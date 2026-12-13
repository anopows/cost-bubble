use cost_bubble_core::{local_usage, pricing, AppPaths};
use serde_json::json;
use std::fs;
use tempfile::TempDir;

#[test]
fn daily_titles_include_requested_archived_sessions_beyond_recent_limit() {
    let temp = TempDir::new().unwrap();
    let db = rusqlite::Connection::open(temp.path().join("state_5.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TABLE threads(id TEXT PRIMARY KEY, title TEXT, updated_at REAL, archived INTEGER);
         INSERT INTO threads VALUES ('a','Recent',4,0), ('b','Older',3,0),
             ('c','Archived today',2,1), ('d','Unrelated',1,1);",
    ).unwrap();
    let ids = ["a", "b", "c", "missing"].into_iter().map(String::from).collect();
    let chats = cost_bubble_core::codex_sessions::chats(temp.path(), None, 1, &ids).unwrap();
    assert_eq!(chats.len(), 3);
    assert_eq!(chats[0].id, "a");
    assert!(chats.iter().any(|c| c.title == "Archived today"));
    assert!(chats.iter().any(|c| c.title == "Older"));
}

#[test]
fn only_known_account_scoped_guardian_calls_are_free() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("review.jsonl");
    for (account, role, model, count) in [
        (true, "guardian", "codex-auto-review", 0),
        (false, "guardian", "codex-auto-review", 1),
        (true, "other", "codex-auto-review", 1),
        (true, "guardian", "gpt-6.3-astra", 1),
    ] {
        let meta = json!({"type":"session_meta","payload":{"account_scoped":account,
            "source":{"subagent":{"other":role}},"creator_account_id":"fixture","model_provider":"openai"}});
        let ctx = json!({"type":"turn_context","payload":{"model":model}});
        let call = json!({"type":"token_usage_record","timestamp":"2026-12-11T12:00:00Z",
            "payload":{"response_id":"r1","usage":{"input_tokens":100,"output_tokens":50}}});
        fs::write(&path, format!("{meta}\n{ctx}\n{call}\n")).unwrap();
        assert_eq!(
            local_usage::scan_codex_file(&path, None, None)
                .unwrap()
                .1
                .len(),
            count
        );
    }
}

#[test]
fn claude_day_and_latest_ignore_older_turns_and_helper_recency() {
    let temp = TempDir::new().unwrap();
    let paths = AppPaths::for_test_home(temp.path());
    let dir = paths.claude_projects_dir().join("project");
    let helpers = dir.join("chat/subagents");
    fs::create_dir_all(&helpers).unwrap();
    let request = |id: &str, ts: &str, read: i64| {
        json!({
            "type":"assistant","requestId":id,"timestamp":ts,"sessionId":"chat",
            "message":{"model":"claude-opus-5-5","usage":{"input_tokens":6000,
            "cache_creation_input_tokens":1000,"cache_creation":{"ephemeral_1h_input_tokens":1000},"cache_read_input_tokens":read,"output_tokens":100}}
        })
    };
    let old = request("a", "2026-12-07T00:00:00Z", 80000);
    let last = request("b", "2026-12-11T12:00:00Z", 93000);
    let sub = request("c", "2026-12-11T12:00:01Z", 100);
    fs::write(dir.join("chat.jsonl"), format!("{old}\n{last}\n")).unwrap();
    fs::write(helpers.join("agent-test.jsonl"), format!("{sub}\n")).unwrap();
    let prices = pricing::load_bundled_snapshot();
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-11T12:00:02Z")
        .unwrap()
        .timestamp() as f64;
    let report =
        |scope| local_usage::session_report("claude", &paths, scope, Some(now), &prices, None);
    let today = &report("today")["chat"];
    assert_eq!(today.calls, Some(2));
    let mut engine = cost_bubble_core::SessionEngine::new(paths.clone(), false);
    let mut hours = [0.0; 24];
    let menu = engine.today_with_hours("claude", now, &mut hours);
    assert_eq!(menu["chat"].cost, today.cost);
    assert_eq!(hours.iter().filter(|&&v| v > 0.0).count(), 1);
    assert!((hours.iter().sum::<f64>() - today.cost.unwrap()).abs() < 1e-9);
    assert!(today.subagent_cost.unwrap() > 0.0);
    assert!(report("lifetime")["chat"].cost > today.cost);
    let prompt = today.latest.as_ref().unwrap();
    assert_eq!((prompt.input, prompt.cached), (100000, 93000));
    assert!((prompt.rewrite_extra.unwrap() - 93000.0 * (0.000008 - 0.0000002)).abs() < 1e-8);
    assert!(!prompt.idle(now));
    assert!(prompt.idle(now + 1800.0));
    assert_eq!(prompt.low_hit(), None);

    let tomorrow = now + 86_400.0;
    let next_day =
        local_usage::session_report("claude", &paths, "today", Some(tomorrow), &prices, None);
    assert!(!next_day.contains_key("chat"));
    let lifetime = report("lifetime");
    let retained = cost_bubble_core::Usage::latest_prompt(next_day.get("chat"), lifetime.get("chat"));
    assert_eq!(retained, Some(prompt));
    assert!(retained.unwrap().idle(tomorrow));
}

