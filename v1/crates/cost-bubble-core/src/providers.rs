use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::local_usage::CallRecord;
use crate::paths::AppPaths;
use crate::pricing::PricingCatalog;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum BillingMode {
    #[default]
    EstimatedUsd,
    /// Counted against an allowance, not in dollars.
    Quota,
    Free,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing_mode: Option<BillingMode>,
    /// Another provider that pays for this one, such as a gateway that one app
    /// reaches through a local proxy and another directly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_as: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInfo {
    pub id: String,
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discovered_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    pub source: String,
    pub billing_mode: BillingMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_as: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_provider: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSpend {
    pub provider: ProviderInfo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    pub partial_cost: bool,
    pub calls: usize,
    /// Dollars by app. Empty for providers that are not billed in dollars.
    pub tool_cost: BTreeMap<String, f64>,
    pub tool_calls: BTreeMap<String, usize>,
}

/// Source of providers that are a group of models, such as "team/" for "team/model".
/// They only exist once the user bills them apart from the gateway they run through.
const MODEL_PREFIX: &str = "model_prefix";

#[derive(Debug, Clone, Default)]
pub struct ProviderRegistry {
    providers: BTreeMap<String, ProviderInfo>,
    default_codex_provider: Option<String>,
    default_claude_provider: Option<String>,
}

#[derive(Debug, Default)]
struct CodexConfig {
    default_provider: Option<String>,
    providers: BTreeMap<String, CodexProviderEntry>,
}

#[derive(Debug, Default)]
struct CodexProviderEntry {
    name: Option<String>,
    base_url: Option<String>,
}

impl ProviderRegistry {
    pub fn discover(paths: &AppPaths, overrides: &BTreeMap<String, ProviderOverride>) -> Self {
        let mut registry = Self::default();

        // 1. Discover Codex providers from <codex_home>/config.toml (read-only).
        let codex_cfg = read_codex_config(&paths.codex_home.join("config.toml"));
        registry.default_codex_provider = codex_cfg.default_provider;
        for (id, entry) in codex_cfg.providers {
            let info = ProviderInfo::new(&id, entry.name, "codex_config", entry.base_url);
            registry.providers.insert(id, info);
        }

        // 2. Discover Claude custom endpoint from <claude_config_dir>/settings.json.
        if let Some(url) = read_claude_base_url(&paths.claude_config_dir.join("settings.json")) {
            let id = registry.match_base_url(&url).unwrap_or_else(|| {
                registry.providers.entry("claude".to_string()).or_insert_with(|| {
                    ProviderInfo::new("claude", Some("Claude".to_string()), "claude_settings", Some(url))
                });
                "claude".to_string()
            });
            registry.default_claude_provider = Some(id);
        }

        // 3. Apply user overrides.
        for (id, ov) in overrides {
            if !registry.providers.contains_key(id) {
                let source = if id.ends_with('/') {
                    // Without a choice, these models stay with their gateway.
                    if ov.billing_mode.is_none() && ov.same_as.is_none() { continue; }
                    MODEL_PREFIX
                } else if crate::t3_usage::APPS.contains(&id.as_str()) {
                    // Set for a custom endpoint the app no longer uses. The app is
                    // back on its own service, so the old choice must not apply.
                    continue;
                } else {
                    "override"
                };
                registry.providers.insert(id.clone(), ProviderInfo::new(id, None, source, None));
            }
            let info = registry.providers.get_mut(id).unwrap();
            if let Some(name) = ov.display_name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                info.display_name = name.to_string();
            }
            info.billing_mode = ov.billing_mode.unwrap_or_default();
            info.same_as = ov.same_as.clone();
        }

        // 4. Ignore links that lead nowhere or to another link.
        let linked: Vec<_> = registry.providers.values()
            .filter_map(|p| Some((p.id.clone(), p.same_as.clone()?))).collect();
        for (id, target) in &linked {
            if id != target && !linked.iter().any(|(other, _)| other == target)
                && registry.providers.contains_key(target)
            {
                continue;
            }
            if id.ends_with('/') && overrides.get(id).is_some_and(|o| o.billing_mode.is_none()) {
                registry.providers.remove(id);
            } else if let Some(info) = registry.providers.get_mut(id) {
                info.same_as = None;
            }
        }

        registry
    }

    pub fn providers(&self) -> Vec<ProviderInfo> {
        self.providers.values().cloned().collect()
    }

    /// Everything the user can set: providers, then model prefixes without a choice yet.
    pub fn choices(&self, prefixes: &[String]) -> Vec<ProviderInfo> {
        let mut all = self.providers();
        all.extend(prefixes.iter().filter(|p| self.lookup(p).is_none())
            .map(|p| ProviderInfo::new(p, None, MODEL_PREFIX, None)));
        all
    }

    /// Everything the user can set, with discovered parent gateways attached to model prefixes.
    pub fn choices_with_parents(&self, prefixes: &BTreeMap<String, String>) -> Vec<ProviderInfo> {
        let mut all = self.providers();
        for info in &mut all {
            if info.source == MODEL_PREFIX {
                info.parent_provider = prefixes.get(&info.id).cloned();
            }
        }
        for (prefix, parent) in prefixes {
            if self.lookup(prefix).is_none() {
                let mut info = ProviderInfo::new(prefix, None, MODEL_PREFIX, None);
                info.parent_provider = Some(parent.clone());
                all.push(info);
            }
        }
        all
    }

    /// Model prefixes used through a custom provider, such as "team/" in "team/model".
    pub fn model_prefixes<'a>(&self, calls: impl Iterator<Item = &'a CallRecord>) -> Vec<String> {
        self.model_prefix_parents(calls).into_keys().collect()
    }

    /// Model prefixes mapped to the custom provider (gateway) they were most frequently observed through.
    pub fn model_prefix_parents<'a>(
        &self,
        calls: impl Iterator<Item = &'a CallRecord>,
    ) -> BTreeMap<String, String> {
        let mut counts: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
        for call in calls {
            let Some((prefix, _)) = call.model.split_once('/').filter(|(p, _)| !p.is_empty()) else {
                continue;
            };
            let parent = call
                .provider_id
                .as_deref()
                .and_then(|id| self.providers.get(id))
                .filter(|p| p.source != MODEL_PREFIX)
                .or_else(|| self.route_gateway(&call.billing_provider, call.upstream_provider.as_deref()));
            if let Some(parent) = parent {
                *counts
                    .entry(prefix.to_ascii_lowercase() + "/")
                    .or_default()
                    .entry(parent.id.clone())
                    .or_default() += 1;
            }
        }
        counts
            .into_iter()
            .filter_map(|(prefix, by_parent)| {
                let best = by_parent
                    .into_iter()
                    .max_by(|(a_id, a_n), (b_id, b_n)| a_n.cmp(b_n).then_with(|| b_id.cmp(a_id)))
                    .map(|(id, _)| id)?;
                Some((prefix, best))
            })
            .collect()
    }

    pub fn default_codex_provider(&self) -> Option<&str> {
        self.default_codex_provider.as_deref()
    }

    /// Native Codex rollouts name the upstream "openai". Keep gateway and
    /// model-prefix billing separate, and map only the built-in service to the plan.
    pub(crate) fn plan_id<'a>(&self, app: &'a str, call: &'a CallRecord) -> &'a str {
        let id = call.provider_id.as_deref().unwrap_or(app);
        if call.billing_provider == "codex" && id == "openai" && self.lookup(id).is_none() {
            "codex"
        } else {
            id
        }
    }

    /// The provider that pays for a call.
    pub fn resolve_call(
        &self,
        tool: &str,
        upstream_provider: Option<&str>,
        model: &str,
    ) -> ProviderInfo {
        let info = self.route(tool, upstream_provider, model);
        info.same_as.as_deref().and_then(|id| self.providers.get(id)).cloned().unwrap_or(info)
    }

    fn route(
        &self,
        tool: &str,
        upstream_provider: Option<&str>,
        model: &str,
    ) -> ProviderInfo {
        // 1. Models the user bills apart from their gateway. The longest prefix wins.
        let grouped = self.providers.values()
            .filter(|p| p.source == MODEL_PREFIX)
            .filter(|p| model.get(..p.id.len()).is_some_and(|start| start.eq_ignore_ascii_case(&p.id)))
            .max_by_key(|p| p.id.len());
        if let Some(info) = grouped {
            return info.clone();
        }
        if let Some(info) = self.route_gateway(tool, upstream_provider) {
            return info.clone();
        }
        if let Some(upstream) = upstream_provider.map(str::trim).filter(|s| !s.is_empty()) {
            return inferred_provider(upstream);
        }
        if tool == "codex" {
            if let Some(default_id) = &self.default_codex_provider {
                return inferred_provider(default_id);
            }
        }
        inferred_provider(tool)
    }

    /// Resolves the non-prefix provider in this registry for a call, if any.
    fn route_gateway(&self, tool: &str, upstream_provider: Option<&str>) -> Option<&ProviderInfo> {
        let non_prefix = |id: &str| self.lookup(id).filter(|p| p.source != MODEL_PREFIX);
        if let Some(upstream) = upstream_provider.map(str::trim).filter(|s| !s.is_empty()) {
            return non_prefix(upstream);
        }
        if tool == "codex" {
            if let Some(default_id) = &self.default_codex_provider {
                return non_prefix(default_id);
            }
        }
        if tool == "claude" {
            if let Some(default_id) = &self.default_claude_provider {
                return non_prefix(default_id);
            }
        }
        non_prefix(tool)
    }


    fn lookup(&self, id: &str) -> Option<&ProviderInfo> {
        self.providers.get(id).or_else(|| {
            self.providers
                .values()
                .find(|p| p.id.eq_ignore_ascii_case(id))
        })
    }

    fn match_base_url(&self, target: &str) -> Option<String> {
        let target = normalize_base_url(target);
        self.providers.values()
            .find(|p| p.base_url.as_ref().is_some_and(|url| urls_match(&target, &normalize_base_url(url))))
            .map(|p| p.id.clone())
    }
}

