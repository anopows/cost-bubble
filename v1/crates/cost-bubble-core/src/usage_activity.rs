use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde_json::Value;

use crate::codex_sessions;
use crate::local_database::open_read_only;
use crate::local_usage::{
    self, build_hourly_buckets, classify_call_driver, is_reviewer, round_n, select_top_drivers,
    recent_start, CostDriver, SessionHelper, SpendDetail,
};
use crate::paths::AppPaths;
use crate::pricing::{self, PricingCatalog};
use crate::reviewer_records::review_index;

fn delegation_parent_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)<source_thread_id>\s*([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})\s*</source_thread_id>").unwrap()
    })
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

fn make_helper(
    key: &str,
    roles: &[Option<&str>],
    role: Option<&str>,
    model: Option<&str>,
) -> SessionHelper {
    let reviewer = is_reviewer(roles);
    SessionHelper {
        id: key.to_string(),
        reviewer,
        cost: None,
        calls: None,
        role: if !reviewer {
            role.map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| truncate_chars(s, 32))
        } else {
            None
        },
        model: if !reviewer {
            model
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| truncate_chars(s.rsplit('/').next().unwrap_or(s), 28))
        } else {
            None
        },
    }
}

fn clean_agent_path(path: Option<&str>) -> Option<String> {
    let s = path?.trim();
    if s.is_empty() {
        return None;
    }
    let mut parts: Vec<&str> = s
        .trim_matches('/')
        .split('/')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.first().is_some_and(|p| p.eq_ignore_ascii_case("root")) {
        parts.remove(0);
    }
    parts.last().map(|s| (*s).to_string())
}

fn clean_subagent_title(title: Option<&str>) -> Option<String> {
    let text: String = title?.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() || text.starts_with("<codex_delegation>") {
        None
    } else {
        Some(text)
    }
}

#[derive(Default)]
struct ThreadRecord {
    id: String,
    thread_source: Option<String>,
    model: Option<String>,
    source: Option<String>,
    attached_thread_parent_id: Option<String>,
    agent_role: Option<String>,
    agent_nickname: Option<String>,
    agent_path: Option<String>,
    name: Option<String>,
    title: Option<String>,
    rollout_path: Option<String>,
}

