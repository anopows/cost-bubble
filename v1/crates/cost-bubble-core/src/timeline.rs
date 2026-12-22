//! One chat's last 24 hours: where the money went, hour by hour, and why.
use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use crate::local_usage::{fmt_compact_tokens, recent_start, CallRecord};
use crate::pricing::{self, PricingCatalog};

pub const DEFAULT_LIFETIME: f64 = 30.0 * 60.0;

/// Seconds an unused prompt cache can be expected to last, by model.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lifetimes(HashMap<String, f64>);

fn prompt(c: &CallRecord) -> i64 {
    c.input + c.cr + c.cw
}

/// Claude records which lifetime it paid for, so nothing has to be inferred.
pub(crate) fn recorded_lifetime(calls: &[&CallRecord]) -> Option<f64> {
    let write = calls.iter().rev().find(|c| c.billing_provider == "claude" && c.cw > 0)?;
    Some(if write.cw1h > 0 { 3600.0 } else { 300.0 })
}

impl Lifetimes {
    /// Learn from past pauses: after how long was most of the previous prompt
    /// billed again? OpenAI and Google only document rough or no lifetimes.
    pub(crate) fn learn<'a>(chats: impl Iterator<Item = &'a [CallRecord]>) -> Self {
        const STEPS: [f64; 6] = [5.0, 10.0, 20.0, 30.0, 60.0, 120.0];
        // (kept, lost) pauses of at least STEPS[i] and less than twice that.
        let mut seen: HashMap<&str, [(u32, u32); 6]> = HashMap::new();
        for calls in chats {
            let mut calls: Vec<_> = calls.iter()
                .filter(|c| !c.estimated && c.ts.is_some() && c.billing_provider != "claude").collect();
            calls.sort_by(|a, b| a.ts.unwrap().total_cmp(&b.ts.unwrap()));
            for pair in calls.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let (before, after) = (prompt(a), prompt(b));
                // A smaller prompt was compacted. It says nothing about expiry.
                if a.model != b.model || before < 20_000 || after * 10 < before * 7 {
                    continue;
                }
                let minutes = (b.ts.unwrap() - a.ts.unwrap()) / 60.0;
                let kept = b.cr * 5 >= before.min(after) * 4;
                for (i, step) in STEPS.iter().enumerate() {
                    if minutes >= *step && minutes < step * 2.0 {
                        let slot = &mut seen.entry(&b.model).or_default()[i];
                        if kept { slot.0 += 1 } else { slot.1 += 1 }
                    }
                }
            }
        }
        Self(seen.into_iter().map(|(model, slots)| {
            let mut lifetime = DEFAULT_LIFETIME;
            for (i, (kept, lost)) in slots.into_iter().enumerate() {
                if kept + lost < 5 { continue; }
                if lost >= kept {
                    lifetime = STEPS[i] * 60.0;
                    break;
                }
                // Never claim more than the longest pause that was observed to hold.
                lifetime = lifetime.max((STEPS[i] * 120.0).min(3600.0));
            }
            (model.to_string(), lifetime)
        }).collect())
    }

    pub fn get(&self, model: &str) -> f64 {
        self.0.get(model).copied().unwrap_or(DEFAULT_LIFETIME)
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq)]
pub struct Parts {
    /// Extra paid because an earlier prompt was no longer cached.
    pub miss: f64,
    pub new: f64,
    pub read: f64,
    pub output: f64,
    pub agents: f64,
}

