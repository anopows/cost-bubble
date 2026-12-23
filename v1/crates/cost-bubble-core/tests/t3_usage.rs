use cost_bubble_core::{local_usage, pricing, t3_sessions, t3_usage, AppPaths, SessionEngine};
use tempfile::TempDir;

#[test]
#[ignore = "read-only smoke against local provider stores, aggregate output only"]
fn local_t3_smoke() {
    let tmp = TempDir::new().unwrap();
    let mut paths = AppPaths::system();
    paths.cache_dir = tmp.path().to_owned();
    let index = t3_sessions::index(&paths);
    let mut engine = SessionEngine::new(paths.clone(), false);
    let now = chrono::Local::now().timestamp() as f64;
    let activity = engine.daily_activity(now);
    let lifetime = engine.report("t3code", "lifetime");
    eprintln!(
        "lifetime_sessions={} lifetime_partial={} lifetime_unresolved={} lifetime_unknown={}",
        lifetime.len(),
        lifetime
            .values()
            .filter(|u| u.partial_cost == Some(true))
            .count(),
        lifetime.values().filter(|u| u.unresolved).count(),
        lifetime.values().filter(|u| u.cost.is_none()).count(),
    );
    let app_sum: f64 = activity
        .sessions
        .values()
        .flat_map(|s| s.values().filter_map(|u| u.cost))
        .sum();
    let hours: f64 = activity.hours.iter().sum();
    let total = activity.summary.total.cost.unwrap();
    assert!((total - app_sum).abs() < 1e-7 && (total - hours).abs() < 1e-7);
    // Verify uniqueness separately from the arithmetic on the snapshot.
    // Antigravity request IDs are local to the conversation. The mirrored
    // conversation fixture below exercises that independent scope.
    let mut ids = std::collections::HashSet::new();
    for app in t3_usage::APPS {
        for call in local_usage::provider_calls(app, &paths, None, &Default::default())
            .into_values()
            .flatten()
        {
            let key = match call.billing_provider.as_str() {
                "codex" => call.rid,
                "claude" => call.id,
                _ => None,
            };
            if let Some(key) = key {
                assert!(
                    ids.insert((call.billing_provider, key)),
                    "duplicate native request"
                );
            }
        }
    }
    let detail = engine.details("t3code", &index.threads.keys().cloned().collect::<Vec<_>>());
    let today = &activity.sessions["t3code"];
    let mut astra = std::collections::HashSet::new();
    for id in index.helpers.keys() {
        if today
            .get(id)
            .is_some_and(|u| u.models.keys().any(|m| m.contains("gemini")))
        {
            for child in index.child_session_ids(id) {
                if today
                    .get(&child)
                    .is_some_and(|u| u.models.contains_key("gpt-6.3-astra"))
                {
                    astra.insert(child);
                }
            }
        }
    }
    let cached: i64 = today.values().filter_map(|u| u.cache_read_tokens).sum();
    let input: i64 = today.values().map(|u| u.total_prompt_tokens()).sum();
    eprintln!(
        "threads={} contexts={} t3_today={} orphan_sessions={} calls={} cache={:.2}% cross_provider_astra={} partial={} unknown={} hours={:.6} unique_codex_claude_ids={} {:?}",
        index.threads.len(),
        detail.values().filter(|d|d.context.is_some() && d.context_window.is_some()).count(),
        today.len(),
        today.keys().filter(|k|!index.threads.contains_key(*k)).count(),
        today.values().filter_map(|u|u.calls).sum::<i64>(),
        100.*cached as f64/input as f64,
        astra.len(),
        today.values().filter(|u|u.partial_cost==Some(true)).count(),
        today.values().filter(|u|u.cost.is_none()).count(),
        hours,
        ids.len(),
        activity.summary
    );
    assert!(!today.is_empty() && !detail.is_empty());
}

use chrono::{Local, TimeZone};
use rusqlite::Connection;
use serde_json::json;
use std::fs;
use std::path::Path;

