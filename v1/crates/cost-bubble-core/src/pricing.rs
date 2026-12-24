use std::collections::{HashMap, HashSet, VecDeque};
use std::env;
use std::fs;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const LITELLM_URL: &str =
    "https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json";
pub const CACHE_TTL_SECONDS: f64 = 24.0 * 60.0 * 60.0;
pub const RETRY_TTL_SECONDS: f64 = 30.0 * 60.0;
pub const ONE_HOUR_CACHE_MULTIPLIER: f64 = 1.6;

const BUNDLED_SNAPSHOT: &str = include_str!("../assets/pricing_snapshot.json");

const PROVIDER_PREFIXES: &[&str] = &[
    "openai/",
    "anthropic/",
    "google/",
    "gemini/",
    "vertex_ai/",
    "bedrock/",
    "azure/",
    "openrouter/openai/",
    "openrouter/anthropic/",
    "openrouter/google/",
];

const VENDOR_DOT_PREFIXES: &[&str] = &[
    "us.anthropic.",
    "eu.anthropic.",
    "global.anthropic.",
    "apac.anthropic.",
    "anthropic.",
    "us.meta.",
    "eu.meta.",
    "meta.",
    "us.amazon.",
    "eu.amazon.",
    "amazon.",
    "cohere.",
    "mistral.",
];

/// Names Antigravity records for its own roles, with the model that runs them.
/// Its records show the worker as "Gemini 4 Hydrogen (Orchestrator)". The
/// "g1-pro" planner was Argon, which costs the same as its successor Carbon.
const ANTIGRAVITY_ROLES: &[(&str, &str)] = &[
    ("gemini-flash-worker-agy", "gemini-4-hydrogen"),
    ("gemini-pro-orchestrator", "gemini-4-carbon"),
    ("gemini-pro-orchestrator-neon", "gemini-4-neon"),
    ("gemini-pro-orchestrator-argon", "gemini-4-argon"),
    ("gemini-pro-orchestrator-g1-pro", "gemini-4-argon"),
    ("gemini-4-argon-trial", "gemini-4-argon"),
];

const TRAILING_TAGS: &[&str] = &["-latest", "-preview", "-exp"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PriceEntry {
    #[serde(rename = "in")]
    pub input: f64,
    #[serde(rename = "out")]
    pub output: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cr: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cw: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast: Option<f64>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub speeds: HashMap<String, PriceEntry>,
    /// [threshold_tokens, in_rate, out_rate, cr_rate, cw_rate]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<Vec<Option<f64>>>,
}

pub type PricingCatalog = HashMap<String, PriceEntry>;

#[derive(Debug, Clone, PartialEq)]
pub struct TierInfo {
    pub threshold: i64,
    pub multiplier: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PricingCacheFile {
    version: u32,
    #[serde(rename = "fetchedAt", default)]
    fetched_at: f64,
    #[serde(rename = "failedAt", default)]
    failed_at: f64,
    #[serde(default)]
    data: PricingCatalog,
}

fn tier_key_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(input_cost_per_token|output_cost_per_token|cache_read_input_token_cost|cache_creation_input_token_cost)_above_(\d+)k_tokens$").unwrap()
    })
}

fn date_suffix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:[-@])(?:\d{8}|\d{4}-\d{2}-\d{2})$").unwrap())
}

fn tier_suffix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"-tiered-(?:minimal|low|medium|high)$").unwrap())
}

// Antigravity appends the selected reasoning level, as in claude-opus-5-5-high.
fn effort_suffix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"-(?:minimal|low|medium|high|xhigh|max)$").unwrap())
}

fn claude_dot_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(\d+)\.(\d+)").unwrap())
}

fn claude_hyphen_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(opus|sonnet|haiku)-(\d+)-(\d+)").unwrap())
}

fn finite_nonneg(v: Option<&Value>) -> Option<f64> {
    let val = v?;
    if val.is_boolean() {
        return None;
    }
    let f = val.as_f64()?;
    if f.is_finite() && f >= 0.0 {
        Some(f)
    } else {
        None
    }
}

pub fn load_bundled_snapshot() -> PricingCatalog {
    serde_json::from_str::<PricingCatalog>(BUNDLED_SNAPSHOT).unwrap_or_default()
}