impl Parts {
    pub fn total(&self) -> f64 {
        self.miss + self.new + self.read + self.output + self.agents
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ModelShare {
    pub name: String,
    pub hours: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AgentRun {
    pub id: String,
    pub role: String,
    pub model: String,
    pub calls: usize,
    pub misses: f64,
    pub hours: Vec<f64>,
    pub first: f64,
    pub last: f64,
}

/// Something that made the chat expensive, with the hours it happened in.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Reason {
    /// Names the cause. Points carry the same value for cache misses.
    pub id: &'static str,
    pub kind: &'static str,
    pub title: String,
    pub detail: String,
    pub hours: Vec<f64>,
    pub cost: f64,
}

/// A main request: time, prompt tokens, percent read from cache, and extra cost of a miss.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Point {
    pub ts: f64,
    pub tokens: i64,
    pub hit: f64,
    pub miss: f64,
    pub compacted: bool,
    pub cause: Option<&'static str>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Timeline {
    pub since: f64,
    pub hours: Vec<Parts>,
    pub models: Vec<ModelShare>,
    pub agents: Vec<AgentRun>,
    pub reasons: Vec<Reason>,
    pub points: Vec<Point>,
    /// Every provider this chat has used, not only today, largest spend first.
    pub providers: Vec<String>,
    pub calls: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Cause { Idle, Model, Prefix }

impl Cause {
    fn id(self) -> &'static str {
        match self { Cause::Idle => "idle", Cause::Model => "model", Cause::Prefix => "prefix" }
    }
}

struct Priced<'a> {
    call: &'a CallRecord,
    ts: f64,
    cost: f64,
    miss: f64,
    new: f64,
    read: f64,
    output: f64,
    lost: i64,
    cause: Option<Cause>,
    pause: f64,
    compacted: bool,
}

/// Price one request sequence and find prompts that had to be sent again.
/// `calls` can include older requests, which only serve as the comparison.
fn price<'a>(calls: &'a [CallRecord], since: f64, catalog: &PricingCatalog, lifetimes: &Lifetimes) -> Vec<Priced<'a>> {
    let mut calls: Vec<_> = calls.iter().filter(|c| !c.estimated && c.ts.is_some()).collect();
    calls.sort_by(|a, b| a.ts.unwrap().total_cmp(&b.ts.unwrap()));
    let recorded = recorded_lifetime(&calls);
    let mut previous: Option<&CallRecord> = None;
    let mut same_model: HashMap<&str, &CallRecord> = HashMap::new();
    let mut result = Vec::new();
    for (i, &c) in calls.iter().enumerate() {
        let ts = c.ts.unwrap();
        let size = prompt(c);
        // Ignore an earlier side request on this model. The chat itself moved here.
        let last = same_model.get(c.model.as_str()).copied()
            .filter(|p| previous.is_none_or(|q| prompt(p) * 10 >= prompt(q) * 7));
        let (mut lost, mut cause, mut pause, mut compacted) = (0, None, 0.0, false);
        if let Some(p) = last.or(previous) {
            let before = prompt(p);
            pause = ts - p.ts.unwrap();
            if size * 10 < before * 7 {
                // A single small side request is not a compaction.
                compacted = last.is_some() && before >= 20_000
                    && calls.get(i + 1).is_none_or(|n| prompt(n) * 10 < before * 7);
            } else {
                let gone = before.min(size) - c.cr;
                // Caches work in blocks, so the tail of a prompt is often new.
                if gone >= 1024 && gone * 20 >= before {
                    lost = gone;
                    let lifetime = recorded.unwrap_or_else(|| lifetimes.get(&c.model));
                    cause = Some(if last.is_none() { Cause::Model }
                        else if pause >= lifetime { Cause::Idle } else { Cause::Prefix });
                }
            }
        }
        // Side requests to a small model must not become the comparison.
        if previous.is_none_or(|p| size * 10 >= prompt(p) * 7) || compacted {
            previous = Some(c);
        }
        same_model.insert(&c.model, c);
        if ts < since { continue; }
        let split = |input, cr, cw, hour| pricing::cost_split(
            Some(&c.model), input, c.output, cr, cw, hour, &c.speed, catalog);
        let Some((cost, new, read, output)) = split(c.input, c.cr, c.cw, c.cw1h) else { continue };
        // The same request with the lost tokens still cached. Writes go first,
        // since a lost Claude prefix is written again.
        let from_write = lost.min(c.cw);
        let hour = if c.cw > 0 { c.cw1h * (c.cw - from_write) / c.cw } else { 0 };
        let warm = split((c.input - (lost - from_write)).max(0), c.cr + lost, c.cw - from_write, hour);
        let miss = warm.filter(|_| lost > 0).map_or(0.0, |w| (cost - w.0).max(0.0)).min(new);
        result.push(Priced { call: c, ts, cost, miss, new: new - miss, read, output, lost, cause, pause, compacted });
    }
    result
}

fn duration(seconds: f64) -> String {
    let minutes = (seconds / 60.0).round() as i64;
    match minutes {
        m if m < 60 => format!("{m} min"),
        m if m < 48 * 60 => format!("{} h", (m as f64 / 60.0).round()),
        m => format!("{} days", m / 1440),
    }
}