fn codex_display_role(
    rec: &ThreadRecord,
    spawn: Option<&serde_json::Map<String, Value>>,
    other_role: Option<&str>,
) -> Option<String> {
    let spawn_path = spawn.and_then(|s| s.get("agent_path")).and_then(Value::as_str);
    let path_slug = clean_agent_path(rec.agent_path.as_deref().or(spawn_path));

    let spawn_role = spawn.and_then(|s| s.get("agent_role")).and_then(Value::as_str);
    let raw_role = rec
        .agent_role
        .as_deref()
        .or(other_role)
        .or(spawn_role);
    let specific_role = raw_role
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("default"))
        .map(str::to_string);

    let spawn_nick = spawn
        .and_then(|s| s.get("agent_nickname"))
        .and_then(Value::as_str);
    let nickname = rec
        .agent_nickname
        .as_deref()
        .or(spawn_nick)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let title = clean_subagent_title(rec.name.as_deref().or(rec.title.as_deref()));

    path_slug
        .or(specific_role)
        .or(title)
        .or(nickname)
        .or_else(|| {
            raw_role
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
}

pub fn codex_helpers(paths: &AppPaths) -> HashMap<String, Vec<SessionHelper>> {
    let Ok(conn) = codex_sessions::connect(&paths.codex_home) else {
        return HashMap::new();
    };
    let mut cols = HashSet::new();
    if let Ok(mut stmt) = conn.prepare("PRAGMA table_info(threads)") {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(1)) {
            for c in rows.flatten() {
                cols.insert(c);
            }
        }
    }
    let all_fields = [
        "id",
        "thread_source",
        "model",
        "source",
        "attached_thread_parent_id",
        "agent_role",
        "agent_nickname",
        "agent_path",
        "name",
        "title",
        "rollout_path",
    ];
    let fields: Vec<&str> = all_fields
        .iter()
        .copied()
        .filter(|c| cols.contains(*c))
        .collect();
    if !fields.contains(&"id") {
        return HashMap::new();
    }

    let mut parents: HashMap<String, String> = HashMap::new();
    let has_edges = conn
        .query_row(
            "select 1 from sqlite_master where name='thread_spawn_edges'",
            [],
            |_| Ok(true),
        )
        .unwrap_or(false);
    if has_edges {
        if let Ok(mut stmt) =
            conn.prepare("select child_thread_id,parent_thread_id from thread_spawn_edges")
        {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                for (child, parent) in rows.flatten() {
                    parents.insert(child, parent);
                }
            }
        }
    }

    let mut groups: HashMap<String, Vec<SessionHelper>> = HashMap::new();
    let mut reviews: HashMap<String, String> = HashMap::new();
    let mut review_parents: HashMap<String, Option<String>> = HashMap::new();

    let sql = format!("select {} from threads", fields.join(","));
    if let Ok(mut stmt) = conn.prepare(&sql) {
        if let Ok(rows) = stmt.query_map([], |r| {
            let mut rec = ThreadRecord::default();
            for (idx, &f) in fields.iter().enumerate() {
                let val: Option<String> = r.get(idx).ok().flatten();
                match f {
                    "id" => rec.id = val.unwrap_or_default(),
                    "thread_source" => rec.thread_source = val,
                    "model" => rec.model = val,
                    "source" => rec.source = val,
                    "attached_thread_parent_id" => rec.attached_thread_parent_id = val,
                    "agent_role" => rec.agent_role = val,
                    "agent_nickname" => rec.agent_nickname = val,
                    "agent_path" => rec.agent_path = val,
                    "name" => rec.name = val,
                    "title" => rec.title = val,
                    "rollout_path" => rec.rollout_path = val,
                    _ => {}
                }
            }
            Ok(rec)
        }) {
            for rec in rows.flatten() {
                if rec.id.is_empty() {
                    continue;
                }
                let key = rec.id.clone();
                let source_str = rec.source.as_deref().unwrap_or("");
                let origin: Value = if source_str.starts_with('{') {
                    serde_json::from_str(source_str).unwrap_or(Value::Null)
                } else {
                    Value::Null
                };
                let sub = origin.get("subagent");
                let other_role = sub.and_then(|v| {
                    v.as_object()
                        .and_then(|o| o.get("other").and_then(Value::as_str))
                        .or_else(|| v.as_str())
                });
                let spawn = sub
                    .and_then(Value::as_object)
                    .and_then(|o| o.get("thread_spawn"))
                    .and_then(Value::as_object);
                let spawn_role = spawn.and_then(|s| s.get("agent_role")).and_then(Value::as_str);
                let display_role = codex_display_role(&rec, spawn, other_role);
                let item = make_helper(
                    &key,
                    &[
                        other_role,
                        rec.thread_source.as_deref(),
                        rec.model.as_deref(),
                        rec.agent_role.as_deref(),
                        spawn_role,
                    ],
                    display_role.as_deref(),
                    rec.model.as_deref(),
                );
                let mut parent = parents
                    .get(&key)
                    .cloned()
                    .or_else(|| rec.attached_thread_parent_id.clone().filter(|s| !s.is_empty()))
                    .or_else(|| {
                        spawn
                            .and_then(|s| s.get("parent_thread_id"))
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                    });
                if parent.is_none() && rec.thread_source.as_deref() == Some("subagent") {
                    if let Some(title) = rec.title.as_deref() {
                        let stripped = title.trim_start();
                        if stripped.starts_with("<codex_delegation>") {
                            if let Some(caps) = delegation_parent_re().captures(stripped) {
                                parent = Some(caps[1].to_lowercase());
                            }
                        }
                    }
                }
                if item.reviewer {
                    if let Some(rpath) = rec.rollout_path.filter(|s| !s.is_empty()) {
                        reviews.insert(key.clone(), rpath);
                        review_parents.insert(key, parent);
                        continue;
                    }
                }
                if let Some(p) = parent {
                    if p != key {
                        groups.entry(p).or_default().push(item);
                    }
                }
            }
        }
    }

    let index = review_index(&reviews, &paths.review_index_path());
    for key in reviews.keys() {
        let rec = index.get(key);
        let parent = review_parents
            .get(key)
            .and_then(|p| p.clone())
            .or_else(|| rec.and_then(|r| r.parent.clone()));
        if let Some(p) = parent {
            if p != *key {
                let mut item = make_helper(key, &[Some("guardian")], None, None);
                if let Some(r) = rec {
                    item.calls = Some(r.calls);
                }
                groups.entry(p).or_default().push(item);
            }
        }
    }

    groups
}