pub fn aggregate_provider_spend<'a, 'b>(
    registry: &ProviderRegistry,
    calls: impl Iterator<Item = (&'a str, &'b CallRecord)>,
    since: Option<f64>,
    catalog: &PricingCatalog,
) -> Vec<ProviderSpend> {
    struct Accum {
        provider: ProviderInfo,
        usd_sum: f64,
        has_priced: bool,
        partial_cost: bool,
        calls: usize,
        tool_cost: BTreeMap<String, f64>,
        tool_calls: BTreeMap<String, usize>,
    }

    let mut buckets: BTreeMap<std::sync::Arc<str>, Accum> = BTreeMap::new();

    for (app, call) in calls {
        if let Some(floor) = since {
            if call.ts.is_none_or(|t| t < floor) {
                continue;
            }
        }
        let resolve = || {
            let tool = if call.billing_provider.is_empty() { app } else { call.billing_provider.as_str() };
            registry.resolve_call(tool, call.upstream_provider.as_deref(), &call.model)
        };
        // Calls from the ledger already know who bills them.
        let id = call.provider_id.clone().unwrap_or_else(|| resolve().id.into());
        let entry = buckets.entry(id).or_insert_with(|| Accum {
            provider: resolve(),
            usd_sum: 0.0,
            has_priced: false,
            partial_cost: false,
            calls: 0,
            tool_cost: BTreeMap::new(),
            tool_calls: BTreeMap::new(),
        });

        entry.calls += 1;
        *entry.tool_calls.entry(app.to_string()).or_default() += 1;
        if entry.provider.billing_mode != BillingMode::EstimatedUsd || call.estimated {
            continue;
        }
        if let Some(c) = call.cost(catalog) {
            entry.usd_sum += c;
            entry.has_priced = true;
            *entry.tool_cost.entry(app.to_string()).or_default() += c;
        } else if !call.model.is_empty()
            && !matches!(call.model.as_str(), "unknown" | "<synthetic>" | "codex-auto-review")
        {
            entry.partial_cost = true;
        }
    }

    let mut out: Vec<ProviderSpend> = buckets
        .into_values()
        .map(|acc| {
            let cost = match acc.provider.billing_mode {
                BillingMode::EstimatedUsd if acc.has_priced => Some(acc.usd_sum),
                _ => None,
            };
            ProviderSpend {
                provider: acc.provider,
                cost,
                partial_cost: acc.partial_cost,
                calls: acc.calls,
                tool_cost: acc.tool_cost,
                tool_calls: acc.tool_calls,
            }
        })
        .collect();

    out.sort_by(|a, b| {
        let ca = a.cost.unwrap_or(-1.0);
        let cb = b.cost.unwrap_or(-1.0);
        cb.partial_cmp(&ca)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.calls.cmp(&a.calls))
            .then_with(|| a.provider.id.cmp(&b.provider.id))
    });

    out
}

