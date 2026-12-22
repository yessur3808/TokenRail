//! Automatic local AI agent log capture (Claude Code, Codex CLI, Gemini CLI,
//! OpenCode), local weight discovery (Ollama, LM Studio), and zero-dependency
//! localhost HTTP collector (`tokenrail serve`).
//!
//! Designed for 0.0% idle CPU: on macOS, `FSEvents` wakes capture only when
//! watched agent log folders change, and incremental file-offset + mtime
//! cursors skip unchanged files in microseconds without double-counting.

use crate::{
    model::Store,
    storage::{self, day_from_unix, today},
    usage::{self, Usage},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    net::{TcpListener, TcpStream},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const MAX_SCAN_DEPTH: usize = 6;
const MAX_SEEN_IDS: usize = 2048;
const MAX_HTTP_HEADER: usize = 16 * 1024;
const MAX_HTTP_BODY: usize = 16 * 1024 * 1024;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncReport {
    pub events: usize,
    pub tokens: u64,
    pub files_scanned: usize,
    pub models_discovered: usize,
}

#[derive(Default, Serialize, Deserialize)]
struct CaptureCursor {
    files: BTreeMap<String, FileCursor>,
}

#[derive(Default, Clone, Serialize, Deserialize)]
struct FileCursor {
    mtime: u64,
    size: u64,
    offset: u64,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    codex_total: u64,
    #[serde(default)]
    seen_ids: Vec<String>,
}

/// Parses an ISO-8601 timestamp prefix (`YYYY-MM-DDTHH:MM:SS...`) into a local calendar day ordinal.
pub fn parse_iso_day(ts: &str) -> Option<i32> {
    let b = ts.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || (b[10] != b'T' && b[10] != b' ') {
        return None;
    }
    let y: i64 = ts.get(0..4)?.parse().ok()?;
    let m: i64 = ts.get(5..7)?.parse().ok()?;
    let d: i64 = ts.get(8..10)?.parse().ok()?;
    let hh: i64 = ts.get(11..13)?.parse().ok()?;
    let mm: i64 = ts.get(14..16)?.parse().ok()?;
    let ss: i64 = ts.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    // Howard Hinnant's civil_to_days algorithm (days since 1970-01-01 UTC).
    let y_adj = y - if m <= 2 { 1 } else { 0 };
    let era = y_adj.div_euclid(400);
    let yoe = y_adj - era * 400;
    let mp = m + if m > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let mut unix = days * 86400 + hh * 3600 + mm * 60 + ss.min(59);

    // Handle optional timezone offset (+HH:MM / -HH:MM) after fractional seconds.
    let rest = &ts[19..];
    let tz = rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    if let Some(sign) = tz.bytes().next().filter(|&c| c == b'+' || c == b'-')
        && tz.len() >= 6
        && tz.as_bytes()[3] == b':'
        && let (Ok(oh), Ok(om)) = (tz[1..3].parse::<i64>(), tz[4..6].parse::<i64>())
    {
        let off = (oh * 3600 + om * 60) * if sign == b'+' { 1 } else { -1 };
        unix -= off;
    }
    Some(day_from_unix(unix))
}

#[derive(Clone, Copy)]
enum AgentKind {
    ClaudeCode,
    CodexCli,
    GeminiCli,
    OpenCode,
}

fn default_agent_roots() -> Vec<(AgentKind, PathBuf)> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    let mut roots = vec![
        (AgentKind::ClaudeCode, home.join(".claude/projects")),
        (AgentKind::ClaudeCode, home.join(".config/claude/projects")),
        (AgentKind::CodexCli, home.join(".codex/sessions")),
        (AgentKind::GeminiCli, home.join(".gemini/tmp")),
        (
            AgentKind::OpenCode,
            home.join(".local/share/opencode/storage/message"),
        ),
    ];
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from) {
        roots.push((AgentKind::ClaudeCode, dir.join("projects")));
    }
    if let Some(dir) = std::env::var_os("CODEX_HOME").map(PathBuf::from) {
        roots.push((AgentKind::CodexCli, dir.join("sessions")));
    }
    roots
}

