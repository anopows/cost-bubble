import json
from pathlib import Path
import sqlite3
import tempfile
import unittest
from unittest.mock import patch

import session_cost as hud


def _pb_varint(value):
    out = bytearray()
    while True:
        byte = value & 0x7F
        value >>= 7
        if value:
            out.append(byte | 0x80)
        else:
            out.append(byte)
            return bytes(out)


def _pb_field_bytes(number, data):
    return _pb_varint(number * 8 + 2) + _pb_varint(len(data)) + data


def _pb_field_varint(number, value):
    return _pb_varint(number * 8) + _pb_varint(value)


def _agy_generation(response=b"", limit=None, input_tokens=0, output_tokens=0,
                    cache_read=0, cache_write=0, model=b"gemini-2.5-pro", ts_iso=b"", prompt=b""):
    usage = b""
    if input_tokens:
        usage += _pb_field_varint(2, input_tokens)
    if output_tokens:
        usage += _pb_field_varint(3, output_tokens)
    if cache_write:
        usage += _pb_field_varint(4, cache_write)
    if cache_read:
        usage += _pb_field_varint(5, cache_read)
    if response:
        usage += _pb_field_bytes(11, response)
    start = b""
    if ts_iso:
        start += _pb_field_bytes(4, ts_iso)
    if limit is not None:
        start += _pb_field_bytes(10, _pb_field_varint(4, limit))
    chat = b""
    if prompt:
        chat += _pb_field_bytes(1, prompt)
    chat += _pb_field_bytes(4, usage)
    if start:
        chat += _pb_field_bytes(9, start)
    if model:
        chat += _pb_field_bytes(19, model)
    return _pb_field_bytes(1, chat)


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
        env = patch.dict("os.environ", COST_BUBBLE_NO_NETWORK="1", CLAUDE_CONFIG_DIR="", CODEX_HOME="")
        env.start()
        self.addCleanup(env.stop)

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
            conn.executemany("insert into conversation_summaries values (?,?)", [(self.route, "First"), (self.child, "Second")])
        layout = {"rootNode": {"type": "split", "children": [{"type": "pane", "id": "a", "cascadeId": self.route},
                                                             {"type": "pane", "id": "b", "cascadeId": self.child}]},
                  "focusedPaneId": "b"}
        storage = folder / "app_storage.json"

        def save():
            storage.write_text(json.dumps({"antigravity-multi-conversation-layout-v3-" + self.route: json.dumps(layout)}))

        save()
        self.assertEqual(hud.agy_session(self.route), (self.child, "Second"))
        layout["focusedPaneId"] = "missing"
        save()
        self.assertIsNone(hud.agy_session(self.route))

    def test_only_exact_provider_and_id_can_supply_cost(self):
        projects = self.home / ".claude/projects/demo"
        projects.mkdir(parents=True)
        transcript = projects / (self.route + ".jsonl")
        transcript.write_text(json.dumps({
            "type": "assistant", "sessionId": self.route, "timestamp": "2026-12-04T10:00:00Z",
            "requestId": "req-1",
            "message": {"model": "test-model", "usage": {"input_tokens": 100_000, "output_tokens": 10_000}},
        }) + "\n")
        catalog = {"test-model": {"in": 2e-6, "out": 9e-6}}
        self.assertAlmostEqual(hud.read_cost("claude", self.route, catalog=catalog), 0.29)
        self.assertIsNone(hud.read_cost("claude", self.child, catalog=catalog))
        self.assertIsNone(hud.read_cost("codex", self.route, catalog=catalog))

    def test_report_excludes_ambiguous_claude_sessions_and_marks_unpriced(self):
        for proj in ("proj-a", "proj-b"):
            d = self.home / ".claude/projects" / proj
            d.mkdir(parents=True)
            (d / (self.route + ".jsonl")).write_text(json.dumps({
                "type": "assistant", "sessionId": self.route, "requestId": "r1",
                "message": {"model": "known", "usage": {"input_tokens": 1000, "output_tokens": 100}},
            }) + "\n")
        d = self.home / ".claude/projects/proj-a"
        (d / (self.child + ".jsonl")).write_text(json.dumps({
            "type": "assistant", "sessionId": self.child, "requestId": "r2",
            "message": {"model": "unpriced-model", "usage": {"input_tokens": 42, "output_tokens": 3}},
        }) + "\n")
        report = hud.session_report("claude", catalog={"known": {"in": 1e-6, "out": 1e-6}})
        self.assertNotIn(self.route, report)
        self.assertEqual(report[self.child]["cost"], None)
        self.assertEqual(report[self.child]["calls"], 1)
        self.assertEqual(report[self.child]["inputTokens"], 42)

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

    def test_antigravity_detail_and_window_from_local_db(self):
        folder = self.home / ".gemini/antigravity/conversations"
        folder.mkdir(parents=True)
        database = folder / (self.route + ".db")
        with sqlite3.connect(database) as conn:
            conn.execute("create table gen_metadata(idx integer primary key, data blob)")
            conn.executemany("insert into gen_metadata values(?,?)", [
                (1, _agy_generation(b"first", limit=256_000, input_tokens=20, output_tokens=5,
                                    cache_read=2, cache_write=3, ts_iso=b"2026-12-04T10:00:00Z")),
                (2, _agy_generation(b"second", limit=512_000, input_tokens=40_000, output_tokens=500,
                                    cache_read=1000, cache_write=0, ts_iso=b"2026-12-04T11:00:00Z", prompt=b"first")),
                (3, b"\x0a\xffcorrupt-row"),
            ])
        detail = hud.agy_detail(self.route)
        self.assertEqual(detail["context"], 41_000)
        self.assertEqual(detail["contextWindow"], 512_000)
        self.assertEqual(detail["model"], "gemini-2.5-pro")
        self.assertEqual(hud.agy_detail(self.child), {})

        # Moving DB to antigravity-cli still resolves; duplicate DB across two app dirs is rejected.
        cli = self.home / ".gemini/antigravity-cli/conversations"
        cli.mkdir(parents=True)
        database.rename(cli / database.name)
        self.assertEqual(hud.agy_detail(self.route)["contextWindow"], 512_000)
        database.touch()
        self.assertEqual(hud.agy_detail(self.route), {})

    def test_measured_spend_uses_native_decay_and_keeps_event_units(self):
        events = [(1150, 2.0), (1000, 4.0)]
        result = hud.spend_stats(events, "requests", now=1150)
        self.assertEqual(result["score"], 4.0)
        self.assertEqual((result["average"], result["peak"], result["last"]), (3.0, 4.0, 2.0))
        self.assertIsNone(hud.cost_event("2026-12-04T12:00:00Z", float("nan")))
        self.assertEqual(hud.spend_stats([], "turns"), {})

    def test_claude_new_session_lists_across_workspaces(self):
        for folder, sid, title, stamp in [
            ("org/ws-a", self.route, "Chat A", 10_000),
            ("org/ws-b", self.child, "Chat B", 20_000),
        ]:
            d = self.support / "Claude/claude-code-sessions" / folder
            d.mkdir(parents=True, exist_ok=True)
            (d / ("local_" + sid + ".json")).write_text(json.dumps({
                "sessionId": "local_" + sid, "cliSessionId": sid, "title": title, "lastActivityAt": stamp,
            }))
        listed = hud.recent_sessions("claude", "new")
        self.assertEqual([item["id"] for item in listed], [self.child, self.route])
