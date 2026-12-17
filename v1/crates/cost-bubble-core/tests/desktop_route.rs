use chrono::Local;
use cost_bubble_core::codex_sessions::selected_id;
use rusqlite::Connection;
use serde_json::json;
use std::fs;

#[test]
fn saved_selection_overrides_stale_sidebar_even_when_leaving_a_chat() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let selected = || selected_id(home, home);
    let old = "10000000-0000-4000-8000-000000000001";
    let new = "10000000-0000-4000-8000-000000000002";
    let logs = home.join(Local::now().format("%Y/%m/%d").to_string());
    fs::create_dir_all(&logs).unwrap();
    fs::write(logs.join("example-t0-current.log"), format!(
        "2026-01-01T00:00:00.000Z IAB_LIFECYCLE received browser sidebar owner sync ownerRoutePath=/local/{old}"
    )).unwrap();
    assert_eq!(selected().as_deref(), Some(old));

    let db = Connection::open(home.join(".codex-global-state.sqlite")).unwrap();
    db.execute("CREATE TABLE settings(scope TEXT,key TEXT,value TEXT)", [])
        .unwrap();
    // New chat removes the saved route. Old sidebar events still exist.
    db.execute(
        "INSERT INTO settings VALUES ('a','thread-workspace-draft-tabs-v1','{}')",
        [],
    )
    .unwrap();
    assert_eq!(selected(), None);
    let save = |route: serde_json::Value| {
        db.execute("DELETE FROM settings WHERE key='desktop-last-route-v1'", [])
            .unwrap();
        db.execute(
            "INSERT INTO settings VALUES ('a','desktop-last-route-v1',?)",
            [route.to_string()],
        )
        .unwrap();
    };
    save(json!({"route":format!("/local/{new}?panel=1")}));
    assert_eq!(selected().as_deref(), Some(new));
    save(json!("/home"));
    assert_eq!(selected(), None);
    save(json!("/local/client-new-thread%3Aexample"));
    assert_eq!(selected(), None);
    db.execute(
        "INSERT INTO settings VALUES ('a','client-thread-bindings-v1',?)",
        [json!({"client-new-thread:example":new}).to_string()],
    )
    .unwrap();
    assert_eq!(selected().as_deref(), Some(new));
    db.execute(
        "INSERT INTO settings VALUES ('b','desktop-last-route-v1',?)",
        [json!(format!("/local/{old}")).to_string()],
    )
    .unwrap();
    assert_eq!(selected(), None);
}