impl ProviderInfo {
    fn new(id: &str, name: Option<String>, source: &str, base_url: Option<String>) -> Self {
        Self {
            id: id.to_string(),
            display_name: name.clone().unwrap_or_else(|| id.to_string()),
            discovered_name: name,
            base_url,
            source: source.to_string(),
            billing_mode: BillingMode::default(),
            same_as: None,
            parent_provider: None,
        }
    }
}

fn inferred_provider(id: &str) -> ProviderInfo {
    ProviderInfo::new(id, None, "inferred", None)
}

fn normalize_base_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_ascii_lowercase()
}

fn strip_v1_suffix(norm_url: &str) -> &str {
    norm_url.strip_suffix("/v1").unwrap_or(norm_url)
}

fn urls_match(a: &str, b: &str) -> bool {
    !a.is_empty() && !b.is_empty() && (a == b || strip_v1_suffix(a) == strip_v1_suffix(b))
}

fn read_claude_base_url(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    val.get("env")
        .and_then(|env| env.get("ANTHROPIC_BASE_URL"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn read_codex_config(path: &Path) -> CodexConfig {
    let Ok(content) = fs::read_to_string(path) else {
        return CodexConfig::default();
    };
    parse_codex_config(&content)
}

fn parse_codex_config(content: &str) -> CodexConfig {
    // Codex refuses to start with an invalid file, so there is nothing to salvage.
    let Ok(root) = content.parse::<toml::Table>() else {
        return CodexConfig::default();
    };
    let text = |table: &toml::Table, key: &str| {
        table.get(key).and_then(toml::Value::as_str).map(str::trim)
            .filter(|s| !s.is_empty()).map(str::to_string)
    };
    CodexConfig {
        default_provider: text(&root, "model_provider"),
        providers: root.get("model_providers").and_then(toml::Value::as_table).into_iter().flatten()
            .filter(|(id, _)| !id.is_empty())
            .filter_map(|(id, entry)| {
                let entry = entry.as_table()?;
                Some((id.clone(), CodexProviderEntry { name: text(entry, "name"), base_url: text(entry, "base_url") }))
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pricing;
    use crate::session_cost::SessionEngine;
    use tempfile::TempDir;

    fn write_file(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    #[test]
    fn parses_codex_config_toml_providers_and_ignores_nested_subtables() {
        let tmp = TempDir::new().unwrap();
        let paths = AppPaths::for_test_home(tmp.path());
        write_file(
            &paths.codex_home.join("config.toml"),
            r#"
# Top-level default provider
model_provider = "gateway"

[model_providers.gateway]
name = "Acme Gateway" # inline comment
base_url = "https://gateway.example.internal/v1"

[model_providers.gateway.auth]
name = "Should Not Overwrite"
base_url = "https://wrong.example.internal"

[model_providers.local]
name = "Local models"
base_url = "http://127.0.0.1:8080/v1"
"#,
        );

        let registry = ProviderRegistry::discover(&paths, &BTreeMap::new());
        assert_eq!(registry.default_codex_provider(), Some("gateway"));

        let providers = registry.providers();
        assert_eq!(providers.len(), 2);

        let gateway = providers.iter().find(|p| p.id == "gateway").unwrap();
        assert_eq!(gateway.display_name, "Acme Gateway");
        assert_eq!(gateway.discovered_name.as_deref(), Some("Acme Gateway"));
        assert_eq!(
            gateway.base_url.as_deref(),
            Some("https://gateway.example.internal/v1")
        );
        assert_eq!(gateway.source, "codex_config");
        assert_eq!(gateway.billing_mode, BillingMode::EstimatedUsd);

        let local = providers.iter().find(|p| p.id == "local").unwrap();
        assert_eq!(local.display_name, "Local models");
        assert_eq!(
            local.base_url.as_deref(),
            Some("http://127.0.0.1:8080/v1")
        );
    }

    #[test]
    fn display_name_override_takes_precedence_over_discovered_name() {
        let tmp = TempDir::new().unwrap();
        let paths = AppPaths::for_test_home(tmp.path());
        write_file(
            &paths.codex_home.join("config.toml"),
            r#"
model_provider = "gateway"

[model_providers.gateway]
name = "Acme Gateway"
base_url = "https://gateway.example.internal/v1"
"#,
        );

        let mut overrides = BTreeMap::new();
        overrides.insert(
            "gateway".to_string(),
            ProviderOverride {
                display_name: Some("Work gateway".to_string()),
                ..Default::default()
            },
        );

        let registry = ProviderRegistry::discover(&paths, &overrides);
        let gateway = registry
            .providers()
            .into_iter()
            .find(|p| p.id == "gateway")
            .unwrap();
        assert_eq!(gateway.display_name, "Work gateway");
        assert_eq!(gateway.discovered_name.as_deref(), Some("Acme Gateway"));
    }

    #[test]
    fn model_prefix_routing_separates_seats_quota_from_gateway_usd_spend() {
        let tmp = TempDir::new().unwrap();
        let paths = AppPaths::for_test_home(tmp.path());
        write_file(
            &paths.codex_home.join("config.toml"),
            r#"
model_provider = "gateway"

[model_providers.gateway]
name = "Acme Gateway"
base_url = "https://gateway.example.internal/v1"
"#,
        );

        let overrides = BTreeMap::from([("seats/".to_string(), ProviderOverride {
            billing_mode: Some(BillingMode::Quota), ..Default::default()
        })]);
        let registry = ProviderRegistry::discover(&paths, &overrides);
        let catalog = pricing::load_bundled_snapshot();
        let now = 1_800_000_000.0;

        let calls = vec![
            (
                "codex",
                CallRecord {
                    billing_provider: "codex".into(),
                    upstream_provider: Some("gateway".into()),
                    provider_id: None,
                    billing: BillingMode::default(),
                    t3_thread_id: None,
                    turn_id: None,
                    id: None,
                    rid: None,
                    ts: Some(now - 60.0),
                    model: "seats/claude-opus-5.6".into(),
                    input: 10_000,
                    output: 2_000,
                    cr: 0,
                    cw: 0,
                    cw1h: 0,
                    speed: "standard".into(),
                    turn: None,
                    window: None,
                    estimated: false,
                },
            ),
            (
                "codex",
                CallRecord {
                    billing_provider: "codex".into(),
                    upstream_provider: Some("gateway".into()),
                    provider_id: None,
                    billing: BillingMode::default(),
                    t3_thread_id: None,
                    turn_id: None,
                    id: None,
                    rid: None,
                    ts: Some(now - 30.0),
                    model: "gpt-5.4".into(),
                    input: 100_000,
                    output: 10_000,
                    cr: 0,
                    cw: 0,
                    cw1h: 0,
                    speed: "standard".into(),
                    turn: None,
                    window: None,
                    estimated: false,
                },
            ),
        ];

        let spend = aggregate_provider_spend(
            &registry,
            calls.iter().map(|(app, c)| (*app, c)),
            Some(now - 3600.0),
            &catalog,
        );
        assert_eq!(spend.len(), 2);

        let gateway = spend.iter().find(|s| s.provider.id == "gateway").unwrap();
        assert_eq!(gateway.calls, 1);
        assert!(gateway.cost.unwrap_or(0.0) > 0.0);
        assert_eq!(gateway.provider.billing_mode, BillingMode::EstimatedUsd);

        let seats = spend.iter().find(|s| s.provider.id == "seats/").unwrap();
        assert_eq!(seats.calls, 1);
        assert_eq!(seats.cost, None);
        assert_eq!(seats.provider.billing_mode, BillingMode::Quota);
        assert_eq!(seats.tool_calls.get("codex"), Some(&1));
        assert!(seats.tool_cost.is_empty());
    }

    #[test]
    fn codex_session_meta_model_provider_flows_through_session_engine_provider_spend() {
        let tmp = TempDir::new().unwrap();
        let paths = AppPaths::for_test_home(tmp.path());
        write_file(
            &paths.codex_home.join("config.toml"),
            r#"
model_provider = "gateway"

[model_providers.gateway]
name = "Acme Gateway"
base_url = "https://gateway.example.internal/v1"

[model_providers.local]
name = "Local models"
base_url = "http://127.0.0.1:8080/v1"
"#,
        );
        write_file(
            &paths.claude_config_dir.join("settings.json"),
            r#"{"env":{"ANTHROPIC_BASE_URL":"https://gateway.example.internal"}}"#,
        );

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs_f64();
        let ts_iso = chrono::DateTime::from_timestamp(now as i64 - 60, 0)
            .unwrap()
            .to_rfc3339();
        let session_file = paths
            .codex_home
            .join("sessions/2026/12/23/rollout-2026-12-23T12-00-00-019d0000-0000-7000-8000-000000000001.jsonl");
        let lines = [
            serde_json::json!({
                "timestamp": ts_iso,
                "type": "session_meta",
                "payload": {
                    "id": "019d0000-0000-7000-8000-000000000001",
                    "model_provider": "gateway"
                }
            }),
            serde_json::json!({
                "timestamp": ts_iso,
                "type": "token_usage_record",
                "payload": {
                    "response_id": "resp-1",
                    "model": "gpt-5.4",
                    "usage": {
                        "input_tokens": 50_000,
                        "cached_input_tokens": 10_000,
                        "output_tokens": 5_000
                    }
                }
            }),
            serde_json::json!({
                "timestamp": ts_iso,
                "type": "token_usage_record",
                "payload": {
                    "response_id": "resp-2",
                    "model": "seats/claude-opus-5.6",
                    "usage": {
                        "input_tokens": 20_000,
                        "cached_input_tokens": 0,
                        "output_tokens": 1_000
                    }
                }
            }),
            serde_json::json!({
                "timestamp": ts_iso,
                "type": "token_usage_record",
                "payload": {
                    "response_id": "resp-3",
                    "model": "local/qwen3-coder",
                    "usage": {
                        "input_tokens": 15_000,
                        "cached_input_tokens": 0,
                        "output_tokens": 500
                    }
                }
            }),
        ]
        .iter()
        .map(serde_json::Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
        write_file(&session_file, &lines);

        let mut engine = SessionEngine::new(paths, false);
        for (prefix, choice) in [
            ("seats/", ProviderOverride { billing_mode: Some(BillingMode::Quota), ..Default::default() }),
            ("local/", ProviderOverride { same_as: Some("local".into()), ..Default::default() }),
        ] {
            engine.provider_overrides.insert(prefix.into(), choice);
        }
        let discovered = engine.discovered_providers();
        assert!(discovered.iter().any(|p| p.id == "gateway"));
        assert!(discovered.iter().any(|p| p.id == "local"));

        let spend = engine.provider_spend("today");
        let gateway = spend.iter().find(|s| s.provider.id == "gateway").unwrap();
        assert_eq!(gateway.calls, 1);
        assert!(gateway.cost.unwrap_or(0.0) > 0.0);

        let seats = spend.iter().find(|s| s.provider.id == "seats/").unwrap();
        assert_eq!(seats.calls, 1);
        assert_eq!(seats.cost, None);

        let local = spend.iter().find(|s| s.provider.id == "local").unwrap();
        assert_eq!(local.calls, 1);
    }

    #[test]
    fn toml_unicode_escapes_are_decoded_in_keys_and_values() {
        let cfg = parse_codex_config(
            r#"
[model_providers."g\u0061teway"]
name = "Caf\u00e9 \U0001F680"
"#,
        );
        let entry = cfg.providers.get("gateway").expect("unescaped key");
        assert_eq!(entry.name.as_deref(), Some("Café 🚀"));
    }
}
