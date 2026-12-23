//! Partition native billing records before computing app totals or folding descendants.
use crate::limits::{burn, Burn};
use crate::local_usage::{self, CallRecord, UsageReader};
use crate::pricing::PricingCatalog;
use crate::providers::{BillingMode, ProviderRegistry};
use crate::t3_sessions::{self, Index, PROVIDER};
use crate::{antigravity_context, AppPaths, DailySummary, DailyTotal, SessionHelper, Usage};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const APPS: [&str; 4] = ["codex", "claude", "antigravity", PROVIDER];

pub struct DailyActivity {
    pub summary: DailySummary,
    /// Direct session usage. Fold descendants only for displaying parent rows.
    pub sessions: HashMap<&'static str, HashMap<String, Usage>>,
    /// Rolling hours, oldest first and ending now.
    pub hours: [f64; 24],
    pub burn: HashMap<&'static str, Burn>,
    pub total_burn: Burn,
}

#[derive(Default)]
pub(crate) struct Session {
    pub main: Vec<CallRecord>,
    pub helpers: Vec<(PathBuf, Vec<CallRecord>)>,
    unresolved: Vec<Option<f64>>,
    codex_turns: HashSet<String>,
    evidence: HashMap<&'static str, HashMap<String, Vec<f64>>>,
}

impl Session {
    // Only main calls can establish execution. Reserve identified Codex calls for
    // their projected turn so they cannot also satisfy a different, ID-less turn.
    fn record(&mut self, driver: &'static str, sid: &str, call: CallRecord, owners: &Ownership) {
        if call.t3_thread_id.is_some() && !call.estimated {
            if let Some(id) = call
                .turn_id
                .as_ref()
                .filter(|id| driver == "codex" && owners.turns.contains_key(*id))
            {
                self.codex_turns.insert(id.clone());
            } else if let Some(ts) = call.ts {
                self.evidence
                    .entry(driver)
                    .or_default()
                    .entry(sid.to_lowercase())
                    .or_default()
                    .push(ts);
            }
        }
        self.main.push(call);
    }

    fn covers(&mut self, driver: &str, turn: &t3_sessions::Turn) -> bool {
        if driver == "codex" {
            if let Some(id) = &turn.id {
                return self.codex_turns.remove(id);
            }
        }
        let Some(end) = turn.time.or(turn.started) else {
            return false;
        };
        let start = turn.started.unwrap_or(end);
        let Some(times) = turn
            .native
            .as_ref()
            .and_then(|id| self.evidence.get_mut(driver)?.get_mut(&id.to_lowercase()))
        else {
            return false;
        };
        // A single timestamp proves only that instant. Never reuse a call, even
        // for two attempts with coincident execution windows.
        let Some(i) = times.iter().position(|&ts| start <= ts && ts <= end) else {
            return false;
        };
        times.swap_remove(i);
        true
    }

    fn summary(
        &self,
        start: Option<f64>,
        catalog: &PricingCatalog,
        hours: Option<&mut [f64; 24]>,
    ) -> Option<Usage> {
        let mut agents = Vec::new();
        let mut subs = Vec::new();
        for (path, calls) in &self.helpers {
            if let Some(u) = local_usage::summarize_calls(calls, catalog, start, None, None) {
                agents.push(SessionHelper {
                    id: path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    role: local_usage::claude_helper_role(path),
                    model: u.latest.map(|p| p.model),
                    reviewer: false,
                    cost: u.cost,
                    calls: u.calls,
                });
                subs.extend_from_slice(calls);
            }
        }
        let mut usage =
            local_usage::summarize_calls(&self.main, catalog, start, Some(&subs), hours);
        if self
            .unresolved
            .iter()
            .any(|ts| start.is_none_or(|s| ts.is_none_or(|t| t >= s)))
        {
            let u = usage.get_or_insert_with(Usage::default);
            // Distinguish an unresolved main execution from an absent parent during folding.
            u.unresolved = true;
            u.partial_cost = u.cost.map(|_| true);
        }
        let mut u = usage?;
        u.agents = agents;
        Some(u)
    }
}

