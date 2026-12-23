//! Local T3 projections. App thread IDs are opaque keys, never filesystem paths.
use crate::local_database::open_read_only;
use crate::local_usage::{file_signature, parse_timestamp_str};
use crate::{AppPaths, RecentChat, SessionHelper, TokenDetail};
use rusqlite::{Connection, Row};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub const PROVIDER: &str = "t3code";
pub const DISPLAY_NAME: &str = "T3 Code";

pub fn valid_thread_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 512
        && id != "."
        && id != ".."
        && !id
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '/' | '\\'))
}

pub fn environment_id(paths: &AppPaths) -> Option<String> {
    let id = std::fs::read_to_string(paths.t3_userdata().join("environment-id")).ok()?;
    let id = id.trim();
    (!id.is_empty()).then(|| id.to_owned())
}

#[derive(Clone, Debug)]
pub struct Thread {
    pub id: String,
    pub title: String,
    pub project_title: Option<String>,
    pub updated: Option<f64>,
    pub imported: bool,
    pub archived: bool,
    pub active_provider_thread_id: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct Turn {
    pub started: Option<f64>,
    pub id: Option<String>,
    pub native: Option<String>,
    pub model: Option<String>,
    pub usage: Value,
    pub time: Option<f64>,
    ordinal: i64,
    pub executed: bool,
}

#[derive(Debug)]
pub(crate) struct ProviderThread {
    pub thread: String,
    pub driver: &'static str,
    pub native: Option<String>,
    pub attempts: Vec<String>,
    pub turns: Vec<Turn>,
    context: Value,
    updated: Option<f64>,
}

#[derive(Default)]
pub struct Index {
    pub threads: HashMap<String, Thread>,
    pub helpers: HashMap<String, Vec<SessionHelper>>,
    pub(crate) providers: HashMap<String, ProviderThread>,
    pub(crate) unresolved: Vec<(String, Option<f64>)>,
}

fn text(row: &Row, key: &str) -> Option<String> {
    row.get::<_, String>(key)
        .ok()
        .filter(|s| !s.trim().is_empty())
}

fn timestamp(row: &Row, key: &str, fallback: &Value) -> Option<f64> {
    text(row, key)
        .or_else(|| string(fallback))
        .and_then(|s| parse_timestamp_str(&s))
}

fn payload(row: &Row) -> Value {
    text(row, "payload_json")
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn string(v: &Value) -> Option<String> {
    v.as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
}

// T3 assigns native IDs before the first call. Keep those IDs for ownership,
// but only require billing evidence once the execution is no longer active.
fn requires_evidence(row: &Row, p: &Value, has_execution_data: bool) -> bool {
    let status = text(row, "status").or_else(|| string(&p["status"]));
    match status.as_deref() {
        Some("running" | "pending" | "queued") => false,
        Some("completed") => true,
        _ => has_execution_data,
    }
}

fn driver(name: &str) -> Option<&'static str> {
    match name {
        "codex" => Some("codex"),
        "antigravity" => Some("antigravity"),
        "claudeAgent" | "claude" => Some("claude"),
        _ => None,
    }
}

// A projection may not exist yet. Look up columns by name to tolerate older schemas.
fn rows(db: &Connection, table: &str, mut visit: impl FnMut(&Row) -> Option<()>) {
    let Ok(mut stmt) = db.prepare(&format!("SELECT * FROM {table}")) else {
        return;
    };
    let Ok(mut iter) = stmt.query([]) else { return };
    while let Ok(Some(row)) = iter.next() {
        visit(row);
    }
}

struct CachedIndex {
    path: PathBuf,
    signature: Vec<u64>,
    index: Arc<Index>,
}

pub fn index(paths: &AppPaths) -> Arc<Index> {
    static CACHE: Mutex<Option<CachedIndex>> = Mutex::new(None);
    let path = paths.t3_state_db();
    let Ok(signature) = file_signature(&path) else {
        return Arc::default();
    };
    if let Ok(cache) = CACHE.lock() {
        if let Some(c) = cache
            .as_ref()
            .filter(|c| c.path == path && c.signature == signature)
        {
            return Arc::clone(&c.index);
        }
    }
    let Ok(db) = open_read_only(&path) else {
        return Arc::default();
    };
    if db.execute_batch("PRAGMA query_only=ON; BEGIN").is_err() {
        return Arc::default();
    }
    let index = Arc::new(Index::read(&db));
    if file_signature(&path).ok().as_ref() == Some(&signature) {
        if let Ok(mut cache) = CACHE.lock() {
            *cache = Some(CachedIndex {
                path,
                signature,
                index: Arc::clone(&index),
            });
        }
    }
    index
}

impl Index {
    fn read(db: &Connection) -> Self {
        let mut result = Self::default();
        let mut projects = HashMap::new();
        rows(db, "projection_projects", |r| {
            projects.insert(text(r, "project_id")?, text(r, "title")?);
            Some(())
        });
        let mut parents = HashMap::new();
        rows(db, "orchestration_v2_projection_threads", |r| {
            let id = text(r, "thread_id").filter(|s| valid_thread_id(s))?;
            let p = payload(r);
            if r.get_ref("deleted_at")
                .is_ok_and(|v| !matches!(v, rusqlite::types::ValueRef::Null))
                || !p["deletedAt"].is_null()
            {
                return None;
            }
            if p["lineage"]["relationshipToParent"] == "subagent" {
                if let Some(parent) = string(&p["lineage"]["parentThreadId"]) {
                    parents.insert(id.clone(), parent);
                }
            }
            result.threads.insert(
                id.clone(),
                Thread {
                    title: text(r, "title")
                        .or_else(|| string(&p["title"]))
                        .unwrap_or_default(),
                    project_title: text(r, "project_id").and_then(|k| projects.get(&k).cloned()),
                    active_provider_thread_id: text(r, "active_provider_thread_id")
                        .or_else(|| string(&p["activeProviderThreadId"])),
                    updated: text(r, "updated_at").and_then(|s| parse_timestamp_str(&s)),
                    imported: id.starts_with("import:codex:") || !p["historyOrigin"].is_null(),
                    archived: text(r, "archived_at").is_some() || !p["archivedAt"].is_null(),
                    id,
                },
            );
            Some(())
        });
        rows(db, "orchestration_v2_projection_subagents", |r| {
            parents.insert(text(r, "child_thread_id")?, text(r, "thread_id")?);
            Some(())
        });
        for (child, parent) in parents {
            if child == parent || !result.threads.contains_key(&parent) {
                continue;
            }
            let Some(t) = result.threads.get(&child) else {
                continue;
            };
            result
                .helpers
                .entry(parent)
                .or_default()
                .push(SessionHelper {
                    id: child,
                    reviewer: false,
                    role: Some(t.title.chars().take(48).collect()),
                    model: None,
                    calls: None,
                    cost: None,
                });
        }
        let mut runtime = HashMap::new();
        rows(db, "provider_session_runtime", |r| {
            let cursor: Value = serde_json::from_str(&text(r, "resume_cursor_json")?).ok()?;
            runtime.insert(
                text(r, "thread_id")?,
                (text(r, "provider_name"), string(&cursor["threadId"])?),
            );
            Some(())
        });
        rows(db, "orchestration_v2_projection_provider_threads", |r| {
            let p = payload(r);
            let thread = text(r, "thread_id")?;
            result.threads.get(&thread)?;
            let key = text(r, "provider_thread_id")?;
            let driver = text(r, "driver")
                .or_else(|| string(&p["driver"]))
                .or_else(|| text(r, "provider"))
                .as_deref()
                .and_then(driver)?;
            let native = string(&p["nativeThreadRef"]["nativeId"]).or_else(|| {
                let (name, id) = runtime.get(&thread)?;
                (name
                    .as_deref()
                    .is_none_or(|n| self::driver(n) == Some(driver)))
                .then(|| id.clone())
            });
            result.providers.insert(
                key,
                ProviderThread {
                    thread,
                    driver,
                    native,
                    attempts: Vec::new(),
                    turns: Vec::new(),
                    context: p["contextUsage"].clone(),
                    updated: text(r, "updated_at").and_then(|s| parse_timestamp_str(&s)),
                },
            );
            Some(())
        });
        // Keep execution intervals separate even when retries reuse the same session.
        let mut attempts = HashMap::new();
        let mut covered = HashSet::new();
        rows(db, "orchestration_v2_projection_run_attempts", |r| {
            let p = payload(r);
            let key = text(r, "provider_thread_id")?;
            let pt = result.providers.get_mut(&key)?;
            let native = string(&p["nativeThreadId"]);
            if let Some(id) = &native {
                if !pt.attempts.contains(id) {
                    pt.attempts.push(id.clone());
                }
            }
            let executed = requires_evidence(r, &p, native.is_some());
            if native.is_some() || executed {
                let started = timestamp(r, "started_at", &p["startedAt"]);
                let time = timestamp(r, "completed_at", &p["completedAt"]);
                let attempt = Turn {
                    native: native.or_else(|| pt.native.clone()),
                    started,
                    time,
                    executed,
                    ..Default::default()
                };
                if let Some(id) = text(r, "attempt_id").or_else(|| text(r, "run_attempt_id")) {
                    attempts.insert((key, id), attempt);
                } else {
                    pt.turns.push(attempt);
                }
            }
            Some(())
        });
        rows(db, "orchestration_v2_projection_provider_turns", |r| {
            let p = payload(r);
            let started = timestamp(r, "started_at", &p["startedAt"]);
            let time = timestamp(r, "completed_at", &p["completedAt"]).or_else(|| {
                string(&p["tokenUsage"]["updatedAt"]).and_then(|s| parse_timestamp_str(&s))
            });
            // Local commands such as /compact run inside the client. Claude Code
            // writes no billing record for them, so there is nothing to wait for.
            let local = p["turnTokenUsage"]["localCommand"].as_bool() == Some(true);
            let executed = !local && requires_evidence(
                r,
                &p,
                !p["turnTokenUsage"].is_null()
                    || !p["tokenUsage"].is_null()
                    || !p["nativeTurnRef"]["nativeId"].is_null(),
            );
            let Some(pt) = text(r, "provider_thread_id").and_then(|k| result.providers.get_mut(&k))
            else {
                let id = text(r, "thread_id")?;
                if executed && result.threads.contains_key(&id) {
                    result.unresolved.push((id, time.or(started)));
                }
                return None;
            };
            let attempt = text(r, "provider_thread_id")
                .zip(text(r, "run_attempt_id"))
                .and_then(|key| {
                    let attempt = attempts.get(&key)?;
                    if executed || local {
                        covered.insert(key);
                    }
                    Some(attempt)
                });
            let started = started.or_else(|| attempt.and_then(|a| a.started));
            pt.turns.push(Turn {
                id: string(&p["nativeTurnRef"]["nativeId"]),
                native: attempt
                    .and_then(|a| a.native.clone())
                    .or_else(|| pt.native.clone()),
                started,
                time: time.or_else(|| attempt.and_then(|a| a.time)).or(started),
                executed,
                ordinal: r.get("ordinal").unwrap_or_default(),
                model: string(&p["model"]).or_else(|| string(&p["turnTokenUsage"]["models"][0])),
                usage: p["tokenUsage"].clone(),
            });
            Some(())
        });
        for (key, attempt) in attempts {
            if !covered.contains(&key) {
                result
                    .providers
                    .get_mut(&key.0)
                    .unwrap()
                    .turns
                    .push(attempt);
            }
        }
        for pt in result.providers.values_mut() {
            pt.turns.sort_by(|a, b| {
                a.ordinal.cmp(&b.ordinal).then_with(|| {
                    a.time
                        .partial_cmp(&b.time)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
            });
        }
        result
    }

    pub fn thread(&self, id: &str) -> Option<&Thread> {
        self.threads.get(id)
    }

    pub fn by_title(&self, title: &str) -> Option<&Thread> {
        let title = title.trim();
        let mut matches = self.threads.values().filter(|t| {
            if t.title.is_empty() {
                return false;
            }
            if title == t.title {
                return true;
            }
            let Some(project) = &t.project_title else {
                return false;
            };
            let suffix = format!("{} - {project}", t.title);
            title == format!("{project} / {}", t.title)
                || title == suffix
                || title
                    .strip_suffix(&suffix)
                    .and_then(|p| p.strip_suffix(": "))
                    .is_some_and(|s| {
                        !s.is_empty()
                            && s.len() <= 32
                            && s.chars().all(|c| c.is_alphabetic() || c == ' ')
                    })
        });
        let one = matches.next()?;
        matches.next().is_none().then_some(one)
    }

    pub fn recent(&self, limit: usize, extra: &HashSet<String>) -> Vec<RecentChat> {
        let children: HashSet<_> = self.helpers.values().flatten().map(|h| &h.id).collect();
        let mut threads: Vec<_> = self.threads.values().collect();
        threads.sort_by(|a, b| {
            b.updated
                .partial_cmp(&a.updated)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.id.cmp(&b.id))
        });
        let mut recent = 0;
        threads
            .into_iter()
            .filter(|t| {
                if recent < limit && !t.archived && !children.contains(&t.id) {
                    recent += 1;
                    true
                } else {
                    extra.contains(&t.id)
                }
            })
            .map(|t| RecentChat {
                id: t.id.clone(),
                title: t.title.clone(),
                updated: t.updated,
                route: Some(t.id.clone()),
            })
            .collect()
    }

    pub fn child_session_ids(&self, root: &str) -> Vec<String> {
        crate::usage_activity::descendants(&self.helpers, root)
            .into_iter()
            .map(|h| h.id)
            .collect()
    }

    pub(crate) fn active(&self, id: &str) -> Option<&ProviderThread> {
        let t = self.thread(id)?;
        if let Some(key) = &t.active_provider_thread_id {
            return self.providers.get(key).filter(|pt| pt.thread == id);
        }
        self.providers
            .values()
            .filter(|p| p.thread == id)
            .max_by(|a, b| {
                a.updated
                    .partial_cmp(&b.updated)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    }
}

impl ProviderThread {
    pub fn context_detail(&self) -> TokenDetail {
        let turns = || self.turns.iter().rev();
        let number = |name: &str| {
            self.context[name]
                .as_i64()
                .or_else(|| turns().find_map(|t| t.usage[name].as_i64()))
        };
        let context = number("usedTokens").filter(|v| *v >= 0);
        let cached_input = turns()
            .find(|t| t.usage["usedTokens"].as_i64() == context)
            .and_then(|t| t.usage["cachedInputTokens"].as_i64())
            .filter(|v| *v >= 0 && Some(*v) <= context);
        TokenDetail {
            context,
            context_window: number("maxTokens").filter(|v| *v > 0),
            model: turns().find_map(|t| t.model.clone()),
            cached_input,
            fresh_input: context.zip(cached_input).map(|(a, b)| a - b),
            ..Default::default()
        }
    }
}
