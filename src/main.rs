#[cfg(any(test, target_os = "macos"))]
mod anim;
mod capture;
mod insights;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mac;
mod model;
#[cfg(any(test, target_os = "macos", target_os = "linux"))]
#[cfg_attr(target_os = "linux", allow(dead_code))]
mod state;
mod storage;
#[cfg(test)]
mod tests;
mod update;
mod usage;

use std::io::{self, Read, Write};
use storage::{directory, today};

fn main() {
    if let Err(e) = run() {
        eprintln!("TokenRail: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    match command.as_deref() {
        None | Some("-psn_0_0") => {
            #[cfg(target_os = "macos")]
            mac::launch();
            #[cfg(target_os = "linux")]
            linux::launch()?;
            #[cfg(not(any(target_os = "macos", target_os = "linux")))]
            return Err("The sidebar requires macOS. Try --help for feed commands.".into());
        }
        #[cfg(target_os = "linux")]
        Some("desktop-data") => linux::desktop(args.next().as_deref())?,
        Some("insights") => {
            if args.next().is_some() {
                return Err("Usage: tokenrail insights".into());
            }
            let state = state::State::load(storage::read(&directory())?, today());
            let now = unsafe { libc::time(std::ptr::null_mut()) } as i64;
            println!("{}", insights::snapshot(&state, now));
        }
        Some("--version" | "-V") => println!("TokenRail {}", env!("CARGO_PKG_VERSION")),
        Some("record" | "tap" | "devin") => {
            let devin = command.as_deref() == Some("devin");
            let alias = args.next();
            let budget = if devin { args.next() } else { None };
            if args.next().is_some() {
                return Err("Quote the model name".into());
            }
            let mut bytes = Vec::new();
            const LIMIT: u64 = 16 * 1024 * 1024;
            io::stdin()
                .take(LIMIT + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            if bytes.len() as u64 > LIMIT {
                return Err("Response exceeds 16 MiB".into());
            }
            if command.as_deref() == Some("tap") {
                io::stdout().write_all(&bytes).map_err(|e| e.to_string())?
            }
            let data = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if devin {
                let amount = |s: Option<String>| {
                    s.and_then(|v| v.parse::<f64>().ok())
                        .ok_or("Usage: tokenrail devin PRICE_PER_ACU DAILY_BUDGET")
                };
                let rate = amount(alias)?;
                let limit = amount(budget)?;
                storage::update(&directory(), |s| s.devin(today(), &data, rate, limit))?;
            } else {
                let (mut name, delta) = usage::parse(&data, alias.as_deref())?;
                storage::update(&directory(), |s| {
                    if alias.is_none()
                        && (data.get("eval_count").is_some()
                            || data.get("prompt_eval_count").is_some())
                    {
                        s.match_ollama(&mut name);
                    }
                    s.record(today(), name, delta)
                })?;
            }
            #[cfg(target_os = "macos")]
            mac::notify();
        }
        Some("status") => {
            let verbose_flag = match args.next().as_deref() {
                None => false,
                Some("--verbose" | "-v") if args.next().is_none() => true,
                _ => return Err("Usage: tokenrail status [--verbose]".into()),
            };
            let db = storage::read(&directory())?;
            let verbose = verbose_flag || db.settings.verbose;
            let group = db.settings.group_quotas;
            for (i, m) in db.live.iter().enumerate() {
                let visibility = if m.hidden() {
                    Some("hidden")
                } else if verbose && model::rail_overflow(&db.live, group, i) {
                    Some("temporarily hidden (rail full)")
                } else {
                    None
                };
                let s = m.summary(today(), db.settings.period);
                let amount = if s.unpriced && s.spent == 0. {
                    "No price data".to_string()
                } else if s.estimated {
                    format!("{} API estimate", s.money_label(db.settings))
                } else {
                    format!("{} spent", s.money_label(db.settings))
                };
                if s.managed {
                    let mut quota = s.quota_label();
                    if let Some(q) = s.account {
                        quota.push_str(&format!(" used · resets {}", q.reset_label()));
                        if m.snapshot_quota {
                            quota.push_str(" · local snapshot");
                        }
                        if verbose {
                            quota.push_str(&format!(
                                " · checked {}s ago",
                                storage::now().saturating_sub(q.fetched_at)
                            ));
                        }
                        if let Some(w) = q.weekly {
                            quota.push_str(&format!(" · Week {}", model::quota_percent(w)));
                        }
                    }
                    if let Some(q) = m.last_account {
                        quota.push_str(&format!(" · {}", q.historical_label()));
                    }
                    if verbose && let Some(price) = m.quote() {
                        quota.push_str(&format!(
                            " · API prices checked {}h ago · expire in {}h",
                            storage::now().saturating_sub(price.checked) / 3600,
                            price.expires.saturating_sub(storage::now()) / 3600
                        ));
                    }
                    if verbose && let Some(label) = visibility {
                        quota.push_str(" · ");
                        quota.push_str(label);
                    }
                    println!(
                        "{}\t{} new tokens\t{}\t{} total · {} input · {} output · {} cache read · {} cache write\t{}",
                        m.name,
                        s.headline(),
                        quota,
                        s.tokens,
                        s.input,
                        s.output,
                        s.cached,
                        s.write,
                        amount
                    );
                    continue;
                }
                let mut extras = Vec::new();
                if verbose {
                    extras.push(format!(
                        "in {} / out {} / cache {}",
                        model::compact(s.input),
                        model::compact(s.output),
                        model::compact(s.cached)
                    ));
                    if s.reasoning > 0 {
                        extras.push(format!("think {}", model::compact(s.reasoning)));
                    }
                    if let Some(label) = visibility {
                        extras.push(label.into());
                    }
                }
                if let Some(hit) = s.cache_hit_rate() {
                    let pct = (hit * 100.0).round() as u64;
                    if s.cache_saved >= 0.005 {
                        extras.push(format!(
                            "{pct}% cached (saved {})",
                            db.settings.money(s.cache_saved)
                        ));
                    } else {
                        extras.push(format!("{pct}% cached"));
                    }
                }
                if s.calls > 0 {
                    extras.push(format!("{} calls", s.calls));
                }
                if let Some(tps) = s.tok_per_sec() {
                    extras.push(format!("{tps:.0} tok/s"));
                }
                if extras.is_empty() {
                    println!(
                        "{}\t{} tokens\t{}\t{} used",
                        m.name,
                        s.tokens,
                        amount,
                        s.percent()
                    );
                } else {
                    println!(
                        "{}\t{} tokens\t{}\t{} used\t{}",
                        m.name,
                        s.tokens,
                        amount,
                        s.percent(),
                        extras.join(" · ")
                    );
                }
            }
        }
        Some("sync") => {
            #[cfg(target_os = "macos")]
            mac::request_companion_refresh();
            let report = capture::sync_default(&directory())?;
            if report.events > 0 || report.models_discovered > 0 {
                #[cfg(target_os = "macos")]
                mac::notify();
            }
            println!(
                "Synced {} new calls ({} tokens) across {} log files; discovered {} local models.",
                report.events, report.tokens, report.files_scanned, report.models_discovered
            );
        }
        Some("agents") => {
            if args.next().is_some() {
                return Err("Usage: tokenrail agents".into());
            }
            let db = storage::read(&directory()).unwrap_or_default();
            let watched = capture::existing_watched_directories();
            println!(
                "Auto-capture: {}  ({} watched folder{})",
                if db.settings.auto_capture {
                    "enabled"
                } else {
                    "disabled"
                },
                watched.len(),
                if watched.len() == 1 { "" } else { "s" }
            );
            if !db.cursor_models.is_empty() {
                let choices: Vec<_> = db
                    .cursor_models
                    .iter()
                    .map(|m| (&m.name, db.live_index(&m.name).is_some()))
                    .collect();
                let tracked = choices.iter().filter(|(_, active)| *active).count();
                println!(
                    "Cursor       {} models · {} tracked",
                    db.cursor_models.len(),
                    tracked
                );
                for (name, active) in choices {
                    let state = if active { "tracked" } else { "available" };
                    println!("  {name}  {state}");
                }
            }
            for agent in capture::detected_agents() {
                if agent.detected {
                    let joined: Vec<String> = agent
                        .paths
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect();
                    println!("{:<12} detected   {}", agent.name, joined.join(", "));
                } else {
                    println!("{:<12} not found", agent.name);
                }
            }
        }
        Some("serve") => {
            let port = match args.next() {
                None => 4319,
                Some(p) => p
                    .parse::<u16>()
                    .map_err(|_| "Usage: tokenrail serve [PORT]")?,
            };
            if args.next().is_some() {
                return Err("Usage: tokenrail serve [PORT]".into());
            }
            capture::serve_http(port, &directory(), || {
                #[cfg(target_os = "macos")]
                mac::notify();
            })?;
        }
        Some("update") => {
            let force = match args.next().as_deref() {
                None => false,
                Some("--force" | "-f") => true,
                _ => return Err("Usage: tokenrail update [--force]".into()),
            };
            if args.next().is_some() {
                return Err("Usage: tokenrail update [--force]".into());
            }
            update::run_cli_update(force)?;
        }
        Some("--help" | "-h") => println!(
            "tokenrail                 Open the desktop sidebar\ntokenrail record [MODEL]  Read one usage response from stdin\ntokenrail tap [MODEL]     Also forward that response to stdout\ntokenrail devin RATE CAP  Import daily ACU totals from stdin\ntokenrail sync            Import local agent logs and discover Ollama/LM Studio models\ntokenrail agents          List supported local agents and detected log paths\ntokenrail serve [PORT]    Run localhost HTTP collector on 127.0.0.1 (default 4319)\ntokenrail insights        Print quota timing and 30-day history as JSON\ntokenrail status [-v]     Show live totals, add --verbose for breakdown and visibility\ntokenrail update          Download and install the latest macOS release"
        ),
        _ => return Err("Unknown command. Try --help.".into()),
    }
    Ok(())
}