#[derive(Default)]
pub(crate) struct Ledger {
    apps: HashMap<&'static str, HashMap<String, Session>>,
}

#[derive(Default)]
struct Ownership {
    // Native session IDs are scoped to a driver. Codex turn IDs override session ownership.
    sessions: HashMap<&'static str, HashMap<String, String>>,
    imported: HashMap<String, String>,
    turns: HashMap<String, String>,
}

impl Ownership {
    fn new(index: &Index) -> Self {
        let mut owners = Self::default();
        let mut providers: Vec<_> = index.providers.iter().collect();
        providers.sort_by_key(|(id, _)| *id);
        for (_, pt) in providers {
            let imported = pt.driver == "codex" && index.threads[&pt.thread].imported;
            for turn in &pt.turns {
                if pt.driver == "codex" {
                    if let Some(id) = &turn.id {
                        owners.turns.insert(id.clone(), pt.thread.clone());
                    }
                }
            }
            // A stale provider reference must not claim a different session when
            // an attempt supplies a native ID. Null-attempt turns retain their own fallback.
            let fallback = pt.native.iter().filter(|_| pt.attempts.is_empty());
            for id in pt
                .attempts
                .iter()
                .chain(fallback)
                .chain(pt.turns.iter().filter_map(|t| t.native.as_ref()))
            {
                let target = if imported {
                    &mut owners.imported
                } else {
                    owners.sessions.entry(pt.driver).or_default()
                };
                target.insert(id.to_lowercase(), pt.thread.clone());
            }
        }
        owners
    }

    fn owner(&self, driver: &str, id: &str) -> Option<&String> {
        self.sessions.get(driver)?.get(&id.to_lowercase())
    }
}

fn files(root: &Path, extension: &str) -> Vec<PathBuf> {
    let mut paths: Vec<_> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == extension) && p.is_file())
        .collect();
    paths.sort();
    paths
}

// ID-less samples mirror rollout occurrences, not a set of unique calls.
#[derive(Hash, Eq, PartialEq)]
struct SampleKey {
    session: String,
    turn: Option<String>,
    timestamp: Option<u64>,
    model: String,
    tokens: [i64; 5],
}

impl SampleKey {
    fn new(sid: &str, c: &CallRecord) -> Self {
        Self {
            session: sid.to_owned(),
            turn: c.turn_id.clone(),
            timestamp: c.ts.map(f64::to_bits),
            model: c.model.clone(),
            tokens: [c.input, c.output, c.cr, c.cw, c.cw1h],
        }
    }
}

impl Ledger {
    pub fn into_sessions(mut self, provider: &str) -> HashMap<String, Session> {
        self.apps.remove(provider).unwrap_or_default()
    }

    fn session(&mut self, driver: &'static str, sid: &str, owner: Option<&str>) -> &mut Session {
        let (app, id) = owner.map_or((driver, sid), |o| (PROVIDER, o));
        self.apps
            .entry(app)
            .or_default()
            .entry(id.to_owned())
            .or_default()
    }

    pub fn read(
        paths: &AppPaths,
        cache: Option<&Path>,
        filter: Option<&str>,
        registry: &ProviderRegistry,
    ) -> Self {
        let index = t3_sessions::index(paths);
        let owners = Ownership::new(&index);
        let mut ledger = Self::default();
        let mut reader = UsageReader::new(paths, cache);
        let needs = |driver| filter.is_none() || filter == Some(driver) || filter == Some(PROVIDER);
        if needs("codex") {
            ledger.codex(paths, &mut reader, &owners);
        }
        if needs("claude") && (filter != Some(PROVIDER) || owners.sessions.contains_key("claude")) {
            ledger.claude(paths, &mut reader, &owners);
        }
        if needs("antigravity") {
            ledger.antigravity(paths, &mut reader, &owners);
        }
        reader.finish();
        if needs(PROVIDER) {
            ledger.check_turns(&index);
        }
        ledger.assign(registry);
        ledger
    }

