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
