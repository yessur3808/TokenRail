#!/usr/bin/env python3
"""On-device usage importer with optional CLI quotas and public price updates."""

import collections, contextlib, datetime as dt, fcntl, hashlib, json, os, re
import select, sqlite3, subprocess, sys, tempfile, time
from pathlib import Path
from compression import zstd
from concurrent.futures import ThreadPoolExecutor

# Isolated Python (-I) omits the script directory. Only import the installed sibling.
sys.path.insert(0, str(Path(__file__).resolve().parent))
try:
    import feeds
finally:
    sys.path.pop(0)

os.umask(0o077)
HOME = Path.home()
ROOT = HOME / ".local/share/tokenrail-sync"
APP = HOME / "Library/Application Support/TokenRail"
EPOCH = dt.date(1970, 1, 1)


def unix_seconds(t):
    if isinstance(t, str):
        t = dt.datetime.fromisoformat(t).timestamp()
    if not t:
        return 0
    return int(t / 1000 if t > 1e11 else t)


def day(t):
    t = unix_seconds(t)
    return (dt.date.fromtimestamp(t) - EPOCH).days if t else -1


TODAY = day(time.time())
START = TODAY - 29
NAMES = {
    "codex": "Codex",
    "claude-code": "Claude Code",
    "grok": "Grok",
    "cursor": "Cursor",
    "antigravity": "Antigravity",
    "pi": "Pi",
    "opencode": "OpenCode",
    "devin": "Devin",
    "copilot": "Copilot",
    "gemini": "Gemini CLI",
}


def key(*v):
    return hashlib.sha256(json.dumps(v, separators=(",", ":")).encode()).hexdigest()[
        :40
    ]


def model(x):
    if isinstance(x, dict):
        x = x.get("id") or x.get("modelName") or x.get("modelId")
    return (
        x
        if isinstance(x, str)
        and re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_./+: @()-]{0,95}", x)
        else "unspecified"
    )


def counts(u):
    return tuple(
        u.get(k) or 0
        for k in ("inputTokens", "outputTokens", "cacheReadTokens", "cacheWriteTokens")
    )


def atom(path, obj):
    with tempfile.NamedTemporaryFile("w", dir=path.parent, delete=False) as f:
        json.dump(obj, f, ensure_ascii=False, separators=(",", ":"), allow_nan=False)
        f.flush()
        os.fsync(f.fileno())
    os.replace(f.name, path)


def readonly(p):
    return sqlite3.connect(p.as_uri() + "?mode=ro", uri=True, timeout=1)


def cursor_counts(usage):
    v = counts(usage)
    if usage.get("totalTokens") == sum(v[:2]) and v[0] >= sum(v[2:]):
        return (v[0] - sum(v[2:]), *v[1:])
    return v


def cursor_label(label):
    prefix = "Cursor · "
    if label.startswith(prefix):
        return prefix + feeds.cursor_base(label.removeprefix(prefix))
    return label