    /// Decide once who bills each call, so that every total and chart agrees.
    fn assign(&mut self, registry: &ProviderRegistry) {
        // Neighbouring calls nearly always share a provider and model.
        let mut last: Option<(String, Option<String>, String)> = None;
        let mut owner: (std::sync::Arc<str>, BillingMode) = ("".into(), BillingMode::default());
        let calls = self.apps.values_mut().flat_map(|m| m.values_mut())
            .flat_map(|s| s.main.iter_mut().chain(s.helpers.iter_mut().flat_map(|(_, calls)| calls)));
        for c in calls {
            if !last.as_ref().is_some_and(|(app, upstream, model)| {
                *app == c.billing_provider && *upstream == c.upstream_provider && *model == c.model
            }) {
                let info = registry.resolve_call(&c.billing_provider, c.upstream_provider.as_deref(), &c.model);
                owner = (info.id.into(), info.billing_mode);
                last = Some((c.billing_provider.clone(), c.upstream_provider.clone(), c.model.clone()));
            }
            c.provider_id = Some(owner.0.clone());
            c.billing = owner.1;
        }
    }

    fn codex(&mut self, paths: &AppPaths, reader: &mut UsageReader, owners: &Ownership) {
        let mut sources: Vec<_> = local_usage::codex_sources(&paths.codex_home)
            .into_iter()
            .collect();
        sources.sort_by(|a, b| a.0.cmp(&b.0));
        let mut seen = HashSet::new();
        // Supplementary records are always T3-owned, even for an imported session.
        let mut samples = Vec::new();
        for dir in std::fs::read_dir(paths.t3_codex_samples())
            .into_iter()
            .flatten()
            .flatten()
        {
            samples.extend(files(&dir.path(), "jsonl"));
        }
        samples.sort();
        let mut sample_owners = HashMap::new();
        let mut unmatched: HashMap<SampleKey, Vec<usize>> = HashMap::new();
        let mut supplemental = Vec::new();
        for path in samples {
            let fallback = path.file_stem().and_then(|s| s.to_str());
            let Some((Some(sid), calls)) = reader.read(&path, || {
                local_usage::scan_codex_file(&path, fallback, None).ok()
            }) else {
                continue;
            };
            for mut call in calls {
                let owner = call
                    .turn_id
                    .as_ref()
                    .and_then(|t| owners.turns.get(t))
                    .or_else(|| owners.owner("codex", &sid))
                    .or_else(|| owners.imported.get(&sid))
                    .cloned()
                    .unwrap_or_else(|| format!("t3:codex:{sid}"));
                if let Some(rid) = &call.rid {
                    sample_owners.insert(rid.clone(), owner.clone());
                } else {
                    unmatched
                        .entry(SampleKey::new(&sid, &call))
                        .or_default()
                        .push(supplemental.len());
                }
                call.t3_thread_id = Some(owner);
                supplemental.push(Some((sid.clone(), call)));
            }
        }
        for (path, (sid, model)) in sources {
            let path = Path::new(&path);
            let Some((Some(sid), calls)) = reader.read(path, || {
                local_usage::scan_codex_file(path, sid.as_deref(), model.as_deref()).ok()
            }) else {
                continue;
            };
            let owner = owners.owner("codex", &sid);
            if calls.is_empty() {
                self.session("codex", &sid, owner.map(String::as_str));
            }
            for mut call in calls {
                if call.rid.as_ref().is_some_and(|r| !seen.insert(r.clone())) {
                    continue;
                }
                let sample_owner = if let Some(rid) = &call.rid {
                    sample_owners.get(rid).cloned()
                } else if unmatched.is_empty() {
                    None
                } else {
                    unmatched
                        .get_mut(&SampleKey::new(&sid, &call))
                        .and_then(Vec::pop)
                        .and_then(|i| supplemental[i].take()?.1.t3_thread_id)
                };
                let thread = call
                    .turn_id
                    .as_ref()
                    .and_then(|t| owners.turns.get(t))
                    .or(sample_owner.as_ref())
                    .or(owner);
                call.t3_thread_id = thread.cloned();
                self.session("codex", &sid, thread.map(String::as_str))
                    .record("codex", &sid, call, owners);
            }
        }
        for (sid, call) in supplemental.into_iter().flatten() {
            if call.rid.as_ref().is_some_and(|r| !seen.insert(r.clone())) {
                continue;
            }
            self.session("codex", &sid, call.t3_thread_id.as_deref())
                .record("codex", &sid, call, owners);
        }
    }

