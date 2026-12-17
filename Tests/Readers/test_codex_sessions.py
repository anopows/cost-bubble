import json
from datetime import date
from pathlib import Path
import sqlite3
import tempfile
import unittest

import codex_sessions as codex


class CodexSessionTests(unittest.TestCase):
    first = "10000000-0000-4000-8000-000000000001"
    second = "10000000-0000-4000-8000-000000000002"

    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.home = Path(directory.name)

    def test_new_chat_binding_and_leaving_chat(self):
        folder = self.home / date.today().strftime("%Y/%m/%d")
        folder.mkdir(parents=True)
        marker = " IAB_LIFECYCLE received browser sidebar owner sync ownerRoutePath="
        key = "client-new-thread:example"
        with sqlite3.connect(self.home / ".codex-global-state.sqlite") as conn:
            conn.execute("CREATE TABLE settings(key TEXT, value TEXT)")
            conn.execute("INSERT INTO settings VALUES (?,?)", ("client-thread-bindings-v1", json.dumps({key: self.second})))
        log = folder / "example-t0-current.log"
        log.write_text("2026-01-01T00:00:00.000Z" + marker + "/local/" + self.first + "\n"
                       + "2026-01-01T00:01:00.000Z" + marker + "/local/" + key + "\n")
        self.assertEqual(codex.selected_id(self.home, self.home), self.second)
        with log.open("a") as stream:
            stream.write("2026-01-01T00:02:00.000Z" + marker + "/home\n")
        self.assertIsNone(codex.selected_id(self.home, self.home))

    def test_desktop_route_wins_over_stale_sidebar(self):
        folder = self.home / date.today().strftime("%Y/%m/%d")
        folder.mkdir(parents=True)
        marker = " IAB_LIFECYCLE received browser sidebar owner sync ownerRoutePath="
        (folder / "example-t0-current.log").write_text("2026-01-01T00:00:00.000Z" + marker + "/local/" + self.first)
        self.assertEqual(codex.selected_id(self.home, self.home), self.first)
        with sqlite3.connect(self.home / ".codex-global-state.sqlite") as conn:
            conn.execute("CREATE TABLE settings(key TEXT, value TEXT)")
            conn.execute("INSERT INTO settings VALUES ('thread-workspace-draft-tabs-v1', '{}')")
            conn.commit()
            self.assertIsNone(codex.selected_id(self.home, self.home))
            conn.execute("INSERT INTO settings VALUES ('desktop-last-route-v1', ?)", (json.dumps({"route": "/local/" + self.second}),))
            conn.commit()
            self.assertEqual(codex.selected_id(self.home, self.home), self.second)
            conn.execute("UPDATE settings SET value=?", (json.dumps("/home"),))
            conn.commit()
            self.assertIsNone(codex.selected_id(self.home, self.home))

    def test_visible_chats_and_latest_measured_input(self):
        transcript = self.home / "example.jsonl"
        transcript.write_text(json.dumps({"type": "token_usage_record", "payload": {"usage": {"input_tokens": 100}}}) + "\n"
                              + json.dumps({"type": "event_msg", "payload": {"type": "token_count", "info": {
                                  "last_token_usage": {"input_tokens": 25}}}}) + "\n")
        with sqlite3.connect(self.home / "state_12.sqlite") as conn:
            conn.execute("CREATE TABLE threads(id, title, updated_at, archived, rollout_path, model)")
            conn.execute("CREATE TABLE thread_spawn_edges(parent_thread_id, child_thread_id)")
            conn.executemany("INSERT INTO threads VALUES (?,?,?,?,?,?)", [
                (self.first, "Example chat", 1, 0, str(transcript), "example-model"),
                (self.second, "Example helper", 2, 0, "", None),
                ("archived", "Older chat", 3, 1, "", None)])
            conn.execute("INSERT INTO thread_spawn_edges VALUES (?,?)", (self.first, self.second))
        (self.home / "state_9.sqlite").touch()
        self.assertEqual([r["id"] for r in codex.chats(self.home)], [self.first])
        detail = codex.detail(self.home, self.first)
        self.assertEqual(detail["context"], 25)
        with transcript.open("a") as stream:
            for event in [
                {"type":"event_msg","payload":{"type":"task_started","turn_id":"a","model_context_window":258400}},
                {"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":30000},
                                                                       "model_context_window":258400}}},
                {"type":"token_usage_record","payload":{"turn_id":"a","usage":{"input_tokens":40000}}},
            ]:
                print(json.dumps(event), file=stream)
        detail = codex.detail(self.home, self.first)
        self.assertEqual((detail["context"], detail["contextWindow"]), (40000, 258400))
        with transcript.open("a") as stream:
            print(json.dumps({"type":"token_usage_record","payload":{"turn_id":"b","usage":{"input_tokens":12}}}), file=stream)
        self.assertNotIn("contextWindow", codex.detail(self.home, self.first))
        from usage_activity import codex_helpers
        self.assertEqual(codex_helpers(self.home)[self.first], [{"id": self.second, "reviewer": False, "role": "Example helper"}])
