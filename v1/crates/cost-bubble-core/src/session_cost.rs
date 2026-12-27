use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::codex_sessions::{self, RecentChat};
use crate::local_database::open_read_only;
use crate::allowance::{self, History, PlanCall};
use crate::limits::{self, PlanLimits};
use crate::local_usage::{self, round_n, DailySummary, SpendDetail, TokenDetail, Usage};
use crate::paths::AppPaths;
use crate::pricing::{self, PricingCatalog};
use crate::providers::{self, ProviderInfo, ProviderOverride, ProviderRegistry, ProviderSpend};
use crate::timeline::{self, AgentCalls, Lifetimes, Timeline};
use crate::{t3_sessions, t3_usage, usage_activity};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionIdentity {
    pub id: String,
    pub title: String,
}

pub fn valid_id(value: &str) -> bool {
    value.len() == 36
        && Uuid::parse_str(value)
            .map(|u| u.to_string() == value.to_lowercase())
            .unwrap_or(false)
}

pub fn agy_session(paths: &AppPaths, route: &str) -> Option<SessionIdentity> {
    let storage = paths.antigravity_app_storage();
    let layouts: Value = serde_json::from_slice(&fs::read(storage).ok()?).ok()?;
    let layout_str = layouts
        .get(format!("antigravity-multi-conversation-layout-v3-{}", route))
        .and_then(Value::as_str)
        .unwrap_or("{}");
    let layout: Value = serde_json::from_str(layout_str).ok()?;
    let pane = layout.get("focusedPaneId").and_then(Value::as_str);

    let mut pending: Vec<&Value> = Vec::new();
    if let Some(root_node) = layout.get("rootNode") {
        pending.push(root_node);
    }
    let mut target = route.to_string();
    let mut found = false;
    while let Some(node) = pending.pop() {
        let Some(obj) = node.as_object() else { continue };
        if obj.get("type").and_then(Value::as_str) == Some("pane")
            && obj.get("id").and_then(Value::as_str) == pane
        {
            if let Some(cid) = obj.get("cascadeId").and_then(Value::as_str) {
                target = cid.to_string();
            } else {
                target.clear();
            }
            found = true;
            break;
        }
        for child in obj.values() {
            if child.is_object() {
                pending.push(child);
            } else if let Some(arr) = child.as_array() {
                pending.extend(arr.iter());
            }
        }
    }

    if (pane.is_some() && !found) || !valid_id(&target) {
        return None;
    }

    let db = open_read_only(&paths.antigravity_summaries_db()).ok()?;
    let title: Option<String> = db
        .query_row(
            "SELECT title FROM conversation_summaries WHERE conversation_id=?1",
            [&target],
            |r| r.get(0),
        )
        .ok()?;
    Some(SessionIdentity {
        id: target,
        title: title
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Antigravity session".to_string()),
    })
}

fn find_claude_records(root: &Path, filename_filter: Option<&str>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(lvl1) = fs::read_dir(root) else { return out };
    for e1 in lvl1.flatten() {
        let p1 = e1.path();
        if !p1.is_dir() {
            continue;
        }
        let Ok(lvl2) = fs::read_dir(&p1) else {
            continue;
        };
        for e2 in lvl2.flatten() {
            let p2 = e2.path();
            if !p2.is_dir() {
                continue;
            }
            if let Some(exact) = filename_filter {
                let candidate = p2.join(exact);
                if candidate.is_file() {
                    out.push(candidate);
                }
            } else if let Ok(files) = fs::read_dir(&p2) {
                for f in files.flatten() {
                    let fp = f.path();
                    if let Some(name) = fp.file_name().and_then(|s| s.to_str()) {
                        if name.starts_with("local_") && name.ends_with(".json") && fp.is_file() {
                            out.push(fp);
                        }
                    }
                }
            }
        }
    }
    out
}

pub fn claude_record(paths: &AppPaths, route: &str) -> Option<PathBuf> {
    let exact = format!("local_{}.json", route);
    let mut files: Vec<_> = paths
        .claude_session_roots()
        .flat_map(|root| find_claude_records(&root, Some(&exact)))
        .collect();
    if files.len() != 1 {
        None
    } else {
        Some(files.remove(0))
    }
}

pub fn claude_session(paths: &AppPaths, route: &str) -> Option<SessionIdentity> {
    let record = claude_record(paths, route)?;
    let data: Value = serde_json::from_slice(&fs::read(record).ok()?).ok()?;
    let target = data.get("cliSessionId").and_then(Value::as_str)?;
    let expected = format!("local_{}", route);
    if data.get("sessionId").and_then(Value::as_str) != Some(expected.as_str()) || !valid_id(target)
    {
        return None;
    }
    let title = data
        .get("title")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("Claude Code session")
        .to_string();
    Some(SessionIdentity {
        id: target.to_string(),
        title,
    })
}

pub fn picker_title(paths: &AppPaths, session: &str) -> Option<String> {
    if !valid_id(session) {
        return None;
    }
    let db = open_read_only(&paths.antigravity_summaries_db()).ok()?;
    db.query_row(
        "SELECT title FROM conversation_summaries main WHERE conversation_id = ?1
          AND title != '' AND NOT EXISTS (
            SELECT 1 FROM conversation_summaries other
            WHERE other.conversation_id != main.conversation_id AND
                  (other.title = main.title OR instr(other.title, main.title || ' ') = 1))",
        [session],
        |r| r.get::<_, String>(0),
    )
    .ok()
}

