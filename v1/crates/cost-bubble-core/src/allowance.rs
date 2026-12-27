//! What a subscription limit is worth at API prices. Providers report only a
//! percentage, so this compares it with the spend recorded here over the same
//! time. Use on other machines or on the web makes the result too low.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::limits::{model_group, RawWindow, Reading};

/// Periods to learn from, and how much of a limit makes an estimate steady.
const KEEP: usize = 12;
const MIN_POINTS: f64 = 5.0;
const MIN_SPENT: f64 = 1.0;
const MIN_TOTAL: f64 = 2.0;
const ENOUGH_POINTS: f64 = 100.0;
/// Reset times move by a few seconds between readings.
const SAME_RESET: f64 = 900.0;
/// Antigravity stamps calls at request start, while resetTime is set once the
/// opening request finishes and starts the window.
const ANTIGRAVITY_START_SLACK: f64 = 120.0;
/// The longest limit to learn, with room for a late reading.
pub const HISTORY_SECONDS: f64 = 9.0 * 86_400.0;

/// One call a subscription paid for. `cost` is `None` without a known price.
#[derive(Debug, Clone)]
pub struct PlanCall {
    pub provider: String,
    pub ts: f64,
    pub group: Option<&'static str>,
    pub cost: Option<f64>,
}

/// Dollars a full limit is worth, and the measurements behind it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Estimate {
    pub total: f64,
    pub spent: f64,
    /// Percentage points of the limit that `spent` used.
    pub points: f64,
    pub periods: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Period {
    provider: String,
    plan: Option<String>,
    seconds: f64,
    group: Option<String>,
    resets_at: f64,
    /// Where measuring began. Usually the start of the limit, at 0%.
    from: f64,
    from_used: f64,
    at: f64,
    used: f64,
    spent: f64,
}

impl Period {
    fn is_for(&self, provider: &str, w: &RawWindow) -> bool {
        self.provider == provider && Some(self.seconds) == w.seconds && self.group == w.group
    }
}

#[derive(Debug, Default)]
pub struct History {
    path: PathBuf,
    periods: Vec<Period>,
}

impl History {
    pub fn load(path: &Path) -> Self {
        let periods = std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { path: path.to_path_buf(), periods }
    }

    /// Learn from a reading. Only whole-priced spend counts.
    pub(crate) fn observe(&mut self, provider: &str, reading: &Reading, calls: &[PlanCall]) {
        let before = self.periods.clone();
        for w in &reading.windows {
            self.observe_window(provider, reading, w, calls);
        }
        if self.periods != before {
            crate::pricing::write_json_atomic(&self.path, &self.periods);
        }
    }

    fn observe_window(&mut self, provider: &str, reading: &Reading, w: &RawWindow, calls: &[PlanCall]) {
        let (Some(seconds), Some(resets_at)) = (w.seconds, w.resets_at) else { return };
        let at = reading.observed_at;
        if w.dollars.is_some() || at >= resets_at || seconds > HISTORY_SECONDS {
            return;
        }
        let index = self.periods.iter().position(|p| p.is_for(provider, w) && (p.resets_at - resets_at).abs() < SAME_RESET);
        let index = match index {
            // A new plan, or a percentage that fell, means the limit itself
            // changed. Measure only from here on.
            Some(i) if self.periods[i].plan != reading.plan || w.used < self.periods[i].used - 1.0 => {
                let p = &mut self.periods[i];
                if at <= p.at { return; }
                *p = Period { plan: reading.plan.clone(), from: at, from_used: w.used, at, used: w.used, spent: 0.0, ..p.clone() };
                return;
            }
            Some(i) => i,
            None => {
                // After a plan change the running limit started under the old plan.
                let switched = self.periods.iter().rev().find(|p| p.is_for(provider, w))
                    .is_some_and(|p| p.plan != reading.plan && p.resets_at > at);
                // Do not push empty unused periods: rolling reset times at 0% would evict learned history.
                if w.used <= 0.0 && !switched {
                    return;
                }
                let (from, from_used) = if switched { (at, w.used) } else { (resets_at - seconds, 0.0) };
                self.periods.push(Period {
                    provider: provider.into(), plan: reading.plan.clone(), seconds, group: w.group.clone(),
                    resets_at, from, from_used, at: from, used: from_used, spent: 0.0,
                });
                let mine: Vec<_> = self.periods.iter().enumerate()
                    .filter(|(_, p)| p.is_for(provider, w)).map(|(i, _)| i).collect();
                if mine.len() > KEEP { self.periods.remove(mine[0]); }
                self.periods.len() - 1
            }
        };
        let prev_at = self.periods.iter().enumerate()
            .filter(|&(i, q)| i != index && q.is_for(provider, w) && q.resets_at < self.periods[index].resets_at - SAME_RESET)
            .map(|(_, q)| q.at)
            .fold(f64::NEG_INFINITY, f64::max);
        let p = &mut self.periods[index];
        // At 100% further spend is on credits, or was never allowed.
        if w.used >= 100.0 || at < p.at { return; }
        let start = if provider == "antigravity" && p.from_used == 0.0 {
            (p.from - ANTIGRAVITY_START_SLACK).max(prev_at)
        } else {
            p.from
        };
        let mut spent = 0.0;
        for c in calls.iter().filter(|c| c.provider == provider && c.ts > start && c.ts <= at) {
            if w.group.as_deref().is_some_and(|g| c.group != Some(g)) { continue; }
            let Some(cost) = c.cost else { return };
            spent += cost;
        }
        // The same reading again can find late calls, but old ones may be gone.
        if at == p.at { spent = spent.max(p.spent); }
        (p.at, p.used, p.spent) = (at, w.used, spent);
    }