class Collector:
    def __init__(self, db, *, verify=False):
        self.db = db
        self.verify = verify
        db.executescript("""
        CREATE TABLE IF NOT EXISTS events(eid TEXT PRIMARY KEY,src TEXT,sid TEXT,label TEXT,d INT,
            inp INT,outp INT,cache INT,writes INT,secondary INT) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS coverage ON events(src,sid,d,secondary);
        CREATE TABLE IF NOT EXISTS activity(eid TEXT PRIMARY KEY, ts INT) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS files(k TEXT PRIMARY KEY,stamp TEXT,pos INT,ctx TEXT,seen INT);
        CREATE TABLE IF NOT EXISTS cursor_requests(
            eid TEXT PRIMARY KEY, rid TEXT NOT NULL, ide INT NOT NULL
        ) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS cursor_by_request ON cursor_requests(rid);
        -- An SDK run can summarize several IDE bubbles. Match one run to
        -- the entire request in the same agent, never to a partial sum.
        CREATE TEMP VIEW IF NOT EXISTS mirrored_requests AS
        WITH records AS (
            SELECT *, CASE WHEN ide=1 THEN -1 ELSE 1 END AS sign
            FROM cursor_requests JOIN events USING(eid) LEFT JOIN activity USING(eid)
        )
        SELECT rid FROM records GROUP BY rid
        HAVING sum(ide=0)=1 AND sum(ide)>0 AND count(ts)=count(*)
           AND min(label)=max(label) AND min(d)=max(d)
           AND abs(max(CASE WHEN ide=0 THEN ts END)-max(CASE WHEN ide=1 THEN ts END))<=60
           AND sum(sign*inp)=0 AND sum(sign*outp)=0
           AND sum(sign*cache)=0 AND sum(sign*writes)=0;
        -- Both usage and tiered pricing must see exactly the same events.
        CREATE TEMP VIEW IF NOT EXISTS counted_events AS
        SELECT * FROM events e
        WHERE (secondary=0 OR NOT EXISTS (
            SELECT 1 FROM events n WHERE n.src=e.src AND n.sid=e.sid AND n.d=e.d AND n.secondary=0))
          AND eid NOT IN (SELECT eid FROM cursor_requests
                          WHERE ide=1 AND rid IN (SELECT rid FROM mirrored_requests));
        """)
        self.errors = collections.Counter()
        self.scanned = collections.Counter()
        self.changed = False
        self.grok_models = {}
        self.last_activity = {}
        self.codex_window = None
        for path in HOME.glob(".grok/sessions/**/events.jsonl"):
            if (path.parent / "usage.json").exists() or day(
                path.stat().st_mtime
            ) < START:
                continue
            try:
                with path.open("rb") as f:
                    models = {
                        model(json.loads(b).get("model_id"))
                        for b in f
                        if b'"turn_started"' in b[:110]
                    }
                if len(models) == 1:
                    sid = key(path.parent.name)
                    name = models.pop()
                    self.grok_models[sid] = name
                    if db.execute(
                        "UPDATE events SET label=? WHERE sid=? AND label='Grok · unspecified'",
                        ("Grok · " + name, sid),
                    ).rowcount:
                        self.changed = True
            except (OSError, ValueError):
                self.errors["grok metadata"] += 1
        self.new_day = db.execute("DELETE FROM events WHERE d<?", (START,)).rowcount
        if self.new_day:
            db.execute("DELETE FROM activity WHERE eid NOT IN (SELECT eid FROM events)")
            db.execute(
                "DELETE FROM cursor_requests WHERE eid NOT IN (SELECT eid FROM events)"
            )
        db.execute("DELETE FROM files WHERE seen<?", (START,))

    def timed(self, src, sid, uid, m, timestamp, v):
        ts = unix_seconds(timestamp)
        self.put(src, sid, uid, m, day(ts), v, ts=ts)

    def cursor_event(self, agent, uid, request, name, timestamp, usage, *, ide):
        if not agent or not uid:
            return
        sid = key(agent)
        ts = unix_seconds(timestamp)
        eid = self.put("cursor", sid, uid, name, day(ts), cursor_counts(usage), ts=ts)
        if eid and isinstance(request, str) and request.strip():
            self.db.execute(
                "INSERT OR IGNORE INTO cursor_requests VALUES(?,?,?)",
                (eid, key(sid, request), int(ide)),
            )

    def put(self, src, sid, uid, m, d, v, secondary=False, *, ts=0):
        if (
            not START <= d <= TODAY
            or not all(type(n) == int and 0 <= n <= 10**12 for n in v)
            or not sum(v)
        ):
            return
        label = NAMES.get(src, model(src)) + " · " + model(m)
        if src == "cursor":
            label = cursor_label(label)
        if len(label.encode()) > 155:
            return
        eid = key(src, uid, secondary)
        written = self.db.execute(
            """INSERT INTO events VALUES(?,?,?,?,?,?,?,?,?,?)
          ON CONFLICT(eid) DO UPDATE SET inp=excluded.inp,outp=excluded.outp,
          cache=excluded.cache,writes=excluded.writes,
          label=CASE WHEN excluded.label='Cursor · unspecified' THEN label ELSE excluded.label END
          WHERE excluded.inp+excluded.outp+excluded.cache+excluded.writes > inp+outp+cache+writes
             OR (src='cursor' AND cache+writes=0 AND excluded.cache+excluded.writes>0
                 AND inp=excluded.inp+excluded.cache+excluded.writes AND outp=excluded.outp)
             OR (label='Cursor · unspecified' AND excluded.label != label AND
                 (excluded.inp,excluded.outp,excluded.cache,excluded.writes)=(inp,outp,cache,writes))""",
            (eid, src, sid, label, d, *v, int(secondary)),
        ).rowcount
        # Existing IDs may reappear in copied sessions. Fill missing timestamps
        # on upgrade, but only advance an existing response for richer counters.
        if ts and ts <= time.time():
            self.db.execute(
                """INSERT INTO activity VALUES(?,?) ON CONFLICT(eid)
                DO UPDATE SET ts=excluded.ts WHERE ? AND excluded.ts > ts""",
                (eid, ts, written),
            )
        self.changed = True
        return eid

    def line(self, src, r, c, fid, stamp):
        sid = c.get("sid", fid)
        if src == "codex":
            p = r.get("payload") or {}
            if p.get("type") == "token_count" and p.get("rate_limits"):
                self.read_limit(r.get("timestamp"), p["rate_limits"])
            if r["type"] == "session_meta":
                if "sid" not in c:
                    c["sid"] = key(p.get("id") or p.get("session_id") or fid)
                    c["child"] = bool(
                        p.get("parent_thread_id") or p.get("forked_from_id")
                    )
            elif r["type"] == "turn_context":
                c["model"] = model(p.get("model"))
            else:
                if r["type"] == "token_usage_record":
                    # Actual response IDs survive copies, retries, compactions and thread forks.
                    c["responses"] = True
                    u = p["usage"]
                    uid = p.get("response_id") or (
                        sid,
                        r["timestamp"],
                        u.get("total_tokens"),
                    )
                elif (
                    r["type"] == "event_msg"
                    and p.get("type") == "token_count"
                    and p.get("info")
                    and not c.get("responses")
                    and not c.get("child")
                ):
                    info = p["info"]
                    total = info["total_token_usage"]["total_tokens"]
                    if total == c.get("total"):
                        return
                    c["total"] = total
                    u = info["last_token_usage"]
                    # A resumed thread may start with the previous response's counters.
                    if not c.get("started") and total != u.get("total_tokens", total):
                        c["started"] = True
                        return
                    c["started"] = True
                    uid = (sid, total)
                else:
                    return
                read = u.get("cached_input_tokens", 0)
                write = u.get("cache_write_input_tokens", 0)
                i, o = u["input_tokens"], u["output_tokens"]
                if i + o == u.get("total_tokens") and i >= read + write:
                    i -= read + write
                elif i + o + write == u.get("total_tokens") and i >= read:
                    i -= read
                self.timed(
                    src,
                    sid,
                    uid,
                    p.get("model") or c.get("model"),
                    r["timestamp"],
                    (i, o, read, write),
                )
        elif src == "claude-code" and r.get("type") == "assistant":
            m = r["message"]
            u = m.get("usage")
            if (
                not u
                or m.get("model") == "<synthetic>"
                or not (m.get("id") or r.get("requestId"))
            ):
                return
            self.timed(
                src,
                key(r.get("sessionId") or fid),
                (r.get("requestId"), m.get("id")),
                m.get("model"),
                r["timestamp"],
                tuple(
                    u.get(k) or 0
                    for k in (
                        "input_tokens",
                        "output_tokens",
                        "cache_read_input_tokens",
                        "cache_creation_input_tokens",
                    )
                ),
            )
        elif (
            src == "antigravity"
            and r.get("type") == "PLANNER_RESPONSE"
            and r.get("status") == "DONE"
        ):
            self.timed(
                src,
                sid,
                (sid, r["step_index"], r["created_at"]),
                r.get("model"),
                r["created_at"],
                tuple(
                    r.get(k) or 0
                    for k in (
                        "input_tokens",
                        "output_tokens",
                        "cache_read_tokens",
                        "cache_write_tokens",
                    )
                ),
            )
        elif src == "cursor" and r.get("usage") and r.get("endedAt"):
            self.cursor_event(
                r["agentId"],
                r["runId"],
                r.get("requestId"),
                r.get("model") or r.get("modelId"),
                r["endedAt"],
                r["usage"],
                ide=False,
            )
        elif src == "pi":
            if r.get("type") == "session":
                c["sid"] = key(r.get("id") or fid)
            m = r.get("message") or {}
            u = m.get("usage")
            if m.get("role") == "assistant" and u:
                self.timed(
                    src,
                    sid,
                    (r.get("id"), r["timestamp"]),
                    m.get("model"),
                    r["timestamp"],
                    tuple(
                        u.get(k) or 0
                        for k in ("input", "output", "cacheRead", "cacheWrite")
                    ),
                )
        elif src == "copilot":
            p = r.get("data") or {}
            if r.get("type") == "assistant.usage":
                self.timed(
                    src,
                    sid,
                    (r.get("id"), r["timestamp"]),
                    p.get("model"),
                    r["timestamp"],
                    counts(p),
                )
        elif src == "zeron":
            e = r["event"]
            if e["type"] == "sessionStarted":
                c.update(
                    src=model(e["harness"]),
                    sid=key(e.get("sessionId") or fid),
                    model=model(e.get("model")),
                )
            elif e["type"] == "usage" and c.get("src") and stamp:
                m = c.get("model")
                if c["src"] == "grok" and m == "unspecified":
                    m = self.grok_models.get(sid, m)
                self.put(c["src"], sid, (fid, r["seq"]), m, stamp, counts(e), True)

    def document(self, src, r, fid):
        if src == "grok":
            for t in r.get("turns", []):
                for name, u in (
                    t.get("modelUsage") or {t.get("primaryModelId"): t}
                ).items():
                    read = u.get("cachedReadTokens", 0)
                    w = u.get("cacheCreationTokens", 0)
                    i, o = u["inputTokens"], u["outputTokens"]
                    if i + o == u.get("totalTokens") and i >= read + w:
                        i -= read + w
                    self.timed(
                        src,
                        key(r["sessionId"]),
                        (r["sessionId"], t["turnNumber"], name),
                        name,
                        t["endedAt"],
                        (i, o, read, w),
                    )
        if src == "gemini":
            for m in r.get("messages", []):
                u = m.get("tokens")
                if m.get("type") == "gemini" and u:
                    read = u.get("cached", 0)
                    self.timed(
                        src,
                        key(r.get("sessionId") or fid),
                        m.get("id") or (fid, m["timestamp"]),
                        m.get("model"),
                        m["timestamp"],
                        (
                            u.get("input", 0) - read + u.get("tool", 0),
                            u.get("output", 0) + u.get("thoughts", 0),
                            read,
                            0,
                        ),
                    )

    def file(self, src, p):
        st = p.stat()
        if day(st.st_mtime) < START or not st.st_size or p.is_symlink():
            return
        fid = key("responses-v2", str(p)) if src == "codex" else key(str(p))
        # Replay v2 summaries once to recover skipped rewrites and link requests.
        if src == "cursor":
            fid = key("cursor-runs-v3", str(p))
        row = self.db.execute(
            "SELECT stamp,pos,ctx FROM files WHERE k=?", (fid,)
        ).fetchone()
        stamp = f"{st.st_ino}:{st.st_size}:{st.st_mtime_ns}"
        if row and stamp == row[0] and not (src == "cursor" and self.verify):
            return
        self.scanned[src] += 1
        c = {}
        pos = 0
        if src == "antigravity":
            c["sid"] = key(p.parents[2].name)
        if src == "copilot":
            c["sid"] = key(p.parent.name)
        if src in ("grok", "gemini"):
            self.document(src, json.loads(p.read_bytes()), fid)
        else:
            compressed = p.suffix == ".zst"
            # Cursor replaces running summaries in place, even on file growth.
            if (
                row
                and src != "cursor"
                and not compressed
                and row[0].split(":")[0] == str(st.st_ino)
                and st.st_size > row[1]
            ):
                pos = row[1]
                c = json.loads(row[2])
            # Journals omit timestamps. Only assign existing entries to unambiguous days.
            journal_day = None
            if src == "zeron" and (
                pos or day(getattr(st, "st_birthtime", 0)) == day(st.st_mtime)
            ):
                journal_day = day(st.st_mtime)
            with zstd.open(p, "rb") if compressed else p.open("rb") as f:
                if pos:
                    f.seek(pos)
                for b in f:
                    if (
                        not b.endswith(b"\n")
                        and not compressed
                        and src not in ("antigravity", "cursor")
                    ):
                        break
                    if src == "cursor" and not b.endswith(b"\n"):
                        # A split final write must be readable again on the next poll.
                        try:
                            json.loads(b)
                        except ValueError:
                            break
                    pos += len(b)
                    if (
                        src == "zeron"
                        and b'"usage"' not in b[:150]
                        and b'"sessionStarted"' not in b[:150]
                    ):
                        continue
                    if src == "codex" and not any(
                        s in b[:220]
                        for s in (
                            b'"session_meta"',
                            b'"turn_context"',
                            b'"token_count"',
                            b'"token_usage_record"',
                        )
                    ):
                        continue
                    if src == "claude-code" and b'"usage":' not in b:
                        continue
                    if src == "antigravity" and b'"PLANNER_RESPONSE"' not in b[:200]:
                        continue
                    if not b.strip():
                        continue
                    try:
                        self.line(src, json.loads(b), c, fid, journal_day)
                    except (
                        ValueError,
                        KeyError,
                        TypeError,
                        AttributeError,
                        IndexError,
                    ):
                        self.errors[src + " record"] += 1
        self.db.execute(
            "INSERT OR REPLACE INTO files VALUES(?,?,?,?,?)",
            (fid, stamp, pos, json.dumps(c), TODAY),
        )

    def cursor_ide(self):
        p = HOME / "Library/Application Support/Cursor/User/globalStorage/state.vscdb"
        if not p.exists():
            return
        fid = key("cursor-ide-v3", str(p))
        stamp = str(
            [
                (f.stat().st_size, f.stat().st_mtime_ns)
                for f in (p, Path(str(p) + "-wal"))
                if f.exists()
            ]
        )
        if (
            not self.verify
            and self.db.execute(
                "SELECT 1 FROM files WHERE k=? AND stamp=?", (fid, stamp)
            ).fetchone()
        ):
            return
        with contextlib.closing(readonly(p)) as db:
            # Some builds put the model only on the corresponding user request.
            # A chat can switch models, so never use a thread's latest selection.
            choices = collections.defaultdict(set)
            replies = []
            for k, kind, request, m, t, usage in db.execute("""
                SELECT key,json_extract(value,'$.type'),json_extract(value,'$.requestId'),
                    coalesce(nullif(json_extract(value,'$.modelInfo.modelName'),''),
                        json_extract(value,'$.modelInfo.modelId'),json_extract(value,'$.modelId')),
                    json_extract(value,'$.createdAt'),json_extract(value,'$.tokenCount')
                FROM cursorDiskKV WHERE key GLOB 'bubbleId:*' AND json_valid(value)
                AND (json_extract(value,'$.type')=1 OR (json_extract(value,'$.type')=2
                  AND (json_extract(value,'$.tokenCount.inputTokens')>0
                    OR json_extract(value,'$.tokenCount.outputTokens')>0)))"""):
                sid = k.split(":")[1]
                name = feeds.cursor_base(model(m))
                if kind == 1:
                    if sid and request and name != "unspecified":
                        choices[sid, request].add(name)
                else:
                    replies.append((sid, request, k, name, t, usage))
            for sid, request, k, name, t, usage in replies:
                candidates = choices.get((sid, request))
                if name == "unspecified" and candidates and len(candidates) == 1:
                    name = next(iter(candidates))
                try:
                    self.cursor_event(
                        sid, k, request, name, t, json.loads(usage), ide=True
                    )
                except (OSError, TypeError, ValueError, OverflowError, AttributeError):
                    self.errors["cursor IDE record"] += 1
        self.db.execute(
            "INSERT OR REPLACE INTO files VALUES(?,?,?,?,?)",
            (fid, stamp, 0, "{}", TODAY),
        )

    def databases(self):
        try:
            self.cursor_ide()
        except (sqlite3.Error, OSError, ValueError, TypeError):
            self.errors["cursor IDE"] += 1
        p = HOME / ".local/share/opencode/opencode.db"
        if p.exists():
            try:
                with contextlib.closing(readonly(p)) as db:
                    table = (
                        "session_message"
                        if db.execute(
                            "SELECT 1 FROM sqlite_master WHERE name='session_message'"
                        ).fetchone()
                        else "message"
                    )
                    for mid, sid, t, s in db.execute(
                        f"SELECT id,session_id,time_created,data FROM {table} WHERE time_created>=?"
                        + (
                            " AND type='assistant'"
                            if table == "session_message"
                            else ""
                        ),
                        ((START - 1) * 86400000,),
                    ):
                        r = json.loads(s)
                        u = r.get("tokens")
                        if not u or r.get("role", "assistant") != "assistant":
                            continue
                        cache = u.get("cache") or {}
                        self.timed(
                            "opencode",
                            key(sid),
                            mid,
                            r.get("model") or r.get("modelID"),
                            t,
                            (
                                u.get("input", 0),
                                u.get("output", 0) + u.get("reasoning", 0),
                                cache.get("read", 0),
                                cache.get("write", 0),
                            ),
                        )
            except (sqlite3.Error, ValueError, TypeError, KeyError, AttributeError):
                self.errors["opencode"] += 1
        p = HOME / ".local/share/devin/cli/sessions.db"
        if p.exists():
            try:
                with contextlib.closing(readonly(p)) as db:
                    for sid, mid, t, s, m in db.execute(
                        """SELECT n.session_id,n.node_id,n.created_at,n.metadata,s.model FROM message_nodes n JOIN sessions s ON n.session_id=s.id WHERE n.metadata IS NOT NULL AND json_valid(n.metadata) AND json_type(n.metadata,'$.usage')='object'"""
                    ):
                        r = json.loads(s)
                        u = r["usage"]
                        v = (
                            counts(u)
                            if "inputTokens" in u
                            else (
                                u.get("input_tokens", 0),
                                u.get("output_tokens", 0),
                                0,
                                0,
                            )
                        )
                        self.timed(
                            "devin",
                            key(sid),
                            (sid, mid),
                            r.get("model") or m,
                            t,
                            v,
                        )
            except (sqlite3.Error, ValueError, TypeError, KeyError, AttributeError):
                self.errors["devin"] += 1

    def read_limit(self, stamp, limits):
        if limits.get("limit_id") not in (None, "codex"):
            return
        try:
            when = int(dt.datetime.fromisoformat(stamp).timestamp())
            if not time.time() - 86400 < when <= time.time():
                return
            window = codex_window(limits, when)
            if window and (
                not self.codex_window or when > self.codex_window["fetched_at"]
            ):
                self.codex_window = window
        except (TypeError, ValueError, OverflowError, OSError):
            pass

    def scan(self, include_zeron=False, cursor_runs=None):
        sources = [
            ("codex", ".codex/sessions/**/rollout-*.jsonl*"),
            ("codex", ".codex/archived_sessions/**/rollout-*.jsonl*"),
            ("claude-code", ".claude/projects/**/*.jsonl"),
            ("cursor", ".cursor/agents/**/runs.ndjson"),
            (
                "antigravity",
                ".gemini/antigravity*/brain/*/.system_generated/logs/transcript.jsonl",
            ),
            ("grok", ".grok/sessions/**/usage.json"),
            ("pi", ".pi/agent/sessions/**/*.jsonl"),
            ("copilot", ".copilot/session-state/**/events.jsonl"),
            ("gemini", ".gemini/tmp/*/chats/session-*.json"),
            ("zeron", ".zeron/orgs/*/*/journals/*.jsonl"),
            ("zeron", ".zeron/profiles/*/journals/*.jsonl"),
        ]
        files = [
            (src, HOME.glob(pat))
            for src, pat in sources
            if src != "zeron" or include_zeron
        ]
        # A Cursor SDK store is independent of journal imports. Only read its run summaries.
        roots = set()
        if include_zeron:
            roots.add(HOME / ".zeron/cursor-state/agents")
        if cursor_runs:
            roots.add(cursor_runs)
        for folder in roots:
            files.append(("cursor", folder.glob("*/runs.ndjson")))
        for src, paths in files:
            for p in paths:
                if p.suffix not in (".json", ".jsonl", ".ndjson", ".zst"):
                    continue
                try:
                    self.file(src, p)
                except (
                    OSError,
                    ValueError,
                    KeyError,
                    TypeError,
                    AttributeError,
                    zstd.ZstdError,
                ) as exc:
                    self.errors[src + " " + type(exc).__name__] += 1
        self.databases()
        if getattr(self, "migrating", False) and any(
            k.startswith("codex") for k in self.errors
        ):
            self.db.rollback()
            raise RuntimeError("Codex rescan incomplete")
        self.db.commit()

    def totals(self):
        # A native session takes precedence over its mirrored Zeron events.
        totals = {}
        self.last_activity.clear()
        for n, d, i, o, r, w, ts in self.db.execute("""
          SELECT label,d,sum(inp),sum(outp),sum(cache),sum(writes),max(ts)
          FROM counted_events LEFT JOIN activity USING(eid)
          GROUP BY label,d ORDER BY d DESC,sum(inp+outp+cache+writes) DESC"""):
            totals[n, str(d)] = [i, o, r, w]
            if ts:
                self.last_activity[n] = max(self.last_activity.get(n, 0), ts)
        return totals