/// Specific local agent & model directories watched via macOS FSEvents when auto-capture is enabled.
#[cfg(any(test, target_os = "macos"))]
pub fn watched_directories() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = default_agent_roots()
        .into_iter()
        .map(|(_, path)| path)
        .collect();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let ollama = std::env::var_os("OLLAMA_MODELS")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".ollama/models"));
        dirs.push(ollama.join("manifests"));
        dirs.push(home.join(".lmstudio/models"));
        dirs.push(home.join(".cache/lm-studio/models"));
    }
    dirs.sort();
    dirs.dedup();
    dirs
}

fn read_cursor(dir: &Path) -> CaptureCursor {
    fs::read(dir.join("capture.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn write_cursor(dir: &Path, cursor: &CaptureCursor) -> Result<(), String> {
    let temp = dir.join("capture.tmp");
    let mut f = File::options()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temp)
        .map_err(|e| e.to_string())?;
    f.write_all(&serde_json::to_vec(cursor).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    fs::rename(&temp, dir.join("capture.json")).map_err(|e| e.to_string())
}

fn collect_recent_files(
    root: &Path,
    ext: &str,
    cutoff_secs: u64,
    depth: usize,
    out: &mut Vec<(PathBuf, u64, u64)>,
) {
    if depth > MAX_SCAN_DEPTH || !root.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            collect_recent_files(&path, ext, cutoff_secs, depth + 1, out);
        } else if ft.is_file()
            && path.extension().and_then(|e| e.to_str()) == Some(ext)
            && let Ok(meta) = entry.metadata()
        {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            if mtime >= cutoff_secs {
                out.push((path, mtime, meta.len()));
            }
        }
    }
}

