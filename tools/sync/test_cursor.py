"""Regression checks for the Cursor SDK, IDE, and saved selections."""

import contextlib
import json
import os
import sqlite3
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import feeds
import sync


class CursorTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.enterContext(
            patch.multiple(
                sync,
                HOME=self.home,
                APP=self.home,
                ROOT=self.home,
                STATE=self.home / "import.json",
                PENDING=self.home / "pending.json",
            )
        )
        self.enterContext(patch.object(sync, "notify"))
        self.file = self.home / ".cursor/agents/session/runs.ndjson"
        self.file.parent.mkdir(parents=True)
        self.db = self.home / "sync.sqlite"
        self.ledger = self.home / "usage.json"
        self.day = str(sync.TODAY)
        self.name = "Cursor · gemini-4-neon"
        self.now = int(sync.time.time())
        self.event = {
            "agentId": "session",
            "runId": "one",
            "requestId": "request-one",
            "model": {"id": "gemini-4-neon-high"},
            "endedAt": self.now,
            "usage": {
                "inputTokens": 110,
                "outputTokens": 3,
                "cacheReadTokens": 10,
                "totalTokens": 113,
            },
        }

    def poll(self, *args):
        with (
            patch.object(sync.sys, "argv", ["sync.py", *args]),
            patch("builtins.print"),
        ):
            self.assertEqual(sync.main(), 0)

    def runs(self, *events):
        self.file.write_text("".join(json.dumps(e) + "\n" for e in events))

    def test_in_place_completion_and_larger_unnamed_update(self):
        self.runs({"agentId": "session", "runId": "one", "status": "running"})
        self.poll("--init")
        self.runs(self.event)
        self.poll()
        self.assertEqual(
            sync.read_json(sync.STATE), {self.name: {self.day: [100, 3, 10, 0]}}
        )
        updated = {**self.event, "usage": {"inputTokens": 300, "outputTokens": 10}}
        del updated["model"]
        self.runs(self.event, updated)
        self.poll()
        self.poll("--verify")
        self.assertEqual(
            sync.read_json(sync.STATE), {self.name: {self.day: [300, 10, 0, 0]}}
        )

    def test_verify_rescans_stamped_summaries_without_replacing_feeds(self):
        self.runs(self.event)
        self.poll("--init", "--cursor-model", "composer-2.5")
        original = self.file.stat()
        # Simulate an unchanged stamp recorded after a skipped update.
        self.event["usage"].update(inputTokens=210, totalTokens=213)
        self.runs(self.event)
        os.utime(self.file, ns=(original.st_atime_ns, original.st_mtime_ns))
        self.poll("--cursor-model", "composer-2.5")
        self.assertEqual(sync.read_json(sync.STATE)[self.name][self.day][0], 100)
        files = [
            self.home / name
            for name in ("cursor-catalog.json", "account-usage.json", "status.json")
        ]
        before = [sync.read_json(p) for p in files]
        refresh = self.home / "refresh-request"
        refresh.touch()
        self.poll("--verify")
        after = [sync.read_json(p) for p in files]
        self.assertEqual(after[:2], before[:2])
        self.assertEqual(after[2]["feeds"], before[2]["feeds"])
        self.assertTrue(refresh.exists())
        self.assertEqual(sync.read_json(sync.STATE)[self.name][self.day][0], 200)
        sync.update_accounts()
        self.assertEqual(sync.read_json(files[0]), before[0])
        sync.update_accounts(clear_catalog=True)
        self.assertEqual(sync.read_json(files[0]), {"models": []})

    def test_ide_bubbles_reconcile_as_one_run_in_usage_and_prices(self):
        ide = (
            self.home
            / "Library/Application Support/Cursor/User/globalStorage/state.vscdb"
        )
        ide.parent.mkdir(parents=True)
        with contextlib.closing(sqlite3.connect(ide)) as db:
            db.execute("CREATE TABLE cursorDiskKV(key,value)")
            for i, counts in enumerate(
                [
                    {
                        "inputTokens": 60,
                        "outputTokens": 1,
                        "cacheReadTokens": 10,
                        "totalTokens": 61,
                    },
                    {"inputTokens": 50, "outputTokens": 2},
                ]
            ):
                bubble = {
                    "requestId": "request-one",
                    "type": 2,
                    "modelId": "gemini-4-neon",
                    "createdAt": self.now,
                    "tokenCount": counts,
                }
                db.execute(
                    "INSERT INTO cursorDiskKV VALUES(?,?)",
                    (f"bubbleId:session:{i}", json.dumps(bubble)),
                )
            db.commit()
        self.poll("--init")
        # Legacy IDE imports included cache reads in the input field.
        with contextlib.closing(sqlite3.connect(self.db)) as db:
            db.execute("UPDATE events SET inp=inp+cache,cache=0")
            db.commit()
        self.runs(self.event)
        self.poll("--verify")
        self.poll()
        self.assertEqual(
            sync.read_json(sync.STATE), {self.name: {self.day: [100, 3, 10, 0]}}
        )
        prices = {"base": [1, 1, 1, 1], "tiers": [[40, [2, 2, 2, 2]]]}
        catalog = {
            "prices": {"checked": self.now, "values": {"google/gemini-4-neon": prices}}
        }
        with contextlib.closing(sqlite3.connect(self.db)) as db:
            sync.Collector(db)
            self.assertEqual(db.execute("SELECT count(*) FROM events").fetchone()[0], 3)
            self.assertNotIn(
                "request-one",
                str(db.execute("SELECT * FROM cursor_requests").fetchall()),
            )
            quote = feeds.pricing(catalog, [self.name], db, self.now)
            self.assertEqual(
                quote["models"][self.name]["adjustments"], {self.day: 113 / 1e6}
            )

    def test_ambiguous_overlaps_stay_separate(self):
        args = {
            "agent": "a",
            "request": "req",
            "name": "gemini-4-neon",
            "timestamp": self.now,
            "usage": {"inputTokens": 10},
        }
        for override in (
            {"agent": "b"},
            {"request": ""},
            {"request": "other"},
            {"timestamp": self.now - 120},
            {"name": "gemini-4-carbon"},
            {"usage": {"inputTokens": 9, "outputTokens": 1}},
        ):
            with (
                self.subTest(override=override),
                contextlib.closing(sqlite3.connect(":memory:")) as db,
            ):
                c = sync.Collector(db)
                c.cursor_event(uid="run", ide=False, **args)
                c.cursor_event(uid="bubble", ide=True, **{**args, **override})
                self.assertEqual(sum(map(sum, c.totals().values())), 20)

    def test_upgrade_without_original_log_preserves_manual_changes(self):
        self.runs(self.event)
        self.poll("--init")
        self.file.unlink()
        old = self.name + "-high"
        with contextlib.closing(sqlite3.connect(self.db)) as db:
            db.execute("PRAGMA user_version=3")
            db.execute("UPDATE events SET label=?", (old,))
            db.commit()
        sync.atom(sync.STATE, {old: {self.day: [100, 3, 10, 0]}})
        ledger = sync.read_json(self.ledger)
        row = ledger["live"][0]
        row.update(name=old, hidden=True, token_cap=500, daily=3.0, rates=[2, 3, 4, 5])
        row["days"][self.day]["input"] += 7
        sync.atom(self.ledger, ledger)
        self.poll()
        self.poll("--verify")
        self.assertEqual(
            sync.read_json(self.ledger)["live"], [{**row, "name": self.name}]
        )
        self.assertEqual(
            sync.read_json(sync.STATE), {self.name: {self.day: [100, 3, 10, 0]}}
        )

    def test_split_rows_merge_once_and_preserve_conflicting_overrides(self):
        old = self.name + "-high"
        prev = {old: {self.day: [10, 0, 0, 0]}, self.name: {self.day: [20, 0, 0, 0]}}
        cur = {self.name: {self.day: [30, 0, 0, 0]}}
        sync.publish(prev, True)
        ledger = sync.read_json(self.ledger)
        alias, base = ledger["live"]
        alias.update(hidden=False, daily=2, rates=[1, 2, 3, 4])
        base["token_cap"] = 999
        conflict = json.loads(json.dumps(ledger))
        conflict["live"][1]["daily"] = 5
        sync.merge(conflict, prev, cur)
        self.assertEqual([m["daily"] for m in conflict["live"]], [2, 5])
        self.assertFalse(conflict["live"][0]["days"])
        sync.atom(self.ledger, ledger)
        sync.publish(cur)
        self.assertFalse(sync.publish(cur))
        (merged,) = sync.read_json(self.ledger)["live"]
        self.assertEqual(merged["name"], self.name)
        self.assertEqual(merged["days"][self.day]["input"], 30)
        self.assertEqual(merged["daily"], 2)
        self.assertEqual(merged["token_cap"], 999)
        self.assertEqual(merged["rates"], [1, 2, 3, 4])
        self.assertFalse(merged["hidden"])

    def test_selection_survives_expiration_and_new_run(self):
        sync.publish({self.name: {str(sync.START): [20, 0, 0, 0]}}, True)
        ledger = sync.read_json(self.ledger)
        ledger["live"][0]["hidden"] = False
        sync.atom(self.ledger, ledger)
        with patch.object(sync, "START", sync.START + 1):
            sync.publish({})
        sync.update_accounts()
        self.assertIn(self.name, sync.read_json(self.home / "account-usage.json"))
        (row,) = sync.read_json(self.ledger)["live"]
        self.assertFalse(row["days"])
        self.assertFalse(row["hidden"])
        sync.publish({self.name: {self.day: [5, 0, 0, 0]}})
        (row,) = sync.read_json(self.ledger)["live"]
        self.assertEqual(row["days"][self.day]["input"], 5)
        self.assertFalse(row["hidden"])
