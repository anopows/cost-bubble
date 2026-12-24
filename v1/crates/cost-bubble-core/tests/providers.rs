//! Shared gateways, quota and free providers across every view of the data.
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use cost_bubble_core::providers::{BillingMode, ProviderOverride, ProviderRegistry};
use cost_bubble_core::session_cost::SessionEngine;
use cost_bubble_core::AppPaths;
use serde_json::{json, Value};
use tempfile::TempDir;

const CODEX: &str = "019d0000-0000-7000-8000-000000000001";
const CLAUDE: &str = "11111111-2222-4333-8444-555555555555";
const CONFIG: &str = r#"
model_provider = "gateway"
[model_providers.gateway]
name = "Acme Gateway"
base_url = "http://127.0.0.1:4000"
[model_providers.local]
name = "Local models"
base_url = "http://127.0.0.1:4000/local"
"#;

fn now() -> f64 {
    chrono::Utc::now().timestamp() as f64
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn lines(rows: &[Value]) -> String {
    rows.iter().map(|r| r.to_string() + "\n").collect()
}

fn home(config: &str) -> (TempDir, AppPaths) {
    let tmp = TempDir::new().unwrap();
    let paths = AppPaths::for_test_home(tmp.path());
    write(&paths.codex_home.join("config.toml"), config);
    (tmp, paths)
}

fn codex_chat(paths: &AppPaths, models: &[&str]) {
    let at = |ago: i64| (chrono::Utc::now() - chrono::Duration::seconds(ago)).to_rfc3339();
    let mut rows = vec![json!({"timestamp": at(300), "type": "session_meta", "payload": {"id": CODEX, "model_provider": "gateway"}})];
    for (i, model) in models.iter().enumerate() {
        rows.push(json!({"timestamp": at(200 - i as i64), "type": "token_usage_record", "payload": {
            "response_id": format!("r{i}"), "model": model,
            "usage": {"input_tokens": 50_000, "cached_input_tokens": 0, "output_tokens": 2_000}}}));
    }
    write(&paths.codex_home.join(format!("sessions/2026/12/23/rollout-2026-12-23T12-00-00-{CODEX}.jsonl")), &lines(&rows));
}

fn claude_chat(paths: &AppPaths) {
    write(&paths.claude_config_dir.join("settings.json"), r#"{"env":{"ANTHROPIC_BASE_URL":"https://gateway.example"}}"#);
    let at = (chrono::Utc::now() - chrono::Duration::seconds(60)).to_rfc3339();
    write(&paths.claude_config_dir.join(format!("projects/p/{CLAUDE}.jsonl")), &lines(&[json!({
        "type": "assistant", "sessionId": CLAUDE, "timestamp": at, "requestId": "q1",
        "message": {"id": "m1", "role": "assistant", "model": "claude-opus-4-6",
            "usage": {"input_tokens": 10_000, "output_tokens": 1_000, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0}}})]));
}

fn bill(mode: BillingMode) -> ProviderOverride {
    ProviderOverride { billing_mode: Some(mode), ..Default::default() }
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}

#[test]
fn every_view_of_a_mixed_chat_shows_the_same_cost() {
    let (_tmp, paths) = home(CONFIG);
    // The seats model has a public price, so any view that forgets the billing mode doubles.
    codex_chat(&paths, &["gpt-5.4", "seats/gpt-5.4", "local/local-model"]);
    let mut engine = SessionEngine::new(paths, false);
    engine.provider_overrides.insert("seats/".into(), bill(BillingMode::Quota));
    engine.provider_overrides.insert("local/".into(), bill(BillingMode::Free));

    let usage = engine.report("codex", "24h").remove(CODEX).unwrap();
    let cost = usage.cost.unwrap();
    assert!(cost > 0.0);
    assert_eq!(usage.calls, Some(3));
    assert_eq!(usage.partial_cost, None);

    let timeline = engine.timeline("codex", CODEX, now());
    assert_eq!(timeline.calls, 3);
    close(timeline.hours.iter().map(|h| h.total()).sum(), cost);
    close(timeline.models.iter().flat_map(|m| &m.hours).sum(), cost);
    assert_eq!(timeline.models.len(), 1);
    assert_eq!(timeline.gateways, ["gateway", "local/", "seats/"]);

    let overview = engine.overview("codex", false).remove(CODEX).unwrap();
    close(overview.recent.unwrap().iter().map(|r| r[1]).sum(), cost);
    assert_eq!(overview.drivers.unwrap().len(), 1);

    let daily = engine.daily_activity(now());
    close(daily.summary.total.cost.unwrap(), cost);
    assert!(!daily.summary.total.partial);
    close(daily.hours.iter().sum(), cost);

    let spend = engine.provider_spend("24h");
    close(spend.iter().filter_map(|s| s.cost).sum(), cost);
    for s in &spend {
        assert_eq!(s.tool_calls["codex"], 1);
        assert_eq!(s.tool_cost.is_empty(), s.provider.billing_mode != BillingMode::EstimatedUsd);
    }
}

#[test]
fn changing_the_billing_mode_changes_every_view() {
    let (_tmp, paths) = home(CONFIG);
    codex_chat(&paths, &["gpt-5.4"]);
    let mut engine = SessionEngine::new(paths, false);
    engine.provider_overrides.insert("gateway".into(), bill(BillingMode::Free));
    assert_eq!(engine.report("codex", "24h")[CODEX].cost, Some(0.0));
    close(engine.timeline("codex", CODEX, now()).hours.iter().map(|h| h.total()).sum(), 0.0);
    assert_eq!(engine.overview("codex", false)[CODEX].drivers, None);
    assert_eq!(engine.daily_activity(now()).summary.total.cost, Some(0.0));
}

#[test]
fn linked_providers_share_one_budget() {
    let (_tmp, paths) = home(CONFIG);
    codex_chat(&paths, &["gpt-5.4"]);
    claude_chat(&paths);
    let mut engine = SessionEngine::new(paths, false);
    engine.budgets.insert("gateway".into(), 100.0);
    let spent = |engine: &mut SessionEngine| {
        let _ = engine.daily_activity(now());
        let plans = engine.limits(now());
        let plan = plans.iter().find(|p| p.provider == "gateway").unwrap();
        assert_eq!(plan.display_name.as_deref(), Some("Acme Gateway"));
        plan.windows[0].budget.unwrap()[0]
    };
    let codex_only = spent(&mut engine);
    assert!(engine.timeline("claude", CLAUDE, now()).gateways.is_empty());

    engine.provider_overrides.insert("claude".into(), ProviderOverride { same_as: Some("gateway".into()), ..Default::default() });
    let both = spent(&mut engine);
    let claude = engine.report("claude", "24h")[CLAUDE].cost.unwrap();
    assert!(claude > 0.0);
    close(both, codex_only + claude);
    assert_eq!(engine.timeline("claude", CLAUDE, now()).gateways, ["gateway"]);
    // The link stays listed so that Settings can undo it.
    assert!(engine.discovered_providers().iter().any(|p| p.id == "claude" && p.same_as.as_deref() == Some("gateway")));
}

#[test]
fn links_to_nothing_themselves_or_another_link_are_ignored() {
    let (_tmp, paths) = home(CONFIG);
    let link = |to: &str| ProviderOverride { same_as: Some(to.into()), ..Default::default() };
    let pays = |overrides: &[(&str, &str)]| {
        let overrides: BTreeMap<_, _> = overrides.iter().map(|(a, b)| (a.to_string(), link(b))).collect();
        ProviderRegistry::discover(&paths, &overrides).resolve_call("codex", Some("local"), "m").id
    };
    assert_eq!(pays(&[("local", "gateway")]), "gateway");
    assert_eq!(pays(&[("local", "gone")]), "local");
    assert_eq!(pays(&[("local", "local")]), "local");
    assert_eq!(pays(&[("local", "gateway"), ("gateway", "local")]), "local");
}

#[test]
fn settings_for_a_removed_claude_endpoint_no_longer_apply() {
    let (_tmp, paths) = home(CONFIG);
    let overrides = BTreeMap::from([("claude".to_string(), ProviderOverride {
        same_as: Some("gateway".into()), billing_mode: Some(BillingMode::Free), ..Default::default()
    })]);
    let registry = ProviderRegistry::discover(&paths, &overrides);
    let claude = registry.resolve_call("claude", None, "claude-opus-4-6");
    assert_eq!((claude.id.as_str(), claude.billing_mode), ("claude", BillingMode::EstimatedUsd));
}

#[test]
fn no_name_changes_how_a_provider_is_billed() {
    let ids = ["copilot", "local-models", "ollama", "free", "gateway"];
    let (_tmp, paths) = home(&ids.map(|id| format!("[model_providers.{id}]\n")).concat());
    let registry = ProviderRegistry::discover(&paths, &BTreeMap::new());
    for id in ids {
        assert_eq!(registry.resolve_call("codex", Some(id), "m").billing_mode, BillingMode::EstimatedUsd);
        // A prefix that looks like another provider still belongs to the gateway.
        assert_eq!(registry.resolve_call("codex", Some("gateway"), &format!("{id}/m")).id, "gateway");
    }
}

#[test]
fn model_prefixes_are_offered_and_do_nothing_until_chosen() {
    let (_tmp, paths) = home(CONFIG);
    codex_chat(&paths, &["gpt-5.4", "Team/gpt-5.4", "team/gpt-5.4"]);
    let mut engine = SessionEngine::new(paths, false);
    let _ = engine.daily_activity(now());
    assert_eq!(engine.model_prefixes, ["team/"]);
    let offered = engine.registry().choices(&engine.model_prefixes);
    assert_eq!(offered.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["gateway", "local", "team/"]);
    let with_parents = engine.registry().choices_with_parents(&engine.model_prefix_parents);
    let team = with_parents.iter().find(|p| p.id == "team/").unwrap();
    assert_eq!(team.parent_provider.as_deref(), Some("gateway"));

    let calls = |engine: &mut SessionEngine| engine.provider_spend("24h").into_iter()
        .map(|s| (s.provider.id, s.calls)).collect::<BTreeMap<_, _>>();
    let all = BTreeMap::from([("gateway".to_string(), 3)]);
    assert_eq!(calls(&mut engine), all);
    // A new name alone does not move the models.
    engine.provider_overrides.insert("team/".into(), ProviderOverride { display_name: Some("Team".into()), ..Default::default() });
    assert_eq!(calls(&mut engine), all);

    engine.provider_overrides.insert("team/".into(), bill(BillingMode::Quota));
    assert_eq!(calls(&mut engine), BTreeMap::from([("gateway".to_string(), 1), ("team/".to_string(), 2)]));
    assert_eq!(engine.registry().choices(&engine.model_prefixes).len(), 3);
    let _ = engine.daily_activity(now());
    let with_parents = engine.registry().choices_with_parents(&engine.model_prefix_parents);
    let team = with_parents.iter().find(|p| p.id == "team/").unwrap();
    assert_eq!(team.parent_provider.as_deref(), Some("gateway"));
    // A link that leads nowhere puts the models back.
    engine.provider_overrides.insert("team/".into(), ProviderOverride { same_as: Some("gone".into()), ..Default::default() });
    assert_eq!(calls(&mut engine), all);
}

#[test]
fn prefixes_are_only_offered_behind_a_custom_provider() {
    let (_tmp, paths) = home("");
    codex_chat(&paths, &["team/gpt-5.4"]);
    let mut engine = SessionEngine::new(paths, false);
    let _ = engine.daily_activity(now());
    assert!(engine.model_prefixes.is_empty());
}

#[test]
fn every_valid_way_to_write_a_provider_is_read() {
    for config in [
        "model_providers = { gw = { name = \"Gateway\", base_url = \"https://gw.example\" } }",
        "model_providers.gw.name = \"Gateway\"\nmodel_providers.gw.base_url = \"https://gw.example\"",
        "[model_providers]\ngw = { name = \"Gateway\", base_url = \"https://gw.example\" }",
        "notes = \"\"\"\n[model_providers.fake]\nname = \"No\"\n\"\"\"\n[model_providers.gw]\nname = \"Gateway\"\nbase_url = \"https://gw.example\"",
    ] {
        let (_tmp, paths) = home(config);
        let found = ProviderRegistry::discover(&paths, &BTreeMap::new()).providers();
        let found: Vec<_> = found.iter().map(|p| (p.id.as_str(), p.display_name.as_str(), p.base_url.as_deref())).collect();
        assert_eq!(found, [("gw", "Gateway", Some("https://gw.example"))], "{config}");
    }
    let (_tmp, paths) = home("model_provider = \"half");
    assert!(ProviderRegistry::discover(&paths, &BTreeMap::new()).providers().is_empty());
}
