#!/usr/bin/env python3
"""On-device usage importer. Optional quota reads through the installed Codex CLI."""

import collections, contextlib, datetime as dt, fcntl, hashlib, json, os, re
import select, sqlite3, subprocess, sys, tempfile, time
from pathlib import Path
from compression import zstd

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
        x = x.get("id") or x.get("modelName")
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


class Collector:
    def __init__(self, db):
        self.db = db
        db.executescript("""
        CREATE TABLE IF NOT EXISTS events(eid TEXT PRIMARY KEY,src TEXT,sid TEXT,label TEXT,d INT,
            inp INT,outp INT,cache INT,writes INT,secondary INT) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS coverage ON events(src,sid,d,secondary);
        CREATE TABLE IF NOT EXISTS activity(eid TEXT PRIMARY KEY, ts INT) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS files(k TEXT PRIMARY KEY,stamp TEXT,pos INT,ctx TEXT,seen INT);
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
        db.execute("DELETE FROM files WHERE seen<?", (START,))

    def timed(self, src, sid, uid, m, timestamp, v):
        ts = unix_seconds(timestamp)
        self.put(src, sid, uid, m, day(ts), v, ts=ts)

    def put(self, src, sid, uid, m, d, v, secondary=False, *, ts=0):
        if (
            not START <= d <= TODAY
            or not all(type(n) == int and 0 <= n <= 10**12 for n in v)
            or not sum(v)
        ):
            return
        label = NAMES.get(src, model(src)) + " · " + model(m)
        if len(label.encode()) > 155:
            return
        eid = key(src, uid, secondary)
        written = self.db.execute(
            """INSERT INTO events VALUES(?,?,?,?,?,?,?,?,?,?)
          ON CONFLICT(eid) DO UPDATE SET inp=excluded.inp,outp=excluded.outp,
          cache=excluded.cache,writes=excluded.writes,label=excluded.label
          WHERE excluded.inp+excluded.outp+excluded.cache+excluded.writes > inp+outp+cache+writes""",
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
            u = r["usage"]
            v = counts(u)
            if u.get("totalTokens") == sum(v[:2]) and v[0] >= sum(v[2:]):
                v = (v[0] - sum(v[2:]), *v[1:])
            self.timed(
                src, key(r["agentId"]), r["runId"], r.get("model"), r["endedAt"], v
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
        row = self.db.execute(
            "SELECT stamp,pos,ctx FROM files WHERE k=?", (fid,)
        ).fetchone()
        stamp = f"{st.st_ino}:{st.st_size}:{st.st_mtime_ns}"
        if row and stamp == row[0]:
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
            if (
                row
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
        fid = key(str(p))
        stamp = str(
            [
                (f.stat().st_size, f.stat().st_mtime_ns)
                for f in (p, Path(str(p) + "-wal"))
                if f.exists()
            ]
        )
        if self.db.execute(
            "SELECT 1 FROM files WHERE k=? AND stamp=?", (fid, stamp)
        ).fetchone():
            return
        with contextlib.closing(readonly(p)) as db:
            for k, t, i, o, m in db.execute("""
                SELECT key,json_extract(value,'$.createdAt'),json_extract(value,'$.tokenCount.inputTokens'),
                    json_extract(value,'$.tokenCount.outputTokens'),json_extract(value,'$.modelInfo.modelName')
                FROM cursorDiskKV WHERE key GLOB 'bubbleId:*' AND json_valid(value)
                AND json_extract(value,'$.type')=2 AND (json_extract(value,'$.tokenCount.inputTokens')>0
                  OR json_extract(value,'$.tokenCount.outputTokens')>0)"""):
                sid = k.split(":")[1]
                self.timed("cursor", key(sid), k, m, t, (i or 0, o or 0, 0, 0))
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

    def scan(self, include_zeron=False):
        for src, pat in [
            ("codex", ".codex/sessions/**/rollout-*.jsonl*"),
            ("codex", ".codex/archived_sessions/**/rollout-*.jsonl*"),
            ("claude-code", ".claude/projects/**/*.jsonl"),
            ("cursor", ".zeron/cursor-state/agents/*/runs.ndjson"),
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
        ]:
            if pat.startswith(".zeron/") and not include_zeron:
                continue
            for p in HOME.glob(pat):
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
          FROM events e LEFT JOIN activity USING(eid)
          WHERE secondary=0 OR NOT EXISTS
          (SELECT 1 FROM events n WHERE n.src=e.src AND n.sid=e.sid AND n.d=e.d AND n.secondary=0)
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


def merge(ledger, prev, cur):
    rows = {m["name"]: m for m in ledger["live"]}
    if len(rows) != len(ledger["live"]):
        raise ValueError("duplicate model names")
    for name in dict.fromkeys([*cur, *prev]):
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
        if (
            not row["days"]
            and not row["daily"]
            and not any(row["rates"])
            and row["token_cap"] == 0
            and name not in cur
        ):
            ledger["live"].remove(row)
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
        fetched = entry.get("fetchedAt", 0) / 1000
        if entry.get("error") or not (0 <= now - fetched < 900):
            continue
        available = {}
        for w in entry.get("usage", {}).get("windows", []):
            label = w.get("label")
            if label not in ("Week", "Session", "Cursor", "Other", "Grok"):
                continue
            used = w.get("usedFraction")
            if type(used) not in (int, float) or not 0 <= used <= 1:
                continue
            try:
                reset = int(dt.datetime.fromisoformat(w["resetsAt"]).timestamp())
            except (ValueError, TypeError, KeyError):
                continue
            if reset <= now:
                continue
            available[label] = dict(
                used=used,
                window=label,
                reset=reset,
                valid_until=min(int(fetched) + 900, reset),
                fetched_at=int(fetched),
            )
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


def cli_path():
    if "--codex-cli" not in sys.argv:
        return None
    path = Path(sys.argv[sys.argv.index("--codex-cli") + 1])
    if not path.is_absolute():
        raise ValueError("--codex-cli requires an absolute executable path")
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
    if (
        not isinstance(candidate, dict)
        or any(
            type(candidate.get(field)) is not int
            for field in ("reset", "valid_until", "fetched_at")
        )
        or type(candidate.get("used")) not in (int, float)
        or not 0 <= candidate["used"] <= 1
        or candidate.get("window") not in ("Week", "Session")
        or candidate["valid_until"] > candidate["fetched_at"] + 900
    ):
        candidate = None
    if candidate and (
        not 0 <= now - candidate["fetched_at"] < 86400 or candidate["reset"] <= now
    ):
        candidate = None
    if (
        log_window
        and log_window["reset"] > now
        and (not candidate or log_window["fetched_at"] > candidate["fetched_at"])
    ):
        candidate = log_window
    retry = old.get("retry", 0)
    if type(retry) is not int or retry > now + 120:
        retry = 0
    due = now >= retry and (
        not candidate
        or now - candidate["fetched_at"] >= 300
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
            candidate, retry = current, 0
        else:
            retry = now + 60
            if candidate:
                candidate = dict(
                    candidate, valid_until=min(now, candidate["valid_until"])
                )
    new = dict(window=candidate, retry=retry)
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


def update_accounts(log_window=None, cli=None, include_zeron=False):
    if not STATE.exists():
        return False
    names = json.loads(STATE.read_bytes())
    now = int(time.time())
    force = consume_refresh()
    view = dict.fromkeys(names)
    if include_zeron:
        try:
            view = account_snapshot(
                names, read_json(HOME / ".zeron/agent-accounts/usage-cache.json"), now
            )
        except (ValueError, TypeError, AttributeError, OverflowError, OSError):
            pass
    for prefix, reader in (
        ("Codex · ", lambda: direct_codex(log_window, cli, now, force)),
        ("Claude Code · ", lambda: claude_window(now)),
    ):
        if any(n.startswith(prefix) for n in names):
            window = reader()
            if window:
                for name in names:
                    if name.startswith(prefix) and (
                        not view[name]
                        or window["fetched_at"] >= view[name]["fetched_at"]
                    ):
                        view[name] = window
    path = APP / "account-usage.json"
    if path.exists() and read_json(path) == view:
        return False
    atom(path, view)
    return True


def main():
    ROOT.mkdir(mode=0o700, parents=True, exist_ok=True)
    if "--init" in sys.argv:
        APP.mkdir(mode=0o700, parents=True, exist_ok=True)
    elif not STATE.exists() and not PENDING.exists():
        raise RuntimeError("Run with --init to enable the optional importer")
    with (ROOT / "sync.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        with contextlib.closing(sqlite3.connect(ROOT / "sync.sqlite")) as db:
            c = Collector(db)
            schema = db.execute("PRAGMA user_version").fetchone()[0]
            c.migrating = schema < 2
            if c.migrating:
                db.execute("DELETE FROM events WHERE src='codex' AND secondary=0")
            if schema < 3:
                # Replay available files once with the same event IDs. Preserve
                # counters from logs no longer on disk and the old import format.
                db.execute("DELETE FROM files")
                db.execute("PRAGMA user_version=3")
                c.changed = True
            c.scan("--include-zeron" in sys.argv)
            # Avoid a full aggregation during idle polls, including after a restart.
            version = [db.execute("SELECT count(*) FROM events").fetchone()[0], TODAY]
            status = ROOT / "status.json"
            last = json.loads(status.read_bytes()) if status.exists() else {}
            if (
                c.changed
                or c.new_day
                or last.get("version") != version
                or PENDING.exists()
                or "--init" in sys.argv
                or "--verify" in sys.argv
            ):
                cur = snapshot(c.totals())
                changed = publish(cur, "--init" in sys.argv, c.last_activity)
                if changed or last.get("notifyPending"):
                    atom(status, {"notifyPending": True})
                    notify()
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
            if update_accounts(
                c.codex_window, cli_path(), "--include-zeron" in sys.argv
            ):
                atom(status, {"notifyPending": True})
                notify()
            last.update(
                checked=dt.datetime.now().astimezone().isoformat(),
                errors=c.errors,
                files=c.scanned,
            )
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