fn setup() -> (TempDir, AppPaths, Connection) {
    let temp = TempDir::new().unwrap();
    let paths = AppPaths::for_test_home(temp.path());
    fs::create_dir_all(paths.t3_userdata()).unwrap();
    let db = Connection::open(paths.t3_state_db()).unwrap();
    db.execute_batch(r#"
        CREATE TABLE orchestration_v2_projection_threads(thread_id TEXT, title TEXT, active_provider_thread_id TEXT,payload_json TEXT);
        INSERT INTO orchestration_v2_projection_threads VALUES
        ('parent','Gemini','a','{}'), ('thread:delegated-child','Astra','c','{}'),
        ('import:codex:old','Imported','i','{}'),('switched','Two drivers','cc','{}');
        CREATE TABLE orchestration_v2_projection_provider_threads(provider_thread_id TEXT,thread_id TEXT,driver TEXT,provider_session_id TEXT,payload_json TEXT);
        INSERT INTO orchestration_v2_projection_provider_threads VALUES
        ('a','parent','antigravity',NULL,'{"nativeThreadRef":{"nativeId":"00000000-0000-4000-8000-000000000003"}}'),
        ('c','thread:delegated-child','codex','shared','{"nativeThreadRef":{"nativeId":""}}'),
        ('i','import:codex:old','codex',NULL,'{"nativeThreadRef":{"nativeId":"old"}}'),
        ('s','switched','codex','shared','{}'),
        ('cc','switched','claudeAgent',NULL,'{"nativeThreadRef":{"nativeId":"00000000-0000-4000-8000-000000000002"}}');
        CREATE TABLE orchestration_v2_projection_run_attempts(attempt_id TEXT,provider_thread_id TEXT,payload_json TEXT);
        INSERT INTO orchestration_v2_projection_run_attempts VALUES ('run','c','{"nativeThreadId":"child"}');
        CREATE TABLE orchestration_v2_projection_provider_turns(provider_thread_id TEXT,run_attempt_id TEXT,payload_json TEXT);
        INSERT INTO orchestration_v2_projection_provider_turns VALUES
        ('c','run','{"nativeTurnRef":{"nativeId":"child-turn"},"model":"gpt-6.3-astra"}'),
        ('i',NULL,'{"nativeTurnRef":{"nativeId":"new-turn"}}');
        CREATE TABLE orchestration_v2_projection_subagents(thread_id TEXT,child_thread_id TEXT,origin TEXT);
        INSERT INTO orchestration_v2_projection_subagents VALUES ('parent','thread:delegated-child','app_owned');
        CREATE TABLE provider_session_runtime(thread_id TEXT,provider_name TEXT,resume_cursor_json TEXT);
        INSERT INTO provider_session_runtime VALUES ('switched','codex','{"threadId":"switch"}');
    "#).unwrap();
    (temp, paths, db)
}

const STAMP: &str = "2026-12-11T12:00:00Z";
const ASTRA: &str = "gpt-6.3-astra";
const CLAUDE: &str = "claude-opus-4-6";
const NEON: &str = "gemini-4-neon";
fn now() -> f64 {
    local_usage::parse_timestamp_str(STAMP).unwrap() + 60.
}
fn codex(id: &str, turn: &str, model: &str) -> String {
    format!(
        "{}\n",
        json!({"type":"token_usage_record","timestamp":STAMP,
        "payload":{"turn_id":turn,"model":model,"response_id":id,"usage":{"input_tokens":10000,"cached_input_tokens":2000,"output_tokens":100}}})
    )
}
fn claude(id: &str) -> String {
    format!(
        "{}\n",
        json!({"type":"assistant","timestamp":STAMP,"requestId":id,
        "message":{"model":CLAUDE,"usage":{"input_tokens":8000,"cache_read_input_tokens":2000,"output_tokens":100}}})
    )
}
fn bytes(n: u64, b: &[u8]) -> Vec<u8> {
    let tag = 8 * n + 2;
    let mut v = if tag < 128 {
        vec![tag as u8]
    } else {
        vec![tag as u8 | 128, 1]
    };
    assert!(b.len() < 128);
    v.push(b.len() as u8);
    v.extend(b);
    v
}
fn agy(dir: &Path, id: &str) {
    fs::create_dir_all(dir).unwrap();
    let db = Connection::open(dir.join(format!("{id}.db"))).unwrap();
    db.execute_batch("CREATE TABLE gen_metadata(idx INTEGER,data BLOB)")
        .unwrap();
    let usage = [
        vec![8, 1, 16, 192, 62, 24, 100, 40, 208, 15],
        bytes(11, b"request"),
    ]
    .concat();
    let chat = [
        bytes(4, &usage),
        bytes(9, &bytes(4, STAMP.as_bytes())),
        bytes(19, NEON.as_bytes()),
        bytes(21, b"Display only"),
    ]
    .concat();
    db.execute("INSERT INTO gen_metadata VALUES (1,?)", [bytes(1, &chat)])
        .unwrap();
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}

#[test]
fn exclusive_native_ownership_multi_driver_switch_and_cross_provider_folding() {
    let (_tmp, paths, _db) = setup();

    fs::create_dir_all(&paths.codex_home).unwrap();
    let state = Connection::open(paths.codex_home.join("state_5.sqlite")).unwrap();
    state
        .execute_batch("CREATE TABLE threads(id TEXT, rollout_path TEXT)")
        .unwrap();
    for (id, data) in [
        ("child", codex("child", "child-turn", ASTRA)),
        (
            "old",
            codex("prior", "before", ASTRA) + &codex("new", "new-turn", ASTRA),
        ),
        ("switch", codex("other", "other-turn", ASTRA)),
    ] {
        let path = paths.codex_home.join(format!("{id}.jsonl"));
        state
            .execute(
                "INSERT INTO threads VALUES (?1,?2)",
                [id, path.to_str().unwrap()],
            )
            .unwrap();
        fs::write(
            path.with_extension("jsonl.zst"),
            zstd::encode_all(data.as_bytes(), 1).unwrap(),
        )
        .unwrap();
    }
    let dir = paths.t3_codex_samples().join("ff");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("old.jsonl"),
        codex("new", "new-turn", ASTRA) + &codex("suggestion", "suggest", ASTRA),
    )
    .unwrap();
    let claude_dir = paths.claude_projects_dir().join("project");
    let claude_id = "00000000-0000-4000-8000-000000000002";
    let sub = claude_dir.join(claude_id).join("subagents");
    fs::create_dir_all(&sub).unwrap();
    fs::write(claude_dir.join(format!("{claude_id}.jsonl")), claude("t3")).unwrap();
    fs::write(sub.join("agent-helper.jsonl"), claude("helper")).unwrap();
    fs::write(
        claude_dir.join("desktop.jsonl"),
        claude("desktop") + &claude("t3"),
    )
    .unwrap();
    let acp = paths
        .t3_userdata()
        .join("providers/antigravity/abcd/antigravity-acp/conversations");
    let agy_id = "00000000-0000-4000-8000-000000000003";
    agy(&acp, agy_id);
    let standalone = paths.antigravity_root_dir().join("conversations");
    agy(&standalone, "standalone");
    agy(&standalone, agy_id);
    let cat = pricing::load_bundled_snapshot();
    let cost = |model| pricing::cost(Some(model), 8000, 100, 2000, 0, 0, "standard", &cat).unwrap();
    let (astra, claude, neon) = (cost(ASTRA), cost(CLAUDE), cost(NEON));
    let expected = 5. * astra + 3. * claude + 2. * neon;
    let mut engine = SessionEngine::new(paths.clone(), false);
    let daily = engine.daily_activity(now());
    assert!(!daily.summary.total.partial);
    close(daily.summary.total.cost.unwrap(), expected);
    close(daily.summary.codex.unwrap().cost.unwrap(), astra);
    close(daily.summary.claude.unwrap().cost.unwrap(), claude);
    close(daily.summary.antigravity.unwrap().cost.unwrap(), neon);
    close(
        daily.summary.t3code.unwrap().cost.unwrap(),
        4. * astra + 2. * claude + neon,
    );
    close(daily.hours.iter().sum(), expected);
    close(daily.hours[23], expected);
    let mut hours = [0.; 24];
    for app in t3_usage::APPS {
        assert_eq!(
            engine.recent_with_hours(app, now(), &mut hours),
            daily.sessions[app]
        );
    }
    close(hours.iter().sum(), expected);
    let report = &daily.sessions["t3code"];
    assert_eq!(report["import:codex:old"].calls, Some(2));
    assert_eq!(report["switched"].calls, Some(3));
    assert_eq!(report["switched"].agents.len(), 1);
    assert_eq!(report["switched"].models.len(), 2);
    let child = "thread:delegated-child";
    let own = &report["parent"];
    close(own.cost.unwrap(), neon);
    let detail = engine.details("t3code", &["parent".into(), child.into()]);
    assert_eq!(detail[child].context, Some(10000));
    assert_eq!(detail["parent"].context, Some(10000));
    let overview = cost_bubble_core::usage_activity::overview(
        "t3code",
        &paths,
        Some(now()),
        false,
        &cat,
        None,
        &Default::default(),
    );
    let parent = &overview["parent"];
    let agents = parent.helpers.as_ref().unwrap();
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].id, child);
    close(agents[0].cost.unwrap(), astra);
    assert_eq!(
        parent
            .drivers
            .as_ref()
            .unwrap()
            .iter()
            .filter(|d| d.kind == "subagent")
            .count(),
        1
    );
    let folded = own.including_helpers(agents, report);
    assert_eq!(folded.agents.len(), 1);
    assert_eq!(folded.models.len(), 2);
    close(folded.cost.unwrap(), neon + astra);
    let calls = local_usage::provider_calls("t3code", &paths, None, &Default::default());
    assert_eq!(calls[child][0].billing_provider, "codex");
    assert_eq!(calls[child][0].turn_id.as_deref(), Some("child-turn"));
    assert_eq!(calls[child][0].t3_thread_id.as_deref(), Some(child));
}