pub fn recent_sessions(
    paths: &AppPaths,
    provider: &str,
    route: &str,
    limit: usize,
    extra_ids: &HashSet<String>,
) -> Vec<RecentChat> {
    if provider == "t3code" {
        let mut requested = extra_ids.clone();
        requested.insert(route.to_owned());
        return t3_sessions::index(paths).recent(limit, &requested);
    }
    if provider == "codex" {
        return codex_sessions::chats(&paths.codex_home, None, limit, extra_ids)
            .unwrap_or_default();
    }
    if provider == "antigravity" {
        let Ok(db) = open_read_only(&paths.antigravity_summaries_db()) else {
            return Vec::new();
        };
        let sql_limit: i64 = if !extra_ids.is_empty() {
            -1
        } else {
            limit as i64
        };
        let Ok(mut stmt) = db.prepare(
            "SELECT conversation_id, title, unixepoch(last_modified_time) FROM conversation_summaries
             WHERE coalesce(parent_conversation_id, '') = '' AND coalesce(nesting_depth, 0) = 0
               AND coalesce(source, '') != 'CORTEX_TRAJECTORY_SOURCE_CLI'
               AND coalesce(killed, 0) = 0
             ORDER BY julianday(last_modified_time) DESC, conversation_id LIMIT ?1",
        ) else {
            return Vec::new();
        };
        let rows: Vec<_> = stmt
            .query_map([sql_limit], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<f64>>(2)?,
                ))
            })
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .collect();
        return rows
            .into_iter()
            .enumerate()
            .filter(|(i, (sid, _, _))| *i < limit || extra_ids.contains(sid))
            .map(|(_, (sid, title, stamp))| RecentChat {
                id: sid,
                title: title
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Antigravity session".to_string()),
                updated: Some(stamp.unwrap_or(0.0)),
                route: None,
            })
            .collect();
    }
    if provider != "claude" {
        return Vec::new();
    }

    let records = if route == "new" {
        paths.claude_session_roots()
            .flat_map(|root| find_claude_records(&root, None))
            .collect::<Vec<_>>()
    } else {
        let Some(current) = claude_record(paths, route) else {
            return Vec::new();
        };
        let Some(parent) = current.parent() else {
            return Vec::new();
        };
        fs::read_dir(parent)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.file_name()
                        .and_then(|s| s.to_str())
                        .is_some_and(|n| n.starts_with("local_") && n.ends_with(".json"))
            })
            .collect()
    };

    let mut sessions: HashMap<String, (i64, String, String)> = HashMap::new();
    let mut duplicates: HashSet<String> = HashSet::new();

    for record in records {
        let Ok(bytes) = fs::read(&record) else {
            continue;
        };
        let Ok(data) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        let Some(stem) = record.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(session) = data.get("cliSessionId").and_then(Value::as_str) else {
            continue;
        };
        if data
            .get("isArchived")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || data.get("sessionId").and_then(Value::as_str) != Some(stem)
            || !valid_id(session)
        {
            continue;
        }
        let updated = data
            .get("lastActivityAt")
            .and_then(Value::as_i64)
            .or_else(|| data.get("createdAt").and_then(Value::as_i64))
            .unwrap_or(0);
        if sessions.contains_key(session) {
            duplicates.insert(session.to_string());
        }
        let title = data
            .get("title")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("Claude Code session")
            .to_string();
        let route_id = stem.strip_prefix("local_").unwrap_or(stem).to_string();
        sessions.insert(session.to_string(), (updated, title, route_id));
    }

    let mut ordered: Vec<String> = sessions
        .keys()
        .filter(|k| !duplicates.contains(*k))
        .cloned()
        .collect();
    ordered.sort_by(|a, b| sessions[b].0.cmp(&sessions[a].0).then_with(|| a.cmp(b)));

    ordered
        .into_iter()
        .enumerate()
        .filter(|(i, key)| *i < limit || extra_ids.contains(key))
        .map(|(_, key)| {
            let (upd, title, route_id) = &sessions[&key];
            RecentChat {
                id: key,
                title: title.clone(),
                updated: Some(*upd as f64 / 1000.0),
                route: Some(route_id.clone()),
            }
        })
        .collect()
}

fn token_sum(usage: &serde_json::Map<String, Value>) -> Option<i64> {
    let first = usage.get("input_tokens").and_then(Value::as_i64)?;
    if first < 0 {
        return None;
    }
    let cr = match usage.get("cache_read_input_tokens") {
        None => 0,
        Some(v) => v.as_i64().filter(|&n| n >= 0)?,
    };
    let cw = match usage.get("cache_creation_input_tokens") {
        None => 0,
        Some(v) => v.as_i64().filter(|&n| n >= 0)?,
    };
    Some(first + cr + cw)
}

pub fn claude_detail(paths: &AppPaths, session: &str) -> Option<TokenDetail> {
    let root = paths.claude_projects_dir();
    let target_name = format!("{}.jsonl", session);
    let mut matches = Vec::new();
    if let Ok(entries) = fs::read_dir(&root) {
        for e in entries.flatten() {
            let p = e.path().join(&target_name);
            if p.is_file() {
                matches.push(p);
            }
        }
    }
    local_usage::collapse_copies(&mut matches);
    if matches.len() != 1 {
        return None;
    }
    let source = &matches[0];
    let mut file = File::open(source).ok()?;
    let size = file.metadata().ok()?.len();
    let start = size.saturating_sub(8 * 1024 * 1024);
    let _ = file.seek(SeekFrom::Start(start));
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    if start > 0 {
        let _ = reader.read_until(b'\n', &mut buf);
    }

    let mut lines: VecDeque<Vec<u8>> = VecDeque::with_capacity(1024);
    loop {
        buf.clear();
        let Ok(n) = reader.read_until(b'\n', &mut buf) else {
            break;
        };
        if n == 0 {
            break;
        }
        if lines.len() == 8192 {
            lines.pop_front();
        }
        lines.push_back(buf.clone());
    }

    for raw in lines.iter().rev() {
        let Ok(line) = std::str::from_utf8(raw) else {
            continue;
        };
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if event.get("sessionId").and_then(Value::as_str) != Some(session)
            || event.get("type").and_then(Value::as_str) != Some("assistant")
            || event
                .get("isSidechain")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        {
            continue;
        }
        let Some(msg) = event.get("message").and_then(Value::as_object) else {
            continue;
        };
        if msg.get("model").and_then(Value::as_str) == Some("<synthetic>") {
            continue;
        }
        let Some(usage) = msg.get("usage").and_then(Value::as_object) else {
            continue;
        };
        if let Some(tokens) = token_sum(usage) {
            if tokens > 0 {
                let cached = usage
                    .get("cache_read_input_tokens")
                    .and_then(Value::as_i64)
                    .filter(|&n| n >= 0)
                    .unwrap_or(0)
                    .min(tokens);
                let window = usage
                    .get("context_window_size")
                    .and_then(Value::as_i64)
                    .filter(|&n| n > 0);
                return Some(TokenDetail {
                    context: Some(tokens),
                    cached_input: Some(cached),
                    fresh_input: Some((tokens - cached).max(0)),
                    model: msg.get("model").and_then(Value::as_str).map(str::to_string),
                    context_window: window,
                    tier_threshold: None,
                    tier_multiplier: None,
                });
            }
        }
    }
    None
}

