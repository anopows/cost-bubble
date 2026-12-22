use cost_bubble_core::{t3_sessions, AppPaths, SessionEngine};
use rusqlite::Connection;
use std::fs;
use tempfile::TempDir;

#[test]
fn opaque_routes_exact_titles_lineage_and_wal_refresh() {
    let tmp = TempDir::new().unwrap();
    let paths = AppPaths::for_test_home(tmp.path());
    assert!(t3_sessions::index(&paths).threads.is_empty());
    assert!(t3_sessions::environment_id(&paths).is_none());
    assert!(!paths.t3_state_db().exists());
    fs::create_dir_all(paths.t3_userdata()).unwrap();
    let env = paths.t3_userdata().join("environment-id");
    fs::write(&env, " \n").unwrap();
    assert!(t3_sessions::environment_id(&paths).is_none());
    fs::write(&env, "  local-id\n").unwrap();
    assert_eq!(
        t3_sessions::environment_id(&paths).as_deref(),
        Some("local-id")
    );
    let db = Connection::open(paths.t3_state_db()).unwrap();
    db.execute_batch(r#"
        PRAGMA journal_mode=WAL;
        CREATE TABLE projection_projects(project_id TEXT,title TEXT);
        INSERT INTO projection_projects VALUES ('p','Repo'),('q','Other');
        CREATE TABLE orchestration_v2_projection_threads(thread_id TEXT, project_id TEXT,title TEXT,deleted_at TEXT,payload_json TEXT);
        INSERT INTO orchestration_v2_projection_threads VALUES
        ('00000000-0000-4000-8000-000000000001','p','Alpha',NULL,'{}'),
        ('import:codex:old','q','Alpha',NULL,'{}'),
        ('thread:delegated-1','p','Nested',NULL,'{"lineage":{"relationshipToParent":"subagent","parentThreadId":"import:codex:old"}}'),
        ('thread:sub:2','p','Child',NULL,'{"lineage":{"relationshipToParent":"subagent","parentThreadId":"thread:delegated-1"}}'),
        ('fork','p','Fork',NULL,'{"lineage":{"relationshipToParent":"fork","parentThreadId":"thread:delegated-1"}}'),
        ('gone','p','Alpha','2026-12-20','{}'),
        ('bad','p','Child',NULL,'{"deletedAt":"2026-12-20"}');
        CREATE TABLE orchestration_v2_projection_subagents(thread_id TEXT,child_thread_id TEXT,origin TEXT);
        INSERT INTO orchestration_v2_projection_subagents VALUES
        ('00000000-0000-4000-8000-000000000001','thread:delegated-1','app_owned'),
        ('00000000-0000-4000-8000-000000000001','thread:delegated-1','provider_native');
    "#).unwrap();
    let idx = t3_sessions::index(&paths);
    let root = "00000000-0000-4000-8000-000000000001";
    assert_eq!(idx.threads.len(), 5);
    assert_eq!(
        idx.thread(root).unwrap().project_title.as_deref(),
        Some("Repo")
    );
    assert!(idx.thread("gone").is_none());
    assert!(idx.by_title("Alpha").is_none());
    assert!(idx.by_title("Alph").is_none());
    for title in ["Repo / Alpha", "Running: Alpha - Repo", "Alpha - Repo"] {
        assert_eq!(idx.by_title(title).unwrap().id, root);
    }
    assert_eq!(idx.by_title("Child").unwrap().id, "thread:sub:2");
    assert_eq!(
        idx.child_session_ids(root),
        ["thread:delegated-1", "thread:sub:2"]
    );
    assert!(idx.child_session_ids("import:codex:old").is_empty());
    let engine = SessionEngine::new(paths.clone(), false);
    for id in [
        root,
        "import:codex:old",
        "thread:delegated-1",
        "thread:sub:2",
    ] {
        assert_eq!(engine.identity("t3code", id).unwrap().id, id);
    }
    assert!(engine.identity("codex", "thread:delegated-1").is_none());
    assert_eq!(engine.list("t3code", "new", &Default::default()).len(), 3);
    db.execute(
        "UPDATE orchestration_v2_projection_threads SET title='Beta' WHERE thread_id=?1",
        [root],
    )
    .unwrap();
    assert_eq!(engine.identity("t3code", root).unwrap().title, "Beta");
    for id in ["", "..", "a/b", "a\\b", "a\nb", "a b", &"x".repeat(513)] {
        assert!(!t3_sessions::valid_thread_id(id));
    }
}

#[test]
fn active_provider_context_precedes_history_and_null_attempt_turns_survive() {
    let tmp = TempDir::new().unwrap();
    let paths = AppPaths::for_test_home(tmp.path());
    fs::create_dir_all(paths.t3_userdata()).unwrap();
    let db = Connection::open(paths.t3_state_db()).unwrap();
    db.execute_batch(r#"
    CREATE TABLE orchestration_v2_projection_threads(thread_id TEXT,active_provider_thread_id TEXT);
    INSERT INTO orchestration_v2_projection_threads VALUES ('thread:sub:abc','new');
    CREATE TABLE orchestration_v2_projection_provider_threads(provider_thread_id TEXT,thread_id TEXT,driver TEXT,payload_json TEXT);
    INSERT INTO orchestration_v2_projection_provider_threads VALUES
    ('old','thread:sub:abc','codex','{"contextUsage":{"usedTokens":12,"maxTokens":13}}'),
    ('new','thread:sub:abc','claudeAgent','{"contextUsage":{"usedTokens":80,"maxTokens":100}}');
    CREATE TABLE orchestration_v2_projection_provider_turns(provider_thread_id TEXT,run_attempt_id TEXT,ordinal INTEGER,payload_json TEXT);
    INSERT INTO orchestration_v2_projection_provider_turns VALUES
    ('new',NULL,2,'{"model":"claude-opus-4-6","tokenUsage":{"usedTokens":60,"maxTokens":90,"cachedInputTokens":31}}'),
    ('new',NULL,1,'{"tokenUsage":{"usedTokens":22}}'),
    ('old',NULL,3,'{"tokenUsage":{"usedTokens":44}}');
    "#).unwrap();
    let mut engine = SessionEngine::new(paths, false);
    let mut read = || {
        engine
            .details("t3code", &["thread:sub:abc".into()])
            .remove("thread:sub:abc")
            .unwrap()
    };
    let first = read();
    assert_eq!((first.context, first.context_window), (Some(80), Some(100)));
    assert_eq!(first.model.as_deref(), Some("claude-opus-4-6"));
    db.execute("UPDATE orchestration_v2_projection_provider_threads SET payload_json='{}' WHERE provider_thread_id='new'",[]).unwrap();
    let second = read();
    assert_eq!(
        (second.context, second.context_window, second.cached_input),
        (Some(60), Some(90), Some(31))
    );
}

#[test]
fn context_follows_the_request_log_during_a_long_turn() {
    let tmp = TempDir::new().unwrap();
    let paths = AppPaths::for_test_home(tmp.path());
    fs::create_dir_all(paths.t3_userdata()).unwrap();
    let native = "00000000-0000-4000-8000-000000000009";
    let db = Connection::open(paths.t3_state_db()).unwrap();
    db.execute_batch(&format!(r#"
    CREATE TABLE orchestration_v2_projection_threads(thread_id TEXT,active_provider_thread_id TEXT);
    INSERT INTO orchestration_v2_projection_threads VALUES ('chat','p');
    CREATE TABLE orchestration_v2_projection_provider_threads(provider_thread_id TEXT,thread_id TEXT,driver TEXT,payload_json TEXT);
    INSERT INTO orchestration_v2_projection_provider_threads VALUES ('p','chat','claudeAgent',
      '{{"nativeThreadRef":{{"nativeId":"{native}"}},"contextUsage":{{"usedTokens":748000,"maxTokens":1000000}}}}');
    "#)).unwrap();
    let project = paths.claude_projects_dir().join("project");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(format!("{native}.jsonl")), format!(
        r#"{{"type":"assistant","sessionId":"{native}","message":{{"model":"claude-opus-5-6","usage":{{"input_tokens":4000,"cache_read_input_tokens":800000}}}}}}"#
    ) + "\n").unwrap();
    let mut engine = SessionEngine::new(paths, false);
    let detail = engine.details("t3code", &["chat".into()]).remove("chat").unwrap();
    assert_eq!((detail.context, detail.context_window), (Some(804_000), Some(1_000_000)));
}