FIELDS = ("input", "output", "cached", "write")
STATE = ROOT / "import.json"
PENDING = ROOT / "pending.json"


def snapshot(v):
    result = {}
    for (name, date), values in v.items():
        result.setdefault(name, {})[date] = list(values)
    return result


def migrate_cursor_rows(rows, prev, cur):
    # Only touch labels owned by this importer. Renaming both the ledger and
    # its checkpoint preserves manual corrections when we apply the next delta.
    for old in list(prev):
        name = cursor_label(old)
        if name == old or old not in rows or name not in cur:
            continue
        alias = rows[old]
        if name not in rows and name not in prev:
            alias["name"] = name
            rows[name] = rows.pop(old)
            prev[name] = prev.pop(old)
            continue
        if name not in rows:
            continue
        target = rows[name]
        if "hidden" in alias:
            target.setdefault("hidden", alias["hidden"])
        target["last_activity"] = max(
            target.get("last_activity", 0), alias.get("last_activity", 0)
        )
        # If both rows already exist, prefer explicit base-model settings.
        # Keep a conflicting override on its own row instead of overwriting it.
        for field, empty in (("token_cap", 0), ("daily", 0.0), ("rates", [0.0] * 4)):
            if target[field] == empty:
                target[field] = alias[field]


def merge(ledger, prev, cur):
    rows = {m["name"]: m for m in ledger["live"]}
    if len(rows) != len(ledger["live"]):
        raise ValueError("duplicate model names")
    prev = prev.copy()
    migrate_cursor_rows(rows, prev, cur)
    for name in dict.fromkeys([*prev, *cur]):
        row = rows.get(name)
        if not row:
            if name not in cur or prev.get(name) == cur[name]:
                continue
            if len(rows) >= 128:
                raise ValueError("TokenRail model limit")
            row = dict(name=name, daily=0.0, token_cap=0, rates=[0.0] * 4, days={})
            ledger["live"].append(row)
            rows[name] = row
        old = prev.get(name, {})
        new = cur.get(name, {})
        for d in old.keys() | new.keys():
            if int(d) < START:
                row["days"].pop(d, None)
                continue
            if old.get(d) == new.get(d):
                continue
            u = row["days"].setdefault(
                d, dict(input=0, output=0, cached=0, write=0, cost=0.0, prepaid=0)
            )
            for field, now, before in zip(
                FIELDS, new.get(d, [0] * 4), old.get(d, [0] * 4)
            ):
                u[field] = max(0, u[field] + now - before)
                if u[field] > 10**15:
                    raise ValueError("usage overflow")
            if not any(u.values()):
                row["days"].pop(d)
        if row["days"] or name in cur:
            continue
        # Expiration removes measurements, not a saved rail selection.
        # A corrected identity (e.g. unspecified -> named) is not expiry.
        if (
            name.startswith("Cursor · ")
            and row.get("hidden") is False
            and old
            and all(int(d) < START for d in old)
        ):
            continue
        # Retain custom settings unless they moved to the consolidated row.
        base = cursor_label(name)
        target = rows.get(base, {}) if base != name and base in cur else {}
        if (
            (row["daily"] and row["daily"] != target.get("daily"))
            or (row["token_cap"] and row["token_cap"] != target.get("token_cap"))
            or (any(row["rates"]) and row["rates"] != target.get("rates"))
        ):
            continue
        ledger["live"].remove(row)
        del rows[name]
    return ledger


