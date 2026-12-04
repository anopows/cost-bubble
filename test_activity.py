import json
from pathlib import Path
import sqlite3
import tempfile
import unittest
from unittest.mock import patch

import reviewer_records
import session_cost
import usage_activity as activity


class ActivityTests(unittest.TestCase):
    def test_provider_call_windows_and_child_classification(self):
        stamp = "2026-12-04T17:00:00Z"
        now = activity.event_time(stamp)
        for provider, version, section, filename in [
            ("codex", 25, "files", "codex-results.v25.json"),
            ("antigravity", 11, "cascades", "antigravity-results.v11.json")
        ]:
            with self.subTest(provider=provider), tempfile.TemporaryDirectory() as folder:
                cache = Path(folder)
                def call(key, uid, cost):
                    return dict(provider=provider, sessionId=key, timestamp=stamp, deduplicationKey=uid, costUSD=cost)
                groups = {"main": {"calls": [call("main", "first", 0.04)]},
                          "child": {"calls": [call("child", "second", 0.02), call("child", "second", 0.02)]},
                          "review": {"calls": [call("review", "third", 0.0)]}}
                (cache / filename).write_text(json.dumps(dict(version=version, **{section: groups})))
                with patch.dict("os.environ", CODEBURN_CACHE_DIR=folder), patch(
                    "usage_activity." + ("codex_helpers" if provider == "codex" else "agy_helpers"),
                    return_value={"main": [activity.helper("child", "worker"), activity.helper("review", "guardian_review")]}
                ):
                    data = activity.overview(provider, cache, now)["main"]
                self.assertAlmostEqual(sum(e[1] for e in data["recent"]), 0.06)
                self.assertEqual([h["id"] for h in data["helpers"] if not h["reviewer"]], ["child"])
                self.assertEqual(data["helpers"][1]["cost"], 0)

    def test_claude_uses_request_end_and_explicit_roles(self):
        stamp = "2026-12-04T17:00:00Z"
        now = activity.event_time(stamp) + 900
        from datetime import datetime
        explanation = {"sessionId": "main", "turns": [{"ts": stamp, "cost": 10, "steps": [
            {"kind": "model", "end": 890000, "cost": 2}, {"kind": "tool", "end": 891000, "cost": 8}],
            "helpers": [{"id": "a", "agentType": "auto-reviewer", "cost": 0.1, "calls": 1},
                        {"id": "b", "agentType": "reviewer", "cost": 0.2, "calls": 2}]}]}
        with patch("session_cost.codeburn_json", return_value=explanation), patch("session_cost.datetime", wraps=datetime) as clock:
            clock.now.return_value = datetime.fromtimestamp(now)
            result = session_cost.session_spend("claude", "main")
        self.assertEqual(result["recent"], [[now-10, 2]])
        self.assertEqual([v["reviewer"] for v in result["helpers"]], [True, False])

    def test_cached_reviewer_parent_and_exact_request_count(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            meta = {"type": "session_meta", "payload": {"id": "r", "parent_thread_id": "p"}}
            path = root / "r.jsonl"
            records = [meta, {"type": "token_usage_record", "payload": {}},
                       {"type": "event_msg", "payload": {"type": "token_count", "info": {"x": 1}}}]
            path.write_text("\n".join(map(json.dumps, records)))
            cache = root / "index.json"
            result = reviewer_records.review_index({"r": str(path)}, cache)
            self.assertEqual((result["r"]["parent"],result["r"]["calls"]), ("p",1))
            with patch("reviewer_records.scan", side_effect=AssertionError("unchanged file rescanned")):
                self.assertEqual(reviewer_records.review_index({"r":str(path)}, cache), result)

    def test_nested_helpers_and_cycle_are_counted_once(self):
        graph = {"main": [activity.helper("child")],
                 "child": [activity.helper("review", "auto-reviewer"), activity.helper("main")],
                 "review": [activity.helper("review", "auto-reviewer")]}
        result = activity.descendants(graph, "main")
        self.assertEqual(result, [activity.helper("child"), activity.helper("review", "auto-reviewer")])

    def test_review_survives_resume_and_temporarily_missing_file(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            path = root / "r.jsonl"
            path.write_text("\n".join(json.dumps({"type":"session_meta", "payload":p}) for p in
                                      [{"id":"r","parent_thread_id":"p"}, {"id":"r"}]))
            cache = root / "index.json"
            before = reviewer_records.review_index({"r":str(path)},cache)
            self.assertEqual(before["r"]["parent"],"p")
            path.rename(root/"rotated")
            self.assertEqual(reviewer_records.review_index({"r":str(path)},cache), before)

    def test_claude_helper_metadata_and_explanation_join_on_physical_id(self):
        from datetime import datetime
        with tempfile.TemporaryDirectory() as tmp:
            projects = Path(tmp)
            folder = projects / "folder" / "session" / "subagents" / "nested"
            folder.mkdir(parents=True)
            transcript = folder / "agent-123.jsonl"
            transcript.touch()
            transcript.with_suffix(".meta.json").write_text(json.dumps({"agentType": "auto-reviewer"}))
            meta, = activity.claude_helpers(projects)["session"]
            self.assertEqual(meta, {"id": "agent-123", "reviewer": True})
            now = datetime.now().timestamp()
            stamp = datetime.fromtimestamp(now - 11).isoformat()
            item = {"id": "agent-123", "agentType": "auto-reviewer", "firstCallAt": stamp,
                    "cost": 0.42, "calls": 1, "steps": [{"kind": "model", "start": 0, "end": 1000, "cost": 0.42}]}
            report = {"sessionId": "session", "turns": [{"helpers": [item, item], "steps": []}]}
            with patch("session_cost.codeburn_json", return_value=report):
                result = session_cost.session_spend("claude", "session")
            measured, = result["helpers"]
            self.assertEqual(measured["id"], meta["id"])
            self.assertTrue(measured["reviewer"])
            self.assertEqual(len(result["recent"]), 1)
            self.assertEqual(result["recent"][0][1], 0.42)

    def test_nanosecond_provider_timestamp(self):
        self.assertEqual(activity.event_time("2026-12-04T17:00:00.123456789Z"),
                         activity.event_time("2026-12-04T17:00:00.123456Z"))