pub fn session_spend(
    paths: &AppPaths,
    provider: &str,
    session: &str,
    now: Option<f64>,
    catalog: &PricingCatalog,
    cache_path: Option<&Path>,
    registry: &ProviderRegistry,
) -> SpendDetail {
    if provider == "t3code" && t3_sessions::valid_thread_id(session) {
        return usage_activity::overview(provider, paths, now, false, catalog, cache_path, registry)
            .remove(session).unwrap_or_default();
    }
    if !valid_id(session) {
        return SpendDetail::default();
    }
    if provider == "claude" {
        return local_usage::claude_spend(session, paths, now, catalog, cache_path, registry);
    }
    if provider == "antigravity" {
        let calls = local_usage::provider_calls("antigravity", paths, cache_path, registry)
            .remove(session)
            .unwrap_or_default();
        let mut events: Vec<(f64, f64)> = Vec::new();
        for call in calls {
            if call.estimated {
                continue;
            }
            let Some(ts) = call.ts else { continue };
            if let Some(amt) = call.cost(catalog) {
                events.push((ts, amt));
            }
        }
        if events.is_empty() {
            return SpendDetail::default();
        }
        events.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let now_ts = now.unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0)
        });
        let amounts: Vec<f64> = events.iter().map(|(_, c)| *c).collect();
        let sum: f64 = amounts.iter().sum();
        let peak = amounts.iter().copied().fold(0.0f64, f64::max);
        let last = *amounts.last().unwrap();
        let score: f64 = events
            .iter()
            .map(|(w, c)| c * 0.5f64.powf((now_ts - w).max(0.0) / 150.0))
            .sum();
        let start = amounts.len().saturating_sub(12);
        return SpendDetail {
            average: Some(sum / amounts.len() as f64),
            peak: Some(peak),
            last: Some(last),
            unit: Some("requests".to_string()),
            as_of: Some(now_ts),
            score: Some(score),
            turns: Some(amounts[start..].iter().map(|c| round_n(*c, 5)).collect()),
            ..Default::default()
        };
    }
    SpendDetail::default()
}

fn t3_detail(
    paths: &AppPaths,
    pt: &t3_sessions::ProviderThread,
    cache_path: Option<&Path>,
) -> Option<TokenDetail> {
    // T3 updates its own context figure when a turn ends. The provider's log has
    // every request, so it stays right during a long turn.
    let mut detail = pt.context_detail();
    let native = pt.turns.last().and_then(|t| t.native.as_ref())
        .or_else(|| pt.attempts.last()).or(pt.native.as_ref());
    let fallback = native.filter(|id| t3_sessions::valid_thread_id(id)).and_then(|sid| match pt.driver {
        "codex" => codex_sessions::detail(&paths.codex_home, sid).ok().flatten(),
        "claude" if valid_id(sid) => claude_detail(paths, sid),
        "antigravity" if valid_id(sid) => paths.t3_acp_dirs().into_iter().find_map(|root| {
            let db = root.join("conversations").join(format!("{sid}.db"));
            local_usage::conversation_detail(sid, paths, cache_path, &db)
        }),
        _ => None,
    });
    if let Some(native) = fallback {
        detail.model = detail.model.or(native.model);
        detail.context_window = detail.context_window.or(native.context_window);
        if native.context.is_some() {
            detail.context = native.context;
            detail.cached_input = native.cached_input;
            detail.fresh_input = native.fresh_input;
        }
    }
    (detail.context.is_some() || detail.model.is_some()).then_some(detail)
}

pub fn token_details(
    paths: &AppPaths,
    provider: &str,
    ids: &[String],
    catalog: &PricingCatalog,
    cache_path: Option<&Path>,
) -> HashMap<String, TokenDetail> {
    let mut results = HashMap::new();
    let mut seen = HashSet::new();
    let index = (provider == "t3code").then(|| t3_sessions::index(paths));
    for sid in ids {
        if !seen.insert(sid) || (index.is_none() && !valid_id(sid)) {
            continue;
        }
        let item = match provider {
            "t3code" => index.as_ref().and_then(|i| i.active(sid))
                .and_then(|pt| t3_detail(paths, pt, cache_path)),
            "codex" => codex_sessions::detail(&paths.codex_home, sid).ok().flatten(),
            "claude" => claude_detail(paths, sid),
            "antigravity" => local_usage::antigravity_detail(sid, paths, cache_path),
            _ => None,
        };
        if let Some(mut detail) = item {
            if let Some(ref model) = detail.model {
                if let Some(tier) = pricing::model_tier_info(Some(model), catalog) {
                    detail.tier_threshold = Some(tier.threshold);
                    detail.tier_multiplier = tier.multiplier;
                }
            }
            results.insert(sid.clone(), detail);
        }
    }
    results
}

pub fn resolve_identity(paths: &AppPaths, provider: &str, route: &str) -> Option<SessionIdentity> {
    if provider == "t3code" {
        let index = t3_sessions::index(paths);
        let thread = index.thread(route)?;
        return Some(SessionIdentity { id: thread.id.clone(), title: thread.title.clone() });
    }
    if provider == "codex" {
        let selected = if route == "current" {
            codex_sessions::selected_from_sources(&paths.codex_home, paths.codex_log_roots())?
        } else {
            route.to_string()
        };
        if !valid_id(&selected) {
            return None;
        }
        let empty = HashSet::new();
        let rows = codex_sessions::chats(&paths.codex_home, Some(&selected), 1, &empty).ok()?;
        let row = rows.into_iter().next()?;
        return Some(SessionIdentity {
            id: row.id,
            title: row.title,
        });
    }
    if !valid_id(route) {
        return None;
    }
    match provider {
        "claude" => claude_session(paths, route),
        "antigravity" => agy_session(paths, route),
        _ => None,
    }
}