fn times(n: usize) -> String {
    match n { 1 => "Once".into(), 2 => "Twice".into(), n => format!("{n} times") }
}

fn requests(n: usize) -> String {
    format!("{n} request{}", if n == 1 { "" } else { "s" })
}

pub(crate) struct AgentCalls<'a> {
    pub id: String,
    pub role: String,
    pub calls: &'a [CallRecord],
}

pub(crate) fn build(
    main: &[CallRecord], agents: &[AgentCalls], now: f64,
    catalog: &PricingCatalog, lifetimes: &Lifetimes,
) -> Timeline {
    let since = recent_start(Some(now));
    let slot = |ts: f64| (((ts - since) / 3600.0) as usize).min(23);
    let mut out = Timeline { since, hours: vec![Parts::default(); 24], ..Default::default() };
    let mut models: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut providers: HashMap<&str, f64> = HashMap::new();
    let own = price(main, since, catalog, lifetimes);
    for c in main.iter().chain(agents.iter().flat_map(|a| a.calls)).filter(|c| !c.estimated) {
        // Unpriced models still use their provider's allowance.
        *providers.entry(&c.billing_provider).or_default() += pricing::cost(
            Some(&c.model), c.input, c.output, c.cr, c.cw, c.cw1h, &c.speed, catalog).unwrap_or(0.0);
    }

    for p in &own {
        let h = &mut out.hours[slot(p.ts)];
        h.miss += p.miss;
        h.new += p.new;
        h.read += p.read;
        h.output += p.output;
        models.entry(p.call.model.clone()).or_insert_with(|| vec![0.0; 24])[slot(p.ts)] += p.cost;
        let size = prompt(p.call);
        out.points.push(Point {
            ts: p.ts, tokens: size, miss: p.miss, compacted: p.compacted, cause: p.cause.map(Cause::id),
            hit: if size > 0 { 100.0 * p.call.cr as f64 / size as f64 } else { 0.0 },
        });
    }
    out.calls = own.len();

    for agent in agents {
        let priced = price(agent.calls, since, catalog, lifetimes);
        let Some(last) = priced.last() else { continue };
        let mut run = AgentRun {
            id: agent.id.clone(), role: agent.role.clone(),
            model: last.call.model.rsplit('/').next().unwrap_or_default().to_string(),
            calls: priced.len(), misses: 0.0, hours: vec![0.0; 24], first: priced[0].ts, last: last.ts,
        };
        for p in &priced {
            let i = slot(p.ts);
            out.hours[i].miss += p.miss;
            out.hours[i].agents += p.cost - p.miss;
            run.hours[i] += p.cost;
            run.misses += p.miss;
            models.entry(p.call.model.clone()).or_insert_with(|| vec![0.0; 24])[i] += p.cost;
        }
        out.calls += priced.len();
        out.agents.push(run);
    }
    let sum = |hours: &[f64]| hours.iter().sum::<f64>();
    out.agents.sort_by(|a, b| sum(&b.hours).total_cmp(&sum(&a.hours)).then_with(|| a.id.cmp(&b.id)));
    out.models = models.into_iter().map(|(name, hours)| ModelShare { name, hours })
        .filter(|m| sum(&m.hours) > 0.0).collect();
    out.models.sort_by(|a, b| sum(&b.hours).total_cmp(&sum(&a.hours)));
    let mut providers: Vec<_> = providers.into_iter().collect();
    providers.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    out.providers = providers.into_iter().map(|p| p.0.to_string()).collect();
    out.reasons = reasons(&own, &out, slot);
    out
}

