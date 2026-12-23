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
fn claude_recent_and_latest_ignore_older_turns_and_helper_recency() {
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
    let today = &report("24h")["chat"];
    assert_eq!(today.calls, Some(2));
    let mut engine = cost_bubble_core::SessionEngine::new(paths.clone(), false);
    let mut hours = [0.0; 24];
    let menu = engine.recent_with_hours("claude", now, &mut hours);
    assert_eq!(menu["chat"].cost, today.cost);
    assert_eq!(hours.iter().filter(|&&v| v > 0.0).count(), 1);
    assert!((hours.iter().sum::<f64>() - today.cost.unwrap()).abs() < 1e-9);
    assert!(today.subagent_cost.unwrap() > 0.0);
    assert!(report("lifetime")["chat"].cost > today.cost);
    let prompt = today.latest.as_ref().unwrap();
    assert_eq!((prompt.input, prompt.cached), (100000, 93000));
    assert!((prompt.rewrite_extra.unwrap() - 93000.0 * (0.000008 - 0.0000002)).abs() < 1e-8);
    assert!(!prompt.idle(now));
    // The fixture writes a one-hour cache.
    assert!(!prompt.idle(prompt.ts.unwrap() + 3599.0));
    assert!(prompt.idle(prompt.ts.unwrap() + 3600.0));
    assert_eq!(prompt.low_hit(), None);

    let tomorrow = now + 86_400.0;
    let next_day =
        local_usage::session_report("claude", &paths, "24h", Some(tomorrow), &prices, None);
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
    assert_eq!(
        pricing::lookup(Some("gemini-4-helium"), &prices)
            .unwrap()
            .input,
        pricing::lookup(Some("gemini-helium"), &prices)
            .unwrap()
            .input
    );
    // Antigravity names Claude with its reasoning level.
    assert_eq!(
        pricing::lookup(Some("claude-opus-5-5-high"), &prices),
        pricing::lookup(Some("claude-opus-5-5"), &prices)
    );
    assert!(pricing::lookup(Some("claude-opus-5-5"), &prices).is_some());
    let report =
        local_usage::session_report("antigravity", &paths, "lifetime", None, &prices, None);
    let usage = &report["example"];
    assert!(usage.cost.unwrap() > 0.0);
    let last = usage.latest.as_ref().unwrap();
    assert!(last.first);
    assert_eq!(last.low_hit(), None);
    assert_eq!(last.window, Some(1_000_000));
    assert!(last.rewrite_extra.unwrap() > 0.0);
    assert!(last.idle(last.ts.unwrap() + 3600.0));
    let detail = local_usage::antigravity_detail("example", &paths, None).unwrap();
    assert_eq!(detail.context, Some(100000));
    // A copy in the desktop app's folder counts once instead of hiding both.
    let copy = paths.antigravity_root_dir().join("conversations");
    fs::create_dir_all(&copy).unwrap();
    fs::copy(dir.join("example.db"), copy.join("example.db")).unwrap();
    let both = local_usage::session_report("antigravity", &paths, "lifetime", None, &prices, None);
    assert_eq!(both["example"].cost, usage.cost);
    assert_eq!(both["example"].calls, Some(1));
}