// A quit during a cache write leaves its temporary file behind. Only touch old
// files with the exact name pattern of the tempfile crate in our own folder.
fn remove_interrupted_writes(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let old = entry.metadata().ok().filter(|m| m.is_file())
            .and_then(|m| m.modified().ok()?.elapsed().ok())
            .is_some_and(|age| age.as_secs() > 3600);
        if old && name.len() == 10 && name.to_string_lossy().starts_with(".tmp") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Unified in-process session data & pricing engine.
pub struct SessionEngine {
    pub paths: AppPaths,
    catalog: PricingCatalog,
    catalog_loaded_at: f64,
    last_missing_refresh_at: f64,
    allow_network: bool,
    claude_limits: Option<limits::Reading>,
    /// Set only after the user allows reading Antigravity's local server.
    pub antigravity_allowed: bool,
    antigravity_limits: Option<limits::Reading>,
    antigravity_at: f64,
    /// Set only after the user allows reading GitHub Copilot limits.
    pub copilot_allowed: bool,
    copilot_limits: Option<limits::Reading>,
    copilot_at: f64,
    /// Learns what each limit is worth in dollars.
    limit_history: History,
    plan_calls: Vec<PlanCall>,
    lifetimes: Lifetimes,
    lifetimes_at: f64,
    /// Monthly dollars by app, set by the user.
    pub budgets: BTreeMap<String, f64>,
    month_spend: HashMap<String, f64>,
    provider_month_spend: HashMap<String, f64>,
    /// Optional per-provider overrides (display name, billing mode, link).
    pub provider_overrides: BTreeMap<String, ProviderOverride>,
    /// Model prefixes seen behind custom providers, for Settings to offer.
    pub model_prefixes: Vec<String>,
    /// Model prefixes mapped to the custom provider (gateway) they ran through.
    pub model_prefix_parents: BTreeMap<String, String>,
    /// Latest call timestamp observed per provider ID, app ID, and model prefix.
    pub provider_last_seen: HashMap<String, f64>,
}

impl SessionEngine {
    pub fn new(paths: AppPaths, allow_network: bool) -> Self {
        remove_interrupted_writes(&paths.cache_dir);
        let catalog = pricing::load_catalog(&paths.pricing_cache_path(), allow_network, None);
        let limit_history = History::load(&paths.limit_history_path());
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        Self {
            paths,
            catalog,
            catalog_loaded_at: now,
            last_missing_refresh_at: 0.0,
            allow_network,
            claude_limits: None,
            antigravity_allowed: false,
            antigravity_limits: None,
            antigravity_at: 0.0,
            copilot_allowed: false,
            copilot_limits: None,
            copilot_at: 0.0,
            limit_history,
            plan_calls: Vec::new(),
            lifetimes: Lifetimes::default(),
            lifetimes_at: 0.0,
            budgets: BTreeMap::new(),
            month_spend: HashMap::new(),
            provider_month_spend: HashMap::new(),
            provider_overrides: BTreeMap::new(),
            model_prefixes: Vec::new(),
            model_prefix_parents: BTreeMap::new(),
            provider_last_seen: HashMap::new(),
        }
    }

    pub fn catalog(&mut self) -> &PricingCatalog {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        if now - self.catalog_loaded_at >= 1800.0 {
            self.catalog =
                pricing::load_catalog(&self.paths.pricing_cache_path(), self.allow_network, Some(now));
            self.catalog_loaded_at = now;
        }
        &self.catalog
    }

    fn refresh_if_unpriced(&mut self, ledger: &t3_usage::Ledger, since: Option<f64>) {
        if !self.allow_network {
            return;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        if now - self.last_missing_refresh_at < pricing::RETRY_TTL_SECONDS {
            return;
        }
        if !ledger.has_unpriced_model(&self.catalog, since) {
            return;
        }
        self.last_missing_refresh_at = now;
        self.catalog = pricing::load_catalog_with_ttl(
            &self.paths.pricing_cache_path(),
            true,
            Some(now),
            pricing::RETRY_TTL_SECONDS,
        );
        self.catalog_loaded_at = now;
    }

    /// Subscription usage for each provider that has recorded it locally.
    pub fn limits(&mut self, now: f64) -> Vec<PlanLimits> {
        // Claude Code rewrites this file in place. Skip a half-written read.
        if let Ok(reading) = limits::claude(&self.paths) {
            self.claude_limits = reading;
        }
        let codex = limits::codex(&self.paths);
        if !self.antigravity_allowed {
            self.antigravity_limits = None;
            self.antigravity_at = 0.0;
        } else if now - self.antigravity_at >= 120.0 {
            self.antigravity_at = now;
            // While the app is closed, keep its last answer. It shows its age.
            if let Ok(reading) = limits::antigravity(&self.paths, now) {
                self.antigravity_limits = reading;
            }
        }
        if !self.copilot_allowed {
            self.copilot_limits = None;
            self.copilot_at = 0.0;
        } else if now - self.copilot_at >= 300.0 {
            self.copilot_at = now;
            if let Ok(reading) = limits::copilot(&self.paths, now) {
                self.copilot_limits = reading;
            }
        }
        let readings = [("codex", codex.as_ref()), ("claude", self.claude_limits.as_ref()),
            ("antigravity", self.antigravity_limits.as_ref()),
            ("copilot", self.copilot_limits.as_ref())];
        let mut plans: Vec<_> = readings.into_iter()
            .filter_map(|(provider, reading)| {
                let reading = reading?;
                self.limit_history.observe(provider, reading, &self.plan_calls);
                let mut plan = reading.at(provider, now);
                for (w, raw) in plan.windows.iter_mut().zip(&reading.windows) {
                    if raw.dollars.is_none() {
                        w.estimate = self.limit_history.estimate(provider, reading.plan.as_deref(), raw);
                    }
                }
                Some(plan)
            })
            .collect();
        if let Some(&custom_limit) = self.budgets.get("copilot").filter(|b| **b > 0.0) {
            if let Some(plan) = plans.iter_mut().find(|p| p.provider == "copilot") {
                for w in &mut plan.windows {
                    if let Some([spent, _]) = w.budget {
                        let used = (100.0 * spent / custom_limit).clamp(0.0, 100.0);
                        w.budget = Some([spent, custom_limit]);
                        w.used = used;
                        w.level = if used >= 90.0 {
                            limits::Level::Critical
                        } else if used >= 75.0 {
                            limits::Level::Warning
                        } else {
                            limits::Level::Ok
                        };
                    }
                }
            }
        }
        for app in t3_usage::APPS {
            let Some(limit) = self.budgets.get(app).filter(|b| **b > 0.0) else { continue };
            let window = limits::budget(self.month_spend.get(app).copied().unwrap_or(0.0), *limit, now);
            if let Some(plan) = plans.iter_mut().find(|p| p.provider == app) {
                plan.windows.push(window);
            } else {
                plans.push(PlanLimits {
                    provider: app.to_string(),
                    display_name: None,
                    observed_at: now,
                    windows: vec![window],
                    credits: false,
                });
            }
        }
        let discovered = self.discovered_providers();
        for plan in &mut plans {
            if let Some(name) = self
                .provider_overrides
                .get(&plan.provider)
                .and_then(|o| o.display_name.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                // A name set for an endpoint that is gone has no row to undo it.
                if discovered.iter().any(|p| p.id == plan.provider) {
                    plan.display_name = Some(name.to_string());
                }
            }
        }
        for info in discovered {
            if t3_usage::APPS.contains(&info.id.as_str())
                || info.same_as.is_some()
                || plans.iter().any(|p| p.provider == info.id)
                || info.billing_mode != crate::providers::BillingMode::EstimatedUsd
            {
                continue;
            }
            let Some(limit) = self.budgets.get(&info.id).filter(|b| **b > 0.0) else {
                continue;
            };
            let spent = self.provider_month_spend.get(&info.id).copied().unwrap_or(0.0);
            plans.push(PlanLimits {
                provider: info.id,
                display_name: Some(info.display_name),
                observed_at: now,
                windows: vec![limits::budget(spent, *limit, now)],
                credits: false,
            });
        }
        plans
    }

    /// The subscription behind the selected chat. T3 Code runs other providers.
    pub fn plan_for(&self, provider: &str, session: Option<&str>) -> Option<&'static str> {
        match provider {
            "codex" => Some("codex"),
            "claude" => Some("claude"),
            "antigravity" => Some("antigravity"),
            "t3code" => t3_sessions::index(&self.paths).active(session?).map(|pt| pt.driver),
            _ => None,
        }
    }

    pub fn check_bundle(&self) -> bool {
        !pricing::load_bundled_snapshot().is_empty()
    }

    pub fn identity(&self, provider: &str, route: &str) -> Option<SessionIdentity> {
        resolve_identity(&self.paths, provider, route)
    }

    pub fn list(&self, provider: &str, route: &str, extra_ids: &HashSet<String>) -> Vec<RecentChat> {
        let allowed = (provider == "t3code" && t3_sessions::valid_thread_id(route))
            || (provider == "codex" && route == "current")
            || (matches!(provider, "antigravity" | "claude") && route == "new")
            || valid_id(route);
        if !allowed {
            return Vec::new();
        }
        recent_sessions(&self.paths, provider, route, 12, extra_ids)
    }

    pub fn report(&mut self, provider: &str, period: &str) -> HashMap<String, Usage> {
        let _ = self.catalog();
        let registry = self.registry();
        let ledger = t3_usage::Ledger::read(&self.paths, None, Some(provider), &registry);
        let start = (period == "24h").then(|| local_usage::recent_start(None));
        self.refresh_if_unpriced(&ledger, Some(start.unwrap_or_else(|| local_usage::recent_start(None))));
        let mut report = ledger.report(provider, start, &self.catalog, None);
        self.expect_idle(report.values_mut());
        report
    }

    // Only Claude records how long its cache lasts. Fill in the rest.
    fn expect_idle<'a>(&self, usage: impl Iterator<Item = &'a mut Usage>) {
        for latest in usage.filter_map(|u| u.latest.as_mut()) {
            latest.idle_after.get_or_insert_with(|| self.lifetimes.get(&latest.model));
        }
    }

    /// Everything the panel shows about one chat, with its agents.
    pub fn timeline(&mut self, provider: &str, session: &str, now: f64) -> Timeline {
        let cat = self.catalog().clone();
        let registry = self.registry();
        let ledger = t3_usage::Ledger::read(&self.paths, None, Some(provider), &registry);
        let groups = match provider {
            "codex" => usage_activity::codex_helpers(&self.paths),
            "antigravity" => usage_activity::agy_helpers(&self.paths.antigravity_summaries_db()),
            "t3code" => t3_sessions::index(&self.paths).helpers.clone(),
            _ => HashMap::new(),
        };
        let empty = Vec::new();
        let main = ledger.get(provider, session);
        let mut agents = Vec::new();
        // Claude helpers are stored with their chat, including below T3 agents.
        let mut native = |owner: &'_ str| {
            for (path, calls) in ledger.get(provider, owner).map_or(&[][..], |s| s.helpers.as_slice()) {
                agents.push(AgentCalls {
                    id: path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
                    role: local_usage::claude_helper_role(path).unwrap_or_else(|| "agent".into()),
                    calls,
                });
            }
        };
        native(session);
        let children = usage_activity::descendants(&groups, session);
        for child in &children { native(&child.id); }
        for child in children {
            if let Some(s) = ledger.get(provider, &child.id) {
                let role = if child.reviewer { "auto-review".into() } else { child.role.unwrap_or_else(|| "agent".into()) };
                agents.push(AgentCalls { id: child.id, role, calls: &s.main });
            }
        }
        timeline::build(main.map_or(&empty, |s| &s.main), &agents, now, &cat, &self.lifetimes)
    }

    pub fn overview(&mut self, provider: &str, metadata_only: bool) -> HashMap<String, SpendDetail> {
        let registry = self.registry();
        if !metadata_only && provider != "claude" {
            let _ = self.catalog();
            let ledger = t3_usage::Ledger::read(&self.paths, None, Some(provider), &registry);
            self.refresh_if_unpriced(&ledger, Some(local_usage::recent_start(None)));
        }
        let cat = self.catalog().clone();
        usage_activity::overview(provider, &self.paths, None, metadata_only, &cat, None, &registry)
    }

    pub fn recent_with_hours(&mut self, provider: &str, now: f64, hours: &mut [f64; 24]) -> HashMap<String, Usage> {
        let _ = self.catalog();
        let registry = self.registry();
        let ledger = t3_usage::Ledger::read(&self.paths, None, Some(provider), &registry);
        let start = local_usage::recent_start(Some(now));
        self.refresh_if_unpriced(&ledger, Some(start));
        let mut report = ledger.report(provider, Some(start), &self.catalog, Some(hours));
        self.expect_idle(report.values_mut());
        report
    }

    /// Re-read the local ledger after the account snapshot, including helpers
    /// and Codex calls owned by T3. Never take a delta of rolling daily totals.
    pub fn codex_session_spend(&self, since: f64, until: f64) -> Option<f64> {
        let registry = self.registry();
        let ledger = t3_usage::Ledger::read(&self.paths, None, Some("codex"), &registry);
        let mut spend = 0.0;
        for (app, c) in ledger.all_calls() {
            if c.billing != providers::BillingMode::EstimatedUsd || registry.plan_id(app, c) != "codex"
                || !c.ts.is_some_and(|t| since < t && t <= until) {
                continue;
            }
            spend += c.cost(&self.catalog)?;
        }
        Some(spend)
    }

    /// Freeze the dollar value of each window before the measured interval.
    /// Learning from the interval itself would treat ChatGPT spending as Codex.
    pub fn codex_baseline(&self, plan: &str, minutes: u64, reset: Option<i64>, used: f64,
                          now: f64) -> Option<f64> {
        let seconds = minutes as f64 * 60.0;
        let end = reset? as f64;
        if seconds > allowance::HISTORY_SECONDS || end <= now || used >= 100.0 { return None; }
        let local_spend = self.codex_session_spend(end - seconds, now)?;
        let window = limits::RawWindow {
            label: String::new(), dollars: None, used, seconds: Some(seconds),
            resets_at: Some(end), group: None,
        };
        allowance::window_value(local_spend, used)
            .or_else(|| self.limit_history.estimate("codex", Some(plan), &window).map(|e| e.total))
    }

    pub fn daily_activity(&mut self, now: f64) -> t3_usage::DailyActivity {
        let _ = self.catalog();
        let registry = self.registry();
        let ledger = t3_usage::Ledger::read(&self.paths, None, None, &registry);
        self.refresh_if_unpriced(&ledger, Some(local_usage::recent_start(Some(now))));
        // Learn from the full history, but not again on every refresh.
        if now - self.lifetimes_at >= 3600.0 {
            self.lifetimes = Lifetimes::learn(ledger.chats());
            self.lifetimes_at = now;
        }
        let mut daily = t3_usage::daily_activity_from_ledger(&ledger, Some(now), &self.catalog);
        self.expect_idle(daily.sessions.values_mut().flat_map(|m| m.values_mut()));
        self.plan_calls = ledger.all_calls()
            .filter(|(_, c)| c.billing == providers::BillingMode::EstimatedUsd)
            .filter_map(|(app, c)| {
                let ts = c.ts.filter(|ts| now - ts < allowance::HISTORY_SECONDS)?;
                Some(allowance::plan_call(registry.plan_id(app, c), &c.model, ts, c.cost(&self.catalog)))
            })
            .collect();
        let month = limits::month_start(now);
        self.month_spend = self.budgets.keys()
            .map(|app| (app.clone(), ledger.costs(app, month, &self.catalog).iter().map(|c| c.1).sum()))
            .collect();
        self.model_prefix_parents = registry.model_prefix_parents(ledger.all_calls().map(|(_, c)| c));
        self.model_prefixes = self.model_prefix_parents.keys().cloned().collect();
        self.provider_month_spend = providers::aggregate_provider_spend(
            &registry,
            ledger.all_calls(),
            Some(month),
            &self.catalog,
        )
        .into_iter()
        .filter_map(|ps| ps.cost.map(|c| (ps.provider.id, c)))
        .collect();
        let mut last_seen: HashMap<String, f64> = HashMap::new();
        for (app, call) in ledger.all_calls() {
            let Some(ts) = call.ts else { continue };
            // Ignore failed or rejected requests (e.g., 402/429 quota errors) that produced no output.
            if call.output <= 0 {
                continue;
            }
            let mut record = |key: &str| {
                if let Some(prev) = last_seen.get_mut(key) {
                    *prev = prev.max(ts);
                } else {
                    last_seen.insert(key.to_string(), ts);
                }
            };
            let provider_id = call.provider_id.as_deref().map(str::to_owned).unwrap_or_else(|| {
                let tool = if call.billing_provider.is_empty() { app } else { call.billing_provider.as_str() };
                registry.resolve_call(tool, call.upstream_provider.as_deref(), &call.model).id
            });
            record(&provider_id);
            record(app);
            if let Some((prefix, _)) = call.model.split_once('/').filter(|(p, _)| !p.is_empty()) {
                record(&(prefix.to_ascii_lowercase() + "/"));
            }
        }
        self.provider_last_seen = last_seen;
        daily
    }

    pub fn period_activity(&mut self, period: &str, now: f64) -> t3_usage::PeriodActivity {
        if !matches!(period, "today" | "7d" | "week" | "month" | "all") {
            let daily = self.daily_activity(now);
            return t3_usage::PeriodActivity {
                period: "24h".into(),
                caption: "Last 24 hours".into(),
                summary: daily.summary,
                sessions: daily.sessions,
                bars: daily.hours.to_vec(),
                bar_labels: Vec::new(),
                axis: ["24 h ago".into(), "12 h".into(), "Now".into()],
                total_burn: daily.total_burn,
            };
        }
        let _ = self.catalog();
        let registry = self.registry();
        let ledger = t3_usage::Ledger::read(&self.paths, None, None, &registry);
        let since = t3_usage::period_start(period, now);
        self.refresh_if_unpriced(&ledger, since);
        let mut activity = t3_usage::period_activity_from_ledger(&ledger, period, now, &self.catalog);
        self.expect_idle(activity.sessions.values_mut().flat_map(|m| m.values_mut()));
        activity
    }

    pub fn daily_summary(&mut self) -> DailySummary {
        let _ = self.catalog();
        let registry = self.registry();
        let ledger = t3_usage::Ledger::read(&self.paths, None, None, &registry);
        self.refresh_if_unpriced(&ledger, Some(local_usage::recent_start(None)));
        t3_usage::daily_activity_from_ledger(&ledger, None, &self.catalog).summary
    }

    pub fn spend(&mut self, provider: &str, session: &str) -> SpendDetail {
        let _ = self.catalog();
        let registry = self.registry();
        let ledger = t3_usage::Ledger::read(&self.paths, None, Some(provider), &registry);
        self.refresh_if_unpriced(&ledger, Some(local_usage::recent_start(None)));
        let cat = self.catalog.clone();
        session_spend(&self.paths, provider, session, None, &cat, None, &registry)
    }

    pub fn details(&mut self, provider: &str, ids: &[String]) -> HashMap<String, TokenDetail> {
        let cat = self.catalog().clone();
        token_details(&self.paths, provider, ids, &cat, None)
    }

    pub fn picker_title(&self, session: &str) -> Option<String> {
        picker_title(&self.paths, session)
    }

    pub fn discovered_providers(&self) -> Vec<ProviderInfo> {
        self.registry().providers()
    }

    pub fn registry(&self) -> ProviderRegistry {
        ProviderRegistry::discover(&self.paths, &self.provider_overrides)
    }

    pub fn provider_spend(&mut self, period: &str) -> Vec<ProviderSpend> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let since = match period {
            "today" => Some(local_day_start(now)),
            "month" => Some(limits::month_start(now)),
            "24h" => Some(local_usage::recent_start(Some(now))),
            "lifetime" => None,
            _ => Some(local_day_start(now)),
        };
        let _ = self.catalog();
        let registry = self.registry();
        let ledger = t3_usage::Ledger::read(&self.paths, None, None, &registry);
        self.refresh_if_unpriced(&ledger, since);
        providers::aggregate_provider_spend(&registry, ledger.all_calls(), since, &self.catalog)
    }
}