pub fn agy_helpers(db_path: &Path) -> HashMap<String, Vec<SessionHelper>> {
    let Ok(db) = open_read_only(db_path) else {
        return HashMap::new();
    };
    let mut cols = HashSet::new();
    if let Ok(mut stmt) = db.prepare("pragma table_info(conversation_summaries)") {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(1)) {
            for c in rows.flatten() {
                cols.insert(c);
            }
        }
    }
    let role_col = if cols.contains("agent_name") {
        "agent_name"
    } else {
        "NULL"
    };
    let title_col = if cols.contains("title") {
        "title"
    } else {
        "NULL"
    };
    let sql = format!(
        "select parent_conversation_id, conversation_id, {role_col}, {title_col}, source from conversation_summaries where coalesce(parent_conversation_id,'') != ''"
    );
    let mut groups: HashMap<String, Vec<SessionHelper>> = HashMap::new();
    if let Ok(mut stmt) = db.prepare(&sql) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        }) {
            for (parent, key, agent, label, source) in rows.flatten() {
                if parent != key {
                    let display = agent
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .or_else(|| label.as_deref().map(str::trim).filter(|s| !s.is_empty()));
                    let item = make_helper(
                        &key,
                        &[agent.as_deref(), source.as_deref()],
                        display,
                        None,
                    );
                    groups.entry(parent).or_default().push(item);
                }
            }
        }
    }
    groups
}

pub fn claude_helpers(paths: &AppPaths) -> HashMap<String, Vec<SessionHelper>> {
    let (_, subagents) = local_usage::claude_session_files(paths);
    let mut groups: HashMap<String, Vec<SessionHelper>> = HashMap::new();
    for (session, transcripts) in subagents {
        for transcript in transcripts {
            let meta_path = transcript.with_extension("meta.json");
            let agent_type = fs::read(meta_path)
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                .and_then(|v| {
                    v.get("agentType")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                });
            let stem = transcript
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            groups.entry(session.clone()).or_default().push(make_helper(
                stem,
                &[agent_type.as_deref()],
                agent_type.as_deref(),
                None,
            ));
        }
    }
    groups
}

pub fn descendants(
    groups: &HashMap<String, Vec<SessionHelper>>,
    root: &str,
) -> Vec<SessionHelper> {
    let mut seen = HashSet::new();
    seen.insert(root.to_string());
    let mut pending: Vec<SessionHelper> = groups.get(root).cloned().unwrap_or_default();
    let mut result = Vec::new();
    while let Some(item) = pending.pop() {
        if !seen.insert(item.id.clone()) {
            continue;
        }
        if let Some(children) = groups.get(&item.id) {
            pending.extend(children.iter().cloned());
        }
        result.push(item);
    }
    result.sort_by(|a, b| a.id.cmp(&b.id));
    result
}