/// Convert LiteLLM's model_prices_and_context_window.json into compact rate entries.
pub fn parse_litellm(raw: &Value) -> PricingCatalog {
    let mut catalog = PricingCatalog::new();
    let Some(map) = raw.as_object() else {
        return catalog;
    };

    for (name, spec_val) in map {
        if name == "sample_spec" {
            continue;
        }
        let Some(spec) = spec_val.as_object() else {
            continue;
        };
        let inp = finite_nonneg(spec.get("input_cost_per_token"));
        let outp = finite_nonneg(spec.get("output_cost_per_token"));
        if inp.is_none() && outp.is_none() {
            continue;
        }
        let in_rate = inp.unwrap_or(0.0);
        let out_rate = outp.unwrap_or(0.0);
        let cr = finite_nonneg(spec.get("cache_read_input_token_cost"));
        let cw = finite_nonneg(spec.get("cache_creation_input_token_cost"));
        let fast = finite_nonneg(spec.get("input_cost_per_token_priority")).and_then(|prio| {
            if in_rate > 0.0 {
                let ratio = prio / in_rate;
                if ratio > 1.0 && ratio <= 100.0 {
                    Some((ratio * 10_000.0).round() / 10_000.0)
                } else {
                    None
                }
            } else {
                None
            }
        });

        let mut tiers: HashMap<i64, HashMap<String, f64>> = HashMap::new();
        for (field, value) in spec {
            if let Some(caps) = tier_key_re().captures(field) {
                if let Some(num) = finite_nonneg(Some(value)) {
                    let metric = caps[1].to_string();
                    if let Ok(k) = caps[2].parse::<i64>() {
                        tiers.entry(k * 1000).or_default().insert(metric, num);
                    }
                }
            }
        }

        let tier = tiers.keys().copied().min().map(|threshold| {
            let tv = &tiers[&threshold];
            vec![
                Some(threshold as f64),
                tv.get("input_cost_per_token").copied(),
                tv.get("output_cost_per_token").copied(),
                tv.get("cache_read_input_token_cost").copied(),
                tv.get("cache_creation_input_token_cost").copied(),
            ]
        });

        let mut entry = PriceEntry {
            input: in_rate,
            output: out_rate,
            cr,
            cw,
            fast,
            speeds: HashMap::new(),
            tier,
        };

        for (speed, suffix) in [("fast", "priority"), ("ultrafast", "ultrafast")] {
            if let Some(rates) = premium_rates(&entry, spec, suffix) {
                entry.speeds.insert(speed.into(), rates);
            }
        }

        let key = name.to_lowercase();
        for prefix in PROVIDER_PREFIXES {
            if let Some(bare) = key.strip_prefix(prefix) {
                catalog.entry(bare.to_string()).or_insert_with(|| entry.clone());
            }
        }
        catalog.insert(key, entry);
    }

    catalog
}

// LiteLLM publishes independent rates for each token class and long-context tier.
fn premium_rates(base: &PriceEntry, spec: &serde_json::Map<String, Value>, suffix: &str) -> Option<PriceEntry> {
    let fields = ["input_cost_per_token", "output_cost_per_token", "cache_read_input_token_cost", "cache_creation_input_token_cost"];
    let input = finite_nonneg(spec.get(&format!("{}_{}", fields[0], suffix)))?;
    let factor = if base.input > 0.0 { input / base.input } else { 1.0 };
    let standard = [Some(base.input), Some(base.output), base.cr, base.cw];
    let rates = std::array::from_fn::<_, 4, _>(|i| {
        finite_nonneg(spec.get(&format!("{}_{}", fields[i], suffix))).or_else(|| standard[i].map(|r| r * factor))
    });
    let mut tier = base.tier.clone();
    if let Some(t) = &mut tier {
        let k = t[0]? as u64 / 1000;
        for (i, field) in fields.iter().enumerate() {
            let ratio = match (rates[i], standard[i]) {
                (Some(p), Some(b)) if b > 0.0 => p / b,
                _ => factor,
            };
            t[i+1] = finite_nonneg(spec.get(&format!("{field}_above_{k}k_tokens_{suffix}")))
                .or_else(|| t[i+1].map(|r| r * ratio));
        }
    }
    Some(PriceEntry { input, output: rates[1]?, cr: rates[2], cw: rates[3], fast: None, speeds: HashMap::new(), tier })
}