#[test]
fn startup_removes_only_old_interrupted_cache_writes() {
    let temp = TempDir::new().unwrap();
    let paths = AppPaths::for_test_home(temp.path());
    fs::create_dir_all(&paths.cache_dir).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    for (name, aged) in [(".tmpAbC123", true), (".tmpNew456", false), (".tmp-other-file", true), ("usage-v4.json", true)] {
        let file = fs::File::create(paths.cache_dir.join(name)).unwrap();
        if aged { file.set_modified(old).unwrap(); }
    }
    let _ = cost_bubble_core::SessionEngine::new(paths.clone(), false);
    let left = |name| paths.cache_dir.join(name).exists();
    assert!(!left(".tmpAbC123"));
    assert!(left(".tmpNew456") && left(".tmp-other-file") && left("usage-v4.json"));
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

#[test]
fn duplicated_project_and_helpers_reconcile_across_the_24_hour_window() {
    let temp = TempDir::new().unwrap();
    let paths = AppPaths::for_test_home(temp.path());
    let prices = pricing::load_bundled_snapshot();
    let today = chrono::Local::now().date_naive().and_hms_opt(12, 0, 0).unwrap()
        .and_local_timezone(chrono::Local).unwrap();
    // Yesterday evening is still recent. The same time yesterday has aged out.
    let evening = today - chrono::Duration::hours(13);
    let yesterday = today - chrono::Duration::hours(25);
    let request = |id, ts: chrono::DateTime<chrono::Local>, tokens| {
        json!({"type":"assistant","requestId":id,"sessionId":"chat","timestamp":ts.to_rfc3339(),
             "message":{"model":"claude-opus-4-6","usage":{"input_tokens":tokens,"output_tokens":0}}})
    };
    let main = request("main", today, 10000);
    let one = request("one", yesterday, 100000);
    let two = request("two", evening, 20000);
    let three = request("three", today, 20000);
    let now = Some(today.timestamp() as f64);
    let report = |period| local_usage::session_report("claude", &paths, period, now, &prices, None);
    for project in ["a", "b"] {
        let dir = paths.claude_projects_dir().join(project);
        fs::create_dir_all(dir.join("chat/subagents")).unwrap();
        fs::write(dir.join("chat.jsonl"), format!("{main}\n")).unwrap();
        fs::write(dir.join("chat/subagents/agent-one.jsonl"), format!("{one}\n{two}\n{three}\n")).unwrap();
        for (scope, calls, agent, total) in [("24h", 2, 0.20, 0.25), ("lifetime", 3, 0.70, 0.75)] {
            let usage = &report(scope)["chat"];
            assert_eq!(usage.agents.len(), 1);
            assert_eq!(usage.agents[0].calls, Some(calls));
            assert!((usage.agents[0].cost.unwrap() - agent).abs() < 1e-9);
            assert!((usage.cost.unwrap() - total).abs() < 1e-9);
            let model = &usage.models["claude-opus-4-6"];
            assert!((model.uncached + model.cached + model.output - total).abs() < 1e-9);
        }
        assert_eq!(local_usage::daily_summary(&paths, now, &prices, None).total.cost, Some(0.25));
        assert_eq!(cost_bubble_core::session_cost::claude_detail(&paths, "chat").unwrap().context, Some(10000));
    }
    fs::write(paths.claude_projects_dir().join("b/chat.jsonl"), format!("{two}\n")).unwrap();
    assert_eq!(report("24h")["chat"].cost, None);
    assert_eq!(local_usage::daily_summary(&paths, now, &prices, None).total.cost, None);
}

#[test]
fn first_large_input_is_a_baseline_and_second_can_warn() {
    let temp = TempDir::new().unwrap();
    let paths = AppPaths::for_test_home(temp.path());
    let prices = pricing::load_bundled_snapshot();
    let dir = paths.claude_projects_dir().join("a");
    fs::create_dir_all(&dir).unwrap();
    let mut lines = String::new();
    for n in 1..=2 {
        let call = json!({"type":"assistant","requestId":n.to_string(),"sessionId":"chat",
            "timestamp":"2026-12-11T12:00:00Z",
            "message":{"model":"claude-opus-4-6","usage":{"input_tokens":100000,"output_tokens":0}}});
        lines.push_str(&format!("{call}\n"));
        fs::write(dir.join("chat.jsonl"), &lines).unwrap();
        let report = local_usage::session_report("claude", &paths, "lifetime", None, &prices, None);
        let latest = report["chat"].latest.as_ref().unwrap();
        assert_eq!(latest.first, n == 1);
        assert_eq!(latest.low_hit(), (n == 2).then_some(0));
        let spend = local_usage::claude_spend("chat", &paths, None, &prices, None, &Default::default());
        assert!(spend.drivers.unwrap()[0].label.starts_with("New input"));
    }
}

#[test]
fn model_costs_merge_matching_and_distinct_helper_models_once() {
    use local_usage::{ModelCost, Usage};
    let call = |model: &str, input, read, output| {
        let mut usage = Usage { cost: Some(input + read + output), ..Default::default() };
        usage.models.insert(model.to_string(), ModelCost { uncached: input, cached: read, output });
        usage
    };
    let total = call("main", 1., 2., 3.).including(&[
        call("main", 3., 2., 1.),
        call("helper", 0., 1., 1.),
    ]);
    assert_eq!(total.models["main"], ModelCost { uncached: 4., cached: 4., output: 4. });
    assert_eq!(total.models["helper"].output, 1.);
    assert_eq!(total.cost, Some(14.));
    assert_eq!(total.subagent_cost, Some(8.));
}
