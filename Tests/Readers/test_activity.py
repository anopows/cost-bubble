from datetime import datetime
import json
from pathlib import Path
import sqlite3
import tempfile
import unittest
from unittest.mock import patch

import local_usage
import pricing
import reviewer_records
import session_cost
import usage_activity as activity
from test_session_cost import _agy_generation


class ActivityTests(unittest.TestCase):
    def setUp(self):
        env = patch.dict("os.environ", COST_BUBBLE_NO_NETWORK="1", CLAUDE_CONFIG_DIR="", CODEX_HOME="")
        env.start()
        self.addCleanup(env.stop)

    def test_codex_and_antigravity_call_windows_and_child_classification(self):
        stamp = "2026-12-04T17:00:00Z"
        now = activity.event_time(stamp)
        catalog = {"test-model": {"in": 1e-6, "out": 1e-6, "cr": 1e-7}}

        # Codex fixture
        with tempfile.TemporaryDirectory() as folder:
            home = Path(folder)
            chome = home / ".codex"
            sdir = chome / "sessions/2026/12/04"
            sdir.mkdir(parents=True)

            def write_codex(sid, tokens, resp_id):
                p = sdir / f"rollout-{sid}.jsonl"
                p.write_text("\n".join(map(json.dumps, [
                    {"type": "session_meta", "payload": {"id": sid}},
                    {"type": "turn_context", "payload": {"model": "test-model"}},
                    {"type": "token_usage_record", "timestamp": stamp, "payload": {
                        "response_id": resp_id,
                        "usage": {"input_tokens": tokens, "cached_input_tokens": 0, "output_tokens": 0},
                    }},
                    # Duplicate response_id should be ignored.
                    {"type": "token_usage_record", "timestamp": stamp, "payload": {
                        "response_id": resp_id,
                        "usage": {"input_tokens": tokens, "cached_input_tokens": 0, "output_tokens": 0},
                    }},
                ])) + "\n")

            write_codex("main", 40_000, "r1")
            write_codex("child", 20_000, "r2")
            write_codex("review", 0, "r3")
            with patch("usage_activity.codex_helpers",
                       return_value={"main": [activity.helper("child", "worker"), activity.helper("review", "guardian_review")]}):
                data = activity.overview("codex", home, now=now, catalog=catalog)["main"]
            self.assertAlmostEqual(sum(e[1] for e in data["recent"]), 0.06)
            self.assertEqual([h["id"] for h in data["helpers"] if not h["reviewer"]], ["child"])
            self.assertEqual(data["helpers"][0]["calls"], 1)
            self.assertAlmostEqual(data["helpers"][0]["cost"], 0.02)

        # Antigravity fixture
        with tempfile.TemporaryDirectory() as folder:
            home = Path(folder)
            cdir = home / ".gemini/antigravity/conversations"
            cdir.mkdir(parents=True)

            def write_agy(sid, tokens, resp):
                with sqlite3.connect(cdir / f"{sid}.db") as conn:
                    conn.execute("create table gen_metadata(idx integer primary key, data blob)")
                    conn.executemany("insert into gen_metadata values(?,?)", [
                        (1, _agy_generation(resp, input_tokens=tokens, output_tokens=0,
                                            model=b"test-model", ts_iso=stamp.encode())),
                        (2, _agy_generation(resp, input_tokens=tokens, output_tokens=0,
                                            model=b"test-model", ts_iso=stamp.encode())),
                    ])

            write_agy("main", 40_000, b"first")
            write_agy("child", 20_000, b"second")
            with patch("usage_activity.agy_helpers",
                       return_value={"main": [activity.helper("child", "worker"), activity.helper("review", "guardian_review")]}):
                data = activity.overview("antigravity", home, now=now, catalog=catalog)["main"]
            self.assertAlmostEqual(sum(e[1] for e in data["recent"]), 0.06)
            self.assertEqual([h["id"] for h in data["helpers"] if not h["reviewer"]], ["child"])

    def test_claude_spend_turns_helpers_and_streaming_dedupe(self):
        now = activity.event_time("2026-12-04T17:15:00Z")
        t1 = "2026-12-04T17:14:50Z"
        catalog = {"claude-test": {"in": 1e-6, "out": 1e-6, "cr": 1e-7, "cw": 1.25e-6}}
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            proj = home / ".claude/projects/folder"
            proj.mkdir(parents=True)
            main_file = proj / "session.jsonl"
            # Streaming chunks with same requestId should deduplicate to the final higher output_tokens.
            main_file.write_text("\n".join(map(json.dumps, [
                {"type": "user", "uuid": "u1"},
                {"type": "assistant", "sessionId": "session", "requestId": "req-1", "timestamp": t1,
                 "message": {"model": "claude-test", "usage": {"input_tokens": 1_000_000, "output_tokens": 100}}},
                {"type": "assistant", "sessionId": "session", "requestId": "req-1", "timestamp": t1,
                 "message": {"model": "claude-test", "usage": {"input_tokens": 1_000_000, "output_tokens": 1_000_000}}},
            ])) + "\n")
            sub_dir = proj / "session/subagents/nested"
            sub_dir.mkdir(parents=True)
            sub_file = sub_dir / "agent-123.jsonl"
            sub_file.write_text(json.dumps({
                "type": "assistant", "sessionId": "session", "requestId": "req-sub", "timestamp": t1,
                "message": {"model": "claude-test", "usage": {"input_tokens": 420_000, "output_tokens": 0}},
            }) + "\n")
            sub_file.with_suffix(".meta.json").write_text(json.dumps({"agentType": "auto-reviewer"}))

            meta, = activity.claude_helpers(home / ".claude/projects")["session"]
            self.assertEqual(meta, {"id": "agent-123", "reviewer": True})
            with patch.object(session_cost, "HOME", home):
                result = session_cost.session_spend("claude", "session", now=now, catalog=catalog)
                report = session_cost.session_report("claude", now=now, catalog=catalog)
            self.assertEqual(result["unit"], "turns")
            self.assertAlmostEqual(result["last"], 2.0)
            self.assertEqual(len(result["helpers"]), 1)
            self.assertTrue(result["helpers"][0]["reviewer"])
            self.assertAlmostEqual(result["helpers"][0]["cost"], 0.42)
            self.assertAlmostEqual(sum(e[1] for e in result["recent"]), 2.42)
            # Parent session report includes subagent spend.
            self.assertAlmostEqual(report["session"]["cost"], 2.42)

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
            self.assertEqual((result["r"]["parent"], result["r"]["calls"]), ("p", 1))
            with patch("reviewer_records.scan", side_effect=AssertionError("unchanged file rescanned")):
                self.assertEqual(reviewer_records.review_index({"r": str(path)}, cache), result)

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
            path.write_text("\n".join(json.dumps({"type": "session_meta", "payload": p}) for p in
                                      [{"id": "r", "parent_thread_id": "p"}, {"id": "r"}]))
            cache = root / "index.json"
            before = reviewer_records.review_index({"r": str(path)}, cache)
            self.assertEqual(before["r"]["parent"], "p")
            path.rename(root / "rotated")
            self.assertEqual(reviewer_records.review_index({"r": str(path)}, cache), before)

    def test_nanosecond_provider_timestamp(self):
        self.assertEqual(activity.event_time("2026-12-04T17:00:00.123456789Z"),
                         activity.event_time("2026-12-04T17:00:00.123456Z"))

    def test_codex_helpers_extract_path_title_and_fallback_parents(self):
        with tempfile.TemporaryDirectory() as folder:
            chome = Path(folder)
            db = chome / "state_1.sqlite"
            parent_id = "01a2294f-01a6-7b71-8963-c0ef83e6d9ce"
            child_path = "01a22981-0f23-7200-b1e0-2a40fd8ec1f7"
            child_default = "019ea1b5-8278-7ec2-9190-ea4b99e3ada0"
            child_deleg = "019fe642-5afa-72b2-80f5-2af29ccb0971"
            child_nested_rev = "019fe642-5afa-72b2-80f5-2af29ccb0972"
            child_fake_quote = "019fe642-5afa-72b2-80f5-2af29ccb0973"
            chat_root_title = "019fe642-5afa-72b2-80f5-2af29ccb0974"
            with sqlite3.connect(db) as conn:
                conn.execute("""
                    create table threads(
                        id text primary key,
                        thread_source text,
                        model text,
                        source text,
                        attached_thread_parent_id text,
                        agent_role text,
                        agent_nickname text,
                        agent_path text,
                        name text,
                        title text,
                        rollout_path text,
                        archived integer default 0,
                        updated_at integer default 0
                    )
                """)
                conn.executemany(
                    "insert into threads values(?,?,?,?,?,?,?,?,?,?,?,0,100)",
                    [
                        (parent_id, "user", "gpt-6.2-astra", "vscode", None, None, None, None, None, "Main", ""),
                        # Parent only inside source.subagent.thread_spawn, meaningful agent_path
                        (child_path, "subagent", "gpt-6.2-astra",
                         json.dumps({"subagent": {"thread_spawn": {
                             "parent_thread_id": parent_id, "agent_path": "/root/agy_review", "agent_nickname": "Lovelace"
                         }}}),
                         None, None, "Lovelace", "/root/agy_review", None, "", ""),
                        # Generic agent_role="default" should prefer meaningful title over "default"
                        (child_default, "subagent", "gpt-5.5",
                         json.dumps({"subagent": {"thread_spawn": {
                             "parent_thread_id": parent_id, "agent_nickname": "Carver", "agent_role": "default"
                         }}}),
                         None, "default", "Carver", None, None, "Research Mexico vs South Africa", ""),
                        # Delegation XML fallback parent
                        (child_deleg, "subagent", "gpt-5.6-sol", "vscode", None, None, None, None, None,
                         f"<codex_delegation>\n  <source_thread_id>{parent_id}</source_thread_id>\n</codex_delegation>", ""),
                        # Nested reviewer role inside thread_spawn must classify as reviewer
                        (child_nested_rev, "subagent", "gpt-5.5",
                         json.dumps({"subagent": {"thread_spawn": {
                             "parent_thread_id": parent_id, "agent_role": "guardian_review"
                         }}}),
                         None, None, None, None, None, "", ""),
                        # Free-form title mentioning <source_thread_id> must NOT be attributed as delegation
                        (child_fake_quote, "subagent", "gpt-5.5", "vscode", None, None, None, None, None,
                         f"Explain <source_thread_id>{parent_id}</source_thread_id> parsing", ""),
                        # Ordinary chat explicitly titled with /root/ prefix must keep its exact title
                        (chat_root_title, "user", "gpt-6.2-astra", "vscode", None, None, None, None, None,
                         "/root/project/README.md", ""),
                    ],
                )
            with patch("usage_activity.review_index", return_value={}):
                groups = activity.codex_helpers(chome)
            by_id = {h["id"]: h for h in groups[parent_id]}
            self.assertEqual(by_id[child_path]["role"], "agy_review")
            self.assertEqual(by_id[child_default]["role"], "Research Mexico vs South Africa")
            self.assertIn(child_deleg, by_id)
            self.assertTrue(by_id[child_nested_rev]["reviewer"])
            self.assertNotIn(child_fake_quote, by_id)
            # Opening a subagent thread directly should use clean agent_path leaf as title when title is empty,
            # without stripping explicit user chat titles that start with /root/.
            import codex_sessions
            opened = codex_sessions.chats(chome, session=child_path, limit=1)
            self.assertEqual(opened[0]["title"], "agy_review")
            opened_root = codex_sessions.chats(chome, session=chat_root_title, limit=1)
            self.assertEqual(opened_root[0]["title"], "/root/project/README.md")