// Anthropic's direct API uses usage.speed independently of its service tier.
// https://platform.claude.com/docs/en/build-with-claude/fast-mode
fn call_rates<'a>(model: Option<&str>, speed: &str, catalog: &'a PricingCatalog) -> Option<(&'a PriceEntry, f64)> {
    let entry = lookup(model, catalog)?;
    if speed == "standard" { return Some((entry, 1.0)); }
    if let Some(rates) = entry.speeds.get(speed) { return Some((rates, 1.0)); }
    if speed == "fast" {
        if let Some(mult) = entry.fast { return Some((entry, mult)); }
        for name in candidates(model?) {
            let mult = match name.as_str() {
                "claude-opus-4-6" | "claude-opus-4-7" => 6.0,
                "claude-opus-4-8" | "claude-opus-5" | "claude-opus-5-5" | "claude-opus-5-6" |
                "claude-fable-5-2" | "claude-mythos-5-2" => 2.0,
                _ if name.ends_with("-fast") => 1.0, // already a separately priced SKU
                _ => continue,
            };
            return Some((entry, mult));
        }
    }
    None
}

pub(crate) fn write_json_atomic<T: Serialize>(path: &Path, payload: &T) {
    let Some(parent) = path.parent() else { return };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let Ok(mut tmp) = tempfile::NamedTempFile::new_in(parent) else {
        return;
    };
    let write_ok = {
        let mut writer = BufWriter::new(&mut tmp);
        serde_json::to_writer(&mut writer, payload).is_ok() && writer.flush().is_ok()
    };
    if !write_ok {
        return;
    }
    let _ = tmp.persist(path);
}

fn fetch_litellm() -> Option<PricingCatalog> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_millis(3500))
        .build();
    let resp = agent
        .get(LITELLM_URL)
        .set("User-Agent", "cost-bubble")
        .call()
        .ok()?;
    if resp.status() != 200 {
        return None;
    }
    let raw: Value = resp.into_json().ok()?;
    let parsed = parse_litellm(&raw);
    if parsed.is_empty() {
        None
    } else {
        Some(parsed)
    }
}

fn now_unix() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Return merged pricing catalog (live LiteLLM cache overriding bundled snapshot).
pub fn load_catalog(cache_path: &Path, allow_network: bool, now: Option<f64>) -> PricingCatalog {
    load_catalog_with_ttl(cache_path, allow_network, now, CACHE_TTL_SECONDS)
}

/// Return merged pricing catalog, refreshing from LiteLLM when the cache is older than
/// `ttl_seconds` (clamped to at least `RETRY_TTL_SECONDS` to prevent request storms).
pub fn load_catalog_with_ttl(
    cache_path: &Path,
    allow_network: bool,
    now: Option<f64>,
    ttl_seconds: f64,
) -> PricingCatalog {
    let mut catalog = load_bundled_snapshot();
    let now = now.unwrap_or_else(now_unix);

    let mut cached = PricingCatalog::new();
    let mut fetched_at = 0.0;
    let mut failed_at = 0.0;

    if let Ok(bytes) = fs::read(cache_path) {
        if let Ok(parsed) = serde_json::from_slice::<PricingCacheFile>(&bytes) {
            if parsed.version == 2 {
                cached = parsed.data;
                fetched_at = parsed.fetched_at;
                failed_at = parsed.failed_at;
            }
        }
    }

    let network_allowed = allow_network && env::var("COST_BUBBLE_NO_NETWORK").as_deref() != Ok("1");
    let stale = (now - fetched_at) >= ttl_seconds.max(RETRY_TTL_SECONDS);
    let retry_ready = (now - failed_at) >= RETRY_TTL_SECONDS;

    if network_allowed && stale && retry_ready {
        if let Some(fresh) = fetch_litellm() {
            cached = fresh.clone();
            write_json_atomic(
                cache_path,
                &PricingCacheFile {
                    version: 2,
                    fetched_at: now,
                    failed_at: 0.0,
                    data: fresh,
                },
            );
        } else {
            write_json_atomic(
                cache_path,
                &PricingCacheFile {
                    version: 2,
                    fetched_at,
                    failed_at: now,
                    data: cached.clone(),
                },
            );
        }
    }

    for (k, v) in cached {
        catalog.insert(k, v);
    }
    catalog
}