fn reasons(own: &[Priced], t: &Timeline, slot: impl Fn(f64) -> usize) -> Vec<Reason> {
    let mut found = Vec::new();
    let mut add = |id, kind, title: String, detail: String, hours: Vec<f64>| {
        let cost = hours.iter().sum();
        found.push(Reason { id, kind, title, detail, hours, cost });
    };
    let hours = |items: &[&Priced], cost: &dyn Fn(&Priced) -> f64| {
        let mut h = vec![0.0; 24];
        for p in items { h[slot(p.ts)] += cost(p); }
        h
    };
    let lost = |items: &[&Priced]| fmt_compact_tokens(items.iter().map(|p| p.lost).sum());
    for (cause, title) in [
        (Cause::Idle, "Cache expired while idle"),
        (Cause::Model, "Switched model"),
        (Cause::Prefix, "Cache lost mid-chat"),
    ] {
        let items: Vec<_> = own.iter().filter(|p| p.cause == Some(cause)).collect();
        if items.is_empty() { continue; }
        let mut detail = format!("{}, {} tokens sent again", times(items.len()), lost(&items));
        if cause == Cause::Idle {
            let longest = items.iter().map(|p| p.pause).fold(0.0, f64::max);
            detail = format!("{detail} after {}{}", if items.len() > 1 { "up to " } else { "" }, duration(longest));
        }
        add(cause.id(), "miss", title.into(), detail, hours(&items, &|p| p.miss));
    }
    let long: Vec<_> = own.iter().filter(|p| prompt(p.call) >= 150_000).collect();
    if !long.is_empty() {
        let average = long.iter().map(|p| prompt(p.call)).sum::<i64>() / long.len() as i64;
        add("context", "context", "Long context".into(),
            format!("{} of {} averaged {} tokens", long.len(), requests(own.len()), fmt_compact_tokens(average)),
            hours(&long, &|p| p.read));
    }
    if let Some(top) = t.agents.first() {
        let mut h = vec![0.0; 24];
        for a in &t.agents { for (x, y) in h.iter_mut().zip(&a.hours) { *x += y; } }
        let calls: usize = t.agents.iter().map(|a| a.calls).sum();
        if t.agents.len() == 1 {
            add("agents", "agents", format!("Agent: {}", top.role), format!("{} on {}", requests(calls), top.model), h);
        } else {
            add("agents", "agents", format!("{} agents", t.agents.len()),
                format!("{}, most by {}", requests(calls), top.role), h);
        }
    }
    let all: Vec<_> = own.iter().collect();
    let tokens = |n: i64| fmt_compact_tokens(n);
    let written = all.iter().map(|p| p.call.output).sum();
    let answers = all.iter().filter(|p| p.call.output >= 8_000).count();
    let mut detail = format!("{} written", tokens(written));
    if answers > 0 { detail += &format!(", {answers} answer{} over 8k", if answers == 1 { "" } else { "s" }); }
    add("output", "output", "Output".into(), detail, hours(&all, &|p| p.output));
    let added = |p: &Priced| (p.call.input + p.call.cw - p.lost).max(0);
    let big = all.iter().filter(|p| added(p) >= 20_000).count();
    let mut detail = format!("{} added", tokens(all.iter().map(|p| added(p)).sum()));
    if big > 0 { detail += &format!(", {} over 20k", requests(big)); }
    add("new", "new", "New input".into(), detail, hours(&all, &|p| p.new));
    // Keep what explains a real share of the chat.
    let total: f64 = t.hours.iter().map(Parts::total).sum();
    found.retain(|r| r.cost >= 0.01 && r.cost >= total * 0.03);
    found.sort_by(|a, b| b.cost.total_cmp(&a.cost));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: f64 = 1_800_000_000.0;

    fn call(provider: &str, model: &str, minutes_ago: f64, input: i64, cr: i64, cw: i64, output: i64) -> CallRecord {
        CallRecord {
            billing_provider: provider.into(), t3_thread_id: None, turn_id: None, id: None, rid: None,
            ts: Some(NOW - minutes_ago * 60.0), model: model.into(), input, output, cr, cw,
            cw1h: if provider == "claude" { cw } else { 0 }, speed: "standard".into(),
            turn: None, window: None, estimated: false,
        }
    }

    fn total(t: &Timeline) -> f64 { t.hours.iter().map(Parts::total).sum() }

    #[test]
    fn only_tokens_that_were_cached_before_count_as_a_miss() {
        let cat = pricing::load_bundled_snapshot();
        let m = "claude-opus-5-6";
        let calls = [
            call("claude", m, 300.0, 10, 0, 100_000, 100), // The first prompt is new, not missed.
            call("claude", m, 299.0, 10, 100_000, 30_000, 100), // So is a large file.
            call("claude", m, 200.0, 10, 0, 131_000, 100), // More than an hour later.
            call("claude", m, 199.0, 10, 20_000, 112_000, 100), // The prefix changed.
            call("claude", m, 198.0, 10, 0, 30_000, 100), // Compacted.
            call("claude", m, 197.0, 10, 30_000, 500, 100),
        ];
        let t = build(&calls, &[], NOW, &cat, &Lifetimes::default());
        let missed: Vec<_> = t.points.iter().map(|p| p.miss > 0.0).collect();
        assert_eq!(missed, [false, false, true, true, false, false]);
        assert_eq!(t.points.iter().filter(|p| p.compacted).count(), 1);
        let actual: f64 = calls.iter().map(|c| pricing::cost(
            Some(m), c.input, c.output, c.cr, c.cw, c.cw1h, "standard", &cat).unwrap()).sum();
        assert!((total(&t) - actual).abs() < 1e-9);
        // 130,010 tokens at the one-hour write rate instead of the read rate.
        assert!((t.points[2].miss - 130_010.0 * (8.0 - 0.2) / 1e6).abs() < 1e-3, "{}", t.points[2].miss);
        let titles: Vec<_> = t.reasons.iter().map(|r| r.title.as_str()).collect();
        assert!(titles.contains(&"Cache expired while idle") && titles.contains(&"Cache lost mid-chat"));
        assert!(t.reasons.iter().find(|r| r.title.contains("idle")).unwrap().detail.contains("2 h"));
    }

    #[test]
    fn agents_older_calls_and_side_requests_reconcile() {
        let cat = pricing::load_bundled_snapshot();
        let (a, b) = ("gpt-6.3-astra", "gpt-6.2-sol");
        let main = [
            call("codex", a, 26.0 * 60.0, 60_000, 0, 0, 10),
            call("codex", a, 23.5 * 60.0, 62_000, 0, 0, 10), // Compared with the older request.
            call("codex", b, 62.0, 900, 0, 0, 10), // A title request does not replace the baseline.
            call("codex", a, 61.0, 1_000, 61_000, 0, 9_000),
            call("codex", b, 60.0, 72_000, 0, 0, 10), // The chat moves to another model.
        ];
        let helper = [call("claude", "claude-opus-5-6", 30.0, 10, 0, 50_000, 100)];
        let agents = [AgentCalls { id: "x".into(), role: "reviewer".into(), calls: &helper }];
        let t = build(&main, &agents, NOW, &cat, &Lifetimes::default());
        assert_eq!(t.points.len(), 4);
        assert_eq!(t.points.iter().map(|p| p.miss > 0.0).collect::<Vec<_>>(), [true, false, false, true]);
        assert!(t.reasons.iter().any(|r| r.title == "Switched model"));
        assert_eq!(t.calls, 5);
        assert_eq!(t.providers.len(), 2);
        assert!((t.hours[23].agents - t.agents[0].hours[23]).abs() < 1e-12);
        let by_model: f64 = t.models.iter().flat_map(|m| &m.hours).sum();
        assert!((by_model - total(&t)).abs() < 1e-9);
        assert!(t.reasons.iter().any(|r| r.title == "Agent: reviewer"));
        assert!(t.reasons.windows(2).all(|r| r[0].cost >= r[1].cost));
    }

    #[test]
    fn lifetimes_come_from_past_pauses_with_a_30_minute_default() {
        let chat = |model: &str, pause: f64, kept: bool| vec![
            call("codex", model, pause, 50_000, 0, 0, 1),
            call("codex", model, 0.0, if kept { 1_000 } else { 51_000 }, if kept { 50_000 } else { 0 }, 0, 1),
        ];
        let mut chats = vec![];
        for _ in 0..5 {
            chats.push(chat("short", 7.0, false));
            chats.push(chat("long", 40.0, true));
        }
        chats.push(chat("rare", 7.0, false));
        let l = Lifetimes::learn(chats.iter().map(Vec::as_slice));
        assert_eq!([l.get("short"), l.get("long"), l.get("rare"), l.get("new")], [300.0, 3600.0, 1800.0, 1800.0]);
        let writes = [call("claude", "c", 5.0, 1, 0, 9, 1), call("claude", "c", 1.0, 1, 9, 0, 1)];
        assert_eq!(recorded_lifetime(&writes.iter().collect::<Vec<_>>()), Some(3600.0));
    }
}
