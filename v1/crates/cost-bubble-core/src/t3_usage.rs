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

pub struct PeriodActivity {
    pub period: String,
    pub caption: String,
    pub summary: DailySummary,
    /// Direct session usage. Fold descendants only for displaying parent rows.
    pub sessions: HashMap<&'static str, HashMap<String, Usage>>,
    pub bars: Vec<f64>,
    pub bar_labels: Vec<String>,
    pub axis: [String; 3],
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

const EARLY_REQUEST_SECONDS: f64 = 0.25;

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
        // A turn that a finished background task wakes up can send its request
        // some milliseconds before T3 Code notes the start.
        let within = |from: f64| times.iter().position(|&ts| from <= ts && ts <= end);
        let Some(i) = within(start).or_else(|| within(start - EARLY_REQUEST_SECONDS)) else {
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
        self.costs_since(app, Some(start), catalog)
    }

    pub(crate) fn costs_since(
        &self,
        app: &str,
        start: Option<f64>,
        catalog: &PricingCatalog,
    ) -> Vec<(f64, f64)> {
        self.apps.get(app).into_iter().flat_map(|m| m.values())
            .flat_map(|s| s.main.iter().chain(s.helpers.iter().flat_map(|(_, calls)| calls)))
            .filter(|c| !c.estimated && c.billing == BillingMode::EstimatedUsd)
            .filter_map(|c| {
                let ts = c.ts.filter(|t| start.is_none_or(|s| *t >= s))?;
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
        } else if p {
            missing = true;
        }
    }
    if missing && amount == 0. {
        DailyTotal {
            cost: None,
            partial: true,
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
                .map(|u| (u.cost, u.partial_cost == Some(true) || u.unresolved || u.has_unpriced)),
        );
        sessions.insert(app, report);
        subtotal
    });
    let combined = total(totals.iter().map(|t| (t.cost, t.partial)));
    let [codex, claude, antigravity, t3code] = totals.map(Some);
    let today_since = local_usage::day_start_at_hour(Some(now), local_usage::DAY_START_HOUR);
    let today_totals = APPS.map(|app| {
        let report = ledger.report(app, Some(today_since), catalog, None);
        total(
            report
                .values()
                .map(|u| (u.cost, u.partial_cost == Some(true) || u.unresolved || u.has_unpriced)),
        )
    });
    let today_combined = total(today_totals.iter().map(|t| (t.cost, t.partial)));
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
            today_total: Some(today_combined),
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

/// When a local day starts. Every period uses the same start as Today.
fn day_start(date: chrono::NaiveDate, fallback: f64) -> f64 {
    use chrono::{Local, TimeZone};
    date.and_hms_opt(local_usage::DAY_START_HOUR, 0, 0)
        .and_then(|dt| Local.from_local_datetime(&dt).earliest())
        .map_or(fallback, |d| d.timestamp() as f64)
}

/// The day a call belongs to. 01:00 still belongs to the day before.
fn local_day(ts: f64) -> chrono::NaiveDate {
    use chrono::{Local, TimeZone};
    let start = local_usage::day_start_at_hour(Some(ts), local_usage::DAY_START_HOUR);
    Local
        .timestamp_opt(start as i64, 0)
        .single()
        .unwrap_or_else(Local::now)
        .date_naive()
}

pub(crate) fn period_start(period: &str, now: f64) -> Option<f64> {
    use chrono::Datelike;
    match period {
        "today" => Some(local_usage::day_start_at_hour(Some(now), local_usage::DAY_START_HOUR)),
        "7d" => Some(day_start(local_day(now) - chrono::Duration::days(6), now)),
        "week" => {
            let today = local_day(now);
            let monday = today - chrono::Duration::days(i64::from(today.weekday().num_days_from_monday()));
            Some(day_start(monday, now))
        }
        "month" => {
            let today = local_day(now);
            Some(day_start(today.with_day(1).unwrap_or(today), now))
        }
        "all" => None,
        _ => Some(local_usage::recent_start(Some(now))),
    }
}

pub(crate) fn period_activity_from_ledger(
    ledger: &Ledger,
    period: &str,
    now: f64,
    catalog: &PricingCatalog,
) -> PeriodActivity {
    use chrono::Datelike;

    if !matches!(period, "today" | "7d" | "week" | "month" | "all") {
        let daily = daily_activity_from_ledger(ledger, Some(now), catalog);
        return PeriodActivity {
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

    let since = period_start(period, now);
    let mut sessions = HashMap::new();
    let totals = APPS.map(|app| {
        let report = ledger.report(app, since, catalog, None);
        let subtotal = total(
            report
                .values()
                .map(|u| (u.cost, u.partial_cost == Some(true) || u.unresolved || u.has_unpriced)),
        );
        sessions.insert(app, report);
        subtotal
    });
    let combined = total(totals.iter().map(|t| (t.cost, t.partial)));
    let [codex, claude, antigravity, t3code] = totals.map(Some);

    let mut all_costs = Vec::new();
    let mut recent_costs = Vec::new();
    let recent = local_usage::recent_start(Some(now));
    for app in APPS {
        let costs = ledger.costs_since(app, since, catalog);
        for &(ts, cost) in &costs {
            if ts >= recent {
                recent_costs.push((ts, cost));
            }
        }
        all_costs.extend(costs);
    }
    let total_burn = burn(&recent_costs, now);

    let today = local_day(now);
    let (caption, bars, bar_labels, axis) = match period {
        "today" => {
            use chrono::{Local, TimeZone};
            let start = since.unwrap_or_else(|| local_usage::day_start_at_hour(Some(now), local_usage::DAY_START_HOUR));
            let count = (((now - start) / 3600.0).floor().max(0.0) as usize + 1).min(24);
            let mut bars = vec![0.0; count];
            for &(ts, cost) in &all_costs {
                if ts >= start {
                    let idx = ((ts - start) / 3600.0).floor().clamp(0.0, (count - 1) as f64) as usize;
                    bars[idx] += cost;
                }
            }
            let bar_labels = (0..count)
                .map(|i| {
                    let b0 = start + i as f64 * 3600.0;
                    let b1 = b0 + 3600.0;
                    let fmt = |t: f64| {
                        Local
                            .timestamp_opt(t as i64, 0)
                            .single()
                            .map(|dt| dt.format("%H:%M").to_string())
                            .unwrap_or_default()
                    };
                    format!("{} to {}", fmt(b0), fmt(b1))
                })
                .collect();
            (
                "Today (since 03:00)",
                bars,
                bar_labels,
                ["03:00".into(), "".into(), "Now".into()],
            )
        }
        "7d" => {
            let first = today - chrono::Duration::days(6);
            let mut bars = vec![0.0; 7];
            for &(ts, cost) in &all_costs {
                let idx = (local_day(ts) - first).num_days().clamp(0, 6) as usize;
                bars[idx] += cost;
            }
            let bar_labels = (0..7)
                .map(|i| {
                    let d = first + chrono::Duration::days(i);
                    d.format("%a, %b %-d").to_string()
                })
                .collect();
            (
                "Last 7 days",
                bars,
                bar_labels,
                [first.format("%a").to_string(), "".into(), "Today".into()],
            )
        }
        "week" => {
            let monday = today - chrono::Duration::days(i64::from(today.weekday().num_days_from_monday()));
            let mut bars = vec![0.0; 7];
            for &(ts, cost) in &all_costs {
                let idx = (local_day(ts) - monday).num_days().clamp(0, 6) as usize;
                bars[idx] += cost;
            }
            let bar_labels = (0..7)
                .map(|i| (monday + chrono::Duration::days(i)).format("%a, %b %-d").to_string())
                .collect();
            (
                "This week",
                bars,
                bar_labels,
                ["Mon".into(), "Thu".into(), "Sun".into()],
            )
        }
        "month" => {
            let days = today.day() as usize;
            let first = today.with_day(1).unwrap_or(today);
            let mut bars = vec![0.0; days];
            for &(ts, cost) in &all_costs {
                let idx = (local_day(ts) - first).num_days().clamp(0, (days - 1) as i64) as usize;
                bars[idx] += cost;
            }
            let bar_labels = (0..days)
                .map(|i| (first + chrono::Duration::days(i as i64)).format("%b %-d").to_string())
                .collect();
            (
                "This month",
                bars,
                bar_labels,
                ["1st".into(), "".into(), "Today".into()],
            )
        }
        "all" => {
            if all_costs.is_empty() {
                ("All time", Vec::new(), Vec::new(), ["".into(), "".into(), "Now".into()])
            } else {
                let min_ts = all_costs.iter().map(|c| c.0).fold(f64::INFINITY, f64::min);
                let first = local_day(min_ts).min(today);
                let span_days = (today - first).num_days() + 1;
                if span_days <= 31 {
                    let n = span_days as usize;
                    let mut bars = vec![0.0; n];
                    for &(ts, cost) in &all_costs {
                        let idx = (local_day(ts) - first).num_days().clamp(0, (n - 1) as i64) as usize;
                        bars[idx] += cost;
                    }
                    let bar_labels: Vec<String> = (0..n)
                        .map(|i| (first + chrono::Duration::days(i as i64)).format("%b %-d").to_string())
                        .collect();
                    let first_label = bar_labels.first().cloned().unwrap_or_default();
                    ("All time", bars, bar_labels, [first_label, "".into(), "Now".into()])
                } else {
                    let end_ym = today.year() * 12 + (today.month0() as i32);
                    let start_ym = first.year() * 12 + (first.month0() as i32);
                    let total_months = (end_ym - start_ym + 1).clamp(1, 12) as usize;
                    let first_ym = end_ym - (total_months as i32 - 1);
                    let mut bars = vec![0.0; total_months];
                    for &(ts, cost) in &all_costs {
                        let d = local_day(ts);
                        let ym = d.year() * 12 + (d.month0() as i32);
                        let idx = (ym - first_ym).clamp(0, total_months as i32 - 1) as usize;
                        bars[idx] += cost;
                    }
                    let mut bar_labels: Vec<String> = (0..total_months)
                        .map(|i| {
                            let ym = first_ym + i as i32;
                            let y = ym.div_euclid(12);
                            let m = ym.rem_euclid(12) as u32 + 1;
                            chrono::NaiveDate::from_ymd_opt(y, m, 1)
                                .map_or_else(|| format!("{y}-{m:02}"), |d| d.format("%b %Y").to_string())
                        })
                        .collect();
                    if first_ym > start_ym {
                        bar_labels[0].push_str(" and earlier");
                    }
                    let first_label = first.format("%b %Y").to_string();
                    ("All time", bars, bar_labels, [first_label, "".into(), "Now".into()])
                }
            }
        }
        _ => unreachable!(),
    };

    PeriodActivity {
        period: period.into(),
        caption: caption.into(),
        summary: DailySummary {
            codex,
            claude,
            antigravity,
            t3code,
            total: combined,
            today_total: None,
        },
        sessions,
        bars,
        bar_labels,
        axis,
        total_burn,
    }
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

    #[test]
    fn period_activity_aggregates_7d_week_month_and_all() {
        use chrono::{Datelike, Local, TimeZone};

        let cat = crate::pricing::load_bundled_snapshot();
        // Fixed local Wednesday mid-month so 24h, week, 7d, month, and all are distinct.
        let now_dt = Local
            .with_ymd_and_hms(2026, 6, 17, 15, 0, 0)
            .earliest()
            .unwrap();
        let now = now_dt.timestamp() as f64;
        let unit_cost = call("claude-opus-5-6", now).cost(&cat).unwrap();
        assert!(unit_cost > 0.0);

        let mut ledger = Ledger::default();
        let s1 = ledger.session("claude", "s-recent", None);
        // 1) Today (within 24h, week, 7d, month, all)
        s1.main.push(call("claude-opus-5-6", now - 3600.0));
        // 2) Monday of this week (2 days ago: within week, 7d, month, all; outside 24h)
        s1.main.push(call("claude-opus-5-6", now - 2.0 * 86_400.0));
        // 3) 5 days ago (Fri of prior week: within 7d, month, all; outside week)
        s1.main.push(call("claude-opus-5-6", now - 5.0 * 86_400.0));
        // 4) June 2 (15 days ago: within month, all; outside 7d)
        s1.main.push(call("claude-opus-5-6", now - 15.0 * 86_400.0));
        // 5) 90 days ago (within all; outside month)
        s1.main.push(call("claude-opus-5-6", now - 90.0 * 86_400.0));
        // 6) Quota call today should be excluded from USD totals and bars
        let mut quota_call = call("claude-opus-5-6", now - 1800.0);
        quota_call.billing = BillingMode::Quota;
        s1.main.push(quota_call);

        let p24 = period_activity_from_ledger(&ledger, "24h", now, &cat);
        assert_eq!(p24.period, "24h");
        assert_eq!(p24.caption, "Last 24 hours");
        assert_eq!(p24.bars.len(), 24);
        assert!((p24.summary.total.cost.unwrap() - unit_cost).abs() < 1e-9);

        let p7d = period_activity_from_ledger(&ledger, "7d", now, &cat);
        assert_eq!(p7d.period, "7d");
        assert_eq!(p7d.caption, "Last 7 days");
        assert_eq!(p7d.bars.len(), 7);
        assert_eq!(p7d.bar_labels.len(), 7);
        assert_eq!(p7d.axis, ["Thu", "", "Today"]);
        assert!((p7d.summary.total.cost.unwrap() - 3.0 * unit_cost).abs() < 1e-9);
        assert!((p7d.bars.iter().sum::<f64>() - 3.0 * unit_cost).abs() < 1e-9);

        let pweek = period_activity_from_ledger(&ledger, "week", now, &cat);
        assert_eq!(pweek.period, "week");
        assert_eq!(pweek.caption, "This week");
        assert_eq!(pweek.bars.len(), 7);
        assert_eq!(pweek.bar_labels.len(), 7);
        assert_eq!(pweek.axis, ["Mon", "Thu", "Sun"]);
        assert!((pweek.summary.total.cost.unwrap() - 2.0 * unit_cost).abs() < 1e-9);
        assert!((pweek.bars.iter().sum::<f64>() - 2.0 * unit_cost).abs() < 1e-9);

        let pmonth = period_activity_from_ledger(&ledger, "month", now, &cat);
        assert_eq!(pmonth.period, "month");
        assert_eq!(pmonth.caption, "This month");
        assert_eq!(pmonth.bars.len(), now_dt.day() as usize);
        assert_eq!(pmonth.bar_labels.len(), now_dt.day() as usize);
        assert_eq!(pmonth.axis, ["1st", "", "Today"]);
        assert!((pmonth.summary.total.cost.unwrap() - 4.0 * unit_cost).abs() < 1e-9);
        assert!((pmonth.bars.iter().sum::<f64>() - 4.0 * unit_cost).abs() < 1e-9);

        let pall = period_activity_from_ledger(&ledger, "all", now, &cat);
        assert_eq!(pall.period, "all");
        assert_eq!(pall.caption, "All time");
        assert!(pall.bars.len() >= 3 && pall.bars.len() <= 12);
        assert_eq!(pall.bar_labels.len(), pall.bars.len());
        assert_eq!(pall.axis[2], "Now");
        assert!((pall.summary.total.cost.unwrap() - 5.0 * unit_cost).abs() < 1e-9);
        assert!((pall.bars.iter().sum::<f64>() - 5.0 * unit_cost).abs() < 1e-9);
    }

    #[test]
    fn a_request_just_before_its_turn_covers_it_once() {
        let turn = |start: f64| {
            let mut turn = t3_sessions::Turn::default();
            turn.native = Some("n".into());
            (turn.started, turn.time) = (Some(start), Some(start + 8.0));
            turn
        };
        let session = |ts| {
            let mut s = Session::default();
            s.evidence.entry("antigravity").or_default().insert("n".into(), vec![ts]);
            s
        };
        let mut s = session(99.99);
        assert!(s.covers("antigravity", &turn(100.0)));
        assert!(!s.covers("antigravity", &turn(100.0)));
        assert!(!session(99.0).covers("antigravity", &turn(100.0)));
        assert!(!session(108.1).covers("antigravity", &turn(100.0)));
    }

    #[test]
    fn night_work_counts_to_the_day_before_in_every_period() {
        use chrono::{Local, TimeZone};
        let cat = crate::pricing::load_bundled_snapshot();
        let at = |d, h| Local.with_ymd_and_hms(2026, 6, d, h, 0, 0).earliest().unwrap().timestamp() as f64;
        let unit = call("claude-opus-5-6", 0.0).cost(&cat).unwrap();
        let calls = |times: &[f64]| {
            let mut ledger = Ledger::default();
            ledger.session("claude", "s", None).main.extend(times.iter().map(|t| call("claude-opus-5-6", *t)));
            ledger
        };
        // Monday 01:00 belongs to Sunday, so Today never exceeds the week.
        let ledger = calls(&[at(14, 20), at(15, 1)]);
        for period in ["today", "7d", "week", "month"] {
            let p = period_activity_from_ledger(&ledger, period, at(15, 2), &cat);
            assert!((p.summary.total.cost.unwrap() - 2.0 * unit).abs() < 1e-9, "{period}");
        }
        // At 09:00, yesterday 16:00 is in yesterday's bar, not today's.
        let p = period_activity_from_ledger(&calls(&[at(16, 16)]), "7d", at(17, 9), &cat);
        assert_eq!(p.bar_labels[5], "Tue, Jun 16");
        assert!(p.bars[5] > 0.0 && p.bars[6] == 0.0);
        // Older months share the first bar and it says so.
        let p = period_activity_from_ledger(&calls(&[at(1, 12) - 700.0 * 86_400.0, at(16, 16)]), "all", at(17, 9), &cat);
        assert_eq!(p.bars.len(), 12);
        assert_eq!(p.bar_labels[0], "Jul 2025 and earlier");
        assert_eq!(p.axis[0], "Jul 2024");
    }

    #[test]
    fn period_activity_all_uses_daily_bars_when_span_within_31_days() {
        let cat = crate::pricing::load_bundled_snapshot();
        let now = 1_800_000_000.0;
        let unit_cost = call("claude-opus-5-6", now).cost(&cat).unwrap();
        let mut ledger = Ledger::default();
        let s1 = ledger.session("claude", "s1", None);
        s1.main.push(call("claude-opus-5-6", now - 10.0 * 86_400.0));
        s1.main.push(call("claude-opus-5-6", now - 3600.0));

        let pall = period_activity_from_ledger(&ledger, "all", now, &cat);
        assert!(pall.bars.len() >= 10 && pall.bars.len() <= 12);
        assert_eq!(pall.bar_labels.len(), pall.bars.len());
        assert!((pall.bars.iter().sum::<f64>() - 2.0 * unit_cost).abs() < 1e-9);
    }
}