fn candidates(raw_model: &str) -> Vec<String> {
    let mut name = raw_model.trim().to_lowercase();
    if name.is_empty() || name == "unknown" || name == "<synthetic>" {
        return Vec::new();
    }
    if let Some((before, _)) = name.split_once(':') {
        name = before.to_string();
    }
    let mut queue = VecDeque::new();
    queue.push_back(name.clone());
    for prefix in PROVIDER_PREFIXES {
        if let Some(rest) = name.strip_prefix(prefix) {
            queue.push_back(rest.to_string());
        }
    }
    if let Some((_, last)) = name.rsplit_once('/') {
        queue.push_back(last.to_string());
    }

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    while let Some(item) = queue.pop_front() {
        if item.is_empty() || !seen.insert(item.clone()) {
            continue;
        }
        out.push(item.clone());

        let stripped = date_suffix_re().replace(&item, "").to_string();
        if stripped != item && !seen.contains(&stripped) {
            queue.push_back(stripped);
        }
        let untiered = tier_suffix_re().replace(&item, "").to_string();
        if untiered != item && !seen.contains(&untiered) {
            queue.push_back(untiered);
        }
        let effortless = effort_suffix_re().replace(&item, "").to_string();
        if effortless != item && !seen.contains(&effortless) {
            queue.push_back(effortless);
        }
        for prefix in VENDOR_DOT_PREFIXES {
            if let Some(rest) = item.strip_prefix(prefix) {
                if !rest.is_empty() && !seen.contains(rest) {
                    queue.push_back(rest.to_string());
                }
            }
        }
        if let Some((_, model)) = ANTIGRAVITY_ROLES.iter().find(|(role, _)| *role == item) {
            queue.push_back(model.to_string());
        }
        // Antigravity also records Flash without an explicit reasoning level.
        // Prefer an exact model price if the catalog has one.
        if item == "gemini-3.8-flash-tiered" {
            queue.push_back("gemini-3.8-flash".to_string());
        }
        // Antigravity records Gemini Helium with the generation number, while
        // LiteLLM keys it without one. Prefer an exact catalog key if present.
        if item == "gemini-4-helium" {
            queue.push_back("gemini-helium".to_string());
        }
        for suffix in TRAILING_TAGS {
            if let Some(base) = item.strip_suffix(suffix) {
                if !seen.contains(base) {
                    queue.push_back(base.to_string());
                }
            }
        }
        if item.starts_with("claude-") {
            let swapped = claude_dot_re().replace_all(&item, "$1-$2").to_string();
            if swapped != item && !seen.contains(&swapped) {
                queue.push_back(swapped);
            }
            let dotted = claude_hyphen_re().replace_all(&item, "$1-$2.$3").to_string();
            if dotted != item && !seen.contains(&dotted) {
                queue.push_back(dotted);
            }
        }
    }
    out
}

pub fn lookup<'a>(model: Option<&str>, catalog: &'a PricingCatalog) -> Option<&'a PriceEntry> {
    if catalog.is_empty() {
        return None;
    }
    let raw = model?;
    for key in candidates(raw) {
        if let Some(entry) = catalog.get(&key) {
            return Some(entry);
        }
    }
    None
}

fn is_claude_model(model: Option<&str>) -> bool {
    model
        .map(|m| {
            let l = m.to_lowercase();
            l.contains("claude") || l.contains("anthropic")
        })
        .unwrap_or(false)
}

/// Price one model call in USD as (total, uncached_in, cached_in, output), or None when unpriced.
#[allow(clippy::too_many_arguments)]
pub fn cost_split(
    model: Option<&str>,
    input_tokens: i64,
    output_tokens: i64,
    cache_read: i64,
    cache_write: i64,
    cache_write_1h: i64,
    speed: &str,
    catalog: &PricingCatalog,
) -> Option<(f64, f64, f64, f64)> {
    let (entry, multiplier) = call_rates(model, speed, catalog)?;
    let inp = input_tokens.max(0) as f64;
    let outp = output_tokens.max(0) as f64;
    let cr = cache_read.max(0) as f64;
    let cw_1h = cache_write_1h.max(0) as f64;
    let cw_total = (cache_write.max(0) as f64).max(cw_1h);
    let cw_5m = (cw_total - cw_1h).max(0.0);

    let mut in_rate = entry.input;
    let mut out_rate = entry.output;
    let mut cr_rate = entry.cr.unwrap_or(in_rate);
    let mut cw_rate = if let Some(cw) = entry.cw {
        cw
    } else if is_claude_model(model) {
        in_rate * 1.25
    } else {
        in_rate
    };

    let prompt_tokens = inp + cr + cw_total;
    if let Some(tier) = &entry.tier {
        if tier.len() >= 4 {
            if let Some(threshold) = tier[0] {
                if threshold > 0.0 && prompt_tokens > threshold {
                    if let Some(r) = tier[1] {
                        in_rate = r;
                    }
                    if let Some(r) = tier[2] {
                        out_rate = r;
                    }
                    if let Some(r) = tier[3] {
                        cr_rate = r;
                    }
                    if let Some(Some(r)) = tier.get(4) {
                        cw_rate = *r;
                    }
                }
            }
        }
    }

    let uncached_cost =
        multiplier * (inp * in_rate + cw_5m * cw_rate + cw_1h * cw_rate * ONE_HOUR_CACHE_MULTIPLIER);
    let cached_cost = multiplier * (cr * cr_rate);
    let output_cost = multiplier * (outp * out_rate);
    Some((
        uncached_cost + cached_cost + output_cost,
        uncached_cost,
        cached_cost,
        output_cost,
    ))
}