#[test]
fn missing_execution_and_unpriced_models_are_never_verified_zero() {
    let (_tmp, paths, _db) = setup();
    let cat = pricing::load_bundled_snapshot();
    let read = || t3_usage::daily_activity(&paths, Some(now()), &cat, None);
    let unknown = read();
    assert_eq!(unknown.summary.total.cost, None);
    assert_eq!(unknown.summary.t3code.unwrap().cost, None);
    let dir = paths.t3_codex_samples().join("ff");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("child.jsonl"),
        codex("one", "child-turn", "unpriced-model"),
    )
    .unwrap();
    assert_eq!(read().summary.total.cost, None);
    fs::write(
        dir.join("child.jsonl"),
        codex("one", "child-turn", "unpriced-model") + &codex("two", "child-turn", ASTRA),
    )
    .unwrap();
    let partial = read();
    assert!(partial.summary.total.partial);
    assert!(partial.summary.total.cost.unwrap() > 0.);
    let child = &partial.sessions["t3code"]["thread:delegated-child"];
    assert_eq!(child.partial_cost, Some(true));
    assert_eq!(child.calls, Some(2));
}

#[test]
fn cached_calls_repartition_with_projection_changes_and_rolling_hours() {
    let (_tmp, paths, db) = setup();
    db.execute_batch(
        r#"
        DELETE FROM orchestration_v2_projection_provider_turns;
        DELETE FROM orchestration_v2_projection_run_attempts;
        UPDATE orchestration_v2_projection_threads SET payload_json='{"historyOrigin":"v1_import"}'
            WHERE thread_id='switched';
    "#,
    )
    .unwrap();
    let dir = paths.codex_home.join("sessions/2026/12/11");
    fs::create_dir_all(&dir).unwrap();
    let noon = Local.with_ymd_and_hms(2026, 12, 11, 12, 0, 0).unwrap();
    let morning = noon - chrono::Duration::hours(3);
    let rollout = format!(
        "{}\n{}{}",
        json!({"type":"session_meta","payload":{"id":"switch"}}),
        codex("previous", "t1", ASTRA).replace(STAMP, &morning.to_rfc3339()),
        codex("after", "t2", ASTRA).replace(STAMP, &noon.to_rfc3339())
    );
    fs::write(dir.join("switch.jsonl"), rollout).unwrap();
    let cat = pricing::load_bundled_snapshot();
    let read = || t3_usage::daily_activity(&paths, Some(noon.timestamp() as f64), &cat, None);
    let before = read();
    assert_eq!(before.sessions["codex"]["switch"].calls, Some(2));
    assert!(before.sessions["t3code"].is_empty());
    db.execute_batch(
        r#"INSERT INTO orchestration_v2_projection_provider_turns VALUES
        ('s',NULL,'{"nativeTurnRef":{"nativeId":"t2"}}');"#,
    )
    .unwrap();
    let after = read();
    assert_eq!(after.sessions["codex"]["switch"].calls, Some(1));
    assert_eq!(after.sessions["t3code"]["switched"].calls, Some(1));
    assert_eq!(after.hours, before.hours);
    close(after.hours[21], after.summary.codex.unwrap().cost.unwrap());
    close(after.hours[23], after.summary.t3code.unwrap().cost.unwrap());
    close(after.hours.iter().sum(), before.summary.total.cost.unwrap());
}