    fn claude(&mut self, paths: &AppPaths, reader: &mut UsageReader, owners: &Ownership) {
        let (main, subs) = local_usage::claude_session_files(paths);
        let mut sessions: Vec<_> = main.keys().chain(subs.keys()).collect();
        sessions.sort_by_key(|id| (owners.owner("claude", id).is_none(), *id));
        sessions.dedup();
        let mut seen = HashSet::new();
        for sid in sessions {
            let owner = owners.owner("claude", sid);
            let session = self.session("claude", sid, owner.map(String::as_str));
            if main.get(sid).is_some_and(|v| v.len() > 1) {
                session.unresolved.push(None);
                continue;
            }
            let sources = main
                .get(sid)
                .into_iter()
                .flatten()
                .map(|p| (p, false))
                .chain(subs.get(sid).into_iter().flatten().map(|p| (p, true)));
            for (path, sub) in sources {
                let Some((_, mut calls)) = reader.read(path, || {
                    local_usage::scan_claude_file(path, (!sub).then_some(sid), sub)
                        .ok()
                        .map(|c| (None, c))
                }) else {
                    session.unresolved.push(None);
                    continue;
                };
                calls.retain(|c| c.id.as_ref().is_none_or(|r| seen.insert(r.clone())));
                for c in &mut calls {
                    c.t3_thread_id = owner.cloned();
                }
                if sub {
                    session.helpers.push((path.clone(), calls));
                } else {
                    for call in calls {
                        session.record("claude", sid, call, owners);
                    }
                }
            }
        }
    }