#[allow(clippy::too_many_arguments)]
pub fn cost(
    model: Option<&str>,
    input_tokens: i64,
    output_tokens: i64,
    cache_read: i64,
    cache_write: i64,
    cache_write_1h: i64,
    speed: &str,
    catalog: &PricingCatalog,
) -> Option<f64> {
    cost_split(
        model,
        input_tokens,
        output_tokens,
        cache_read,
        cache_write,
        cache_write_1h,
        speed,
        catalog,
    )
    .map(|s| s.0)
}

pub fn model_tier_info(model: Option<&str>, catalog: &PricingCatalog) -> Option<TierInfo> {
    let entry = lookup(model, catalog)?;
    let tier = entry.tier.as_ref()?;
    if tier.len() < 2 {
        return None;
    }
    let threshold = tier[0]?;
    if threshold <= 0.0 {
        return None;
    }
    let multiplier = tier[1].and_then(|tier_in| {
        if entry.input > 0.0 && tier_in > entry.input {
            Some(((tier_in / entry.input) * 100.0).round() / 100.0)
        } else {
            None
        }
    });
    Some(TierInfo {
        threshold: threshold as i64,
        multiplier,
    })
}

pub fn cache_miss_overhead(
    model: Option<&str>,
    input_tokens: i64,
    cache_read: i64,
    cache_write: i64,
    cache_write_1h: i64,
    speed: &str,
    catalog: &PricingCatalog,
) -> f64 {
    let Some((entry, multiplier)) = call_rates(model, speed, catalog) else {
        return 0.0;
    };
    let Some(mut cr_rate) = entry.cr else {
        return 0.0;
    };
    let inp = input_tokens.max(0) as f64;
    let cr = cache_read.max(0) as f64;
    let cw_1h = cache_write_1h.max(0) as f64;
    let cw_total = (cache_write.max(0) as f64).max(cw_1h);
    let cw_5m = (cw_total - cw_1h).max(0.0);
    let fresh_tokens = inp + cw_total;
    if fresh_tokens == 0.0 {
        return 0.0;
    }

    let mut in_rate = entry.input;
    let mut cw_rate = if let Some(cw) = entry.cw {
        cw
    } else if is_claude_model(model) {
        in_rate * 1.25
    } else {
        in_rate
    };

    let prompt_tokens = inp + cr + cw_total;
    if let Some(tier) = &entry.tier {
        if tier.len() >= 4 {
            if let Some(threshold) = tier[0] {
                if threshold > 0.0 && prompt_tokens > threshold {
                    if let Some(r) = tier[1] {
                        in_rate = r;
                    }
                    if let Some(r) = tier[3] {
                        cr_rate = r;
                    }
                    if let Some(Some(r)) = tier.get(4) {
                        cw_rate = *r;
                    }
                }
            }
        }
    }

    let actual_uncached =
        multiplier * (inp * in_rate + cw_5m * cw_rate + cw_1h * cw_rate * ONE_HOUR_CACHE_MULTIPLIER);
    let cached_equiv = multiplier * (fresh_tokens * cr_rate);
    (actual_uncached - cached_equiv).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn antigravity_roles_use_the_price_of_their_model() {
        let catalog = load_bundled_snapshot();
        for (role, model) in ANTIGRAVITY_ROLES {
            let (a, b) = (lookup(Some(role), &catalog), lookup(Some(model), &catalog));
            assert!(a.is_some() && a == b, "{role}");
        }
        assert!(lookup(Some("gemini-pro-orchestrator-new"), &catalog).is_none());
    }

    #[test]
    fn bundled_snapshot_prices_bedrock_claude_sonnet_5_5() {
        let catalog = load_bundled_snapshot();
        let entry = lookup(Some("bedrock/anthropic.claude-sonnet-5-5"), &catalog)
            .expect("expected bedrock/anthropic.claude-sonnet-5-5 to resolve in bundled snapshot");
        assert!(entry.input > 0.0);
        assert!(entry.output > 0.0);
    }
}
