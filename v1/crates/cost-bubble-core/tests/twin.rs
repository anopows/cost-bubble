use cost_bubble_core::{local_usage, pricing, AppPaths};
use serde_json::json;
use std::fs;
use tempfile::TempDir;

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
            "cache_creation_input_tokens":1000,"cache_read_input_tokens":read,"output_tokens":100}}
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
    assert!(today.subagent_cost.unwrap() > 0.0);
    assert!(report("lifetime")["chat"].cost > today.cost);
    let prompt = today.latest.as_ref().unwrap();
    assert_eq!((prompt.input, prompt.cached), (100000, 93000));
    assert!(!prompt.idle(now));
    assert!(prompt.idle(now + 1800.0));
    assert_eq!(prompt.low_hit(), None);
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