#[test]
fn partial_projection_and_unresolved_parent_survive_child_folding() {
    let (_tmp, paths, db) = setup();
    db.execute_batch(
        r#"
        INSERT INTO orchestration_v2_projection_provider_turns VALUES
        ('a',NULL,'{"turnTokenUsage":{"usageStatus":"complete","inputTokens":100}}'),
        ('cc',NULL,'{"turnTokenUsage":{"usageStatus":"partial"}}');
    "#,
    )
    .unwrap();
    let dir = paths.t3_codex_samples().join("ff");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("child.jsonl"), codex("one", "child-turn", ASTRA)).unwrap();
    let mut engine = SessionEngine::new(paths, false);
    let raw = engine.report("t3code", "lifetime");
    let helpers = engine.overview("t3code", true)["parent"]
        .helpers
        .clone()
        .unwrap();
    let parent = &raw["parent"];
    assert_eq!(parent.cost, None);
    assert_eq!(parent.partial_cost, None);
    let doubled = [helpers[0].clone(), helpers[0].clone()];
    let folded = parent.including_helpers(&doubled, &raw);
    assert_eq!(folded.partial_cost, Some(true));
    assert_eq!(folded.calls, Some(1));
    assert_eq!(folded.agents.len(), 1);
    assert_eq!(folded.cost, raw["thread:delegated-child"].cost);
}

