import json, sqlite3, tempfile, unittest
from pathlib import Path
from unittest.mock import patch
import sync

NOW = sync.dt.datetime.now().astimezone().isoformat()
D = str(sync.TODAY)


class SyncTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.patch = patch.multiple(
            sync,
            HOME=self.root,
            ROOT=self.root,
            APP=self.root,
            STATE=self.root / "state",
            PENDING=self.root / "pending",
        )
        self.patch.start()
        self.addCleanup(self.patch.stop)
        self.db = sqlite3.connect(":memory:")
        self.addCleanup(self.db.close)
        self.c = sync.Collector(self.db)

    def test_dedup(self):
        sid = sync.key("abc")
        self.c.put("codex", sid, "j", "gpt", sync.TODAY, (99, 2, 0, 0), True)
        self.assertEqual(sum(map(sum, self.c.totals().values())), 101)
        obj = dict(
            timestamp=NOW,
            type="event_msg",
            payload=dict(
                type="token_count",
                info=dict(
                    total_token_usage=dict(total_tokens=101),
                    last_token_usage=dict(
                        input_tokens=99,
                        cached_input_tokens=95,
                        output_tokens=2,
                        total_tokens=101,
                    ),
                ),
            ),
        )
        ctx = {"sid": sid, "model": "gpt"}
        for _ in range(3):
            self.c.line("codex", obj, ctx, "f", None)
        self.assertEqual(self.c.totals(), {("Codex · gpt", D): [4, 2, 95, 0]})

    def test_claude(self):
        msg = dict(
            type="assistant",
            timestamp=NOW,
            requestId="r",
            sessionId="session",
            message=dict(
                id="m",
                model="opus",
                usage=dict(
                    input_tokens=3,
                    output_tokens=2,
                    cache_read_input_tokens=6,
                    cache_creation_input_tokens=1,
                ),
            ),
        )
        for _ in range(2):
            self.c.line("claude-code", msg, {}, "f", None)
        self.assertEqual(self.c.totals(), {("Claude Code · opus", D): [3, 2, 6, 1]})

    def test_incremental(self):
        p = self.root / ".pi/agent/sessions/test/test.jsonl"
        p.parent.mkdir(parents=True)
        msg = dict(
            type="message",
            id="x",
            timestamp=NOW,
            message=dict(
                role="assistant",
                model="small",
                usage=dict(input=1, output=2, cacheRead=3),
            ),
        )
        p.write_text(json.dumps(msg) + "\n")
        self.c.scan()
        self.c.scan()
        self.assertEqual(sum(map(sum, self.c.totals().values())), 6)
        msg["id"] = "y"
        with p.open("a") as f:
            f.write(json.dumps(msg) + "\n")
        self.c.scan()
        self.assertEqual(sum(map(sum, self.c.totals().values())), 12)

    def test_activity_uses_latest_distinct_response_not_scan_time(self):
        now = int(sync.time.time())
        v = (10, 5, 0, 0)
        self.c.timed("codex", "a", "r1", "small", (now - 10) * 1000, v)
        self.c.timed("codex", "b", "r1", "small", now, v)  # copied response
        self.c.timed("codex", "a", "r2", "small", now - 30, v)
        self.c.timed("codex", "a", "r3", "large", now - 20, v)
        self.c.put("codex", "a", "mirror", "small", sync.day(now - 10), v, True, ts=now)
        cur = sync.snapshot(self.c.totals())
        times = {"Codex · small": now - 10, "Codex · large": now - 20}
        self.assertEqual(self.c.last_activity, times)
        self.assertTrue(sync.publish(cur, True, times))
        path = self.root / "usage.json"
        ledger = sync.read_json(path)
        self.assertEqual({m["name"]: m["last_activity"] for m in ledger["live"]}, times)
        ledger["live"][0]["last_activity"] = now
        sync.atom(path, ledger)
        self.assertFalse(sync.publish(cur, activity=times))
        self.assertEqual(sync.read_json(path), ledger)

    def test_v2_upgrade_backfills_activity_without_replaying_usage(self):
        p = self.root / ".pi/agent/sessions/test/test.jsonl"
        p.parent.mkdir(parents=True)
        msg = dict(
            id="x", timestamp=NOW,
            message=dict(role="assistant", model="small", usage=dict(input=5)),
        )
        p.write_text(json.dumps(msg) + "\n")
        db = sqlite3.connect(self.root / "sync.sqlite")
        try:
            c = sync.Collector(db)
            c.scan()
            cur = sync.snapshot(c.totals())
            db.executescript("DROP TABLE activity; PRAGMA user_version=2;")
        finally:
            db.close()
        sync.publish(cur, True)
        path = self.root / "usage.json"
        ledger = sync.read_json(path)
        row = ledger["live"][0]
        row.update(hidden=True, token_cap=500)
        sync.atom(path, ledger)
        with patch.object(sync, "notify"), patch.object(sync.sys, "argv", ["sync.py"]):
            self.assertEqual(sync.main(), 0)
            self.assertEqual(sync.main(), 0)
        row["last_activity"] = int(sync.dt.datetime.fromisoformat(NOW).timestamp())
        self.assertEqual(sync.read_json(path), ledger)
        self.assertEqual(sync.read_json(sync.STATE), cur)

    def test_ledger(self):
        p = self.root / "usage.json"
        p.write_text(json.dumps(dict(settings={"display": "Tokens"}, live=[])))
        a = {"Test": {D: [1, 2, 3, 4]}}
        self.assertTrue(sync.publish(a, True))
        self.assertFalse(sync.publish(a))
        ledger = json.loads(p.read_bytes())
        row = ledger["live"][0]
        row["rates"][0] = 23
        row["days"][D]["input"] += 10
        sync.atom(p, ledger)
        sync.publish({"Test": {D: [2, 3, 4, 5]}})
        row = json.loads(p.read_bytes())["live"][0]
        self.assertEqual(row["rates"][0], 23)
        self.assertEqual(row["days"][D]["input"], 12)

    def test_initial_setup(self):
        self.assertTrue(sync.publish({}, True))
        self.assertTrue(sync.update_accounts())
        self.assertEqual(
            json.loads((self.root / "account-usage.json").read_bytes()), {}
        )
        self.assertTrue(sync.publish({"Codex · demo": {D: [10, 20, 30, 0]}}))
        self.assertEqual(
            json.loads((self.root / "usage.json").read_bytes())["live"][0]["token_cap"],
            0,
        )

    def test_native_overlap(self):
        p = self.root / "usage.json"
        p.write_text(json.dumps(dict(settings={}, live=[dict(name="demo")])))
        before = p.read_bytes()
        with self.assertRaisesRegex(RuntimeError, "Overlapping"):
            sync.publish({"Codex · demo": {D: [1, 2, 3, 4]}}, True)
        self.assertEqual(p.read_bytes(), before)
        self.assertFalse(sync.STATE.exists())

    def test_crash(self):
        p = self.root / "usage.json"
        p.write_text(json.dumps(dict(settings={"display": "Tokens"}, live=[])))
        a = {"Test": {D: [1, 2, 3, 4]}}
        orig = sync.atom

        def write(path, data):
            if path == sync.STATE:
                raise OSError()
            orig(path, data)

        with patch.object(sync, "atom", write):
            with self.assertRaises(OSError):
                sync.publish(a, True)
        sync.publish(a, True)
        self.assertEqual(json.loads(p.read_bytes())["live"][0]["days"][D]["input"], 1)

    def test_databases(self):
        for name in ("devin/cli/sessions.db", "opencode/opencode.db"):
            p = self.root / ".local/share" / name
            p.parent.mkdir(parents=True)
            db = sqlite3.connect(p)
            if name.startswith("devin"):
                db.executescript(
                    "CREATE TABLE sessions(id,model); INSERT INTO sessions VALUES('a','dev');CREATE TABLE message_nodes(session_id,node_id,created_at,metadata);"
                )
                db.execute(
                    "INSERT INTO message_nodes VALUES(?,?,?,?)",
                    (
                        "a",
                        "b",
                        NOW,
                        json.dumps(dict(usage=dict(inputTokens=3, outputTokens=5))),
                    ),
                )
            else:
                db.execute(
                    "CREATE TABLE session_message(id,session_id,time_created,type,data)"
                )
                db.execute(
                    "INSERT INTO session_message VALUES(?,?,?,?,?)",
                    (
                        "a",
                        "b",
                        int(sync.time.time() * 1000),
                        "assistant",
                        json.dumps(
                            dict(
                                model=dict(id="open"),
                                tokens=dict(
                                    input=1,
                                    output=2,
                                    reasoning=3,
                                    cache=dict(read=4, write=5),
                                ),
                            )
                        ),
                    ),
                )
            db.commit()
            db.close()
        self.c.scan()
        self.c.scan()
        self.assertEqual(
            self.c.totals(),
            {("Devin · dev", D): [3, 5, 0, 0], ("OpenCode · open", D): [1, 5, 4, 5]},
        )

    def test_disconnect_retry_recovery_without_zeron(self):
        name = "Codex · model"
        sync.atom(sync.STATE, {name: {}})
        now = 1700000000
        first = dict(
            window="Week",
            used=0.32,
            reset=now + 5000,
            fetched_at=now,
            valid_until=now + 900,
        )
        new = dict(first, used=0.42, fetched_at=now + 360, valid_until=now + 1260)
        path = self.root / "account-usage.json"
        with (
            patch.object(
                sync, "read_codex", side_effect=[first, TimeoutError, new]
            ) as fetch,
            patch.object(sync.time, "time") as clock,
        ):
            clock.return_value = now
            self.assertTrue(sync.update_accounts(cli="codex"))
            self.assertEqual(sync.read_json(path)[name], first)
            clock.return_value += 299
            self.assertFalse(sync.update_accounts(cli="codex"))
            clock.return_value += 1
            self.assertTrue(sync.update_accounts(cli="codex"))
            cached = sync.read_json(path)[name]
            self.assertEqual(cached["valid_until"], clock.return_value)
            self.assertEqual(cached["fetched_at"], now)
            clock.return_value += 59
            self.assertFalse(sync.update_accounts(cli="codex"))
            clock.return_value += 1
            self.assertTrue(sync.update_accounts(cli="codex"))
            self.assertEqual(sync.read_json(path)[name], new)
            self.assertEqual(fetch.call_count, 3)
            clock.return_value = new["reset"]
            self.assertTrue(sync.update_accounts())
            self.assertIsNone(sync.read_json(path)[name])

    def test_click_refresh_overrides_cache_and_retry_once(self):
        name = "Codex · demo"
        sync.atom(sync.STATE, {name: {}})
        request = self.root / "refresh-request"
        now = 1700000000
        old = dict(
            window="Week",
            used=0.20,
            reset=now + 5000,
            fetched_at=now,
            valid_until=now + 900,
        )
        fresh = dict(old, used=0.34, fetched_at=now + 12, valid_until=now + 912)
        with (
            patch.object(sync.time, "time", return_value=now + 12),
            patch.object(
                sync, "read_codex", side_effect=[TimeoutError, fresh]
            ) as fetch,
        ):
            sync.update_accounts(log_window=old, cli="codex")
            fetch.assert_not_called()
            request.touch()
            self.assertTrue(sync.update_accounts(cli="codex"))
            self.assertFalse(request.exists())
            self.assertFalse(sync.update_accounts(cli="codex"))
            request.touch()
            self.assertTrue(sync.update_accounts(cli="codex"))
            self.assertEqual(
                sync.read_json(self.root / "account-usage.json")[name], fresh
            )
            self.assertFalse(sync.update_accounts(cli="codex"))
            self.assertEqual(fetch.call_count, 2)

    def test_codex_log_without_cli(self):
        name = "Codex · demo"
        sync.atom(sync.STATE, {name: {}})
        now = int(sync.time.time())
        session = dict(window_minutes=300, used_percent=2, resets_at=now + 500)
        week = dict(window_minutes=10080, used_percent=61, resets_at=now + 5000)
        limits = dict(primary=session, secondary=week, limit_id="codex")
        self.c.line(
            "codex",
            dict(
                timestamp=NOW,
                type="event_msg",
                payload=dict(type="token_count", rate_limits=limits),
            ),
            {},
            "f",
            None,
        )
        self.c.read_limit(NOW, dict(primary=session, limit_id="other"))
        self.assertTrue(sync.update_accounts(self.c.codex_window))
        window = sync.read_json(self.root / "account-usage.json")[name]
        self.assertEqual(window["window"], "Week")
        self.assertEqual(window["used"], 0.61)
        self.assertFalse(sync.update_accounts())
        self.assertIsNone(
            sync.codex_window(dict(primary=dict(week, used_percent=101)), now)
        )
        self.assertIsNone(
            sync.codex_window(dict(primary=dict(week, resets_at=now)), now)
        )
        self.assertIsNone(
            sync.codex_window(dict(primary=dict(week, window_minutes=1)), now)
        )

    def test_native_claude_cache_identity_expiry_and_privacy(self):
        now = 1700000000
        path = self.root / ".claude.json"
        data = dict(
            oauthAccount=dict(accountUuid="active-id"),
            cachedUsageUtilization=dict(
                accountUuid="active-id",
                fetchedAtMs=now * 1000,
                utilization=dict(
                    five_hour=dict(utilization=0, resets_at=None),
                    seven_day=dict(utilization=14, resets_at="2023-11-20T00:00:00Z"),
                ),
            ),
        )
        sync.atom(path, data)
        q = sync.claude_window(now)
        self.assertEqual(q["window"], "Week")
        self.assertEqual(q["used"], 0.14)
        self.assertNotIn("active-id", json.dumps(q))
        self.assertEqual(q["valid_until"], now + 900)
        self.assertIsNone(sync.claude_window(now + 86400))
        data["oauthAccount"]["accountUuid"] = "another"
        sync.atom(path, data)
        self.assertIsNone(sync.claude_window(now))

    def test_codex_protocol_no_turn(self):
        cli = self.root / "codex"
        cli.write_text("""#!/usr/bin/env python3
import json, sys, time
def read():
    return json.loads(input())
assert sys.argv[1:] == ["app-server"]
assert read()["method"] == "initialize"
print(json.dumps(dict(id=1, result={})), flush=True)
assert read()["method"] == "initialized"
assert read()["method"] == "account/rateLimits/read"
print(json.dumps(dict(method="other")))
print(json.dumps(dict(id=2, result=dict(rateLimits=dict(primary=dict(
    usedPercent=52, windowDurationMins=10080, resetsAt=int(time.time())+5000))))), flush=True)
assert not sys.stdin.read()
""")
        cli.chmod(0o700)
        self.assertEqual(sync.read_codex(cli)["used"], 0.52)

    def test_quota(self):
        n = "Codex · test"
        now = 1700000000
        w = {"label": "Week", "usedFraction": 0.31, "resetsAt": "2023-11-20T00:00:00Z"}
        e = {"fetchedAt": now * 1000, "usage": {"windows": [w]}}
        cache = {"entries": {"codex:test": e}}
        q = sync.account_snapshot([n], cache, now)
        self.assertEqual(q[n]["used"], 0.31)
        self.assertNotIn("codex:test", json.dumps(q))
        self.assertIsNone(sync.account_snapshot([n], cache, now + 901)[n])
        e["error"] = {"kind": "unauthorized"}
        self.assertIsNone(sync.account_snapshot([n], cache, now)[n])
        del e["error"]
        w["resetsAt"] = "2020-01-01T00:00:00Z"
        self.assertIsNone(sync.account_snapshot([n], cache, now)[n])

    def test_actual_responses(self):
        u = dict(
            input_tokens=90, cached_input_tokens=70, output_tokens=10, total_tokens=100
        )
        ctx = {"child": True}
        evt = dict(
            type="event_msg",
            timestamp=NOW,
            payload=dict(
                type="token_count", info=dict(total_token_usage=u, last_token_usage=u)
            ),
        )
        self.c.line("codex", evt, ctx, "f", None)
        self.assertFalse(self.c.totals())
        record = dict(
            type="token_usage_record",
            timestamp=NOW,
            payload=dict(model="test", response_id="r1", usage=u),
        )
        for _ in range(2):
            self.c.line("codex", record, ctx, "f", None)
            self.c.line("codex", evt, ctx, "f", None)
        self.assertEqual(self.c.totals(), {("Codex · test", D): [20, 10, 70, 0]})


if __name__ == "__main__":
    unittest.main()