    fn antigravity(&mut self, paths: &AppPaths, reader: &mut UsageReader, owners: &Ownership) {
        let mut sources = Vec::new();
        for dir in paths.t3_acp_dirs() {
            for db in files(&dir.join("conversations"), "db") {
                let Some(sid) = db
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::to_lowercase)
                else {
                    continue;
                };
                let owner = owners
                    .owner("antigravity", &sid)
                    .cloned()
                    .unwrap_or_else(|| format!("t3:antigravity:{sid}"));
                sources.push((sid, db, Some(owner)));
            }
        }
        sources.extend(
            local_usage::antigravity_dbs(paths)
                .into_iter()
                .map(|(id, p)| (id, p, None)),
        );
        let mut seen = HashSet::new();
        for (sid, db, owner) in sources {
            let Some((_, mut calls)) = reader.read(&db, || {
                antigravity_context::parse_calls(&db)
                    .ok()
                    .map(|c| (Some(sid.clone()), c))
            }) else {
                continue;
            };
            calls.retain(|c| {
                c.id.as_ref()
                    .is_none_or(|id| seen.insert((sid.clone(), id.clone())))
            });
            for c in &mut calls {
                c.t3_thread_id = owner.clone();
            }
            let session = self.session("antigravity", &sid, owner.as_deref());
            for call in calls {
                session.record("antigravity", &sid, call, owners);
            }
        }
    }

    // Projection totals are context/evidence, never additional billable calls.
    fn check_turns(&mut self, index: &Index) {
        for (id, time) in &index.unresolved {
            self.session(PROVIDER, id, None).unresolved.push(*time);
        }
        for pt in index.providers.values() {
            let session = self.session(pt.driver, "", Some(&pt.thread));
            for turn in pt.turns.iter().filter(|t| t.executed) {
                // Interrupted turns can have a partial T3 projection even when
                // native billing records cover the execution.
                if !session.covers(pt.driver, turn) {
                    session.unresolved.push(
                        turn.time
                            .or(turn.started)
                            .or(index.threads[&pt.thread].updated),
                    );
                }
            }
        }
    }

    pub fn calls(self, provider: &str) -> HashMap<String, Vec<CallRecord>> {
        self.into_sessions(provider)
            .into_iter()
            .map(|(id, mut session)| {
                for (_, calls) in session.helpers {
                    session.main.extend(calls);
                }
                session
                    .main
                    .sort_by(|a, b| a.ts.partial_cmp(&b.ts).unwrap_or(std::cmp::Ordering::Equal));
                (id, session.main)
            })
            .collect()
    }

    pub(crate) fn has_unpriced_model(&self, catalog: &PricingCatalog, since: Option<f64>) -> bool {
        self.apps.values().flat_map(|m| m.values()).any(|session| {
            session
                .main
                .iter()
                .chain(session.helpers.iter().flat_map(|(_, calls)| calls.iter()))
                .any(|call| {
                    if call.estimated
                        || call.billing != BillingMode::EstimatedUsd
                        || call.model.is_empty()
                        || matches!(
                            call.model.as_str(),
                            "unknown" | "<synthetic>" | "codex-auto-review"
                        )
                    {
                        return false;
                    }
                    if let Some(floor) = since {
                        if call.ts.is_none_or(|t| t < floor) {
                            return false;
                        }
                    }
                    crate::pricing::lookup(Some(&call.model), catalog).is_none()
                })
        })
    }

    /// Priced calls since `start` as (time, cost), including native helpers.
    pub(crate) fn costs(
        &self,
        app: &str,
        start: f64,
        catalog: &PricingCatalog,
    ) -> Vec<(f64, f64)> {
        self.apps.get(app).into_iter().flat_map(|m| m.values())
            .flat_map(|s| s.main.iter().chain(s.helpers.iter().flat_map(|(_, calls)| calls)))
            .filter(|c| !c.estimated && c.billing == BillingMode::EstimatedUsd)
            .filter_map(|c| {
                let ts = c.ts.filter(|t| *t >= start)?;
                Some((ts, c.cost(catalog)?))
            })
            .collect()
    }

    /// Main request sequences only. Helpers have prompts and caches of their own.
    pub(crate) fn chats(&self) -> impl Iterator<Item = &[CallRecord]> {
        self.apps.values().flat_map(|m| m.values()).map(|s| s.main.as_slice())
    }

    /// All calls across every app (main and native helpers), paired with their app name.
    pub(crate) fn all_calls(&self) -> impl Iterator<Item = (&'static str, &CallRecord)> {
        self.apps.iter().flat_map(|(&app, sessions)| {
            sessions.values().flat_map(move |s| {
                s.main
                    .iter()
                    .chain(s.helpers.iter().flat_map(|(_, calls)| calls.iter()))
                    .map(move |c| (app, c))
            })
        })
    }

    pub(crate) fn get(&self, app: &str, id: &str) -> Option<&Session> {
        self.apps.get(app)?.get(id)
    }

    pub fn report(
        &self,
        provider: &str,
        start: Option<f64>,
        catalog: &PricingCatalog,
        mut hours: Option<&mut [f64; 24]>,
    ) -> HashMap<String, Usage> {
        self.apps
            .get(provider)
            .into_iter()
            .flatten()
            .filter_map(|(id, s)| {
                s.summary(start, catalog, hours.as_deref_mut())
                    .map(|u| (id.clone(), u))
            })
            .collect()
    }
}