const CLAUDE_SESSION: &str = "00000000-0000-4000-8000-000000000002";

fn clear_executions(db: &Connection) {
    db.execute_batch(
        "DELETE FROM orchestration_v2_projection_provider_turns;
        DELETE FROM orchestration_v2_projection_run_attempts;",
    )
    .unwrap();
}

#[test]
fn earlier_native_calls_cannot_cover_a_missing_turn_or_retry() {
    let (_tmp, paths, db) = setup();
    clear_executions(&db);
    db.execute_batch(
        r#"
        ALTER TABLE orchestration_v2_projection_provider_turns ADD started_at TEXT;
        ALTER TABLE orchestration_v2_projection_provider_turns ADD completed_at TEXT;
        INSERT INTO orchestration_v2_projection_provider_turns VALUES
        ('cc',NULL,'{"turnTokenUsage":{}}','2026-12-10T11:59:00Z','2026-12-10T12:00:10Z'),
        ('cc',NULL,'{"turnTokenUsage":{}}','2026-12-11T11:59:00Z','2026-12-11T12:00:10Z');
    "#,
    )
    .unwrap();
    let dir = paths.claude_projects_dir().join("project");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{CLAUDE_SESSION}.jsonl"));
    let yesterday = claude("old").replace("2026-12-11", "2026-12-10");
    fs::write(&path, &yesterday).unwrap();
    let cat = pricing::load_bundled_snapshot();
    let read = || t3_usage::daily_activity(&paths, Some(now()), &cat, None);
    let missing = read();
    assert_eq!(missing.summary.t3code.unwrap().cost, None);
    assert_eq!(missing.summary.total.cost, None);
    fs::write(&path, yesterday + &claude("today")).unwrap();
    let complete = read();
    assert!(complete.summary.total.cost.unwrap() > 0.);
    assert!(!complete.summary.total.partial);
    db.execute_batch(
        r#"
        INSERT INTO orchestration_v2_projection_run_attempts VALUES
        ('retry','cc','{"nativeThreadId":"00000000-0000-4000-8000-000000000002",
          "startedAt":"2026-12-11T11:59:00Z","completedAt":"2026-12-11T12:00:10Z"}');
    "#,
    )
    .unwrap();
    let retry = read();
    assert_eq!(retry.summary.total.cost, complete.summary.total.cost);
    assert!(retry.summary.total.partial);
}

#[test]
fn local_commands_such_as_compact_need_no_billing_record() {
    let (_tmp, paths, db) = setup();
    clear_executions(&db);
    db.execute_batch(
        r#"
        ALTER TABLE orchestration_v2_projection_provider_turns ADD started_at TEXT;
        ALTER TABLE orchestration_v2_projection_provider_turns ADD completed_at TEXT;
        ALTER TABLE orchestration_v2_projection_provider_turns ADD status TEXT;
        INSERT INTO orchestration_v2_projection_run_attempts VALUES
        ('compact','cc','{"nativeThreadId":"00000000-0000-4000-8000-000000000002","status":"completed",
          "startedAt":"2026-12-11T12:00:20Z","completedAt":"2026-12-11T12:00:50Z"}');
        INSERT INTO orchestration_v2_projection_provider_turns VALUES
        ('cc',NULL,'{"turnTokenUsage":{}}','2026-12-11T11:59:00Z','2026-12-11T12:00:10Z','completed'),
        ('cc','compact','{"turnTokenUsage":{"localCommand":true,"usageStatus":"complete",
          "otherUsage":{"inputTokens":18000000,"outputTokens":24000}}}',
          '2026-12-11T12:00:20Z','2026-12-11T12:00:50Z','completed');
    "#,
    )
    .unwrap();
    let dir = paths.claude_projects_dir().join("project");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(format!("{CLAUDE_SESSION}.jsonl")), claude("today")).unwrap();
    let cat = pricing::load_bundled_snapshot();
    let day = t3_usage::daily_activity(&paths, Some(now()), &cat, None);
    let u = &day.sessions["t3code"]["switched"];
    assert!(u.cost.unwrap() > 0. && !u.unresolved && u.partial_cost != Some(true));
    assert!(!day.summary.total.partial);
}