pub fn overview(
    provider: &str,
    paths: &AppPaths,
    now: Option<f64>,
    metadata_only: bool,
    catalog: &PricingCatalog,
    cache_path: Option<&Path>,
) -> HashMap<String, SpendDetail> {
    let mut groups = match provider {
        "t3code" => crate::t3_sessions::index(paths).helpers.clone(),
        "codex" => codex_helpers(paths),
        "antigravity" => agy_helpers(&paths.antigravity_summaries_db()),
        "claude" => {
            return claude_helpers(paths)
                .into_iter()
                .map(|(k, items)| {
                    (
                        k,
                        SpendDetail {
                            helpers: Some(items),
                            ..Default::default()
                        },
                    )
                })
                .collect();
        }
        _ => return HashMap::new(),
    };

    if metadata_only {
        return groups
            .keys()
            .map(|k| {
                (
                    k.clone(),
                    SpendDetail {
                        helpers: Some(descendants(&groups, k)),
                        ..Default::default()
                    },
                )
            })
            .collect();
    }

    // Keep native Claude helpers as leaves in the activity tree. Their calls
    // already belong to the parent's direct ledger total. A slash cannot occur
    // in a real T3 thread ID, so folding cannot add their costs a second time.
    let mut calls_by_session = HashMap::new();
    let mut native_helpers = HashSet::new();
    for (session, data) in crate::t3_usage::Ledger::read(paths, cache_path, Some(provider))
        .into_sessions(provider)
    {
        for (path, calls) in data.helpers {
            if calls.is_empty() {
                continue;
            }
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let id = format!("{session}/claude/{stem}");
            let role = local_usage::claude_helper_role(&path);
            groups.entry(session.clone()).or_default().push(make_helper(
                &id, &[role.as_deref()], role.as_deref(), None,
            ));
            native_helpers.insert(id.clone());
            calls_by_session.entry(id).or_insert_with(Vec::new).extend(calls);
        }
        calls_by_session.insert(session, data.main);
    }
    // A successfully scanned guardian with no remaining calls adds no
    // usage. Keep reviewers with unknown pricing or an unreadable source.
    let empty: HashSet<_> = calls_by_session.iter()
        .filter(|(_, calls)| calls.is_empty()).map(|(id, _)| id.clone()).collect();
    let mut events: HashMap<String, Vec<(f64, f64)>> = HashMap::new();
    let mut own_splits: HashMap<String, Vec<(f64, f64, f64, f64, f64)>> = HashMap::new();
    let mut own_drivers: HashMap<String, Vec<CostDriver>> = HashMap::new();
    let mut counts: HashMap<String, i64> = HashMap::new();
    let mut priced_counts: HashMap<String, i64> = HashMap::new();
    let mut priced_totals: HashMap<String, f64> = HashMap::new();
    let mut latest_ts: HashMap<String, f64> = HashMap::new();
    let mut models: HashMap<String, String> = HashMap::new();

    for (session, mut calls) in calls_by_session {
        calls.sort_by(|a, b| a.ts.partial_cmp(&b.ts).unwrap_or(std::cmp::Ordering::Equal));
        for call in calls {
            if call.estimated {
                continue;
            }
            *counts.entry(session.clone()).or_insert(0) += 1;
            if !call.model.is_empty() {
                let short = call.model.rsplit('/').next().unwrap_or(&call.model);
                models.insert(session.clone(), truncate_chars(short, 28));
            }
            if let Some(split) = pricing::cost_split(
                Some(&call.model),
                call.input,
                call.output,
                call.cr,
                call.cw,
                call.cw1h,
                &call.speed,
                catalog,
            ) {
                let (cost_usd, unc_c, cac_c, out_c) = split;
                if cost_usd.is_finite() && cost_usd >= 0.0 {
                    *priced_counts.entry(session.clone()).or_insert(0) += 1;
                    *priced_totals.entry(session.clone()).or_insert(0.0) += cost_usd;
                    own_drivers
                        .entry(session.clone())
                        .or_default()
                        .push(classify_call_driver(&call, split, catalog));
                    if let Some(stamp) = call.ts {
                        events.entry(session.clone()).or_default().push((stamp, cost_usd));
                        own_splits
                            .entry(session.clone())
                            .or_default()
                            .push((stamp, unc_c, cac_c, out_c, 0.0));
                        latest_ts
                            .entry(session.clone())
                            .and_modify(|prev| *prev = prev.max(stamp))
                            .or_insert(stamp);
                    }
                }
            }
        }
    }

    let now_ts = now.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    });
    let since = recent_start(Some(now_ts));
    let mut all_sessions: HashSet<String> = groups.keys().cloned().collect();
    all_sessions.extend(events.keys().filter(|k| !native_helpers.contains(*k)).cloned());

    let mut result = HashMap::new();
    for session in all_sessions {
        let mut children = descendants(&groups, &session);
        if provider == "codex" {
            children.retain(|child| !child.reviewer || !empty.contains(&child.id));
        }
        let own = events.get(&session).cloned().unwrap_or_default();
        let mut combined = own.clone();
        let mut combined_splits = own_splits.get(&session).cloned().unwrap_or_default();
        let mut lifetime_drivers = own_drivers.get(&session).cloned().unwrap_or_default();
        let mut recent_drivers: Vec<CostDriver> = lifetime_drivers
            .iter()
            .filter(|d| d.ts.is_some_and(|t| t >= since))
            .cloned()
            .collect();

        for child in &mut children {
            let detail = events.get(&child.id).cloned().unwrap_or_default();
            combined.extend(detail.iter().copied());
            let mut child_recent_cost = 0.0;
            let mut child_recent_ts: Option<f64> = None;
            for (ts, cost_usd) in detail {
                combined_splits.push((ts, 0.0, 0.0, 0.0, cost_usd));
                if ts >= since {
                    child_recent_cost += cost_usd;
                    child_recent_ts = Some(child_recent_ts.map_or(ts, |p| p.max(ts)));
                }
            }
            if !child.reviewer && child.model.is_none() {
                if let Some(m) = models.get(&child.id) {
                    child.model = Some(m.clone());
                }
            }
            if let Some(&cnt) = counts.get(&child.id) {
                if cnt > 0 {
                    child.calls = Some(cnt);
                    if priced_counts.get(&child.id).copied().unwrap_or(0) > 0 {
                        let c_cost = priced_totals.get(&child.id).copied().unwrap_or(0.0);
                        child.cost = Some(c_cost);
                        if !child.reviewer && c_cost > 0.0 {
                            let lbl = format!(
                                "Subagent · {}",
                                child.role.as_deref().unwrap_or("helper")
                            );
                            lifetime_drivers.push(CostDriver {
                                ts: latest_ts.get(&child.id).copied(),
                                cost: round_n(c_cost, 5),
                                kind: "subagent".to_string(),
                                label: lbl.clone(),
                            });
                            if child_recent_cost > 0.0 && child_recent_ts.is_some() {
                                recent_drivers.push(CostDriver {
                                    ts: child_recent_ts,
                                    cost: round_n(child_recent_cost, 5),
                                    kind: "subagent".to_string(),
                                    label: lbl,
                                });
                            }
                        }
                    }
                }
            }
        }

        let mut record = SpendDetail::default();
        if !combined.is_empty() {
            combined.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            record.recent = Some(
                combined
                    .iter()
                    .filter(|&&(stamp, cost)| stamp > now_ts - 3600.0 && stamp <= now_ts + 60.0 && cost > 0.0)
                    .map(|&(stamp, cost)| [stamp, cost])
                    .collect(),
            );
        }
        record.helpers = Some(children);
        let buckets = build_hourly_buckets(&combined_splits, now_ts);
        if !buckets.is_empty() {
            record.buckets = Some(buckets);
        }
        let drivers = select_top_drivers(&recent_drivers, now_ts, 3, Some(&lifetime_drivers));
        if !drivers.is_empty() {
            record.drivers = Some(drivers);
        }
        if !own.is_empty() {
            let mut ordered_own = own;
            ordered_own.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            let costs: Vec<f64> = ordered_own.iter().map(|(_, c)| *c).collect();
            let sum: f64 = costs.iter().sum();
            let peak = costs.iter().copied().fold(0.0f64, f64::max);
            let last = *costs.last().unwrap();
            let start = costs.len().saturating_sub(12);
            record.average = Some(sum / costs.len() as f64);
            record.peak = Some(peak);
            record.last = Some(last);
            record.unit = Some("requests".to_string());
            record.turns = Some(costs[start..].iter().map(|c| round_n(*c, 5)).collect());
        }
        result.insert(session, record);
    }

    result
}