/// Reads only complete `\n`-terminated lines starting from `cursor.offset`.
fn read_new_lines(path: &Path, offset: &mut u64) -> Vec<String> {
    let Ok(mut file) = File::open(path) else {
        return Vec::new();
    };
    if file.seek(SeekFrom::Start(*offset)).is_err() {
        return Vec::new();
    }
    let mut reader = BufReader::new(file);
    let mut lines = Vec::new();
    let mut pos = *offset;
    let mut buf = String::new();
    loop {
        buf.clear();
        match reader.read_line(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                // Only advance past complete lines so an active mid-write line is retried next sync.
                if buf.ends_with('\n') {
                    pos += n as u64;
                    let trimmed = buf.trim();
                    if !trimmed.is_empty() {
                        lines.push(trimmed.to_string());
                    }
                } else {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    *offset = pos;
    lines
}

fn parse_claude_batch(
    lines: &[String],
    cursor: &mut FileCursor,
    fallback_day: i32,
) -> Vec<(i32, String, Usage)> {
    let existing: HashSet<&str> = cursor.seen_ids.iter().map(String::as_str).collect();
    // Collapse streaming lines sharing the same message.id within a batch to the final entry.
    let mut order: Vec<String> = Vec::new();
    let mut keyed: BTreeMap<String, (i32, String, Usage)> = BTreeMap::new();
    let mut unkeyed: Vec<(i32, String, Usage)> = Vec::new();

    for line in lines {
        if !line.contains("\"usage\"") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if v["type"].as_str() != Some("assistant") {
            continue;
        }
        let Some(msg) = v.get("message").filter(|m| m.is_object()) else {
            continue;
        };
        let Some(u) = msg.get("usage").filter(|u| u.is_object()) else {
            continue;
        };
        let model = msg["model"]
            .as_str()
            .filter(|m| !m.is_empty() && *m != "<synthetic>")
            .unwrap_or("Claude Code");
        let input = u["input_tokens"].as_u64().unwrap_or(0);
        let output = u["output_tokens"].as_u64().unwrap_or(0);
        let cached = u["cache_read_input_tokens"].as_u64().unwrap_or(0);
        let write = u["cache_creation_input_tokens"].as_u64().unwrap_or(0);
        if input == 0 && output == 0 && cached == 0 && write == 0 {
            continue;
        }
        let reasoning = u
            .pointer("/output_tokens_details/thinking_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .min(output);
        let day = v["timestamp"]
            .as_str()
            .and_then(parse_iso_day)
            .unwrap_or(fallback_day);
        let delta = Usage {
            input,
            output,
            cached,
            write,
            calls: 1,
            reasoning,
            ..Usage::default()
        };
        let id = msg["id"]
            .as_str()
            .or_else(|| v["requestId"].as_str())
            .or_else(|| v["uuid"].as_str());
        if let Some(id) = id {
            if existing.contains(id) {
                continue;
            }
            if !keyed.contains_key(id) {
                order.push(id.to_string());
            }
            keyed.insert(id.to_string(), (day, model.to_string(), delta));
        } else {
            unkeyed.push((day, model.to_string(), delta));
        }
    }

    let mut out = Vec::with_capacity(order.len() + unkeyed.len());
    for id in order {
        if let Some(ev) = keyed.remove(&id) {
            out.push(ev);
        }
        cursor.seen_ids.push(id);
    }
    if cursor.seen_ids.len() > MAX_SEEN_IDS {
        let drop_n = cursor.seen_ids.len() - MAX_SEEN_IDS;
        cursor.seen_ids.drain(0..drop_n);
    }
    out.extend(unkeyed);
    out
}

fn parse_codex_batch(
    lines: &[String],
    cursor: &mut FileCursor,
    fallback_day: i32,
) -> Vec<(i32, String, Usage)> {
    let mut out = Vec::new();
    for line in lines {
        if !line.contains("\"token_count\"")
            && !line.contains("\"model\"")
            && !line.contains("\"turn_context\"")
            && !line.contains("\"session_meta\"")
            && !line.contains("\"world_state\"")
        {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let kind = v["type"].as_str().unwrap_or("");
        let pl = &v["payload"];
        if let Some(m) = pl["model"]
            .as_str()
            .or_else(|| pl.pointer("/state/model").and_then(Value::as_str))
            .or_else(|| {
                pl.pointer("/base_instructions/provenance/model")
                    .and_then(Value::as_str)
            })
            .filter(|m| !m.is_empty())
        {
            cursor.model = Some(m.to_string());
        }
        if kind != "event_msg" || pl["type"].as_str() != Some("token_count") {
            continue;
        }
        let info = &pl["info"];
        if !info.is_object() {
            continue;
        }
        let total = info
            .pointer("/total_token_usage/total_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if total > 0 && total <= cursor.codex_total {
            continue;
        }
        let last = &info["last_token_usage"];
        if !last.is_object() {
            continue;
        }
        let input_total = last["input_tokens"].as_u64().unwrap_or(0);
        let cached = last["cached_input_tokens"].as_u64().unwrap_or(0);
        let write = last["cache_write_input_tokens"].as_u64().unwrap_or(0);
        let output = last["output_tokens"].as_u64().unwrap_or(0);
        let reasoning = last["reasoning_output_tokens"]
            .as_u64()
            .unwrap_or(0)
            .min(output);
        if input_total == 0 && output == 0 && cached == 0 && write == 0 {
            continue;
        }
        if total > 0 {
            cursor.codex_total = total;
        }
        let day = v["timestamp"]
            .as_str()
            .and_then(parse_iso_day)
            .unwrap_or(fallback_day);
        let model = cursor.model.clone().unwrap_or_else(|| "Codex".to_string());
        out.push((
            day,
            model,
            Usage {
                input: input_total.saturating_sub(cached),
                output,
                cached,
                write,
                calls: 1,
                reasoning,
                ..Usage::default()
            },
        ));
    }
    out
}

/// Parses Gemini CLI session JSON files (`~/.gemini/tmp/<hash>/chats/session-*.json`).
/// Returns `None` if the file could not be read or parsed (e.g. mid-write) so it is retried next sync.
fn parse_gemini_file(
    path: &Path,
    cursor: &mut FileCursor,
    fallback_day: i32,
) -> Option<Vec<(i32, String, Usage)>> {
    // Only inspect chat session files under `chats/`.
    if path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        != Some("chats")
    {
        return Some(Vec::new());
    }
    let bytes = fs::read(path).ok()?;
    let v = serde_json::from_slice::<Value>(&bytes).ok()?;
    let Some(messages) = v["messages"].as_array() else {
        return Some(Vec::new());
    };
    let session_id = v["sessionId"].as_str().unwrap_or("");
    let existing: HashSet<String> = cursor.seen_ids.iter().cloned().collect();
    let mut out = Vec::new();

    for (idx, msg) in messages.iter().enumerate() {
        if msg["type"].as_str() != Some("gemini") {
            continue;
        }
        let Some(tok) = msg.get("tokens").filter(|t| t.is_object()) else {
            continue;
        };
        let id = msg["id"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{session_id}:{idx}"));
        if existing.contains(&id) {
            continue;
        }
        let input_raw = tok["input"].as_u64().unwrap_or(0);
        let output_raw = tok["output"].as_u64().unwrap_or(0);
        let cached = tok["cached"].as_u64().unwrap_or(0);
        let thoughts = tok["thoughts"].as_u64().unwrap_or(0);
        let tool = tok["tool"].as_u64().unwrap_or(0);
        if input_raw == 0 && output_raw == 0 && cached == 0 && thoughts == 0 && tool == 0 {
            continue;
        }
        let model = msg["model"]
            .as_str()
            .filter(|m| !m.is_empty())
            .unwrap_or("Gemini CLI")
            .to_string();
        let day = msg["timestamp"]
            .as_str()
            .and_then(parse_iso_day)
            .unwrap_or(fallback_day);
        let out_total = output_raw + thoughts;
        out.push((
            day,
            model,
            Usage {
                input: input_raw.saturating_sub(cached) + tool,
                output: out_total,
                cached,
                calls: 1,
                reasoning: thoughts.min(out_total),
                ..Usage::default()
            },
        ));
        cursor.seen_ids.push(id);
    }
    if cursor.seen_ids.len() > MAX_SEEN_IDS {
        let drop_n = cursor.seen_ids.len() - MAX_SEEN_IDS;
        cursor.seen_ids.drain(0..drop_n);
    }
    Some(out)
}

/// Parses OpenCode per-message JSON files (`~/.local/share/opencode/storage/message/<session>/<msg>.json`).
/// Returns `None` on unreadable/malformed JSON or in-flight assistant turns so they are retried next sync.
fn parse_opencode_file(
    path: &Path,
    cursor: &mut FileCursor,
    fallback_day: i32,
) -> Option<Vec<(i32, String, Usage)>> {
    let bytes = fs::read(path).ok()?;
    let v = serde_json::from_slice::<Value>(&bytes).ok()?;
    if v["role"].as_str() != Some("assistant") {
        return Some(Vec::new());
    }
    // Wait until the message has finished streaming (`time.completed` is set).
    // When completed, the file grows/updates its mtime so it will be scanned again automatically.
    let Some(completed_ms) = v.pointer("/time/completed").and_then(Value::as_i64) else {
        return Some(Vec::new());
    };
    let Some(tok) = v.get("tokens").filter(|t| t.is_object()) else {
        return Some(Vec::new());
    };
    let id = v["id"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| path.file_stem().and_then(|s| s.to_str()).map(str::to_owned))
        .unwrap_or_default();
    if !id.is_empty() && cursor.seen_ids.iter().any(|s| s == &id) {
        return Some(Vec::new());
    }
    let input = tok["input"].as_u64().unwrap_or(0);
    let output = tok["output"].as_u64().unwrap_or(0);
    let reasoning = tok["reasoning"].as_u64().unwrap_or(0);
    let cached = tok
        .pointer("/cache/read")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let write = tok
        .pointer("/cache/write")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cost = v["cost"]
        .as_f64()
        .filter(|n| (0.0..=1e12).contains(n))
        .unwrap_or(0.0);
    if input == 0 && output == 0 && cached == 0 && write == 0 && cost == 0.0 {
        return Some(Vec::new());
    }
    let model = v["modelID"]
        .as_str()
        .or_else(|| v["model"].as_str())
        .filter(|m| !m.is_empty())
        .unwrap_or("OpenCode")
        .to_string();
    let secs = if completed_ms > 10_000_000_000 {
        completed_ms / 1000
    } else {
        completed_ms
    };
    let day = if secs > 1_000_000_000 {
        day_from_unix(secs)
    } else {
        fallback_day
    };
    let mut delta = Usage {
        input,
        output,
        cached,
        write,
        calls: 1,
        reasoning: reasoning.min(output),
        ..Usage::default()
    };
    if cost > 0.0 {
        delta = Usage {
            cost,
            prepaid: delta.tokens(),
            calls: 1,
            reasoning: delta.reasoning,
            ..Usage::default()
        };
    }
    if !id.is_empty() {
        cursor.seen_ids.push(id);
        if cursor.seen_ids.len() > MAX_SEEN_IDS {
            let drop_n = cursor.seen_ids.len() - MAX_SEEN_IDS;
            cursor.seen_ids.drain(0..drop_n);
        }
    }
    Some(vec![(day, model, delta)])
}

// Inspect directory entries only. Never load model weights or start a local server.
fn entries(root: &Path, directories: bool) -> impl Iterator<Item = fs::DirEntry> {
    fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(move |e| {
            e.file_type()
                .is_ok_and(|t| if directories { t.is_dir() } else { t.is_file() })
        })
}

pub fn discover_ollama_models(manifests_root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for namespace in entries(&manifests_root.join("registry.ollama.ai"), true) {
        let ns = namespace.file_name();
        let Some(ns) = ns.to_str() else { continue };
        for model in entries(&namespace.path(), true) {
            let name = model.file_name();
            let Some(name) = name.to_str() else { continue };
            let id = if ns == "library" {
                name.to_owned()
            } else {
                format!("{ns}/{name}")
            };
            for file in entries(&model.path(), false) {
                let tag = file.file_name();
                let Some(tag) = tag.to_str() else { continue };
                found.push(if tag == "latest" {
                    id.clone()
                } else {
                    format!("{id}:{tag}")
                });
            }
        }
    }
    found.sort();
    found
}

pub fn discover_lmstudio_models(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for publisher in entries(root, true) {
        for repo in entries(&publisher.path(), true) {
            if entries(&repo.path(), false).any(|file| {
                let name = file.file_name().to_string_lossy().to_ascii_lowercase();
                name.ends_with(".gguf") || name.ends_with(".safetensors")
            }) && let Ok(id) = repo.path().strip_prefix(root)
                && let Some(id) = id.to_str()
            {
                found.push(id.to_owned());
            }
        }
    }
    found.sort();
    found
}

fn default_local_models() -> Vec<String> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    let ollama = std::env::var_os("OLLAMA_MODELS")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".ollama/models"));
    let mut out = discover_ollama_models(&ollama.join("manifests"));
    out.extend(discover_lmstudio_models(&home.join(".lmstudio/models")));
    out.extend(discover_lmstudio_models(
        &home.join(".cache/lm-studio/models"),
    ));
    out.sort();
    out.dedup();
    out
}

/// Syncs new usage deltas from the given agent roots into `store_dir/usage.json`.
#[cfg(test)]
pub fn sync_roots(
    store_dir: &Path,
    claude_root: Option<&Path>,
    codex_root: Option<&Path>,
    gemini_root: Option<&Path>,
    opencode_root: Option<&Path>,
    now_day: i32,
) -> Result<SyncReport, String> {
    let mut roots = Vec::new();
    if let Some(p) = claude_root {
        roots.push((AgentKind::ClaudeCode, p.to_path_buf()));
    }
    if let Some(p) = codex_root {
        roots.push((AgentKind::CodexCli, p.to_path_buf()));
    }
    if let Some(p) = gemini_root {
        roots.push((AgentKind::GeminiCli, p.to_path_buf()));
    }
    if let Some(p) = opencode_root {
        roots.push((AgentKind::OpenCode, p.to_path_buf()));
    }
    sync_with_roots(store_dir, &roots, &[], now_day)
}

pub fn sync_default(store_dir: &Path) -> Result<SyncReport, String> {
    let roots = default_agent_roots();
    let discovered = default_local_models();
    sync_with_roots(store_dir, &roots, &discovered, today())
}

fn sync_with_roots(
    store_dir: &Path,
    roots: &[(AgentKind, PathBuf)],
    discovered_models: &[String],
    now_day: i32,
) -> Result<SyncReport, String> {
    fs::create_dir_all(store_dir).map_err(|e| e.to_string())?;
    let lock = File::options()
        .mode(0o600)
        .create(true)
        .append(true)
        .open(store_dir.join("capture.lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;

    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let cutoff = now_secs.saturating_sub(30 * 86400);

    let mut cursor = read_cursor(store_dir);
    let mut pending: Vec<(i32, String, Usage)> = Vec::new();
    let mut report = SyncReport::default();
    let mut active_keys: HashSet<String> = HashSet::new();
    let mut cursor_dirty = false;

    for (kind, root) in roots {
        let ext = match kind {
            AgentKind::ClaudeCode | AgentKind::CodexCli => "jsonl",
            AgentKind::GeminiCli | AgentKind::OpenCode => "json",
        };
        let mut files = Vec::new();
        collect_recent_files(root, ext, cutoff, 0, &mut files);
        for (path, mtime, size) in files {
            let key = path.to_string_lossy().into_owned();
            active_keys.insert(key.clone());
            let entry = cursor.files.entry(key).or_default();
            if entry.mtime == mtime && entry.size == size {
                continue;
            }
            report.files_scanned += 1;
            let batch = match kind {
                AgentKind::ClaudeCode | AgentKind::CodexCli => {
                    if size < entry.offset {
                        entry.offset = 0;
                        entry.codex_total = 0;
                        entry.seen_ids.clear();
                    }
                    let lines = read_new_lines(&path, &mut entry.offset);
                    entry.mtime = mtime;
                    entry.size = size;
                    cursor_dirty = true;
                    if lines.is_empty() {
                        continue;
                    }
                    match kind {
                        AgentKind::ClaudeCode => parse_claude_batch(&lines, entry, now_day),
                        AgentKind::CodexCli => parse_codex_batch(&lines, entry, now_day),
                        _ => Vec::new(),
                    }
                }
                AgentKind::GeminiCli => {
                    let Some(evs) = parse_gemini_file(&path, entry, now_day) else {
                        continue;
                    };
                    entry.mtime = mtime;
                    entry.size = size;
                    cursor_dirty = true;
                    evs
                }
                AgentKind::OpenCode => {
                    let Some(evs) = parse_opencode_file(&path, entry, now_day) else {
                        continue;
                    };
                    entry.mtime = mtime;
                    entry.size = size;
                    cursor_dirty = true;
                    evs
                }
            };
            for ev in batch {
                report.events += 1;
                report.tokens += ev.2.tokens();
                pending.push(ev);
            }
        }
    }

    // Prune cursor entries for files older than 30 days or deleted.
    let before = cursor.files.len();
    cursor.files.retain(|k, _| active_keys.contains(k));
    if cursor.files.len() != before {
        cursor_dirty = true;
    }

    if !pending.is_empty() || !discovered_models.is_empty() {
        let mut newly_added = 0usize;
        let needs_update = if pending.is_empty() {
            let existing = storage::read(store_dir)?;
            discovered_models
                .iter()
                .any(|name| existing.can_discover(name))
        } else {
            true
        };
        if needs_update {
            storage::update(store_dir, |db: &mut Store| {
                for (day, model, delta) in &pending {
                    db.record_on(now_day, *day, model.clone(), *delta)?;
                }
                for name in discovered_models {
                    if db.ensure_discovered(name.clone()) {
                        newly_added += 1;
                    }
                }
                Ok(())
            })?;
        }
        report.models_discovered = newly_added;
    }
    if cursor_dirty {
        fs::create_dir_all(store_dir).map_err(|e| e.to_string())?;
        write_cursor(store_dir, &cursor)?;
    }

    Ok(report)
}

/// Starts a lightweight localhost-only HTTP collector on `127.0.0.1:<port>`.
pub fn serve_http(port: u16, store_dir: &Path, on_record: impl Fn()) -> Result<(), String> {
    let addr = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&addr).map_err(|e| format!("Could not bind {addr}: {e}"))?;
    eprintln!("TokenRail collector listening on http://{addr}");
    eprintln!("  POST http://{addr}/record   Send any provider JSON response");
    eprintln!("  GET  http://{addr}/status   Read current period totals as JSON");
    for incoming in listener.incoming() {
        let Ok(mut stream) = incoming else { continue };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        if handle_http_connection(&mut stream, store_dir) {
            on_record();
        }
    }
    Ok(())
}

struct HttpRequest {
    method: String,
    target: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

/// Handles one HTTP/1.1 request. Returns `true` when a new usage record was persisted.
pub fn handle_http_connection(stream: &mut TcpStream, store_dir: &Path) -> bool {
    let Some(req) = read_http_request(stream) else {
        write_http_json(stream, 400, &json!({"error": "Malformed HTTP request"}));
        return false;
    };

    let (path, query) = req.target.split_once('?').unwrap_or((&req.target, ""));
    match (req.method.as_str(), path) {
        ("GET", "/health" | "/status") => match storage::read(store_dir) {
            Ok(db) => {
                let d = today();
                let models: Vec<_> = db
                    .live
                    .iter()
                    .map(|m| {
                        let s = m.summary(d, db.settings.period);
                        json!({
                            "model": m.name,
                            "tokens": s.tokens,
                            "input": s.input,
                            "output": s.output,
                            "cached": s.cached,
                            "cache_write": s.write,
                            "reasoning": s.reasoning,
                            "spent": s.spent,
                            "cache_saved": s.cache_saved,
                            "calls": s.calls,
                            "tok_per_sec": s.tok_per_sec(),
                            "percent": s.percent(),
                        })
                    })
                    .collect();
                write_http_json(stream, 200, &json!({"ok": true, "models": models}));
            }
            Err(e) => write_http_json(stream, 500, &json!({"error": e})),
        },
        ("POST", "/record" | "/v1/record") => {
            let alias = req
                .headers
                .get("x-tokenrail-model")
                .cloned()
                .or_else(|| query_param(query, "model"));
            let data: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(e) => {
                    write_http_json(stream, 400, &json!({"error": format!("Invalid JSON: {e}")}));
                    return false;
                }
            };
            let (mut name, delta) = match usage::parse(&data, alias.as_deref()) {
                Ok(v) => v,
                Err(e) => {
                    write_http_json(stream, 400, &json!({"error": e}));
                    return false;
                }
            };
            let tokens = delta.tokens();
            match storage::update(store_dir, |s| {
                if alias.is_none()
                    && (data.get("eval_count").is_some() || data.get("prompt_eval_count").is_some())
                {
                    s.match_ollama(&mut name);
                }
                s.record(today(), name.clone(), delta)
            }) {
                Ok(_) => {
                    write_http_json(
                        stream,
                        200,
                        &json!({"ok": true, "model": name, "tokens": tokens}),
                    );
                    return true;
                }
                Err(e) => write_http_json(stream, 500, &json!({"error": e})),
            }
        }
        _ => write_http_json(stream, 404, &json!({"error": "Not found"})),
    }
    false
}

fn read_http_request(stream: &mut TcpStream) -> Option<HttpRequest> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    let header_end = loop {
        if buf.len() > MAX_HTTP_HEADER {
            return None;
        }
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
    };

    let head = std::str::from_utf8(&buf[..header_end]).ok()?;
    let mut lines = head.split("\r\n");
    let req_line = lines.next()?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();

    let mut headers = BTreeMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let content_len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if content_len > MAX_HTTP_BODY {
        return None;
    }

    let mut body = buf[header_end + 4..].to_vec();
    while body.len() < content_len {
        let want = (content_len - body.len()).min(8192);
        let mut tmp = vec![0u8; want];
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_len);
    Some(HttpRequest {
        method,
        target,
        headers,
        body,
    })
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=')?;
        if k == key && !v.is_empty() {
            return Some(percent_decode(v));
        }
    }
    None
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn write_http_json(stream: &mut TcpStream, status: u16, body: &Value) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Internal Server Error",
    };
    let payload = serde_json::to_vec(body).unwrap_or_default();
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.write_all(&payload);
}