class PricingTests(unittest.TestCase):
    def setUp(self):
        env = patch.dict("os.environ", COST_BUBBLE_NO_NETWORK="1", CLAUDE_CONFIG_DIR="", CODEX_HOME="")
        env.start()
        self.addCleanup(env.stop)

    def test_litellm_parsing_tiers_and_cache_rates(self):
        raw = {
            "openai/gpt-5.4": {
                "input_cost_per_token": 2.5e-6,
                "output_cost_per_token": 1.5e-5,
                "cache_read_input_token_cost": 2.5e-7,
                "input_cost_per_token_priority": 5e-6,
                "input_cost_per_token_above_272k_tokens": 5e-6,
                "output_cost_per_token_above_272k_tokens": 2.25e-5,
                "cache_read_input_token_cost_above_272k_tokens": 5e-7,
            },
            "claude-opus-4-6": {
                "input_cost_per_token": 5e-6,
                "output_cost_per_token": 2.5e-5,
                "cache_read_input_token_cost": 5e-7,
                "cache_creation_input_token_cost": 6.25e-6,
            },
        }
        cat = pricing.parse_litellm(raw)
        # Standard GPT-5.4 call below 272k threshold
        self.assertAlmostEqual(pricing.cost("gpt-5.4", 100_000, 10_000, cache_read=50_000, catalog=cat), 0.4125)
        # Fast priority multiplier (2x)
        self.assertAlmostEqual(pricing.cost("gpt-5.4", 100_000, 10_000, speed="fast", catalog=cat), 0.80)
        # Above 272k tier
        self.assertAlmostEqual(pricing.cost("gpt-5.4", 300_000, 10_000, catalog=cat), 1.725)
        # Claude alias normalization (dots vs hyphens + date stamp) and 1h cache write (1.6x 5m rate = 10e-6)
        self.assertAlmostEqual(
            pricing.cost("anthropic/claude-opus-4.6-20260201", 0, 0, cache_write=100_000, cache_write_1h=100_000, catalog=cat),
            1.0,
        )
        # Unknown model returns None
        self.assertIsNone(pricing.cost("totally-unknown-model-xyz", 1000, 1000, catalog=cat))

    def test_bundled_snapshot_loads_core_models(self):
        snap = pricing._load_snapshot()
        self.assertGreater(len(snap), 100)
        for model in ("claude-opus-4-6", "claude-sonnet-4-6", "gpt-5.3-codex", "gpt-5.4", "gemini-2.5-pro"):
            self.assertIsNotNone(pricing.lookup(model, snap), model)
        # Bundled Antigravity tiered effort suffix (e.g. gemini-4-hydrogen-tiered-high) resolves to base model.
        self.assertIsNotNone(pricing.lookup("gemini-4-hydrogen-tiered-high", snap))
        self.assertEqual(pricing.lookup("gemini-4-hydrogen-tiered-high", snap), pricing.lookup("gemini-4-hydrogen", snap))

    def test_codex_uncached_input_subtracts_cached_and_avoids_double_count(self):
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "rollout-11111111-1111-4111-8111-111111111111.jsonl"
            p.write_text("\n".join(map(json.dumps, [
                {"type": "turn_context", "payload": {"model": "gpt-5.3-codex"}},
                {"type": "token_usage_record", "timestamp": "2026-12-04T10:00:00Z", "payload": {
                    "response_id": "resp-1",
                    "usage": {"input_tokens": 28_821, "cached_input_tokens": 14_976, "output_tokens": 74},
                }},
                # Legacy token_count for the same call must NOT double count when token_usage_record exists.
                {"type": "event_msg", "timestamp": "2026-12-04T10:00:00Z", "payload": {
                    "type": "token_count",
                    "info": {"last_token_usage": {"input_tokens": 28_821, "cached_input_tokens": 14_976, "output_tokens": 74}},
                }},
            ])) + "\n")
            sid, calls = local_usage.scan_codex_file(p)
            self.assertEqual(sid, "11111111-1111-4111-8111-111111111111")
            self.assertEqual(len(calls), 1)
            self.assertEqual(calls[0]["in"], 28_821 - 14_976)
            self.assertEqual(calls[0]["cr"], 14_976)
            self.assertEqual(calls[0]["out"], 74)

    def test_codex_fast_tier_cache_write_mixed_format_and_fork_dedupe(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            sdir = home / ".codex/sessions/2026/12/04"
            sdir.mkdir(parents=True)
            parent = sdir / "rollout-2026-12-04T10-00-00-11111111-1111-4111-8111-111111111111.jsonl"
            parent.write_text("\n".join(map(json.dumps, [
                {"type": "turn_context", "payload": {"model": "gpt-5.4"}},
                # Legacy cumulative-only record before modern format
                {"type": "event_msg", "timestamp": "2026-12-04T10:00:00Z", "payload": {
                    "type": "token_count",
                    "info": {"total_token_usage": {"input_tokens": 1000, "cached_input_tokens": 200,
                                                   "cache_write_input_tokens": 100, "output_tokens": 50}},
                }},
                # Fast mode enabled via thread_settings_applied
                {"type": "event_msg", "payload": {"type": "thread_settings_applied",
                                                  "thread_settings": {"service_tier": "fast"}}},
                # Modern record afterward (must keep legacy call AND apply fast tier + subtract cache_write)
                {"type": "token_usage_record", "timestamp": "2026-12-04T10:01:00Z", "payload": {
                    "response_id": "shared-resp",
                    "usage": {"input_tokens": 5000, "cached_input_tokens": 1000,
                              "cache_write_input_tokens": 500, "output_tokens": 100},
                }},
            ])) + "\n")
            fork = sdir / "rollout-2026-12-04T10-02-00-22222222-2222-4222-8222-222222222222.jsonl"
            fork.write_text("\n".join(map(json.dumps, [
                {"type": "turn_context", "payload": {"model": "gpt-5.4"}},
                # Replayed parent request should be deduplicated across rollouts
                {"type": "token_usage_record", "timestamp": "2026-12-04T10:01:00Z", "payload": {
                    "response_id": "shared-resp",
                    "usage": {"input_tokens": 5000, "cached_input_tokens": 1000,
                              "cache_write_input_tokens": 500, "output_tokens": 100},
                }},
            ])) + "\n")
            calls = local_usage.provider_calls("codex", home)
            p_calls = calls["11111111-1111-4111-8111-111111111111"]
            self.assertEqual(len(p_calls), 2)
            self.assertEqual((p_calls[0]["in"], p_calls[0]["cr"], p_calls[0]["cw"], p_calls[0]["speed"]), (700, 200, 100, "standard"))
            self.assertEqual((p_calls[1]["in"], p_calls[1]["cr"], p_calls[1]["cw"], p_calls[1]["speed"]), (3500, 1000, 500, "fast"))
            self.assertEqual(calls.get("22222222-2222-4222-8222-222222222222", []), [])

    def test_claude_tool_result_stays_in_same_turn(self):
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "session.jsonl"
            p.write_text("\n".join(map(json.dumps, [
                {"type": "user", "uuid": "u1", "message": {"role": "user", "content": "Fix bug"}},
                {"type": "assistant", "sessionId": "s", "requestId": "r1", "timestamp": "2026-12-04T10:00:00Z",
                 "message": {"model": "claude-opus-4-6", "usage": {"input_tokens": 100, "output_tokens": 10}}},
                {"type": "user", "uuid": "u2", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1"}]}},
                {"type": "assistant", "sessionId": "s", "requestId": "r2", "timestamp": "2026-12-04T10:00:05Z",
                 "message": {"model": "claude-opus-4-6", "usage": {"input_tokens": 200, "output_tokens": 20}}},
                {"type": "user", "uuid": "u3", "message": {"role": "user", "content": "Next prompt"}},
                {"type": "assistant", "sessionId": "s", "requestId": "r3", "timestamp": "2026-12-04T10:01:00Z",
                 "message": {"model": "claude-opus-4-6", "usage": {"input_tokens": 300, "output_tokens": 30}}},
            ])) + "\n")
            calls = local_usage.scan_claude_file(p, expected_session="s")
            self.assertEqual([c["turn"] for c in calls], [1, 1, 2])

    def test_cost_split_turns_and_daily_summary(self):
        stamp = datetime.now().astimezone().replace(microsecond=0).isoformat()
        now = activity.event_time(stamp)
        catalog = {"test-model": {"in": 2e-6, "out": 10e-6, "cr": 2e-7}}
        split = pricing.cost_split("test-model", input_tokens=100_000, output_tokens=10_000, cache_read=50_000, catalog=catalog)
        self.assertIsNotNone(split)
        total, uncached, cached, output = split
        self.assertAlmostEqual(uncached, 0.20)
        self.assertAlmostEqual(cached, 0.01)
        self.assertAlmostEqual(output, 0.10)
        self.assertAlmostEqual(total, 0.31)

        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            proj = home / ".claude/projects/demo"
            proj.mkdir(parents=True)
            (proj / "sess.jsonl").write_text("\n".join(map(json.dumps, [
                {"type": "user", "uuid": "u1"},
                {"type": "assistant", "sessionId": "sess", "requestId": "r1", "timestamp": stamp,
                 "message": {"model": "test-model", "usage": {"input_tokens": 100_000, "cache_read_input_tokens": 50_000, "output_tokens": 10_000}}},
            ])) + "\n")
            sub_dir = proj / "sess/subagents"
            sub_dir.mkdir(parents=True)
            sub_file = sub_dir / "agent-1.jsonl"
            sub_file.write_text(json.dumps({
                "type": "assistant", "sessionId": "sess", "requestId": "r2", "timestamp": stamp,
                "message": {"model": "test-model", "usage": {"input_tokens": 50_000, "output_tokens": 0}},
            }) + "\n")
            sub_file.with_suffix(".meta.json").write_text(json.dumps({"agentType": "researcher"}))

            rep = local_usage.session_report("claude", home, period="today", now=now, catalog=catalog)
            self.assertAlmostEqual(rep["sess"]["uncachedCost"], 0.20)
            self.assertAlmostEqual(rep["sess"]["cachedCost"], 0.01)
            self.assertAlmostEqual(rep["sess"]["outputCost"], 0.10)
            self.assertAlmostEqual(rep["sess"]["subagentCost"], 0.10)
            self.assertAlmostEqual(rep["sess"]["cost"], 0.41)

            spend = local_usage.claude_spend("sess", home, now=now, catalog=catalog)
            self.assertEqual(len(spend["turns"]), 1)
            self.assertAlmostEqual(spend["turns"][0], 0.31)
            self.assertEqual(spend["helpers"][0]["role"], "researcher")
            self.assertEqual(spend["helpers"][0]["model"], "test-model")

            summary = local_usage.daily_summary(home, now=now, catalog=catalog)
            self.assertAlmostEqual(summary["claude"]["cost"], 0.41)
            self.assertFalse(summary["claude"]["partial"])
            self.assertAlmostEqual(summary["total"]["cost"], 0.41)
            self.assertFalse(summary["total"]["partial"])

            # Unknown-model calls should surface cost=None (not $0.00), and read errors should return None.
            (proj / "unknown.jsonl").write_text(json.dumps({
                "type": "assistant", "sessionId": "unknown", "requestId": "r3", "timestamp": stamp,
                "message": {"model": "unpriced-xyz", "usage": {"input_tokens": 1000, "output_tokens": 100}},
            }) + "\n")
            partial_summary = local_usage.daily_summary(home, now=now, catalog=catalog)
            self.assertAlmostEqual(partial_summary["claude"]["cost"], 0.41)
            self.assertTrue(partial_summary["claude"]["partial"])
            self.assertTrue(partial_summary["total"]["partial"])

    def test_hourly_buckets_drivers_cache_overhead_and_tier_info(self):
        raw = {
            "openai/gpt-5.4": {
                "input_cost_per_token": 2.5e-6,
                "output_cost_per_token": 1.5e-5,
                "cache_read_input_token_cost": 2.5e-7,
                "input_cost_per_token_priority": 5e-6,
                "input_cost_per_token_above_272k_tokens": 5e-6,
                "output_cost_per_token_above_272k_tokens": 2.25e-5,
                "cache_read_input_token_cost_above_272k_tokens": 5e-7,
            }
        }
        cat = pricing.parse_litellm(raw)
        tier = pricing.model_tier_info("gpt-5.4", catalog=cat)
        self.assertEqual(tier, {"threshold": 272_000, "multiplier": 2.0})
        # 100k uncached input: $0.25 actual vs $0.025 if cache read -> $0.225 overhead
        overhead = pricing.cache_miss_overhead("gpt-5.4", input_tokens=100_000, cache_read=20_000, catalog=cat)
        self.assertAlmostEqual(overhead, 0.225)

        now = 10_000.0
        buckets = local_usage.build_hourly_buckets([
            (now - 3500, 0.10, 0.02, 0.03, 0.0),
            (now - 120, 0.40, 0.05, 0.15, 0.20),
        ], now)
        self.assertEqual(len(buckets), 12)
        self.assertAlmostEqual(buckets[0][1], 0.10)
        self.assertAlmostEqual(buckets[11][1], 0.40)
        self.assertAlmostEqual(buckets[11][4], 0.20)

        call = {"ts": now - 60, "model": "gpt-5.4", "in": 180_000, "cr": 20_000, "cw": 0, "out": 1_000, "speed": "standard"}
        split = pricing.cost_split("gpt-5.4", input_tokens=180_000, cache_read=20_000, output_tokens=1_000, catalog=cat)
        driver = local_usage.classify_call_driver(call, split, catalog=cat)
        self.assertEqual(driver["kind"], "uncached")
        self.assertIn("Cache miss", driver["label"])
        self.assertIn("180k", driver["label"])

        out_call = {"ts": now - 30, "model": "gpt-5.4", "in": 2_000, "cr": 100_000, "cw": 0, "out": 20_000, "speed": "fast"}
        out_split = pricing.cost_split("gpt-5.4", input_tokens=2_000, cache_read=100_000, output_tokens=20_000, speed="fast", catalog=cat)
        out_driver = local_usage.classify_call_driver(out_call, out_split, catalog=cat)
        self.assertEqual(out_driver["kind"], "output")
        self.assertIn("2×", out_driver["label"])