fn local_day_start(now: f64) -> f64 {
    use chrono::{Datelike, Local, TimeZone};
    let day = Local
        .timestamp_opt(now as i64, 0)
        .single()
        .unwrap_or_else(Local::now);
    Local
        .with_ymd_and_hms(day.year(), day.month(), day.day(), 0, 0, 0)
        .earliest()
        .map_or(now - 86_400.0, |d| d.timestamp() as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn write_file(path: &Path, contents: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, contents).unwrap();
    }

    #[test]
    fn codex_interval_counts_native_openai_once_and_excludes_gateways() {
        let tmp = TempDir::new().unwrap();
        let paths = AppPaths::for_test_home(tmp.path());
        let now = 1_800_000_000;
        for (i, provider) in ["openai", "gateway"].into_iter().enumerate() {
            let id = format!("019d0000-0000-7000-8000-00000000009{i}");
            let path = paths.codex_home.join(format!("sessions/2026/12/23/rollout-2026-12-23T12-00-00-{id}.jsonl"));
            let mut events = vec![serde_json::json!({"type":"session_meta","payload":{
                "id":id,"model_provider":provider}})];
            for offset in [0, 10, 20] {
                let ts = chrono::DateTime::from_timestamp(now + offset, 0).unwrap().to_rfc3339();
                events.push(serde_json::json!({"timestamp":ts,"type":"token_usage_record","payload":{
                    "response_id":format!("resp-{i}-{offset}"),"model":"gpt-5.4",
                    "usage":{"input_tokens":10000,"output_tokens":1000}}}));
            }
            write_file(&path, &events.iter().map(serde_json::Value::to_string).collect::<Vec<_>>().join("\n"));
        }
        let engine = SessionEngine::new(paths, false);
        let start = now as f64;
        let one = crate::pricing::cost_split(Some("gpt-5.4"),10000,1000,0,0,0,"standard",&engine.catalog).unwrap().0;
        assert!(one > 0.);
        assert_eq!(engine.codex_session_spend(start, start + 10.), Some(one));
        assert_eq!(engine.codex_session_spend(start, start + 9.), Some(0.));
        assert_eq!(engine.codex_session_spend(start, start + 20.), Some(2. * one));
    }

    #[test]
    fn discovered_provider_budget_emits_plan_limits_excluding_seats_quota() {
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

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs_f64();
        let ts_iso = chrono::DateTime::from_timestamp(now as i64 - 60, 0)
            .unwrap()
            .to_rfc3339();
        let session_file = paths.codex_home.join(
            "sessions/2026/12/23/rollout-2026-12-23T12-00-00-019d0000-0000-7000-8000-000000000099.jsonl",
        );
        let lines = [
            serde_json::json!({
                "timestamp": ts_iso,
                "type": "session_meta",
                "payload": {
                    "id": "019d0000-0000-7000-8000-000000000099",
                    "model_provider": "gateway"
                }
            }),
            serde_json::json!({
                "timestamp": ts_iso,
                "type": "token_usage_record",
                "payload": {
                    "response_id": "resp-gateway-1",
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
                    "response_id": "resp-seats-1",
                    "model": "seats/claude-opus-5.6",
                    "usage": {
                        "input_tokens": 200_000,
                        "cached_input_tokens": 0,
                        "output_tokens": 20_000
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
        engine.provider_overrides.insert("seats/".into(), ProviderOverride {
            billing_mode: Some(providers::BillingMode::Quota), ..Default::default()
        });
        engine.budgets.insert("gateway".into(), 2000.0);
        engine.provider_overrides.insert(
            "gateway".into(),
            ProviderOverride {
                display_name: Some("Work AI".into()),
                ..Default::default()
            },
        );

        let _ = engine.daily_activity(now);
        let expected_gateway_cost = engine
            .provider_spend("month")
            .into_iter()
            .find(|s| s.provider.id == "gateway")
            .and_then(|s| s.cost)
            .unwrap();
        assert!(expected_gateway_cost > 0.0);

        let plans = engine.limits(now);
        let gateway = plans.iter().find(|p| p.provider == "gateway").expect("gateway plan");
        assert_eq!(gateway.display_name.as_deref(), Some("Work AI"));
        assert_eq!(gateway.windows.len(), 1);
        let budget = gateway.windows[0].budget.expect("budget window");
        assert!((budget[0] - expected_gateway_cost).abs() < 1e-9);
        assert_eq!(budget[1], 2000.0);
        assert!(!gateway.credits);
        // Seats calls must not be folded into gateway's estimated USD spend.
        assert!(budget[0] < 1.0);
    }

    #[test]
    fn non_usd_calls_are_excluded_from_daily_activity_month_spend_and_burn() {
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

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs_f64();
        let ts_iso = chrono::DateTime::from_timestamp(now as i64 - 60, 0)
            .unwrap()
            .to_rfc3339();
        let session_file = paths.codex_home.join(
            "sessions/2026/12/23/rollout-2026-12-23T12-00-00-019d0000-0000-7000-8000-000000000101.jsonl",
        );
        let lines = [
            serde_json::json!({
                "timestamp": ts_iso,
                "type": "session_meta",
                "payload": {
                    "id": "019d0000-0000-7000-8000-000000000101",
                    "model_provider": "gateway"
                }
            }),
            serde_json::json!({
                "timestamp": ts_iso,
                "type": "token_usage_record",
                "payload": {
                    "response_id": "resp-usd-1",
                    "model": "gpt-5.4",
                    "usage": {
                        "input_tokens": 50_000,
                        "cached_input_tokens": 0,
                        "output_tokens": 5_000
                    }
                }
            }),
            serde_json::json!({
                "timestamp": ts_iso,
                "type": "token_usage_record",
                "payload": {
                    "response_id": "resp-seats-1",
                    "model": "seats/gpt-5.4",
                    "usage": {
                        "input_tokens": 500_000,
                        "cached_input_tokens": 0,
                        "output_tokens": 50_000
                    }
                }
            }),
            serde_json::json!({
                "timestamp": ts_iso,
                "type": "token_usage_record",
                "payload": {
                    "response_id": "resp-free-1",
                    "model": "local/unpriced-local-model",
                    "usage": {
                        "input_tokens": 100_000,
                        "cached_input_tokens": 0,
                        "output_tokens": 10_000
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
        engine.provider_overrides.insert("seats/".into(), ProviderOverride {
            billing_mode: Some(providers::BillingMode::Quota), ..Default::default()
        });
        engine.budgets.insert("codex".into(), 1000.0);
        engine.budgets.insert("local/".into(), 500.0);
        engine.provider_overrides.insert(
            "local/".into(),
            ProviderOverride {
                billing_mode: Some(crate::providers::BillingMode::Free),
                ..Default::default()
            },
        );

        let expected_usd = engine
            .provider_spend("today")
            .into_iter()
            .find(|s| s.provider.id == "gateway")
            .and_then(|s| s.cost)
            .unwrap();
        assert!(expected_usd > 0.0);

        let daily = engine.daily_activity(now);
        assert!((daily.summary.total.cost.unwrap() - expected_usd).abs() < 1e-9);
        assert!(!daily.summary.total.partial);
        assert!((daily.hours.iter().sum::<f64>() - expected_usd).abs() < 1e-9);
        assert!((daily.total_burn.recent - expected_usd).abs() < 1e-9);

        let plans = engine.limits(now);
        let codex = plans.iter().find(|p| p.provider == "codex").expect("codex budget");
        let codex_budget = codex.windows[0].budget.expect("codex budget window");
        assert!((codex_budget[0] - expected_usd).abs() < 1e-9);
        // Non-USD provider (Free) must not emit a USD budget window.
        assert!(!plans.iter().any(|p| p.provider == "local/"));
    }

    #[test]
    fn copilot_custom_budget_overrides_live_reading_cap_without_duplicating() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::for_test_home(tmp.path());
        let mut engine = SessionEngine::new(paths, false);
        let now = crate::local_usage::parse_timestamp_str("2026-12-24T12:00:00Z").unwrap();
        engine.copilot_allowed = true;
        engine.copilot_at = now;
        engine.copilot_limits = limits::parse_copilot_user(
            &serde_json::json!({
                "quota_reset_date_utc": "2027-01-01T00:00:00.000Z",
                "quota_snapshots": {
                    "premium_interactions": {
                        "token_based_billing": true,
                        "entitlement": 30000,
                        "credits_used": 21600,
                        "percent_remaining": 28.0,
                        "overage_permitted": true
                    }
                }
            }),
            now,
        );
        engine.budgets.insert("copilot".into(), 240.0);

        let plans = engine.limits(now);
        let copilot_plans: Vec<_> = plans.iter().filter(|p| p.provider == "copilot").collect();
        assert_eq!(copilot_plans.len(), 1);
        let w = &copilot_plans[0].windows[0];
        assert_eq!(w.budget, Some([216.0, 240.0]));
        assert!((w.used - 90.0).abs() < 1e-6);
        assert_eq!(w.level, limits::Level::Critical);
    }
}