def publish(cur, initial=False, activity=None):
    path = APP / "usage.json"
    with (APP / "lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if not path.exists() and initial and not STATE.exists():
            atom(
                path,
                dict(
                    settings=dict(source="Live", display="Percent", period="Today"),
                    live=[],
                    manual=[],
                ),
            )
        ledger = json.loads(path.read_bytes())
        if PENDING.exists():
            txn = json.loads(PENDING.read_bytes())
            if ledger["live"] == txn["after"]:
                atom(STATE, txn["cur"])
            elif ledger["live"] != txn["before"]:
                raise RuntimeError("ambiguous interrupted import")
            PENDING.unlink()
        prev = json.loads(STATE.read_bytes()) if STATE.exists() else {}
        if not prev and not initial and not STATE.exists():
            raise RuntimeError("initialize explicitly")
        activity = activity or {}
        if (
            cur == prev
            and STATE.exists()
            and not any(
                activity.get(m["name"], 0) > m.get("last_activity", 0)
                for m in ledger["live"]
            )
        ):
            return False
        before = json.loads(path.read_bytes())
        if initial and not STATE.exists():
            # Do not replay the same local logs on top of native capture.
            old = {m["name"] for m in ledger["live"]}
            if any(name in old or name.partition(" · ")[2] in old for name in cur):
                raise RuntimeError(
                    "Overlapping live models. Reconcile native capture before importing."
                )
            atom(ROOT / "original.json", before)
        merge(ledger, prev, cur)
        for row in ledger["live"]:
            ts = activity.get(row["name"], 0)
            if ts > row.get("last_activity", 0):
                row["last_activity"] = ts
        atom(PENDING, dict(before=before["live"], after=ledger["live"], cur=cur))
        atom(path, ledger)
        atom(STATE, cur)
        PENDING.unlink()
    return True


def notify():
    subprocess.run(
        [
            "/usr/bin/osascript",
            "-l",
            "JavaScript",
            "-e",
            'ObjC.import("Foundation"); $.NSDistributedNotificationCenter.defaultCenter.postNotificationNameObjectUserInfoDeliverImmediately("org.curie.TokenRail.usageDidChange", null, null, true)',
        ],
        timeout=6,
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


def account_snapshot(names, cache, now):
    # Export only selected usage windows. Never forward account names, IDs or credentials.
    providers = {
        "Claude Code": ("claude-code", "Session"),
        "Codex": ("codex", "Week"),
        "Cursor": ("cursor", "Cursor"),
        "Grok": ("grok", "Week"),
    }
    out = {name: None for name in names}
    for agent, (src, priority) in providers.items():
        matches = [
            val
            for k, val in cache.get("entries", {}).items()
            if k.partition(":")[0] == src
        ]
        if len(matches) != 1:
            continue
        entry = matches[0]
        if not isinstance(entry, dict) or entry.get("error"):
            continue
        stamp = entry.get("fetchedAt")
        if type(stamp) not in (float, int) or not 0 <= now * 1000 - stamp < 900000:
            continue
        usage = entry.get("usage")
        windows = usage.get("windows") if isinstance(usage, dict) else None
        if not isinstance(windows, list):
            continue
        available = {}
        for w in windows:
            if not isinstance(w, dict):
                continue
            label = w.get("label")
            if label not in ("Week", "Session", "Cursor", "Other", "Grok"):
                continue
            q = feeds.window(
                label, w.get("usedFraction"), w.get("resetsAt"), int(stamp // 1000)
            )
            if q and q["valid_until"] > now:
                available[label] = q
        for name in out:
            if not name.startswith(agent + " · "):
                continue
            primary = available.get(priority)
            if not primary and src in ("claude-code", "codex"):
                primary = available.get("Week") or available.get("Session")
            if not primary:
                continue
            out[name] = dict(primary)
            if primary["window"] == "Session" and "Week" in available:
                out[name]["weekly"] = available["Week"]["used"]
                out[name]["valid_until"] = min(
                    primary["valid_until"], available["Week"]["valid_until"]
                )
    return out


def cli_path(flag="--codex-cli"):
    if flag not in sys.argv:
        return None
    path = Path(sys.argv[sys.argv.index(flag) + 1])
    if not path.is_absolute():
        raise ValueError(f"{flag} requires an absolute path")
    return path


def codex_window(limits, fetched):
    # The weekly window can be either primary or secondary. Never guess
    # which limit a window represents from its position in the response.
    result = None
    for field in ("primary", "secondary"):
        w = limits.get(field)
        if not isinstance(w, dict):
            continue
        minutes = w.get("windowDurationMins", w.get("window_minutes"))
        percent = w.get("usedPercent", w.get("used_percent"))
        reset = w.get("resetsAt", w.get("resets_at"))
        if (
            minutes not in (300, 10080)
            or type(percent) not in (int, float)
            or not 0 <= percent <= 100
            or type(reset) is not int
            or reset <= fetched
        ):
            continue
        result = dict(
            used=percent / 100,
            window="Week" if minutes == 10080 else "Session",
            reset=reset,
            fetched_at=fetched,
            valid_until=min(reset, fetched + 900),
        )
        if minutes == 10080:
            break
    return result


def read_codex(cli):
    # Keep stdin open for the replies. EOF can shut the server down before
    # the provider answers. Only request rate limits, never start a turn.
    deadline = time.monotonic() + 10
    with subprocess.Popen(
        [str(cli), "app-server"],
        cwd=ROOT,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        bufsize=0,
    ) as child:
        data = bytearray()

        def send(**message):
            child.stdin.write(json.dumps(message).encode() + b"\n")

        def receive(request_id):
            while True:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError
                if b"\n" not in data:
                    if not select.select([child.stdout], [], [], remaining)[0]:
                        raise TimeoutError
                    chunk = os.read(child.stdout.fileno(), 65536)
                    if not chunk or len(data) > 1048576:
                        raise ValueError("Missing Codex reply")
                    data.extend(chunk)
                    continue
                line, _, rest = data.partition(b"\n")
                data[:] = rest
                response = json.loads(line)
                if response.get("id") == request_id:
                    return response["result"]

        try:
            send(
                id=1,
                method="initialize",
                params={"clientInfo": {"name": "tokenrail", "version": "0.8.1"}},
            )
            receive(1)
            send(method="initialized")
            send(id=2, method="account/rateLimits/read", params=None)
            return codex_window(receive(2)["rateLimits"], int(time.time()))
        finally:
            child.stdin.close()
            try:
                child.wait(timeout=0.5)
            except subprocess.TimeoutExpired:
                child.kill()


def read_json(path):
    try:
        obj = json.loads(path.read_bytes())
        return obj if isinstance(obj, dict) else {}
    except (OSError, ValueError):
        return {}


def claude_window(now):
    # Claude Code's own usage cache. Do not export identity or settings.
    config = read_json(HOME / ".claude.json")
    try:
        u = config["cachedUsageUtilization"]
        if (
            not u["accountUuid"]
            or u["accountUuid"] != config["oauthAccount"]["accountUuid"]
        ):
            return None
        fetched = int(u["fetchedAtMs"] / 1000)
        if not 0 <= now - fetched < 86400:
            return None
        limits = {}
        for field, label in (("five_hour", "Session"), ("seven_day", "Week")):
            w = u["utilization"].get(field) or {}
            value = w.get("utilization")
            if (
                type(value) not in (int, float)
                or not 0 <= value <= 100
                or not w.get("resets_at")
            ):
                continue
            reset = int(dt.datetime.fromisoformat(w["resets_at"]).timestamp())
            if reset > now:
                limits[label] = dict(
                    used=value / 100,
                    window=label,
                    reset=reset,
                    valid_until=min(fetched + 900, reset),
                    fetched_at=fetched,
                )
        if "Session" in limits and "Week" in limits:
            limits["Session"]["weekly"] = limits["Week"]["used"]
            limits["Session"]["valid_until"] = min(
                limits["Week"]["valid_until"], limits["Session"]["valid_until"]
            )
        return limits.get("Session") or limits.get("Week")
    except (TypeError, ValueError, KeyError, AttributeError, OSError, OverflowError):
        return None


def direct_codex(log_window, cli, now, force=False):
    # This cache belongs to TokenRail and contains only a single quota
    # window and retry timing. Discard past resets and clock jumps.
    path = ROOT / "codex-window.json"
    old = read_json(path)
    candidate = old.get("window")
    if not feeds.retained(candidate, now) or candidate["window"] not in (
        "Week",
        "Session",
    ):
        candidate = None
    if feeds.retained(log_window, now) and (
        not candidate or log_window["fetched_at"] > candidate["fetched_at"]
    ):
        candidate = log_window
    retry = old.get("retry", 0)
    if type(retry) is not int or retry > now + 120:
        retry = 0
    # A busy local session must not postpone the independent provider check forever.
    checked = old.get("checked", 0)
    if type(checked) is not int or checked > now:
        checked = 0
    due = now >= retry and (
        not candidate
        or now - (checked or candidate["fetched_at"]) >= 60
        or candidate["valid_until"] <= now
    )
    if cli and (force or due):
        try:
            current = read_codex(cli)
        except (
            OSError,
            ValueError,
            TypeError,
            KeyError,
            AttributeError,
            subprocess.SubprocessError,
        ):
            current = None
        if current:
            candidate, retry, checked = current, 0, current["fetched_at"]
        else:
            retry = now + 60
            if candidate:
                candidate = dict(
                    candidate, valid_until=min(now, candidate["valid_until"])
                )
    new = dict(
        window=candidate,
        retry=retry,
        checked=checked or (candidate or {}).get("fetched_at", 0),
    )
    if old != new:
        atom(path, new)
    return candidate


def consume_refresh():
    # A click is a one-shot override of the normal cache and offline delay.
    try:
        (APP / "refresh-request").unlink()
        return True
    except FileNotFoundError:
        return False


def cli_windows(agent, cli, names, now, force):
    path = ROOT / (agent.lower() + "-windows.json")
    prior = read_json(path)
    due = prior.get("next", 0)
    cached = prior.get("windows")
    cached = (
        {n: q for n, q in cached.items() if n in names and feeds.retained(q, now)}
        if isinstance(cached, dict)
        else {}
    )
    if (
        not force
        and type(due) is int
        and now < due <= now + 300
        and (cached or prior.get("failures"))
    ):
        return cached
    values = feeds.probe(cli, agent, names, ROOT)
    failed = not values
    # Keep older windows out of live rings, even on a partial result.
    for name, q in cached.items():
        if name not in values:
            values[name] = dict(q, valid_until=min(now, q["valid_until"]))
    failures = prior.get("failures")
    if type(failures) is not int or failures < 0:
        failures = 0
    attempts = min(4, failures + 1) if failed else 0
    wait = min(300, 60 * 2 ** max(0, attempts - 1))
    atom(path, dict(windows=values, next=now + wait, failures=attempts))
    return values


def discover_cursor(cli, now, force, diagnostics):
    path = ROOT / "cursor-models.json"
    prior = read_json(path)
    checked = prior.get("checked", 0)
    attempt = prior.get("attempt", 0)
    ids = prior.get("models", [])
    if (
        not isinstance(ids, list)
        or len(ids) > 512
        or not all(isinstance(m, str) and feeds.CURSOR_ID.fullmatch(m) for m in ids)
    ):
        ids = []
    if type(checked) is not int or not 0 < checked <= now or not ids:
        checked, ids = 0, []
    if type(attempt) is not int or not 0 < attempt <= now:
        attempt = 0
    # The account catalog changes much less frequently than its quota.
    interval = 60 if force else 300 if attempt > checked else 3600
    if not attempt or now - attempt >= interval:
        attempt = now
        models = feeds.cursor_models(cli, ROOT)
        if models:
            checked, ids = now, models
        atom(path, dict(attempt=attempt, checked=checked, models=ids))
    if now - checked >= 7 * feeds.DAY:
        ids = []
    if diagnostics is not None:
        diagnostics["cursor_catalog"] = dict(
            models=len(ids), checked=checked, retrying=attempt > checked
        )
    return ["Cursor · " + ident for ident in ids]


def update_accounts(
    log_window=None,
    cli=None,
    include_zeron=False,
    *,
    commands=None,
    cursor_cli=None,
    cursor_ids=(),
    clear_catalog=False,
    snapshot_path=None,
    diagnostics=None,
):
    if not STATE.exists():
        return False
    tracked = read_json(STATE)
    names = list(tracked)
    # Selected rows may have no observations left in the rolling window.
    for row in read_json(APP / "usage.json").get("live", []):
        name = row["name"]
        if name.startswith("Cursor · ") and name not in tracked:
            names.append(name)
    now = int(time.time())
    force = consume_refresh()
    path = APP / "account-usage.json"
    previous = read_json(path)
    native = {}
    with ThreadPoolExecutor(4) as pool:
        catalog = (
            pool.submit(discover_cursor, cursor_cli, now, force, diagnostics)
            if cursor_cli
            else None
        )
        tasks = {}
        for agent, executable in (commands or {}).items():
            subset = [n for n in names if n.startswith(agent + " · ")]
            if subset and executable:
                tasks[agent] = pool.submit(
                    cli_windows, agent, executable, subset, now, force
                )
        if any(n.startswith("Codex · ") for n in names):
            q = direct_codex(log_window, cli, now, force)
            native.update(
                dict.fromkeys((n for n in names if n.startswith("Codex · ")), q)
            )
        if any(n.startswith("Claude Code · ") for n in names):
            native.update(
                dict.fromkeys(
                    (n for n in names if n.startswith("Claude Code · ")),
                    claude_window(now),
                )
            )
        for task in tasks.values():
            native.update(task.result())
        choices = set(catalog.result()) if catalog else set()
    # Discovery is independent of quota availability. Keep quota keys for
    # older clients and for showing a shared reading before a model is pinned.
    for ident in cursor_ids:
        if feeds.CURSOR_ID.fullmatch(ident):
            choices.add("Cursor · " + feeds.cursor_base(ident))
    catalog_path = APP / "cursor-catalog.json"
    listing = {"models": sorted(choices)}
    changed = (
        bool(cursor_cli or cursor_ids or clear_catalog)
        and read_json(catalog_path) != listing
    )
    if changed:
        atom(catalog_path, listing)
    names.extend(sorted(choices.difference(names)))
    now = int(time.time())
    fallback = {}
    if include_zeron or snapshot_path:
        try:
            fallback = account_snapshot(
                names,
                read_json(
                    snapshot_path or HOME / ".zeron/agent-accounts/usage-cache.json"
                ),
                now,
            )
        except (ValueError, TypeError, AttributeError, OverflowError, OSError):
            pass
    view = {}
    origins = {}
    mismatches = set()
    for name in names:
        agent = name.partition(" · ")[0]
        direct = native.get(name)
        local = fallback.get(name)
        q = feeds.select(direct, local, now)
        if feeds.conflicts(direct, local, now) or (
            agent == "Codex" and feeds.conflicts(direct, log_window, now)
        ):
            mismatches.add(agent)
        if not q and (include_zeron or snapshot_path):
            # Only a previous snapshot can fill this historical slot.
            old = previous.get(name)
            if feeds.retained(old, now) and old.get("source") == "snapshot":
                q = dict(old, valid_until=min(now, old["valid_until"]))
        view[name] = q
        if name not in tracked:
            continue
        origins[name] = (
            "tokens"
            if not q
            else "historical"
            if q["valid_until"] <= now
            else q.get("source", "native")
        )
    if diagnostics is not None:
        diagnostics.update(sources=origins, quota_disagreements=sorted(mismatches))
    if path.exists() and previous == view:
        return changed
    atom(path, view)
    return True


def update_prices(db, diagnostics):
    path = APP / "pricing.json"
    if "--auto-pricing" not in sys.argv:
        if "--no-auto-pricing" in sys.argv and read_json(path):
            atom(path, {})
            return True
        return False
    now = int(time.time())
    cache = ROOT / "catalog.json"
    old = read_json(cache)
    catalog = feeds.refresh_catalog(old, now)
    if old != catalog:
        atom(cache, catalog)
    result = feeds.pricing(catalog, read_json(STATE), db, now)
    diagnostics["pricing"] = {
        "matched": len(result.get("models", {})),
        "checked": result.get("checked", 0),
        "fx_checked": result.get("fx_checked", 0),
        "retrying": [
            key
            for key, x in catalog.items()
            if x.get("attempt", 0) > x.get("checked", 0)
        ],
    }
    if read_json(path) == result:
        return False
    atom(path, result)
    return True


def main():
    if "--help" in sys.argv:
        print(__doc__)
        print(
            "sync.py [--init | --verify] [--codex-cli PATH] [--cursor-cli PATH] [--cursor-runs DIR] [--cursor-model ID] [--agy-cli PATH] [--grok-cli PATH] [--auto-pricing] [--quota-cache PATH] [--include-zeron]"
        )
        return 0
    ROOT.mkdir(mode=0o700, parents=True, exist_ok=True)
    if "--init" in sys.argv:
        APP.mkdir(mode=0o700, parents=True, exist_ok=True)
    elif not STATE.exists() and not PENDING.exists():
        raise RuntimeError("Run with --init to enable the optional importer")
    with (ROOT / "sync.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        with contextlib.closing(sqlite3.connect(ROOT / "sync.sqlite")) as db:
            c = Collector(db, verify="--verify" in sys.argv)
            schema = db.execute("PRAGMA user_version").fetchone()[0]
            c.migrating = schema < 2
            if c.migrating:
                db.execute("DELETE FROM events WHERE src='codex' AND secondary=0")
            if schema < 3:
                # Replay available files once with the same event IDs. Preserve
                # counters from logs no longer on disk and the old import format.
                db.execute("DELETE FROM files")
            if schema < 4:
                # Also migrate events whose original files are no longer on disk.
                labels = db.execute(
                    "SELECT DISTINCT label FROM events WHERE src='cursor'"
                ).fetchall()
                for (old,) in labels:
                    new = cursor_label(old)
                    if new != old:
                        db.execute(
                            "UPDATE events SET label=? WHERE src='cursor' AND label=?",
                            (new, old),
                        )
                db.execute("PRAGMA user_version=4")
                c.changed = True
            c.scan("--include-zeron" in sys.argv, cli_path("--cursor-runs"))
            # Avoid a full aggregation during idle polls, including after a restart.
            version = [
                db.execute("SELECT count(*) FROM events").fetchone()[0],
                TODAY,
                4,
            ]
            status = ROOT / "status.json"
            last = read_json(status)
            needs_notify = last.pop("notifyPending", False)
            previous_feeds = last.get("feeds", {})
            if (
                c.changed
                or c.new_day
                or last.get("version") != version
                or PENDING.exists()
                or "--init" in sys.argv
                or "--verify" in sys.argv
            ):
                cur = snapshot(c.totals())
                needs_notify |= publish(cur, "--init" in sys.argv, c.last_activity)
                counts_by_agent = collections.Counter()
                current = collections.Counter()
                new_today = collections.Counter()
                for name, days in cur.items():
                    agent = name.split(" · ")[0]
                    counts_by_agent[agent] += sum(map(sum, days.values()))
                    v = days.get(str(TODAY), [0, 0, 0, 0])
                    current[agent] += sum(v)
                    new_today[agent] += sum(v) - v[2]
                last = dict(
                    version=version,
                    models=len(cur),
                    today=current,
                    new_today=new_today,
                    rolling30=counts_by_agent,
                )
            # Without scheduler options, verify local counters only. Preserve
            # configured feeds, their timestamps and any pending manual refresh.
            flags = {arg for arg in sys.argv[1:] if arg.startswith("--")}
            if c.verify and flags <= {"--verify", "--cursor-runs"}:
                report = previous_feeds
            else:
                report = {}
                quota_file = (
                    Path(sys.argv[sys.argv.index("--quota-cache") + 1])
                    if "--quota-cache" in sys.argv
                    else None
                )
                needs_notify |= update_accounts(
                    c.codex_window,
                    cli_path(),
                    "--include-zeron" in sys.argv,
                    commands={
                        "Antigravity": cli_path("--agy-cli"),
                        "Grok": cli_path("--grok-cli"),
                    },
                    cursor_cli=cli_path("--cursor-cli"),
                    clear_catalog="--no-cursor-catalog" in sys.argv,
                    cursor_ids=[
                        v
                        for flag, v in zip(sys.argv, sys.argv[1:])
                        if flag == "--cursor-model"
                    ],
                    snapshot_path=quota_file,
                    diagnostics=report,
                )
                try:
                    needs_notify |= update_prices(db, report)
                except (
                    OSError,
                    ValueError,
                    TypeError,
                    KeyError,
                    AttributeError,
                    OverflowError,
                    sqlite3.Error,
                    subprocess.SubprocessError,
                ) as exc:
                    c.errors["pricing " + type(exc).__name__] += 1
            last["feeds"] = report
            last.update(
                checked=dt.datetime.now().astimezone().isoformat(),
                errors=c.errors,
                files=c.scanned,
            )
            if needs_notify:
                # Keep a full readable status even during a slow notification.
                atom(status, dict(last, notifyPending=True))
                try:
                    notify()
                except (OSError, subprocess.SubprocessError) as exc:
                    last["notifyPending"] = True
                    c.errors["notify " + type(exc).__name__] += 1
            atom(status, last)
            if "--verify" in sys.argv or "--init" in sys.argv:
                print(json.dumps(last, indent=2))
            return int(bool(c.errors))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Exception as exc:
        atom(
            ROOT / "status.json",
            {
                "error": type(exc).__name__,
                "line": exc.__traceback__.tb_lineno,
                "time": time.time(),
            },
        )
        raise
