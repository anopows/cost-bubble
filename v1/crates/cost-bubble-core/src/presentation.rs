use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::codex_sessions::RecentChat;
use crate::local_usage::{CostDriver, DailyTotal, SessionHelper, SpendDetail, TokenDetail, Usage};

pub const BURN_CUTOFF: f64 = 0.15;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TokenTone {
    Mint,
    Cyan,
    Yellow,
    Orange,
    Red,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BreakdownMetric {
    pub label: String,
    pub value: String,
}

impl BreakdownMetric {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CostSplit {
    pub uncached: f64,
    pub cached: f64,
    pub output: f64,
    pub subagents: f64,
}

impl CostSplit {
    pub fn total(&self) -> f64 {
        self.uncached + self.cached + self.output + self.subagents
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HourlyBucket {
    pub start: f64,
    pub uncached: f64,
    pub cached: f64,
    pub output: f64,
    pub subagents: f64,
}

impl HourlyBucket {
    pub fn total(&self) -> f64 {
        self.uncached + self.cached + self.output + self.subagents
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TokenBreakdown {
    pub tokens: Option<i64>,
    #[serde(rename = "contextWindow")]
    pub context_window: Option<i64>,
    #[serde(rename = "cachedInput")]
    pub cached_input: Option<i64>,
    #[serde(rename = "freshInput")]
    pub fresh_input: Option<i64>,
    pub model: Option<String>,
    pub tone: Option<TokenTone>,
    pub badge: Option<String>,
    #[serde(rename = "tierThreshold")]
    pub tier_threshold: Option<i64>,
    #[serde(rename = "tierMultiplier")]
    pub tier_multiplier: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SubagentRow {
    pub id: String,
    pub role: String,
    pub model: Option<String>,
    pub detail: String,
    pub clickable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct CostBreakdown {
    #[serde(default)]
    pub models: std::collections::BTreeMap<String, crate::local_usage::ModelCost>,
    #[serde(rename = "lifetimeAgents")]
    pub lifetime_agents: Vec<SubagentRow>,
    #[serde(rename = "lifetimeExtra")]
    pub lifetime_extra: Option<BreakdownMetric>,
    #[serde(rename = "mainCost")]
    pub main_cost: Option<f64>,
    #[serde(rename = "lifetimeMain")]
    pub lifetime_main: Option<f64>,
    pub title: String,
    pub total: String,
    pub model: Option<String>,
    pub lifetime: Option<String>,
    pub pinned: bool,
    #[serde(rename = "windowDescription")]
    pub window_description: Option<String>,
    #[serde(rename = "tokenTone")]
    pub token_tone: Option<TokenTone>,
    #[serde(rename = "tokenBadge")]
    pub token_badge: Option<String>,
    #[serde(rename = "tokenSummary")]
    pub token_summary: Option<TokenBreakdown>,
    pub calls: Option<String>,
    #[serde(rename = "burnHot")]
    pub burn_hot: bool,
    pub windows: Vec<BreakdownMetric>,
    #[serde(rename = "costSplit")]
    pub cost_split: Option<CostSplit>,
    #[serde(rename = "cacheHitPercent")]
    pub cache_hit_percent: Option<i64>,
    #[serde(rename = "cacheWarning")]
    pub cache_warning: bool,
    #[serde(rename = "cacheMissOverhead")]
    pub cache_miss_overhead: Option<f64>,
    pub tokens: Vec<BreakdownMetric>,
    #[serde(rename = "inputShare")]
    pub input_share: Option<f64>,
    pub cache: Vec<BreakdownMetric>,
    pub unit: Option<String>,
    pub turns: Vec<f64>,
    pub buckets: Vec<HourlyBucket>,
    pub drivers: Vec<CostDriver>,
    pub rates: Vec<BreakdownMetric>,
    pub subagents: Vec<SubagentRow>,
    #[serde(rename = "extraSubagents")]
    pub extra_subagents: Option<BreakdownMetric>,
    #[serde(rename = "reviewSummary")]
    pub review_summary: Option<BreakdownMetric>,
    pub helpers: Vec<BreakdownMetric>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DisplayRow {
    pub latest: Option<crate::local_usage::LatestPrompt>,
    #[serde(rename = "cacheIdle")]
    pub cache_idle: bool,
    pub partial: bool,
    pub id: String,
    pub amount: String,
    pub title: String,
    pub tooltip: String,
    pub current: bool,
    pub daily: bool,
    #[serde(rename = "showArrow")]
    pub show_arrow: bool,
    #[serde(rename = "contextFraction")]
    pub context_fraction: Option<f64>,
    #[serde(rename = "contextTokens")]
    pub context_tokens: Option<i64>,
    #[serde(rename = "tokenTone")]
    pub token_tone: TokenTone,
    #[serde(rename = "tokenFill")]
    pub token_fill: f64,
    #[serde(rename = "agentCount")]
    pub agent_count: usize,
    pub opacity: f64,
    #[serde(rename = "burnHot")]
    pub burn_hot: bool,
    #[serde(rename = "cacheWarnPercent")]
    pub cache_warn_percent: Option<i64>,
    #[serde(rename = "inlineTokens")]
    pub inline_tokens: Option<String>,
    #[serde(rename = "contextWindow")]
    pub context_window: Option<i64>,
    #[serde(rename = "cacheHitPercent")]
    pub cache_hit_percent: Option<i64>,
    pub calls: Option<i64>,
}

pub fn format_int(n: i64) -> String {
    let neg = n < 0;
    let s = n.unsigned_abs().to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3 + 1);
    if neg {
        out.push('-');
    }
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

pub fn formatted_cost(value: Option<f64>, pending: bool) -> String {
    match value {
        None => if pending { "…" } else { "—" }.to_string(),
        Some(v) if v == 0.0 => "$0.00".to_string(),
        Some(v) if v < 0.01 => "<$0.01".to_string(),
        Some(v) => format!("${:.2}", v),
    }
}

/// Compact fixed-width-friendly dollar formatting for pill rows:
/// `$0.12`, `$4.77`, `$10.3`, `$123`, `$1.54k`, `$12.3k`, `$123k`, `$1.54M`.
pub fn formatted_compact_cost(value: Option<f64>, pending: bool) -> String {
    match value {
        None => if pending { "…" } else { "—" }.to_string(),
        Some(v) if !v.is_finite() || v <= 0.0 => "$0.00".to_string(),
        Some(v) if v < 0.01 => "<$0.01".to_string(),
        Some(v) if v < 9.995 => format!("${:.2}", v),
        Some(v) if v < 99.95 => format!("${:.1}", v),
        Some(v) if v < 999.5 => format!("${:.0}", v),
        Some(v) if v < 9_995.0 => format!("${:.2}k", v / 1_000.0),
        Some(v) if v < 99_950.0 => format!("${:.1}k", v / 1_000.0),
        Some(v) if v < 999_500.0 => format!("${:.0}k", v / 1_000.0),
        Some(v) if v < 9_995_000.0 => format!("${:.2}M", v / 1_000_000.0),
        Some(v) if v < 99_950_000.0 => format!("${:.1}M", v / 1_000_000.0),
        Some(v) => format!("${:.0}M", v / 1_000_000.0),
    }
}

pub fn formatted_compact_tokens(count: i64) -> String {
    let n = count.max(0);
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 10_000 {
        format!("{}k", (n as f64 / 1000.0).round() as i64)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1000.0)
    } else {
        n.to_string()
    }
}

impl DailyTotal {
    pub fn display(&self) -> String {
        formatted_cost(self.cost, false)
    }
}

impl Usage {
    // Spend ages out after 24 hours, but the next send still uses the same
    // thread. Never borrow its older cost, rates or driver list.
    pub fn latest_prompt<'a>(
        recent: Option<&'a Self>,
        lifetime: Option<&'a Self>,
    ) -> Option<&'a crate::local_usage::LatestPrompt> {
        recent.and_then(|u| u.latest.as_ref())
            .or_else(|| lifetime.and_then(|u| u.latest.as_ref()))
    }

    pub fn display_cost(&self) -> String {
        formatted_cost(self.cost, false)
    }

    pub fn display_compact_cost(&self) -> String {
        formatted_compact_cost(self.cost, false)
    }

    pub fn total_prompt_tokens(&self) -> i64 {
        self.input_tokens.unwrap_or(0)
            + self.cache_read_tokens.unwrap_or(0)
            + self.cache_write_tokens.unwrap_or(0)
    }

    pub fn cache_hit_percent(&self) -> Option<i64> {
        let cached = self.cache_read_tokens?;
        let total = self.total_prompt_tokens();
        if total <= 0 {
            return None;
        }
        Some(((cached as f64 * 100.0) / total as f64).round() as i64)
    }

    pub fn cache_warning_percent(&self, context_tokens: Option<i64>) -> Option<i64> {
        let pct = self.cache_hit_percent()?;
        if pct >= 60 {
            return None;
        }
        if context_tokens.unwrap_or(0) >= 80_000 || self.total_prompt_tokens() >= 150_000 {
            Some(pct)
        } else {
            None
        }
    }

    /// Fold a flat list of descendants against direct reports for the same period.
    /// Keep native Claude helpers already priced in the parent, and never price
    /// a descendant from the lifetime costs in overview metadata.
    pub fn including_helpers(&self, helpers: &[SessionHelper], raw: &HashMap<String, Usage>) -> Usage {
        let mut seen = std::collections::HashSet::new();
        let mut children = Vec::new();
        let mut agents = Vec::new();
        for helper in helpers {
            if !seen.insert(&helper.id) {
                continue;
            }
            if let Some(child) = raw.get(&helper.id) {
                children.push(child.clone());
                agents.push(SessionHelper { cost: child.cost, calls: child.calls, ..helper.clone() });
            }
        }
        let mut combined = self.including(&children);
        combined.agents.extend(agents);
        combined
    }

    pub fn including(&self, children: &[Usage]) -> Usage {
        if children.is_empty() {
            return self.clone();
        }
        let sum_i64 = |f: fn(&Usage) -> Option<i64>| -> Option<i64> {
            let mut acc = f(self).unwrap_or(0);
            for c in children {
                if let Some(v) = f(c) {
                    acc += v;
                }
            }
            Some(acc)
        };
        let known: Vec<f64> = std::iter::once(self)
            .chain(children.iter())
            .filter_map(|u| u.cost)
            .collect();
        let partial = known.len() < children.len() + usize::from(self.unresolved || self.calls.is_some() || self.cost.is_some())
            || std::iter::once(self)
                .chain(children.iter())
                .any(|u| u.partial_cost == Some(true));
        let sum: f64 = known.iter().sum();
        let estimated = if known.is_empty() || (partial && sum == 0.0) {
            None
        } else {
            Some(sum)
        };
        let child_spend: f64 = children.iter().filter_map(|u| u.cost).sum();
        let merged_sub = self.subagent_cost.unwrap_or(0.0) + child_spend;
        let overheads: Vec<f64> = std::iter::once(self)
            .chain(children.iter())
            .filter_map(|u| u.cache_miss_overhead)
            .collect();
        let merged_overhead = if overheads.is_empty() {
            None
        } else {
            Some(overheads.into_iter().sum())
        };
        let ended = std::iter::once(self)
            .chain(children.iter())
            .filter_map(|u| u.ended)
            .fold(None::<f64>, |acc, v| Some(acc.map_or(v, |p| p.max(v))));

        let mut models = self.models.clone();
        for child in children {
            for (name, costs) in &child.models {
                let model = models.entry(name.clone()).or_default();
                model.uncached += costs.uncached;
                model.cached += costs.cached;
                model.output += costs.output;
            }
        }
        Usage {
            unresolved: self.unresolved || children.iter().any(|u| u.unresolved),
            models,
            has_unpriced: self.has_unpriced || children.iter().any(|u| u.has_unpriced),
            agents: self.agents.clone(),
            latest: self.latest.clone(),
            cost: estimated,
            active: self.active + children.iter().map(|u| u.active).sum::<f64>(),
            ended,
            calls: sum_i64(|u| u.calls),
            input_tokens: sum_i64(|u| u.input_tokens),
            output_tokens: sum_i64(|u| u.output_tokens),
            cache_read_tokens: sum_i64(|u| u.cache_read_tokens),
            cache_write_tokens: sum_i64(|u| u.cache_write_tokens),
            partial_cost: Some(partial),
            uncached_cost: self.uncached_cost,
            cached_cost: self.cached_cost,
            output_cost: self.output_cost,
            subagent_cost: if merged_sub > 0.0 {
                Some(merged_sub)
            } else {
                None
            },
            cache_miss_overhead: merged_overhead,
        }
    }
}

impl SpendDetail {
    pub fn recent_cost(&self, seconds: f64, now: f64) -> f64 {
        self.recent
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .filter(|e| e[0] > now - seconds && e[0] <= now + 60.0 && e[1] > 0.0)
            .map(|e| e[1])
            .sum()
    }

    pub fn decay_score(&self, now: f64, half_life: f64) -> f64 {
        self.recent
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .filter(|e| e[0] <= now + 60.0 && e[1] > 0.0)
            .map(|e| {
                let age = (now - e[0]).max(0.0);
                e[1] * 0.5f64.powf(age / half_life)
            })
            .sum()
    }

    pub fn is_burn_hot(&self, now: f64) -> bool {
        self.decay_score(now, 150.0) >= 1.5 || self.recent_cost(300.0, now) >= 1.5
    }
}

impl TokenDetail {
    pub fn fraction(&self) -> Option<f64> {
        let ctx = self.context.filter(|&c| c >= 0)?;
        let win = self.context_window.filter(|&w| w > 0)?;
        Some((ctx as f64 / win as f64).min(1.0))
    }

    pub fn window_description(&self) -> String {
        match (self.fraction(), self.context_window) {
            (Some(frac), Some(win)) => {
                format!("{}% of {} tokens", (frac * 100.0).round() as i64, format_int(win))
            }
            _ => "Context window unavailable".to_string(),
        }
    }
}

pub fn usage_tip(usage: Option<&Usage>, amount: &str) -> String {
    let mut parts = vec![format!("Last 24 h estimate  {}", amount)];
    if let Some(u) = usage {
        if let Some(calls) = u.calls {
            parts.push(format!("{} model calls", format_int(calls)));
        }
        if let (Some(inp), Some(out)) = (u.input_tokens, u.output_tokens) {
            parts.push(format!(
                "{} input · {} output tokens",
                format_int(inp),
                format_int(out)
            ));
        }
        if let Some(cached) = u.cache_read_tokens {
            if cached > 0 {
                if let Some(pct) = u.cache_hit_percent() {
                    parts.push(format!(
                        "{} cache-read tokens ({}% cache hit)",
                        format_int(cached),
                        pct
                    ));
                } else {
                    parts.push(format!("{} cache-read tokens", format_int(cached)));
                }
            }
        }
    }
    parts.join("\n")
}

pub fn token_tone(tokens: Option<i64>) -> TokenTone {
    let t = tokens.unwrap_or(0);
    if t >= 300_000 {
        TokenTone::Red
    } else if t >= 200_000 {
        TokenTone::Orange
    } else if t >= 100_000 {
        TokenTone::Yellow
    } else if t >= 50_000 {
        TokenTone::Cyan
    } else {
        TokenTone::Mint
    }
}

pub fn token_fill(tokens: Option<i64>) -> Option<f64> {
    let t = tokens?;
    if t < 0 {
        return None;
    }
    if t == 0 {
        return Some(0.0);
    }
    if t < 50_000 {
        Some((0.25 * t as f64 / 50_000.0).max(0.08))
    } else if t < 100_000 {
        Some(0.25 + 0.25 * (t - 50_000) as f64 / 50_000.0)
    } else if t < 200_000 {
        Some(0.50 + 0.25 * (t - 100_000) as f64 / 100_000.0)
    } else if t < 300_000 {
        Some(0.75 + 0.25 * (t - 200_000) as f64 / 100_000.0)
    } else {
        Some(1.0)
    }
}

pub fn token_badge_text(tokens: Option<i64>) -> &'static str {
    let t = tokens.unwrap_or(0);
    if t >= 300_000 {
        "300k+"
    } else if t >= 200_000 {
        "200–300k"
    } else if t >= 100_000 {
        "100–200k"
    } else if t >= 50_000 {
        "50–100k"
    } else {
        "0–50k"
    }
}

pub fn row_opacity(current: bool, expanded: bool, decay_score: f64, fallback_idle: bool) -> f64 {
    if current {
        return 1.0;
    }
    if fallback_idle && !expanded {
        return 0.30;
    }
    if expanded {
        let norm = (decay_score / 1.4).clamp(0.0, 1.0);
        0.58 + norm * 0.34
    } else {
        let norm = ((decay_score - BURN_CUTOFF) / 1.1).clamp(0.0, 1.0);
        0.38 + norm * 0.52
    }
}

pub fn compact_chats<'a, F>(chats: &[RecentChat], now: f64, metrics: F) -> Vec<RecentChat>
where
    F: Fn(&str) -> Option<&'a SpendDetail>,
{
    let mut scored: Vec<(RecentChat, f64)> = chats
        .iter()
        .filter_map(|chat| {
            let score = metrics(&chat.id)
                .map(|m| m.decay_score(now, 150.0))
                .unwrap_or(0.0);
            if score >= BURN_CUTOFF {
                Some((chat.clone(), score))
            } else {
                None
            }
        })
        .collect();
    scored.sort_by(|a, b| {
        if (a.1 - b.1).abs() > 1e-6 {
            b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal)
        } else if a.0.updated != b.0.updated {
            b.0.updated
                .unwrap_or(0.0)
                .partial_cmp(&a.0.updated.unwrap_or(0.0))
                .unwrap_or(std::cmp::Ordering::Equal)
        } else {
            a.0.id.cmp(&b.0.id)
        }
    });
    scored.into_iter().take(2).map(|(c, _)| c).collect()
}

pub fn merge_helpers(metadata: &[SessionHelper], usage: &[SessionHelper]) -> Vec<SessionHelper> {
    let mut by_id: HashMap<String, SessionHelper> = HashMap::new();
    for item in metadata.iter().chain(usage.iter()).cloned() {
        let mut next = item;
        if let Some(prev) = by_id.get(&next.id) {
            next.reviewer = prev.reviewer || next.reviewer;
            next.cost = next.cost.or(prev.cost);
            next.calls = next.calls.or(prev.calls);
            next.role = next.role.or_else(|| prev.role.clone());
            next.model = next.model.or_else(|| prev.model.clone());
        }
        by_id.insert(next.id.clone(), next);
    }
    let mut out: Vec<_> = by_id.into_values().collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

pub fn subagent_rows(
    all: &[SessionHelper],
    clickable: bool,
) -> (Vec<SubagentRow>, Option<BreakdownMetric>) {
    let mut sorted: Vec<&SessionHelper> = all.iter().filter(|h| !h.reviewer).collect();
    sorted.sort_by(|a, b| {
        let ca = a.cost.unwrap_or(-1.0);
        let cb = b.cost.unwrap_or(-1.0);
        if (ca - cb).abs() > f64::EPSILON {
            return cb.partial_cmp(&ca).unwrap_or(std::cmp::Ordering::Equal);
        }
        let ra = a.calls.unwrap_or(-1);
        let rb = b.calls.unwrap_or(-1);
        if ra != rb {
            return rb.cmp(&ra);
        }
        a.id.cmp(&b.id)
    });

    let rows: Vec<SubagentRow> = sorted
        .iter()
        .take(5)
        .map(|h| {
            let mut parts = Vec::new();
            if let Some(calls) = h.calls {
                parts.push(format!(
                    "{}{}",
                    format_int(calls),
                    if calls == 1 { " call" } else { " calls" }
                ));
            }
            parts.push(formatted_cost(h.cost, false));
            let role = h
                .role
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("subagent")
                .to_string();
            SubagentRow {
                id: h.id.clone(),
                role,
                model: h.model.clone(),
                detail: parts.join(" · "),
                clickable,
            }
        })
        .collect();

    let omitted = if sorted.len() > 5 { &sorted[5..] } else { &[] };
    let overflow = if omitted.is_empty() {
        None
    } else {
        let mut parts = Vec::new();
        let calls: Vec<i64> = omitted.iter().filter_map(|h| h.calls).collect();
        if calls.len() == omitted.len() {
            let total_calls: i64 = calls.iter().sum();
            parts.push(format!(
                "{}{}",
                format_int(total_calls),
                if total_calls == 1 { " call" } else { " calls" }
            ));
        }
        let costs: Vec<f64> = omitted.iter().filter_map(|h| h.cost).collect();
        let amount = if costs.is_empty() {
            "—".to_string()
        } else {
            formatted_cost(Some(costs.iter().sum()), false)
        };
        parts.push(amount);
        Some(BreakdownMetric::new(
            format!("+{} more subagents", omitted.len()),
            parts.join(" · "),
        ))
    };

    (rows, overflow)
}

pub fn review_row(all: &[SessionHelper]) -> Option<BreakdownMetric> {
    let group: Vec<&SessionHelper> = all.iter().filter(|h| h.reviewer).collect();
    if group.is_empty() {
        return None;
    }
    let label = format!("Auto-review ×{}", group.len());
    let mut parts = Vec::new();
    let calls: Vec<i64> = group.iter().filter_map(|h| h.calls).collect();
    if calls.len() == group.len() {
        let num: i64 = calls.iter().sum();
        parts.push(format!(
            "{}{}",
            format_int(num),
            if num == 1 { " call" } else { " calls" }
        ));
    }
    let costs: Vec<f64> = group.iter().filter_map(|h| h.cost).collect();
    let cost_val = if costs.len() == group.len() {
        Some(costs.iter().sum())
    } else {
        None
    };
    parts.push(formatted_cost(cost_val, false));
    Some(BreakdownMetric::new(label, parts.join(" · ")))
}

pub fn helper_rows(all: &[SessionHelper]) -> Vec<BreakdownMetric> {
    [false, true]
        .into_iter()
        .filter_map(|is_rev| {
            let group: Vec<&SessionHelper> =
                all.iter().filter(|h| h.reviewer == is_rev).collect();
            if group.is_empty() {
                return None;
            }
            let label = format!(
                "{} ×{}",
                if is_rev { "Auto-review" } else { "Subagents" },
                group.len()
            );
            let mut parts = Vec::new();
            let calls: Vec<i64> = group.iter().filter_map(|h| h.calls).collect();
            if calls.len() == group.len() {
                let num: i64 = calls.iter().sum();
                parts.push(format!(
                    "{}{}",
                    format_int(num),
                    if num == 1 { " call" } else { " calls" }
                ));
            }
            let costs: Vec<f64> = group.iter().filter_map(|h| h.cost).collect();
            let cost_val = if costs.len() == group.len() {
                Some(costs.iter().sum())
            } else {
                None
            };
            parts.push(formatted_cost(cost_val, false));
            Some(BreakdownMetric::new(label, parts.join(" · ")))
        })
        .collect()
}

pub fn inline_tokens(detail: Option<&TokenDetail>, helpers: &[SessionHelper], loading: bool) -> String {
    let tokens = match detail.and_then(|d| d.context) {
        Some(c) => formatted_compact_tokens(c),
        None => if loading { "…" } else { "—" }.to_string(),
    };
    let count = helpers.iter().filter(|h| !h.reviewer).count();
    if count > 0 {
        format!("{} · {} sub", tokens, count)
    } else {
        tokens
    }
}

impl CostBreakdown {
    pub fn tokens(detail: Option<&TokenDetail>, pinned: bool) -> Self {
        let tone = detail.and_then(|d| d.context).map(|c| token_tone(Some(c)));
        let badge = detail
            .and_then(|d| d.context)
            .map(|c| token_badge_text(Some(c)).to_string());
        Self {
            title: "Context window".to_string(),
            total: detail
                .and_then(|d| d.context)
                .map(format_int)
                .unwrap_or_else(|| "—".to_string()),
            model: detail.and_then(|d| d.model.clone()),
            pinned,
            window_description: Some(
                detail
                    .map(|d| d.window_description())
                    .unwrap_or_else(|| "Context window unavailable".to_string()),
            ),
            token_tone: tone,
            token_badge: badge.clone(),
            token_summary: Some(TokenBreakdown {
                tokens: detail.and_then(|d| d.context),
                context_window: detail.and_then(|d| d.context_window),
                cached_input: detail.and_then(|d| d.cached_input),
                fresh_input: detail.and_then(|d| d.fresh_input),
                model: detail.and_then(|d| d.model.clone()),
                tone,
                badge,
                tier_threshold: detail.and_then(|d| d.tier_threshold),
                tier_multiplier: detail.and_then(|d| d.tier_multiplier),
            }),
            ..Default::default()
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn estimate(
        amount: &str,
        lifetime: &str,
        stats: Option<&Usage>,
        model: Option<String>,
        spend: Option<&SpendDetail>,
        helpers: &[SessionHelper],
        context_tokens: Option<i64>,
        subagents_clickable: bool,
        now: f64,
        pinned: bool,
    ) -> Self {
        let mut content = Self {
            title: "Last 24 h estimate".to_string(),
            total: amount.to_string(),
            model,
            lifetime: Some(lifetime.to_string()),
            pinned,
            calls: stats.and_then(|s| s.calls).map(|c| {
                format!(
                    "{} {}",
                    format_int(c),
                    if c == 1 { "call" } else { "calls" }
                )
            }),
            burn_hot: spend.is_some_and(|s| s.is_burn_hot(now)),
            ..Default::default()
        };

        if let Some(sp) = spend {
            if sp.recent.is_some() {
                for (seconds, label) in [(300.0, "Last 5 min"), (3600.0, "Last hour")] {
                    content.windows.push(BreakdownMetric::new(
                        label,
                        formatted_cost(Some(sp.recent_cost(seconds, now)), false),
                    ));
                }
            }
        }
        content
            .windows
            .push(BreakdownMetric::new("Lifetime", lifetime));

        if let Some(st) = stats {
            content.models = st.models.clone();
            content.cache_hit_percent = st.cache_hit_percent();
            content.cache_warning = !st.latest.as_ref().is_some_and(|l| l.first) && st.cache_warning_percent(context_tokens).is_some();
            content.cache_miss_overhead = st.cache_miss_overhead;

            let unc = st.uncached_cost.unwrap_or(0.0);
            let cac = st.cached_cost.unwrap_or(0.0);
            let out = st.output_cost.unwrap_or(0.0);
            let sub = st.subagent_cost.unwrap_or(0.0);
            if unc + cac + out + sub > 0.0 {
                content.cost_split = Some(CostSplit {
                    uncached: unc,
                    cached: cac,
                    output: out,
                    subagents: sub,
                });
            }
            if st.input_tokens.is_some() || st.output_tokens.is_some() {
                content.tokens = vec![
                    BreakdownMetric::new(
                        "Input",
                        st.input_tokens
                            .map(format_int)
                            .unwrap_or_else(|| "—".to_string()),
                    ),
                    BreakdownMetric::new(
                        "Output",
                        st.output_tokens
                            .map(format_int)
                            .unwrap_or_else(|| "—".to_string()),
                    ),
                ];
            }
            if let (Some(inp), Some(outp)) = (st.input_tokens, st.output_tokens) {
                if inp > 0 || outp > 0 {
                    content.input_share = Some(inp as f64 / (inp + outp) as f64);
                }
            }
            if st.cache_read_tokens.is_some() || st.cache_write_tokens.is_some() {
                content.cache = vec![
                    BreakdownMetric::new(
                        "Cache read",
                        st.cache_read_tokens
                            .map(format_int)
                            .unwrap_or_else(|| "—".to_string()),
                    ),
                    BreakdownMetric::new(
                        "Cache written",
                        st.cache_write_tokens
                            .map(format_int)
                            .unwrap_or_else(|| "—".to_string()),
                    ),
                ];
            }
        }

        if let Some(sp) = spend {
            if let (Some(unit), Some(latest), Some(avg), Some(peak)) =
                (sp.unit.as_deref(), sp.last, sp.average, sp.peak)
            {
                content.unit = Some(
                    if unit == "turns" {
                        "Cost per turn"
                    } else {
                        "Cost per request"
                    }
                    .to_string(),
                );
                content.turns = sp.turns.clone().unwrap_or_default();
                content.rates = vec![
                    BreakdownMetric::new("Latest", formatted_cost(Some(latest), false)),
                    BreakdownMetric::new("Average", formatted_cost(Some(avg), false)),
                    BreakdownMetric::new("Peak", formatted_cost(Some(peak), false)),
                ];
            }
            if let Some(raw_buckets) = &sp.buckets {
                let bucket_sec = 300.0;
                let start_ts = now - 12.0 * bucket_sec;
                let mut rebased: Vec<HourlyBucket> = (0..12)
                    .map(|i| HourlyBucket {
                        start: start_ts + (i as f64) * bucket_sec,
                        uncached: 0.0,
                        cached: 0.0,
                        output: 0.0,
                        subagents: 0.0,
                    })
                    .collect();
                let mut any_nonzero = false;
                for row in raw_buckets {
                    let mid = row[0] + bucket_sec * 0.5;
                    if mid < start_ts || mid > now + 60.0 {
                        continue;
                    }
                    let idx = (((mid - start_ts) / bucket_sec).floor() as isize).clamp(0, 11) as usize;
                    let unc = row[1].max(0.0);
                    let cac = row[2].max(0.0);
                    let out = row[3].max(0.0);
                    let sub = row[4].max(0.0);
                    if unc + cac + out + sub > 0.0 {
                        any_nonzero = true;
                    }
                    rebased[idx].uncached += unc;
                    rebased[idx].cached += cac;
                    rebased[idx].output += out;
                    rebased[idx].subagents += sub;
                }
                if any_nonzero {
                    content.buckets = rebased;
                }
            }
            content.drivers = sp
                .drivers
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .filter(|d| d.cost > 0.50)
                .take(3)
                .cloned()
                .collect();
        }

        let (sub_rows, overflow) = subagent_rows(helpers, subagents_clickable);
        content.subagents = sub_rows;
        content.extra_subagents = overflow;
        content.review_summary = review_row(helpers);
        content.helpers = helper_rows(helpers);
        content
    }
}

// A last-call drop must not be hidden by a large, warm history. Idle is
// only a reminder about a previously cached prefix, never an expiry claim.
impl crate::local_usage::LatestPrompt {
    pub fn low_hit(&self) -> Option<i64> {
        if self.first || self.input < 50_000 { return None; }
        let rate = self.cached as f64 * 100.0 / self.input as f64;
        (rate < 60.0).then_some(rate.floor() as i64)
    }

    pub fn idle(&self, now: f64) -> bool {
        self.low_hit().is_none() && self.cached > 0
            && self.ts.is_some_and(|ts| now - ts >= self.idle_after.unwrap_or(crate::timeline::DEFAULT_LIFETIME))
            && self.rewrite_extra.is_some_and(|cost| cost >= 0.01)
    }
}