fn varint(mut n: u64) -> Vec<u8> {
    let mut result = Vec::new();
    while n >= 128 {
        result.push((n as u8) | 128);
        n >>= 7;
    }
    result.push(n as u8);
    result
}
fn field(n: u64, bytes: &[u8]) -> Vec<u8> {
    [
        varint(n * 8 + 2),
        varint(bytes.len() as u64),
        bytes.to_vec(),
    ]
    .concat()
}

#[test]
fn agy_neon_cli_sqlite_to_pocket() {
    let temp = TempDir::new().unwrap();
    let paths = AppPaths::for_test_home(temp.path());
    let dir = temp.path().join(".gemini/antigravity-cli/conversations");
    fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("example.db")).unwrap();
    db.execute_batch("CREATE TABLE gen_metadata(idx INTEGER, data BLOB)")
        .unwrap();
    let usage = [vec![16], varint(92000), vec![24, 70, 40], varint(8000)].concat();
    let window = field(10, &[vec![32], varint(1_000_000)].concat());
    let start = [field(4, b"2026-12-11T12:00:00Z"), window].concat();
    let chat = [
        field(4, &usage),
        field(9, &start),
        field(19, b"gemini-4-neon"),
    ]
    .concat();
    db.execute("INSERT INTO gen_metadata VALUES (1,?)", [field(1, &chat)])
        .unwrap();
    drop(db);
    let prices = pricing::load_bundled_snapshot();
    assert_eq!(
        pricing::lookup(Some("gemini-3.8-flash-tiered"), &prices)
            .unwrap()
            .input,
        pricing::lookup(Some("gemini-3.8-flash"), &prices)
            .unwrap()
            .input
    );
    let report =
        local_usage::session_report("antigravity", &paths, "lifetime", None, &prices, None);
    let usage = &report["example"];
    assert!(usage.cost.unwrap() > 0.0);
    let last = usage.latest.as_ref().unwrap();
    assert_eq!(last.low_hit(), Some(8));
    assert_eq!(last.window, Some(1_000_000));
    assert!(last.rewrite_extra.unwrap() > 0.0);
    assert!(!last.idle(last.ts.unwrap() + 3600.0));
    let detail = local_usage::antigravity_detail("example", &paths, None).unwrap();
    assert_eq!(detail.context, Some(100000));
}

#[test]
fn codex_cold_cost_reprices_the_prefix_as_fresh_input() {
    let temp = TempDir::new().unwrap();
    let paths = AppPaths::for_test_home(temp.path());
    let dir = paths.codex_home.join("sessions/2026/12/11");
    fs::create_dir_all(&dir).unwrap();
    let sid = "00000000-0000-4000-8000-000000000001";
    let path = dir.join(format!("rollout-2026-12-11-{sid}.jsonl"));
    let meta = json!({"type":"session_meta","payload":{"id":sid}});
    let call = json!({"type":"token_usage_record","timestamp":"2026-12-11T12:00:00Z",
        "payload":{"model":"gpt-6.3-astra","response_id":"r1","usage":{"input_tokens":110000,"cached_input_tokens":100000,"output_tokens":100}}});
    fs::write(path, format!("{meta}\n{call}\n")).unwrap();
    let prices = pricing::load_bundled_snapshot();
    let report = local_usage::session_report("codex", &paths, "lifetime", None, &prices, None);
    let latest = report[sid].latest.as_ref().unwrap();
    assert!((latest.rewrite_extra.unwrap() - 0.76).abs() < 1e-8);
    assert_eq!(latest.input, 110000);
}

#[test]
fn resumed_metadata_does_not_reclassify_previous_calls() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("resume.jsonl");
    let meta = |scope| {
        json!({"type":"session_meta","payload":{"account_scoped":scope,
        "source":{"subagent":{"other":"guardian"}},"creator_account_id":"fixture","model_provider":"openai"}})
    };
    let call = |id| {
        json!({"type":"token_usage_record","timestamp":"2026-12-11T12:00:00Z",
        "payload":{"model":"codex-auto-review","response_id":id,"usage":{"input_tokens":100,"output_tokens":50}}})
    };
    fs::write(
        &path,
        format!(
            "{}\n{}\n{}\n{}\n",
            meta(false),
            call("r1"),
            meta(true),
            call("r2")
        ),
    )
    .unwrap();
    let calls = local_usage::scan_codex_file(&path, None, None).unwrap().1;
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].rid.as_deref(), Some("r1"));
}