#[test]
fn idless_legacy_and_modern_codex_samples_match_rollout_occurrences_only() {
    let (_tmp, paths, db) = setup();
    clear_executions(&db);
    let dir = paths.codex_home.join("sessions/2026/12/11");
    let samples = paths.t3_codex_samples().join("ff");
    fs::create_dir_all(&dir).unwrap();
    fs::create_dir_all(&samples).unwrap();
    let header = format!(
        "{}\n{}\n",
        json!({"type":"session_meta","payload":{"id":"old"}}),
        json!({"type":"turn_context","payload":{"turn_id":"legacy","model":ASTRA}})
    );
    let legacy = format!(
        "{}\n",
        json!({"type":"event_msg","timestamp":STAMP,
        "payload":{"type":"token_count","info":{"last_token_usage":{
        "input_tokens":10000,"cached_input_tokens":2000,"output_tokens":100}}}})
    );
    let modern = codex("", "modern", ASTRA);
    // One extra native occurrence stays in imported history. One additional
    // sample occurrence stays in T3. Each matched pair belongs to T3 only.
    fs::write(
        dir.join("old.jsonl"),
        format!("{header}{legacy}{legacy}{modern}"),
    )
    .unwrap();
    fs::write(
        samples.join("old.jsonl"),
        format!("{header}{legacy}{modern}{modern}"),
    )
    .unwrap();
    let cat = pricing::load_bundled_snapshot();
    let one = pricing::cost(Some(ASTRA), 8000, 100, 2000, 0, 0, "standard", &cat).unwrap();
    let day = t3_usage::daily_activity(&paths, Some(now()), &cat, None);
    assert_eq!(day.sessions["codex"]["old"].calls, Some(1));
    assert_eq!(day.sessions["t3code"]["import:codex:old"].calls, Some(3));
    close(day.summary.total.cost.unwrap(), 4. * one);
    close(day.hours.iter().sum(), 4. * one);
    let calls = local_usage::provider_calls("t3code", &paths, None, &Default::default());
    assert_eq!(
        calls["import:codex:old"]
            .iter()
            .filter(|c| c.turn_id.as_deref() == Some("modern"))
            .count(),
        2
    );
}

#[test]
fn claude_details_use_exclusive_deduplicated_main_and_helper_requests() {
    let (_tmp, paths, db) = setup();
    clear_executions(&db);
    let desktop = "00000000-0000-4000-8000-000000000099";
    let dir = paths.claude_projects_dir().join("project");
    let subs = dir.join(desktop).join("subagents");
    fs::create_dir_all(&subs).unwrap();
    fs::write(dir.join(format!("{CLAUDE_SESSION}.jsonl")), claude("t3")).unwrap();
    fs::write(
        dir.join(format!("{desktop}.jsonl")),
        claude("t3") + &claude("keep"),
    )
    .unwrap();
    fs::write(
        subs.join("agent-one.jsonl"),
        claude("keep") + &claude("t3") + &claude("sub"),
    )
    .unwrap();
    fs::write(dir.join("other.jsonl"), claude("keep")).unwrap();
    let cat = pricing::load_bundled_snapshot();
    let day = t3_usage::daily_activity(&paths, Some(now()), &cat, None);
    let one = pricing::cost(Some(CLAUDE), 8000, 100, 2000, 0, 0, "standard", &cat).unwrap();
    close(day.summary.claude.unwrap().cost.unwrap(), 2. * one);
    let spend = |id| local_usage::claude_spend(id, &paths, Some(now()), &cat, None, &Default::default());
    let detail = cost_bubble_core::session_cost::session_spend(
        &paths,
        "claude",
        desktop,
        Some(now()),
        &cat,
        None,
        &Default::default(),
    );
    close(detail.last.unwrap(), one);
    close(detail.agent_cost.unwrap(), one);
    assert_eq!(detail.recent.as_ref().unwrap().len(), 2);
    close(detail.recent.unwrap().iter().map(|r| r[1]).sum(), 2. * one);
    assert_eq!(detail.drivers.as_ref().unwrap().len(), 2);
    close(
        detail.drivers.unwrap().iter().map(|d| d.cost).sum(),
        2. * one,
    );
    for id in [CLAUDE_SESSION, "other"] {
        let excluded = spend(id);
        assert!(excluded.drivers.is_none());
        assert!(excluded.recent.unwrap_or_default().is_empty());
        assert!(excluded.buckets.is_none());
    }
}

