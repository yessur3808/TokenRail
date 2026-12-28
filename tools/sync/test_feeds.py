import http.client
import json
import sqlite3
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import feeds
import sync

NOW = 1700000000
NAME = "Codex · test"
PRICES = {
    "openai": {
        "models": {
            "test": {
                "cost": {
                    "input": 2,
                    "output": 10,
                    "cache_read": 0.5,
                    "tiers": [
                        {
                            "tier": {"type": "context", "size": 200000},
                            "input": 4,
                            "output": 15,
                            "cache_read": 1,
                        }
                    ],
                }
            }
        }
    }
}
FX = {"base": "USD", "amount": 1, "date": "2023-11-14", "rates": {"HKD": 7.8}}


class FeedTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.enterContext(
            patch.multiple(
                sync,
                ROOT=self.root,
                HOME=self.root,
                APP=self.root,
                STATE=self.root / "state",
                PENDING=self.root / "pending",
            )
        )
        self.db = sqlite3.connect(":memory:")
        self.addCleanup(self.db.close)
        self.collector = sync.Collector(self.db)

    def test_antigravity_per_family_and_tightest_window(self):
        names = [
            "Antigravity · " + k
            for k in ("gemini-neon-high", "gemini-neon-xhigh", "claude-test", "other")
        ]
        groups = [
            {
                "buckets": [
                    {
                        "id": "gemini-weekly",
                        "remaining_fraction": 0.5,
                        "reset_time": NOW + 1000,
                    },
                    {
                        "id": "gemini-5h",
                        "remaining_fraction": 0.25,
                        "reset_time": NOW + 2000,
                    },
                ]
            },
            {
                "buckets": [
                    {
                        "id": "3p-weekly",
                        "remaining_fraction": 0,
                        "reset_time": NOW + 3000,
                    }
                ]
            },
        ]
        data = {"command": {"data": {"groups": groups}}}
        rows = feeds.antigravity(data, names, NOW)
        self.assertEqual(rows[names[0]], rows[names[1]])
        self.assertEqual(rows[names[0]]["used"], 0.75)
        self.assertEqual(rows[names[0]]["weekly"], 0.5)
        self.assertEqual(rows[names[2]]["used"], 1)
        self.assertNotIn(names[3], rows)
        self.assertEqual(feeds.antigravity(dict(data, status="ERROR"), names, NOW), {})
        self.assertEqual(feeds.antigravity(data, names, NOW + 3000), {})

    def test_grok_does_not_guess_from_counts_or_invalid_limits(self):
        name = "Grok · test"
        for invalid in (
            {"tokens": 100},
            {"used_fraction": True},
            {"used_percent": 120},
            {"used": 0.4},
        ):
            self.assertFalse(feeds.grok(dict(invalid, resets_at=NOW + 1), [name], NOW))
        for reset in (NOW, NOW * 1000, "2023-11-15T12:00:00"):
            self.assertFalse(
                feeds.grok({"used_fraction": 0.5, "resets_at": reset}, [name], NOW)
            )
        row = feeds.grok({"used_percent": 0, "resets_at": NOW + 10}, [name], NOW)
        self.assertEqual(row[name]["used"], 0)
        self.assertEqual(row[name]["valid_until"], NOW + 10)

    def test_quota_expiry_failed_read_and_manual_recovery(self):
        name = "Grok · test"
        first = feeds.window("Week", 0.8, NOW + 5000, NOW)
        fresh = feeds.window("Week", 0.9, NOW + 5000, NOW + 200)
        with patch.object(
            feeds, "probe", side_effect=[{name: first}, {}, {}, {name: fresh}]
        ) as probe:

            def read(elapsed, force=False):
                return sync.cli_windows("Grok", "grok", [name], NOW + elapsed, force)[
                    name
                ]

            self.assertEqual(read(0), first)
            self.assertEqual(read(59), first)
            self.assertEqual(read(60)["valid_until"], NOW + 60)
            self.assertEqual(read(120)["fetched_at"], NOW)
            self.assertEqual(read(199)["valid_until"], NOW + 60)
            self.assertEqual(probe.call_count, 3)
            self.assertEqual(read(200, True), fresh)

    def test_continuous_logs_do_not_postpone_independent_refresh(self):
        def window(seconds):
            return feeds.window("Week", 0.5, NOW + 5000, NOW + seconds)

        with patch.object(
            sync, "read_codex", side_effect=[window(0), window(65)]
        ) as fetch:
            sync.direct_codex(None, "codex", NOW)
            sync.direct_codex(window(30), "codex", NOW + 30)
            self.assertEqual(
                sync.direct_codex(window(64), "codex", NOW + 65), window(65)
            )
            self.assertEqual(fetch.call_count, 2)

    def test_native_precedence_snapshot_privacy_conflict_and_expiry(self):
        cursor = "Cursor · default"
        sync.atom(sync.STATE, {NAME: {}, cursor: {}})
        file = self.root / "optional.json"
        view = self.root / "account-usage.json"

        def entry(label):
            return {
                "fetchedAt": NOW * 1000,
                "usage": {
                    "windows": [
                        None,
                        {"usedFraction": 0.25, "label": label, "resetsAt": NOW + 5000},
                    ]
                },
            }

        sync.atom(
            file,
            {
                "entries": {
                    "codex:private": entry("Week"),
                    "cursor:private": entry("Cursor"),
                    "claude-code:private": {"fetchedAt": None},
                }
            },
        )
        report = {}
        with patch.object(sync.time, "time", return_value=NOW) as clock:
            q = feeds.window("Week", 0.8, NOW + 5000, NOW - 10)
            sync.update_accounts(q, snapshot_path=file, diagnostics=report)
            self.assertEqual(report["quota_disagreements"], ["Codex"])
            self.assertEqual(sync.read_json(view)[NAME], q)
            self.assertEqual(sync.read_json(view)[cursor]["source"], "snapshot")
            self.assertNotIn("private", json.dumps(report) + view.read_text())
            clock.return_value += 900
            sync.update_accounts(snapshot_path=file)
            self.assertEqual(sync.read_json(view)[cursor]["valid_until"], NOW + 900)
            clock.return_value += 4100
            sync.update_accounts(snapshot_path=file)
            self.assertEqual(sync.read_json(view), {cursor: None, NAME: None})

    def test_no_rollback_or_mixed_accounts(self):
        primary = feeds.window("Week", 0.7, NOW + 5000, NOW)
        primary["valid_until"] = NOW + 1
        older = feeds.window("Week", 0.3, NOW + 5000, NOW - 1)
        self.assertEqual(feeds.select(primary, older, NOW + 1), primary)
        newer = feeds.window("Week", 0.8, NOW + 5000, NOW + 2)
        self.assertEqual(feeds.select(primary, newer, NOW + 2)["source"], "snapshot")
        entry = {
            "fetchedAt": NOW * 1000,
            "usage": {
                "windows": [
                    {"usedFraction": 0.25, "label": "Week", "resetsAt": NOW + 5000}
                ]
            },
        }
        self.assertIsNone(
            sync.account_snapshot(
                [NAME], {"entries": {"codex:a": entry, "codex:b": entry}}, NOW
            )[NAME]
        )

    def test_offline_catalog_retries_without_renewing_good_data(self):
        with patch.object(
            feeds,
            "fetch",
            side_effect=lambda url: PRICES if url == feeds.CATALOG else FX,
        ) as fetch:
            cat = feeds.refresh_catalog({}, NOW)
            self.assertEqual(cat["fx"]["values"]["HKD"], 7.8)
            self.assertEqual(feeds.refresh_catalog(cat, NOW + 600), cat)
            self.assertEqual(fetch.call_count, 2)
        with patch.object(
            feeds, "fetch", side_effect=http.client.IncompleteRead(b"")
        ) as fetch:
            miss = feeds.refresh_catalog(cat, NOW + feeds.DAY)
            self.assertEqual(miss["prices"]["checked"], NOW)
            feeds.refresh_catalog(miss, NOW + feeds.DAY + 299)
            self.assertEqual(fetch.call_count, 2)
            feeds.refresh_catalog(miss, NOW + feeds.DAY + 300)
            self.assertEqual(fetch.call_count, 4)
        self.assertFalse(feeds.pricing(miss, [NAME], self.db, NOW + 7 * feeds.DAY))
        self.assertRaises(ValueError, feeds.exchange, FX, NOW + 8 * feeds.DAY)
        self.assertRaises(ValueError, feeds.price_table, {})

    def test_exact_prices_and_per_request_tiers_including_cache(self):
        cat = {"prices": {"checked": NOW, "values": feeds.price_table(PRICES)}}
        for n, counts in enumerate(
            [(100000, 0, 0, 0), (100000, 0, 100000, 0), (100001, 50, 100000, 0)]
        ):
            self.collector.put("codex", "session", str(n), "test", sync.TODAY, counts)
        self.collector.put(
            "codex", "session", "mirror", "test", sync.TODAY, (500000, 0, 0, 0), True
        )
        res = feeds.pricing(
            cat, [NAME, "Codex · test-alt", "Claude Code · test"], self.db, NOW
        )
        self.assertEqual(list(res["models"]), [NAME])
        self.assertEqual(res["fx"], {"USD": 1})
        adjustments = res["models"][NAME]["adjustments"]
        self.assertAlmostEqual(
            adjustments[str(sync.TODAY)], (200002 + 250 + 50000) / 1e6
        )
        self.assertEqual(
            feeds.price_id("Antigravity · gemini-neon-xhigh"), "google/gemini-neon"
        )

    def test_missed_notification_retries_without_losing_status(self):
        sync.publish({}, True)
        path = self.root / "status.json"
        with (
            patch.object(sync.sys, "argv", ["sync.py"]),
            patch.object(sync, "notify", side_effect=[TimeoutError, None]) as notify,
        ):
            self.assertEqual(sync.main(), 1)
            status = sync.read_json(path)
            self.assertTrue(status["notifyPending"])
            self.assertIn("feeds", status)
            self.assertEqual(sync.main(), 0)
            self.assertNotIn("notifyPending", sync.read_json(path))
            self.assertEqual(notify.call_count, 2)

    def test_disabling_prices_removes_active_quotes(self):
        path = self.root / "pricing.json"
        sync.atom(path, {"checked": NOW})
        with patch.object(sync.sys, "argv", ["sync.py", "--no-auto-pricing"]):
            self.assertTrue(sync.update_prices(self.db, {}))
            self.assertEqual(sync.read_json(path), {})
            self.assertFalse(sync.update_prices(self.db, {}))
