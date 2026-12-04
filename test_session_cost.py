import json
from pathlib import Path
import sqlite3
import tempfile
import unittest
from unittest.mock import patch

import session_cost as hud


class VisibleSession(unittest.TestCase):
    route = "00000000-0000-4000-a000-000000000001"
    child = "00000000-0000-4000-a000-000000000002"

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.support = self.home / "support"
        p = patch.multiple(hud, HOME=self.home, SUPPORT=self.support)
        p.start()
        self.addCleanup(p.stop)

    def test_claude_uses_cli_id_only_for_matching_desktop_record(self):
        folder = self.support / "Claude/claude-code-sessions/account/workspace"
        folder.mkdir(parents=True)
        record = folder / ("local_" + self.route + ".json")
        record.write_text(json.dumps({"sessionId": "local_" + self.route, "title": "Demo", "cliSessionId": self.child}))
        self.assertEqual(hud.claude_session(self.route), (self.child, "Demo"))
        self.assertIsNone(hud.claude_session(self.child))
        other = folder.parent / "other" / record.name
        other.parent.mkdir()
        other.write_bytes(record.read_bytes())
        self.assertIsNone(hud.claude_session(self.route))

    def test_agy_uses_the_focused_split(self):
        folder = self.support / "Antigravity"
        folder.mkdir(parents=True)
        db = self.home / ".gemini/antigravity/conversation_summaries.db"
        db.parent.mkdir(parents=True)
        with sqlite3.connect(db) as conn:
            conn.execute("create table conversation_summaries(conversation_id text, title text)")
            conn.executemany("insert into conversation_summaries values (?,?)", [(self.route,"First"),(self.child,"Second")])
        layout = {"rootNode":{"type":"split","children":[{"type":"pane","id":"a","cascadeId":self.route},
                                                        {"type":"pane","id":"b","cascadeId":self.child}]},
                  "focusedPaneId":"b"}
        storage = folder / "app_storage.json"
        def save():
            storage.write_text(json.dumps({"antigravity-multi-conversation-layout-v3-" + self.route:json.dumps(layout)}))
        save()
        self.assertEqual(hud.agy_session(self.route), (self.child, "Second"))
        layout["focusedPaneId"] = "missing"
        save()
        self.assertIsNone(hud.agy_session(self.route))

    def test_only_exact_provider_and_id_can_supply_cost(self):
        rows = [{"provider":"claude","sessionId":self.route,"cost":0.29},
                {"provider":"antigravity","sessionId":self.route,"cost":9.0}]
        with patch("session_cost.shutil.which", return_value="/example/codeburn"), patch("session_cost.subprocess.run") as run:
            run.return_value.stdout = json.dumps(rows)
            self.assertEqual(hud.read_cost("claude",self.route),0.29)
            self.assertIsNone(hud.read_cost("claude",self.child))
            rows[0]["cost"] = 0
            run.return_value.stdout = json.dumps(rows)
            self.assertIsNone(hud.read_cost("claude",self.route))

    def test_report_excludes_ambiguous_sessions_and_limits_usage_fields(self):
        rows = [
            {"provider": "claude", "sessionId": self.route, "cost": 0.2},
            {"provider": "claude", "sessionId": self.route, "cost": 0.4},
            {"provider": "claude", "sessionId": self.child, "cost": True, "calls": 3,
             "inputTokens": 42, "outputTokens": -1, "cacheReadTokens": False, "title": "Private"},
        ]
        with patch("session_cost.shutil.which", return_value="/example/codeburn"), patch("session_cost.subprocess.run") as run:
            run.return_value.stdout = json.dumps(rows)
            self.assertEqual(hud.session_report("claude"), {
                self.child: {"cost": None, "calls": 3, "inputTokens": 42}
            })

    def test_claude_list_uses_current_workspace_and_excludes_archived_and_ambiguous(self):
        base = self.support / "Claude/claude-code-sessions"
        folder = base / "account/workspace"
        def save(directory, number, cli_id, activity, archived=False):
            directory.mkdir(parents=True, exist_ok=True)
            key = "local_" + str(hud.uuid.UUID(int=number))
            (directory / (key + ".json")).write_text(json.dumps({
                "sessionId": key, "cliSessionId": cli_id, "lastActivityAt": activity,
                "title": str(number), "isArchived": archived,
            }))
        save(folder, 1, self.route, 10)
        save(folder, 2, self.child, 50)
        save(folder, 3, str(hud.uuid.UUID(int=33)), 100, archived=True)
        save(folder, 4, str(hud.uuid.UUID(int=44)), 150)
        save(folder, 5, str(hud.uuid.UUID(int=44)), 150)
        save(base / "other/workspace", 6, str(hud.uuid.UUID(int=66)), 190)
        (folder / "local_broken.json").write_text("{")
        rows = hud.recent_sessions("claude", str(hud.uuid.UUID(int=1)))
        self.assertEqual(rows, [{"id": self.child, "title": "2", "updated": 0.05, "route": str(hud.uuid.UUID(int=2))},
                                {"id": self.route, "title": "1", "updated": 0.01, "route": str(hud.uuid.UUID(int=1))}])

    def test_antigravity_list_orders_desktop_roots_by_last_activity(self):
        db = self.home / ".gemini/antigravity/conversation_summaries.db"
        db.parent.mkdir(parents=True)
        with sqlite3.connect(db) as conn:
            conn.execute("create table conversation_summaries(conversation_id, title, last_modified_time, "
                         "parent_conversation_id, nesting_depth, source, killed)")
            conn.executemany("insert into conversation_summaries values (?,?,?,?,?,?,?)", [
                ("a", "First", "2026-12-01", None, 0, "", 0),
                ("b", "Second", "2026-12-02", "", None, None, None),
                ("c", "CLI", "2026-12-04", "", 0, "CORTEX_TRAJECTORY_SOURCE_CLI", 0),
                ("d", "Child", "2026-12-04", "a", 1, "", 0),
                ("e", "Killed", "2026-12-04", "", 0, "", 1),
                ("f", "First steps", "2026-12-04", "a", 1, "", 0),
            ])
        self.assertEqual(hud.recent_sessions("antigravity", self.route),
                         [{"id": "b", "title": "Second", "updated": 1796169600},
                          {"id": "a", "title": "First", "updated": 1796083200}])

        self.assertEqual(hud.picker_title("b"), "Second")
        self.assertIsNone(hud.picker_title("a"))

    def test_claude_latest_context_counts_cache_once_and_ignores_other_sessions(self):
        base = self.home / ".claude/projects/project"
        base.mkdir(parents=True)
        def message(session, count):
            return {"type": "assistant", "sessionId": session, "message": {"model": "sample", "usage": {
                "input_tokens": count, "cache_creation_input_tokens": 13, "cache_read_input_tokens": 7}}}
        source = base / (self.route + ".jsonl")
        source.write_text("\n".join(json.dumps(event) for event in [
            message(self.route, 2000), message(self.route, 100), message(self.child, 9000), {"type": "progress"},
        ]) + "\n{")
        self.assertEqual(hud.claude_detail(self.route)["context"], 120)
        self.assertEqual(hud.claude_detail(self.child), {})
        self.assertIsNone(hud.token_sum({"input_tokens": 3, "cached": True}, "input_tokens", "cached"))

    def test_antigravity_detail_uses_latest_matching_measured_call(self):
        folder = self.home / ".cache/codeburn"
        folder.mkdir(parents=True)
        call = {"provider": "antigravity", "sessionId": self.route, "timestamp": "2026-12-04T10:00:00Z",
                "model": "sample", "inputTokens": 25, "cacheReadInputTokens": 2, "cacheCreationInputTokens": 3}
        calls = [call, dict(call, timestamp="2026-12-04T11:00:00Z", inputTokens=0, costIsEstimated=True),
                 dict(call, sessionId=self.child, inputTokens=999), dict(call, timestamp="bad")]
        (folder / "antigravity-results.v11.json").write_text(json.dumps({
            "version": 11, "cascades": {self.route: {"calls": calls}}}))
        self.assertEqual(hud.agy_detail(self.route)["context"], 30)
        self.assertNotIn("context", hud.agy_detail(self.child))

    def test_antigravity_window_matches_the_exact_generation(self):
        folder = self.home / ".gemini/antigravity/conversations"
        folder.mkdir(parents=True)
        database = folder / (self.route + ".db")

        def message(number, value):
            # All length-delimited fields in this fixture are shorter than 128 bytes.
            return bytes([number * 8 + 2, len(value)]) + value

        def generation(response, limit, prompt=b""):
            usage = message(11, response) if response else b"\x10\x64"
            start = message(10, b"\x20" + limit)
            return message(1, message(1, prompt) + message(4, usage) + message(9, start))

        with sqlite3.connect(database) as conn:
            conn.execute("create table gen_metadata(idx integer primary key, data blob)")
            conn.executemany("insert into gen_metadata values(?,?)", [
                (1, generation(b"first", b"\x80\xd0\x0f")),  # 256,000
                (2, generation(b"second", b"\x80\xa0\x1f", b"first")),  # 512,000
                (3, generation(b"", b"\x80\xa0\x1f")),
                (4, b"\x0a\xffcorrupt-first"),
            ])
        call = dict(provider="antigravity", sessionId=self.route, timestamp="2026-12-04T11:00:00Z",
                    inputTokens=40_000, model="same-model")
        def detail(response, **extra):
            record = dict(call, deduplicationKey="antigravity:" + self.route + ":" + response, **extra)
            return hud.agy_detail(self.route, {self.route: {"calls": [record]}})

        self.assertEqual(detail("first")["contextWindow"], 256_000)
        self.assertEqual(detail("second")["contextWindow"], 512_000)
        self.assertEqual(detail("3")["contextWindow"], 512_000)
        self.assertNotIn("contextWindow", detail("2"))
        self.assertEqual(detail("missing")["context"], 40_000)
        self.assertNotIn("contextWindow", detail("missing"))
        self.assertEqual(detail("first", contextWindow=128_000)["contextWindow"], 128_000)
        cli = self.home / ".gemini/antigravity-cli/conversations"
        cli.mkdir(parents=True)
        database.rename(cli / database.name)
        self.assertEqual(detail("first")["contextWindow"], 256_000)
        database.touch()
        self.assertNotIn("contextWindow", detail("first"))

    def test_measured_spend_uses_native_decay_and_keeps_event_units(self):
        events = [(1150, 2.0), (1000, 4.0)]
        result = hud.spend_stats(events, "requests", now=1150)
        self.assertEqual(result["score"], 4.0)
        self.assertEqual((result["average"], result["peak"], result["last"]), (3.0, 4.0, 2.0))
        self.assertIsNone(hud.cost_event("2026-12-04T12:00:00Z", float("nan")))
        self.assertEqual(hud.spend_stats([], "turns"), {})

    def test_why_details_require_the_clicked_session_id(self):
        with patch("session_cost.codeburn_json", return_value={"sessionId": self.child, "helperCost": 5}):
            self.assertEqual(hud.session_spend("claude", self.route), {})