#[test]
fn t3_claude_helpers_remain_agent_work_in_drivers_and_buckets() {
    let (_tmp, paths, db) = setup();
    clear_executions(&db);
    let dir = paths.claude_projects_dir().join("project");
    let sub = dir.join(CLAUDE_SESSION).join("subagents");
    fs::create_dir_all(&sub).unwrap();
    fs::write(dir.join(format!("{CLAUDE_SESSION}.jsonl")), claude("main")).unwrap();
    fs::write(
        sub.join("agent-one.jsonl"),
        claude("first") + &claude("second"),
    )
    .unwrap();
    fs::write(
        sub.join("agent-one.meta.json"),
        r#"{"agentType":"explore"}"#,
    )
    .unwrap();
    let cat = pricing::load_bundled_snapshot();
    let day = t3_usage::daily_activity(&paths, Some(now()), &cat, None);
    let one = pricing::cost(Some(CLAUDE), 8000, 100, 2000, 0, 0, "standard", &cat).unwrap();
    let ov = cost_bubble_core::usage_activity::overview(
        "t3code",
        &paths,
        Some(now()),
        false,
        &cat,
        None,
        &Default::default(),
    );
    let detail = &ov["switched"];
    let agents = detail.helpers.as_ref().unwrap();
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].role.as_deref(), Some("explore"));
    assert_eq!(agents[0].calls, Some(2));
    close(agents[0].cost.unwrap(), 2. * one);
    assert!(!ov.contains_key(&agents[0].id));
    let drivers = detail.drivers.as_ref().unwrap();
    assert_eq!(drivers.len(), 2);
    close(
        drivers.iter().find(|d| d.kind == "subagent").unwrap().cost,
        2. * one,
    );
    assert_eq!(detail.turns.as_ref().unwrap().len(), 1);
    assert_eq!(detail.recent.as_ref().unwrap().len(), 3);
    let buckets = detail.buckets.as_ref().unwrap();
    close(buckets.iter().map(|b| b[4]).sum(), 2. * one);
    close(buckets.iter().map(|b| b[1] + b[2] + b[3]).sum(), one);
    let raw = &day.sessions["t3code"];
    let folded = raw["switched"].including_helpers(agents, raw);
    assert_eq!(folded.calls, Some(3));
    close(folded.cost.unwrap(), 3. * one);
    close(day.hours.iter().sum(), 3. * one);
}

#[test]
fn active_turns_keep_flushed_calls_without_requiring_execution_evidence() {
    let (_tmp, paths, db) = setup();
    clear_executions(&db);
    db.execute_batch(r#"
        ALTER TABLE orchestration_v2_projection_provider_turns ADD status TEXT;
        ALTER TABLE orchestration_v2_projection_run_attempts ADD status TEXT;
        INSERT INTO orchestration_v2_projection_run_attempts VALUES
        ('live','c','{"nativeThreadId":"child","startedAt":"2026-12-11T11:59:00Z"}','running'),
        ('pending','c','{"nativeThreadId":"child"}','pending'),
        ('queued','c','{"nativeThreadId":"child"}','queued');
        INSERT INTO orchestration_v2_projection_provider_turns VALUES
        ('c','live','{"nativeTurnRef":{"nativeId":"live-turn"},"startedAt":"2026-12-11T11:59:00Z","tokenUsage":{"usedTokens":12}}','running');
    "#).unwrap();
    let cat = pricing::load_bundled_snapshot();
    let read = || t3_usage::daily_activity(&paths, Some(now()), &cat, None);
    let id = "thread:delegated-child";
    let starting = read();
    assert!(!starting.sessions["t3code"].contains_key(id));
    assert!(!starting.summary.total.partial);

    let dir = paths.t3_codex_samples().join("ff");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("child.jsonl"), codex("one", "live-turn", ASTRA)).unwrap();
    let live = read();
    let u = &live.sessions["t3code"][id];
    assert_eq!(u.calls, Some(1));
    assert!(u.cost.unwrap() > 0. && !u.unresolved && u.partial_cost != Some(true));
    assert!(!live.summary.t3code.unwrap().partial && !live.summary.total.partial);
}