fn total(items: impl Iterator<Item = (Option<f64>, bool)>) -> DailyTotal {
    let mut missing = false;
    let mut amount = 0.;
    let mut partial = false;
    for (cost, p) in items {
        if let Some(c) = cost {
            amount += c;
            partial |= p;
        } else {
            missing = true;
        }
    }
    if missing && amount == 0. {
        DailyTotal {
            cost: None,
            partial: false,
        }
    } else {
        DailyTotal {
            cost: Some(amount),
            partial: partial || missing,
        }
    }
}

pub(crate) fn daily_activity_from_ledger(
    ledger: &Ledger,
    now: Option<f64>,
    catalog: &PricingCatalog,
) -> DailyActivity {
    let since = local_usage::recent_start(now);
    let start = Some(since);
    let now = since + local_usage::RECENT_SECONDS;
    let mut hours = [0.; 24];
    let mut sessions = HashMap::new();
    let totals = APPS.map(|app| {
        let report = ledger.report(app, start, catalog, Some(&mut hours));
        let subtotal = total(
            report
                .values()
                .map(|u| (u.cost, u.partial_cost == Some(true))),
        );
        sessions.insert(app, report);
        subtotal
    });
    let combined = total(totals.iter().map(|t| (t.cost, t.partial)));
    let [codex, claude, antigravity, t3code] = totals.map(Some);
    let mut all = Vec::new();
    let burn_by_app = APPS.map(|app| {
        let costs = ledger.costs(app, since, catalog);
        let result = burn(&costs, now);
        all.extend(costs);
        (app, result)
    });
    DailyActivity {
        summary: DailySummary {
            codex,
            claude,
            antigravity,
            t3code,
            total: combined,
        },
        sessions,
        hours,
        burn: burn_by_app.into(),
        total_burn: burn(&all, now),
    }
}

pub fn daily_activity(
    paths: &AppPaths,
    now: Option<f64>,
    catalog: &PricingCatalog,
    cache: Option<&Path>,
) -> DailyActivity {
    let registry = ProviderRegistry::discover(paths, &Default::default());
    let ledger = Ledger::read(paths, cache, None, &registry);
    daily_activity_from_ledger(&ledger, now, catalog)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(model: &str, ts: f64) -> CallRecord {
        CallRecord {
            billing_provider: "claude".into(),
            upstream_provider: None,
            provider_id: None,
            billing: BillingMode::default(),
            t3_thread_id: None,
            turn_id: None,
            id: None,
            rid: None,
            ts: Some(ts),
            model: model.into(),
            input: 100,
            output: 20,
            cr: 0,
            cw: 0,
            cw1h: 0,
            speed: "standard".into(),
            turn: None,
            window: None,
            estimated: false,
        }
    }

    #[test]
    fn has_unpriced_model_ignores_historical_and_synthetic_calls() {
        let cat = crate::pricing::load_bundled_snapshot();
        let mut ledger = Ledger::default();
        let sess = ledger.session("claude", "s1", None);
        sess.main.push(call("claude-opus-5-6", 2000.0));
        sess.main.push(call("<synthetic>", 2000.0));
        sess.main.push(call("codex-auto-review", 2000.0));
        sess.main.push(call("claude-unreleased-9-9", 500.0));

        assert!(!ledger.has_unpriced_model(&cat, Some(1000.0)));
        assert!(ledger.has_unpriced_model(&cat, Some(100.0)));

        ledger.session("claude", "s1", None).main.push(call("claude-unreleased-9-9", 2500.0));
        assert!(ledger.has_unpriced_model(&cat, Some(1000.0)));

        // A price would not change anything for quota and free models.
        ledger.session("claude", "s1", None).main.last_mut().unwrap().billing = BillingMode::Free;
        assert!(!ledger.has_unpriced_model(&cat, Some(1000.0)));
    }
}