    /// Newest periods first, until they cover about one full limit.
    pub(crate) fn estimate(&self, provider: &str, plan: Option<&str>, w: &RawWindow) -> Option<Estimate> {
        let mut e = Estimate { total: 0.0, spent: 0.0, points: 0.0, periods: 0 };
        for p in self.periods.iter().rev().filter(|p| p.is_for(provider, w) && p.plan.as_deref() == plan) {
            let points = p.used - p.from_used;
            if points <= 0.0 { continue; }
            e.spent += p.spent;
            e.points += points;
            e.periods += 1;
            if e.points >= ENOUGH_POINTS { break; }
        }
        // Without enough spend here the limit was mostly used somewhere else,
        // and rounding sub-$2 totals produces contradictory "$1 of about $1" text.
        e.total = window_value(e.spent, e.points)?;
        Some(e)
    }
}

pub(crate) fn window_value(spent: f64, points: f64) -> Option<f64> {
    if points < MIN_POINTS || spent < MIN_SPENT { return None; }
    let total = 100.0 * spent / points;
    (total >= MIN_TOTAL).then_some(total)
}

pub fn plan_call(provider: &str, model: &str, ts: f64, cost: Option<f64>) -> PlanCall {
    PlanCall { provider: provider.into(), ts, group: model_group(provider, model), cost }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WEEK: f64 = 604_800.0;
    const START: f64 = 1_800_000_000.0;

    fn window(used: f64, start: f64) -> RawWindow {
        RawWindow { label: "Weekly".into(), dollars: None, used, resets_at: Some(start + WEEK), seconds: Some(WEEK), group: None }
    }
    fn reading(plan: &str, at: f64, used: f64, start: f64) -> Reading {
        Reading { observed_at: at, windows: vec![window(used, start)], credits: false, plan: Some(plan.into()) }
    }
    fn call(ts: f64, cost: f64) -> PlanCall { plan_call("codex", "gpt-6.3-astra", ts, Some(cost)) }

    #[test]
    fn learns_the_value_of_a_limit_and_keeps_it_after_the_reset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.json");
        let mut h = History::load(&path);
        let calls = [call(START - 5.0, 99.0), call(START + 10.0, 20.0), call(START + 500.0, 24.0), call(START + 2000.0, 500.0)];
        h.observe("codex", &reading("pro", START + 20.0, 2.0, START), &calls);
        assert_eq!(h.estimate("codex", Some("pro"), &window(2.0, START)), None, "too little to go by");
        h.observe("codex", &reading("pro", START + 600.0, 4.4, START + 3.0), &calls);
        assert_eq!(h.estimate("codex", Some("pro"), &window(0.0, START)), None);
        h.observe("codex", &reading("pro", START + 700.0, 5.5, START), &calls);
        let e = h.estimate("codex", Some("pro"), &window(0.0, START)).unwrap();
        assert_eq!((e.total.round(), e.spent, e.periods), (800.0, 44.0, 1));
        // Spend on credits after 100% is not part of the limit.
        h.observe("codex", &reading("pro", START + 3000.0, 100.0, START), &calls);
        let h = History::load(&path);
        assert_eq!(h.estimate("codex", Some("pro"), &window(0.0, START + WEEK)), Some(e));
        assert_eq!(h.estimate("codex", Some("plus"), &window(0.0, START)), None);
        assert_eq!(h.estimate("claude", Some("pro"), &window(0.0, START)), None);
    }

    #[test]
    fn a_plan_change_starts_over_from_the_current_percentage() {
        let mut h = History::default();
        let calls = [call(START + 10.0, 100.0), call(START + 2000.0, 20.0)];
        h.observe("codex", &reading("pro", START + 100.0, 10.0, START), &calls);
        // The provider may keep the reset time or begin a new period.
        for start in [START, START + 50_000.0] {
            let mut h = History { path: PathBuf::new(), periods: h.periods.clone() };
            h.observe("codex", &reading("plus", START + 1000.0, 50.0, start), &calls);
            assert_eq!(h.estimate("codex", Some("plus"), &window(0.0, START)), None);
            h.observe("codex", &reading("plus", START + 3000.0, 60.0, start), &calls);
            assert_eq!(h.estimate("codex", Some("plus"), &window(0.0, START)).unwrap().total, 200.0);
        }
    }

    #[test]
    fn unpriced_calls_and_other_model_pools_do_not_count() {
        let mut h = History::default();
        let mut r = reading("pro", START + 100.0, 10.0, START);
        h.observe("codex", &r, &[call(START + 1.0, 50.0), plan_call("codex", "new", START + 2.0, None)]);
        assert_eq!(h.estimate("codex", Some("pro"), &r.windows[0]), None);
        r.windows[0].group = Some("gemini".into());
        let agy = |model, cost| plan_call("antigravity", model, START + 5.0, Some(cost));
        h.observe("antigravity", &r, &[agy("gemini-4-neon", 30.0), agy("claude-opus-5-5", 70.0)]);
        assert_eq!(h.estimate("antigravity", Some("pro"), &r.windows[0]).unwrap().total, 300.0);
    }

    #[test]
    fn antigravity_includes_opening_call_and_skips_empty_rolling_windows() {
        let mut h = History::default();
        let mut w3p = window(50.0, START);
        w3p.group = Some("3p".into());
        let r = Reading { observed_at: START + 100.0, windows: vec![w3p.clone()], credits: false, plan: None };
        let calls = [
            plan_call("antigravity", "claude-opus-5-5-high", START - 21.3, Some(1.69)),
            plan_call("antigravity", "claude-opus-5-5-high", START + 1.1, Some(0.53)),
        ];
        h.observe("antigravity", &r, &calls);
        let e = h.estimate("antigravity", None, &w3p).unwrap();
        assert!((e.spent - 2.22).abs() < 1e-6);
        assert!((e.total - 4.44).abs() < 1e-6);

        // Rolling 0%-used windows must not evict learned periods.
        let five_h = 18_000.0;
        let w5 = |used, start| RawWindow {
            label: "5-hour".into(), dollars: None, used, resets_at: Some(start + five_h), seconds: Some(five_h), group: Some("gemini".into()),
        };
        let learned = Reading { observed_at: START + 100.0, windows: vec![w5(20.0, START)], credits: false, plan: None };
        h.observe("antigravity", &learned, &[plan_call("antigravity", "gemini-4-neon", START + 5.0, Some(10.0))]);
        for k in 1..=20 {
            let s = START + k as f64 * 1200.0;
            let empty = Reading { observed_at: s + 100.0, windows: vec![w5(0.0, s)], credits: false, plan: None };
            h.observe("antigravity", &empty, &[]);
        }
        assert_eq!(h.estimate("antigravity", None, &w5(0.0, START + 50_000.0)).unwrap().total, 50.0);

        // Sub-$2 implied limits (e.g. used mostly on another machine) are suppressed.
        let mut h2 = History::default();
        h2.observe("antigravity", &r, &[plan_call("antigravity", "claude-opus-5-5-high", START + 1.1, Some(0.53))]);
        assert_eq!(h2.estimate("antigravity", None, &w3p), None);
    }
}