#[test]
fn interrupted_partial_turn_uses_native_evidence_but_missing_completion_is_partial() {
    let (_tmp, paths, db) = setup();
    clear_executions(&db);
    db.execute_batch(r#"
        ALTER TABLE orchestration_v2_projection_provider_turns ADD status TEXT;
        INSERT INTO orchestration_v2_projection_provider_turns VALUES
        ('c',NULL,'{"nativeTurnRef":{"nativeId":"stopped"},"turnTokenUsage":{"usageStatus":"partial"}}','interrupted');
    "#).unwrap();
    let dir = paths.t3_codex_samples().join("ff");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("child.jsonl"), codex("one", "stopped", ASTRA)).unwrap();
    let cat = pricing::load_bundled_snapshot();
    let read = || t3_usage::daily_activity(&paths, Some(now()), &cat, None);
    let id = "thread:delegated-child";
    let stopped = read();
    let u = &stopped.sessions["t3code"][id];
    assert_eq!(u.calls, Some(1));
    assert!(u.cost.unwrap() > 0. && !u.unresolved && u.partial_cost != Some(true));
    assert!(!stopped.summary.t3code.unwrap().partial && !stopped.summary.total.partial);

    db.execute_batch(r#"
        INSERT INTO orchestration_v2_projection_provider_turns VALUES
        ('c',NULL,'{"nativeTurnRef":{"nativeId":"missing"},"turnTokenUsage":{"usageStatus":"unavailable"}}','completed');
    "#).unwrap();
    let missing = read();
    let m = &missing.sessions["t3code"][id];
    assert_eq!(m.cost, u.cost);
    assert!(m.unresolved);
    assert_eq!(m.partial_cost, Some(true));
    assert!(missing.summary.t3code.unwrap().partial && missing.summary.total.partial);
}

#[test]
fn antigravity_running_turn_counts_calls_before_the_window_closes() {
    let (_tmp, paths, db) = setup();
    clear_executions(&db);
    db.execute_batch(r#"
        INSERT INTO orchestration_v2_projection_run_attempts VALUES
        ('run','a','{"status":"running","nativeThreadId":"00000000-0000-4000-8000-000000000004"}');
        INSERT INTO orchestration_v2_projection_provider_turns VALUES
        ('a','run','{"status":"running","nativeTurnRef":{"nativeId":"session:turn:1"},"startedAt":"2026-12-11T11:59:00Z"}');
    "#).unwrap();
    let acp = paths
        .t3_userdata()
        .join("providers/antigravity/abcd/antigravity-acp/conversations");
    agy(&acp, "00000000-0000-4000-8000-000000000004");
    let cat = pricing::load_bundled_snapshot();
    let read = || t3_usage::daily_activity(&paths, Some(now()), &cat, None);
    let live = read();
    let u = &live.sessions["t3code"]["parent"];
    assert_eq!(u.calls, Some(1));
    assert!(!u.unresolved && !live.summary.total.partial);
    db.execute_batch(r#"
        UPDATE orchestration_v2_projection_run_attempts SET payload_json=json_set(payload_json,'$.status','completed');
        UPDATE orchestration_v2_projection_provider_turns SET payload_json=json_set(payload_json,
            '$.status','completed','$.completedAt','2026-12-11T12:00:10Z','$.turnTokenUsage.usageStatus','unavailable');
    "#).unwrap();
    let done = read();
    assert_eq!(done.sessions["t3code"]["parent"], *u);
    assert!(!done.summary.total.partial);
}

#[test]
fn antigravity_acp_step_only_request_is_priced_once_by_native_model_code() {
    let (_tmp, paths, db) = setup();
    clear_executions(&db);
    let acp = paths
        .t3_userdata()
        .join("providers/antigravity/abcd/antigravity-acp/conversations");
    let sid = "00000000-0000-4000-8000-000000000003";
    agy(&acp, sid);
    let native = Connection::open(acp.join(format!("{sid}.db"))).unwrap();
    native
        .execute_batch(
            "CREATE TABLE steps(idx INTEGER PRIMARY KEY, step_type INTEGER, metadata BLOB)",
        )
        .unwrap();
    let add = |model: u8, id: &[u8]| {
        let usage = [vec![8, model, 16, 42, 24, 7, 40, 12], bytes(11, id)].concat();
        let meta = [bytes(1, STAMP.as_bytes()), bytes(9, &usage)].concat();
        native
            .execute(
                "INSERT INTO steps(step_type,metadata) VALUES (23,?)",
                [meta],
            )
            .unwrap();
    };
    add(1, b"request"); // Already in gen_metadata
    add(1, b"compact");
    add(1, b"compact");
    add(1, b"");
    let cat = pricing::load_bundled_snapshot();
    let read = || t3_usage::daily_activity(&paths, Some(now()), &cat, None);
    let day = read();
    let u = &day.sessions["t3code"]["parent"];
    let price = |i, o, c| pricing::cost(Some(NEON), i, o, c, 0, 0, "standard", &cat).unwrap();
    assert_eq!(u.calls, Some(2));
    close(u.cost.unwrap(), price(8000, 100, 2000) + price(42, 7, 12));
    assert!(!day.summary.total.partial);
    add(2, b"unknown-model");
    let unknown = read();
    let other = &unknown.sessions["t3code"]["parent"];
    assert_eq!(other.calls, Some(3));
    assert_eq!(other.cost, u.cost);
    assert_eq!(other.partial_cost, Some(true));
    assert!(unknown.summary.total.partial);
}
