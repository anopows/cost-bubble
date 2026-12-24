use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local, TimeZone};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::antigravity_context;
use crate::codex_sessions;
use crate::paths::AppPaths;
use crate::pricing::{self, PricingCatalog};
use crate::providers::{BillingMode, ProviderRegistry};
use crate::reviewer_records;

pub const CACHE_VERSION: u32 = 5;

const REVIEWER_ROLES: &[&str] = &[
    "guardian",
    "guardian-review",
    "auto-review",
    "auto-reviewer",
    "codex-auto-review",
    "automatic-reviewer",
    "permission-reviewer",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LatestPrompt {
    #[serde(default)]
    pub first: bool,
    pub ts: Option<f64>,
    pub input: i64,
    pub cached: i64,
    pub rewrite_extra: Option<f64>,
    /// Seconds this prompt is expected to stay cached without another request.
    #[serde(default)]
    pub idle_after: Option<f64>,
    pub model: String,
    pub window: Option<i64>,
}

impl LatestPrompt {
    fn from_call(c: &CallRecord, catalog: &PricingCatalog, provider: &str) -> Self {
        let input = c.input + c.cr + c.cw;
        // Reprice the same prefix, preserving the tier and the recorded speed.
        // Keep all fresh input, output and unrelated writes constant.
        let rewrite_extra = if c.cr > 0 && c.billing == BillingMode::EstimatedUsd {
            let price = |input, read, write, hour| {
                pricing::cost(Some(&c.model), input, 0, read, write, hour, &c.speed, catalog)
            };
            // A Claude prefix is rewritten using the observed cache duration.
            // For mixed/unknown durations use the standard short-write estimate.
            let cold = if provider == "claude" {
                let hour = if c.cw1h > 0 && c.cw1h == c.cw { c.cw1h + c.cr } else { c.cw1h };
                price(c.input, 0, c.cw + c.cr, hour)
            } else {
                price(c.input + c.cr, 0, c.cw, c.cw1h)
            };
            cold.zip(price(c.input, c.cr, c.cw, c.cw1h))
                .map(|(cold, warm)| cold - warm).filter(|v| *v > 0.0)
        } else {
            None
        };
        Self { first: false, ts: c.ts, input, cached: c.cr, rewrite_extra, idle_after: None, model: c.model.clone(), window: c.window }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CallRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    pub billing_provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream_provider: Option<String>,
    // Who bills this call and how. Assigned after reading the cache, since both
    // depend on local configs and settings.
    #[serde(skip)]
    pub provider_id: Option<std::sync::Arc<str>>,
    #[serde(skip)]
    pub billing: BillingMode,
    // Assigned after reading the cache, since projections can change independently.
    #[serde(skip)]
    pub t3_thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rid: Option<String>,
    pub ts: Option<f64>,
    pub model: String,
    #[serde(rename = "in")]
    pub input: i64,
    #[serde(rename = "out")]
    pub output: i64,
    pub cr: i64,
    pub cw: i64,
    pub cw1h: i64,
    pub speed: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<i64>,
    #[serde(default)]
    pub estimated: bool,
}

impl CallRecord {
    /// Dollars as (total, uncached, cached, output). Zero when the call is not
    /// billed in dollars, `None` when its model has no known price. Every view
    /// must price calls through here so that their totals agree.
    pub fn cost_split(&self, catalog: &PricingCatalog) -> Option<(f64, f64, f64, f64)> {
        self.cost_split_as(self.input, self.cr, self.cw, self.cw1h, catalog)
    }

    pub fn cost(&self, catalog: &PricingCatalog) -> Option<f64> {
        self.cost_split(catalog).map(|s| s.0)
    }

    /// The same request with its prompt divided differently.
    pub(crate) fn cost_split_as(
        &self,
        input: i64,
        cr: i64,
        cw: i64,
        cw1h: i64,
        catalog: &PricingCatalog,
    ) -> Option<(f64, f64, f64, f64)> {
        if self.billing != BillingMode::EstimatedUsd {
            return Some((0.0, 0.0, 0.0, 0.0));
        }
        pricing::cost_split(
            Some(&self.model), input, self.output, cr, cw, cw1h, &self.speed, catalog,
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ModelCost {
    pub uncached: f64,
    pub cached: f64,
    pub output: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Usage {
    /// Execution was observed but a native billing record was unavailable.
    #[serde(skip)]
    pub unresolved: bool,
    // Per-model and per-agent views are two ways to group the same calls.
    #[serde(skip)]
    pub models: BTreeMap<String, ModelCost>,
    #[serde(skip)]
    pub has_unpriced: bool,
    // Keep the helper rows from the same snapshot as the aggregate.
    #[serde(skip)]
    pub agents: Vec<SessionHelper>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest: Option<LatestPrompt>,
    pub cost: Option<f64>,
    /// Cost weighted toward the last few minutes. Only used for ordering.
    #[serde(skip)]
    pub active: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calls: Option<i64>,
    #[serde(rename = "inputTokens", default, skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<i64>,
    #[serde(rename = "outputTokens", default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<i64>,
    #[serde(rename = "cacheReadTokens", default, skip_serializing_if = "Option::is_none")]
    pub cache_read_tokens: Option<i64>,
    #[serde(rename = "cacheWriteTokens", default, skip_serializing_if = "Option::is_none")]
    pub cache_write_tokens: Option<i64>,
    #[serde(rename = "partialCost", default, skip_serializing_if = "Option::is_none")]
    pub partial_cost: Option<bool>,
    #[serde(rename = "uncachedCost", default, skip_serializing_if = "Option::is_none")]
    pub uncached_cost: Option<f64>,
    #[serde(rename = "cachedCost", default, skip_serializing_if = "Option::is_none")]
    pub cached_cost: Option<f64>,
    #[serde(rename = "outputCost", default, skip_serializing_if = "Option::is_none")]
    pub output_cost: Option<f64>,
    #[serde(rename = "subagentCost", default, skip_serializing_if = "Option::is_none")]
    pub subagent_cost: Option<f64>,
    #[serde(rename = "cacheMissOverhead", default, skip_serializing_if = "Option::is_none")]
    pub cache_miss_overhead: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DailyTotal {
    pub cost: Option<f64>,
    pub partial: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DailySummary {
    pub codex: Option<DailyTotal>,
    pub claude: Option<DailyTotal>,
    pub antigravity: Option<DailyTotal>,
    #[serde(default)]
    pub t3code: Option<DailyTotal>,
    pub total: DailyTotal,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub today_total: Option<DailyTotal>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionHelper {
    pub id: String,
    pub reviewer: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calls: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CostDriver {
    pub ts: Option<f64>,
    pub cost: f64,
    pub kind: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct SpendDetail {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub average: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(rename = "asOf", default, skip_serializing_if = "Option::is_none")]
    pub as_of: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recent: Option<Vec<[f64; 2]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helpers: Option<Vec<SessionHelper>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turns: Option<Vec<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buckets: Option<Vec<[f64; 5]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drivers: Option<Vec<CostDriver>>,
    #[serde(rename = "agentCost", default, skip_serializing_if = "Option::is_none")]
    pub agent_cost: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct TokenDetail {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(rename = "contextWindow", default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<i64>,
    #[serde(rename = "cachedInput", default, skip_serializing_if = "Option::is_none")]
    pub cached_input: Option<i64>,
    #[serde(rename = "freshInput", default, skip_serializing_if = "Option::is_none")]
    pub fresh_input: Option<i64>,
    #[serde(rename = "tierThreshold", default, skip_serializing_if = "Option::is_none")]
    pub tier_threshold: Option<i64>,
    #[serde(rename = "tierMultiplier", default, skip_serializing_if = "Option::is_none")]
    pub tier_multiplier: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedFileEntry {
    sig: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<String>,
    calls: Vec<CallRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UsageCacheFile {
    version: u32,
    files: HashMap<String, CachedFileEntry>,
}

fn uuid_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}").unwrap()
    })
}

pub fn is_reviewer(roles: &[Option<&str>]) -> bool {
    roles.iter().any(|r| {
        r.is_some_and(|s| {
            let norm = s.to_lowercase().replace('_', "-");
            REVIEWER_ROLES.contains(&norm.as_str())
        })
    })
}

pub fn parse_timestamp_value(v: Option<&Value>) -> Option<f64> {
    let val = v?;
    if val.is_boolean() {
        return None;
    }
    if let Some(f) = val.as_f64() {
        if f.is_finite() {
            return Some(f);
        }
    }
    let s = val.as_str()?;
    parse_timestamp_str(s)
}

pub fn parse_timestamp_str(stamp: &str) -> Option<f64> {
    if stamp.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(stamp) {
        return Some(dt.timestamp() as f64 + dt.timestamp_subsec_nanos() as f64 / 1e9);
    }
    // Fallback for naive ISO timestamps without timezone
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(stamp, "%Y-%m-%dT%H:%M:%S%.f") {
        if let Some(dt) = Local.from_local_datetime(&naive).single() {
            return Some(dt.timestamp() as f64 + dt.timestamp_subsec_nanos() as f64 / 1e9);
        }
    }
    None
}

fn nonneg_int(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n.as_i64().filter(|&i| i >= 0).unwrap_or(0),
        _ => 0,
    }
}

pub(crate) fn file_signature(path: &Path) -> std::io::Result<Vec<u64>> {
    let meta = fs::metadata(path)?;
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    #[cfg(unix)]
    let ino = {
        use std::os::unix::fs::MetadataExt;
        meta.ino()
    };
    #[cfg(not(unix))]
    let ino = 0u64;

    let mut sig = vec![ino, meta.len(), mtime_ns];
    if matches!(path.extension().and_then(|e| e.to_str()), Some("db" | "sqlite")) {
        let wal = PathBuf::from(format!("{}-wal", path.display()));
        if let Ok(wm) = fs::metadata(&wal) {
            let wm_ns = wm
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0);
            sig.push(wm.len());
            sig.push(wm_ns);
        } else {
            sig.push(0);
            sig.push(0);
        }
    }
    Ok(sig)
}

struct MemCacheState {
    path: PathBuf,
    mtime_ns: Option<u128>,
    files: HashMap<String, CachedFileEntry>,
}

fn mem_cache() -> &'static Mutex<Option<MemCacheState>> {
    static CACHE: OnceLock<Mutex<Option<MemCacheState>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn file_mtime_ns(path: &Path) -> Option<u128> {
    fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_nanos())
}

fn load_cache(path: &Path) -> HashMap<String, CachedFileEntry> {
    let disk_mtime = file_mtime_ns(path);
    if let Ok(guard) = mem_cache().lock() {
        if let Some(ref st) = *guard {
            if st.path == path && st.mtime_ns == disk_mtime {
                return st.files.clone();
            }
        }
    }
    let files = fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<UsageCacheFile>(&bytes).ok())
        .filter(|parsed| parsed.version == CACHE_VERSION)
        .map(|parsed| parsed.files)
        .unwrap_or_default();
    if let Ok(mut guard) = mem_cache().lock() {
        *guard = Some(MemCacheState {
            path: path.to_path_buf(),
            mtime_ns: disk_mtime,
            files: files.clone(),
        });
    }
    files
}

#[derive(Serialize)]
struct UsageCacheFileRef<'a> {
    version: u32,
    files: &'a HashMap<String, CachedFileEntry>,
}

fn save_cache(path: &Path, files: &HashMap<String, CachedFileEntry>) {
    let Some(parent) = path.parent() else { return };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let Ok(mut tmp) = tempfile::NamedTempFile::new_in(parent) else {
        return;
    };
    let payload = UsageCacheFileRef {
        version: CACHE_VERSION,
        files,
    };
    let write_ok = {
        let mut writer = BufWriter::with_capacity(256 * 1024, &mut tmp);
        serde_json::to_writer(&mut writer, &payload).is_ok() && writer.flush().is_ok()
    };
    if write_ok {
        if tmp.persist(path).is_ok() {
            let mtime = file_mtime_ns(path);
            if let Ok(mut guard) = mem_cache().lock() {
                *guard = Some(MemCacheState {
                    path: path.to_path_buf(),
                    mtime_ns: mtime,
                    files: files.clone(),
                });
            }
        }
    }
}

fn infer_codex_session_id(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    uuid_re()
        .find_iter(name)
        .last()
        .map(|m| m.as_str().to_lowercase())
}

fn speed_from_tier(tier: Option<&str>) -> Option<&'static str> {
    let s = tier?.trim();
    if s.is_empty() {
        return None;
    }
    if s.eq_ignore_ascii_case("fast") || s.eq_ignore_ascii_case("priority") {
        Some("fast")
    } else if s.eq_ignore_ascii_case("ultrafast") {
        Some("ultrafast")
    } else {
        Some("standard")
    }
}

fn recorded_speed(record: &serde_json::Map<String, Value>) -> Option<&'static str> {
    ["service_tier", "serviceTier", "speed"].iter().find_map(|key| {
        match record.get(*key)? {
            Value::Null => Some("standard"),
            v => speed_from_tier(v.as_str()),
        }
    })
}

pub fn scan_codex_file(
    path: &Path,
    fallback_session: Option<&str>,
    fallback_model: Option<&str>,
) -> std::io::Result<(Option<String>, Vec<CallRecord>)> {
    let mut session_id = fallback_session.map(str::to_lowercase);
    let mut session_model_provider: Option<String> = None;
    let mut turn_id = None;
    let mut current_model = fallback_model.map(str::to_string);
    let mut current_speed = "standard".to_string();
    let mut calls = Vec::new();
    let mut seen_response_ids = HashSet::new();
    let mut account_guardian = false;
    let mut seen_modern = false;
    let mut prev_totals: Option<(i64, i64, i64, i64)> = None;

    let mut reader = reviewer_records::open_jsonl_reader(path)?;
    let mut buf = Vec::new();

    loop {
        buf.clear();
        let n = reader.read_until(b'\n', &mut buf)?;
        if n == 0 {
            break;
        }
        let Ok(line) = std::str::from_utf8(&buf) else {
            continue;
        };
        if !line.contains("\"session_meta\"")
            && !line.contains("\"turn_context\"")
            && !line.contains("\"thread_settings_applied\"")
            && !line.contains("\"token_usage_record\"")
            && !line.contains("\"token_count\"")
        {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
        let Some(payload) = event.get("payload").and_then(Value::as_object) else {
            continue;
        };

        if kind == "session_meta" {
            if let Some(mp) = payload
                .get("model_provider")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                session_model_provider = Some(mp.to_string());
            }
            account_guardian = payload.get("model_provider").and_then(Value::as_str) == Some("openai")
                && payload.get("account_scoped").and_then(Value::as_bool) == Some(true)
                && payload.get("creator_account_id").and_then(Value::as_str).is_some_and(|id| !id.is_empty())
                && payload.get("source") == Some(&serde_json::json!({"subagent":{"other":"guardian"}}));
            if let Some(sid) = payload
                .get("id")
                .or_else(|| payload.get("session_id"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                session_id = Some(sid.to_lowercase());
            }
            continue;
        }
        let native_turn = payload.get("turn_id").and_then(Value::as_str)
            .filter(|s| !s.is_empty()).map(str::to_owned);
        if kind == "turn_context" {
            turn_id = native_turn;
            if let Some(m) = payload
                .get("model")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                current_model = Some(m.to_string());
            }
            if let Some(spd) = recorded_speed(payload) {
                current_speed = spd.to_string();
            }
            continue;
        }
        if kind == "event_msg"
            && payload.get("type").and_then(Value::as_str) == Some("thread_settings_applied")
        {
            if let Some(settings) = payload.get("thread_settings").and_then(Value::as_object) {
                if let Some(spd) = recorded_speed(settings) {
                    current_speed = spd.to_string();
                }
            }
            continue;
        }

        let ts = parse_timestamp_value(event.get("timestamp"));
        if kind == "token_usage_record" {
            let Some(usage) = payload.get("usage").and_then(Value::as_object) else {
                continue;
            };
            seen_modern = true;
            let resp_id = payload
                .get("response_id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            if let Some(ref rid) = resp_id {
                if !seen_response_ids.insert(rid.clone()) {
                    continue;
                }
            }
            let model = payload
                .get("model")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| current_model.clone())
                .unwrap_or_default();
            let total_in = nonneg_int(usage.get("input_tokens"));
            let cached = nonneg_int(usage.get("cached_input_tokens"));
            let cache_write = nonneg_int(usage.get("cache_write_input_tokens"));
            let out = nonneg_int(usage.get("output_tokens"));
            let uncached_in = (total_in - cached - cache_write).max(0);
            if total_in == 0 && out == 0 {
                continue;
            }
            if account_guardian && model == "codex-auto-review" {
                continue;
            }
            calls.push(CallRecord {
                billing_provider: "codex".into(),
                upstream_provider: session_model_provider.clone(),
                provider_id: None,
                billing: BillingMode::default(),
                t3_thread_id: None,
                turn_id: native_turn.or_else(|| turn_id.clone()),
                id: None,
                rid: resp_id,
                ts,
                model,
                input: uncached_in,
                output: out,
                cr: cached,
                cw: cache_write,
                cw1h: 0,
                speed: recorded_speed(payload).or_else(|| recorded_speed(usage)).unwrap_or(&current_speed).to_string(),
                turn: None,
                window: None,
                estimated: false,
            });
        } else if kind == "event_msg"
            && payload.get("type").and_then(Value::as_str) == Some("token_count")
        {
            if seen_modern {
                continue;
            }
            let Some(info) = payload.get("info").and_then(Value::as_object) else {
                continue;
            };
            let mut cur_totals: Option<(i64, i64, i64, i64)> = None;
            if let Some(tu) = info.get("total_token_usage").and_then(Value::as_object) {
                let ct = (
                    nonneg_int(tu.get("input_tokens")),
                    nonneg_int(tu.get("cached_input_tokens")),
                    nonneg_int(tu.get("cache_write_input_tokens")),
                    nonneg_int(tu.get("output_tokens")),
                );
                if prev_totals == Some(ct) {
                    continue;
                }
                cur_totals = Some(ct);
            }
            let (total_in, cached, cache_write, out) =
                if let Some(lu) = info.get("last_token_usage").and_then(Value::as_object) {
                    (
                        nonneg_int(lu.get("input_tokens")),
                        nonneg_int(lu.get("cached_input_tokens")),
                        nonneg_int(lu.get("cache_write_input_tokens")),
                        nonneg_int(lu.get("output_tokens")),
                    )
                } else if let Some(ct) = cur_totals {
                    let base = prev_totals.unwrap_or((0, 0, 0, 0));
                    if ct.0 < base.0 || ct.1 < base.1 || ct.2 < base.2 || ct.3 < base.3 {
                        prev_totals = Some(ct);
                        continue;
                    }
                    (ct.0 - base.0, ct.1 - base.1, ct.2 - base.2, ct.3 - base.3)
                } else {
                    continue;
                };
            if let Some(ct) = cur_totals {
                prev_totals = Some(ct);
            }
            let uncached_in = (total_in - cached - cache_write).max(0);
            if total_in == 0 && out == 0 {
                continue;
            }
            if account_guardian && current_model.as_deref() == Some("codex-auto-review") {
                continue;
            }
            calls.push(CallRecord {
                billing_provider: "codex".into(),
                upstream_provider: session_model_provider.clone(),
                provider_id: None,
                billing: BillingMode::default(),
                t3_thread_id: None,
                turn_id: native_turn.or_else(|| turn_id.clone()),
                id: None,
                rid: None,
                ts,
                model: current_model.clone().unwrap_or_default(),
                input: uncached_in,
                output: out,
                cr: cached,
                cw: cache_write,
                cw1h: 0,
                speed: recorded_speed(info).or_else(|| recorded_speed(payload)).unwrap_or(&current_speed).to_string(),
                turn: None,
                window: None,
                estimated: false,
            });
        }
    }

    if session_id.is_none() {
        session_id = infer_codex_session_id(path);
    }
    Ok((session_id, calls))
}

fn is_tool_result_message(event: &Value) -> bool {
    let Some(content) = event
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(Value::as_array)
    else {
        return false;
    };
    !content.is_empty()
        && content
            .iter()
            .all(|item| item.get("type").and_then(Value::as_str) == Some("tool_result"))
}

pub fn scan_claude_file(
    path: &Path,
    expected_session: Option<&str>,
    is_subagent: bool,
) -> std::io::Result<Vec<CallRecord>> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut calls_by_key: HashMap<String, CallRecord> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut current_turn: i64 = 0;
    let mut last_user_uuid: Option<String> = None;
    let mut buf = Vec::new();

    loop {
        buf.clear();
        let n = reader.read_until(b'\n', &mut buf)?;
        if n == 0 {
            break;
        }
        let Ok(line) = std::str::from_utf8(&buf) else {
            continue;
        };
        if !line.contains("\"assistant\"") && !line.contains("\"user\"") {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let etype = event.get("type").and_then(Value::as_str).unwrap_or("");
        if etype == "user"
            && !event.get("isMeta").and_then(Value::as_bool).unwrap_or(false)
            && !is_tool_result_message(&event)
        {
            let uid = event.get("uuid").and_then(Value::as_str).map(str::to_string);
            if uid != last_user_uuid {
                current_turn += 1;
                last_user_uuid = uid;
            }
            continue;
        }
        if etype != "assistant" {
            continue;
        }
        if !is_subagent
            && event
                .get("isSidechain")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        {
            continue;
        }
        if let Some(exp) = expected_session {
            if let Some(sid) = event.get("sessionId").and_then(Value::as_str) {
                if !sid.is_empty() && sid != exp {
                    continue;
                }
            }
        }
        let Some(msg) = event.get("message").and_then(Value::as_object) else {
            continue;
        };
        let Some(model) = msg
            .get("model")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty() && *s != "<synthetic>")
        else {
            continue;
        };
        let Some(usage) = msg.get("usage").and_then(Value::as_object) else {
            continue;
        };
        let inp = nonneg_int(usage.get("input_tokens"));
        let out = nonneg_int(usage.get("output_tokens"));
        let cr = nonneg_int(usage.get("cache_read_input_tokens"));
        let cw = nonneg_int(usage.get("cache_creation_input_tokens"));
        if inp == 0 && out == 0 && cr == 0 && cw == 0 {
            continue;
        }
        let cw1h = usage
            .get("cache_creation")
            .and_then(Value::as_object)
            .map(|cc| nonneg_int(cc.get("ephemeral_1h_input_tokens")))
            .unwrap_or(0);
        let speed = if usage.get("speed").and_then(Value::as_str) == Some("fast") {
            "fast"
        } else {
            "standard"
        };
        let ts = parse_timestamp_value(event.get("timestamp"));
        let request_id = event
            .get("requestId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                msg.get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
            })
            .map(str::to_string);
        let key = request_id.clone().unwrap_or_else(|| format!("line-{}", order.len()));

        let mut record = CallRecord {
            billing_provider: "claude".into(),
            upstream_provider: None,
            provider_id: None,
            billing: BillingMode::default(),
            t3_thread_id: None,
            turn_id: None,
            id: request_id,
            rid: None,
            ts,
            model: model.to_string(),
            input: inp,
            output: out,
            cr,
            cw,
            cw1h,
            speed: speed.to_string(),
            turn: Some(current_turn),
            window: None,
            estimated: false,
        };

        if let Some(prev) = calls_by_key.get(&key) {
            if out >= prev.output {
                record.turn = prev.turn;
                calls_by_key.insert(key, record);
            }
        } else {
            order.push(key.clone());
            calls_by_key.insert(key, record);
        }
    }

    Ok(order
        .into_iter()
        .filter_map(|k| calls_by_key.remove(&k))
        .collect())
}

fn collect_codex_session_rollouts(dir: &Path, out: &mut Vec<PathBuf>) {
    // Matches sessions/*/*/*/*.jsonl and *.jsonl.zst
    let Ok(years) = fs::read_dir(dir) else { return };
    for y in years.flatten() {
        if !y.path().is_dir() {
            continue;
        }
        let Ok(months) = fs::read_dir(y.path()) else {
            continue;
        };
        for m in months.flatten() {
            if !m.path().is_dir() {
                continue;
            }
            let Ok(days) = fs::read_dir(m.path()) else {
                continue;
            };
            for d in days.flatten() {
                if !d.path().is_dir() {
                    continue;
                }
                let Ok(files) = fs::read_dir(d.path()) else {
                    continue;
                };
                for f in files.flatten() {
                    let p = f.path();
                    if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                        if name.ends_with(".jsonl") || name.ends_with(".jsonl.zst") {
                            out.push(p);
                        }
                    }
                }
            }
        }
    }
}

pub(crate) fn codex_sources(codex_home: &Path) -> HashMap<String, (Option<String>, Option<String>)> {
    let mut sources = HashMap::new();
    if let Ok(conn) = codex_sessions::connect(codex_home) {
        let mut cols = HashSet::new();
        if let Ok(mut stmt) = conn.prepare("PRAGMA table_info(threads)") {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(1)) {
                for c in rows.flatten() {
                    cols.insert(c);
                }
            }
        }
        if cols.contains("rollout_path") {
            let model_col = if cols.contains("model") { "model" } else { "NULL" };
            let sql = format!("SELECT id, rollout_path, {model_col} FROM threads");
            if let Ok(mut stmt) = conn.prepare(&sql) {
                if let Ok(rows) = stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                }) {
                    for (sid, rpath, model) in rows.flatten() {
                        let (Some(sid), Some(rpath)) = (sid, rpath) else {
                            continue;
                        };
                        if sid.is_empty() || rpath.is_empty() {
                            continue;
                        }
                        let mut candidate = PathBuf::from(&rpath);
                        if !candidate.is_file() {
                            let zst = PathBuf::from(format!("{}.zst", rpath));
                            if zst.is_file() {
                                candidate = zst;
                            }
                        }
                        if candidate.is_file() {
                            sources.insert(
                                candidate.to_string_lossy().into_owned(),
                                (Some(sid.to_lowercase()), model),
                            );
                        }
                    }
                }
            }
        }
    }

    let sessions_dir = codex_home.join("sessions");
    if sessions_dir.is_dir() {
        let mut found = Vec::new();
        collect_codex_session_rollouts(&sessions_dir, &mut found);
        for p in found {
            let key = p.to_string_lossy().into_owned();
            sources
                .entry(key)
                .or_insert_with(|| (infer_codex_session_id(&p), None));
        }
    }
    sources
}

/// Every conversation database, newest first. The same conversation can exist
/// in more than one app folder, so callers must count each request once.
pub fn antigravity_dbs(paths: &AppPaths) -> Vec<(String, PathBuf)> {
    let mut dbs = Vec::new();
    for folder in paths.antigravity_conversation_dirs() {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("db") && path.is_file() {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    dbs.push((stem.to_lowercase(), path));
                }
            }
        }
    }
    dbs.sort_by_cached_key(|(sid, path)| {
        (std::cmp::Reverse(file_signature(path).ok().map(|s| s[2])), sid.clone(), path.clone())
    });
    dbs
}

fn cached_calls<F>(
    cache: &mut HashMap<String, CachedFileEntry>,
    path: &Path,
    scanner: F,
) -> (Option<CachedFileEntry>, bool)
where
    F: FnOnce() -> Option<(Option<String>, Vec<CallRecord>)>,
{
    let key = path.to_string_lossy().into_owned();
    let Ok(mut sig) = file_signature(path) else {
        return (None, false);
    };
    // Refresh Antigravity entries made before the reader counted step-only requests.
    if antigravity_context::is_acp_conversation(path) {
        sig.push(1);
    }
    if let Some(entry) = cache.get(&key) {
        if entry.sig == sig {
            return (Some(entry.clone()), false);
        }
    }
    match scanner() {
        Some((session, calls)) => {
            let rec = CachedFileEntry {
                sig,
                session,
                calls,
            };
            cache.insert(key, rec.clone());
            (Some(rec), true)
        }
        None => (cache.get(&key).cloned(), false),
    }
}

pub(crate) struct UsageReader {
    path: PathBuf,
    files: HashMap<String, CachedFileEntry>,
    dirty: bool,
}

impl UsageReader {
    pub fn new(paths: &AppPaths, cache_path: Option<&Path>) -> Self {
        let path = cache_path.map(PathBuf::from).unwrap_or_else(|| paths.usage_cache_path());
        Self { files: load_cache(&path), path, dirty: false }
    }

    pub fn read(
        &mut self,
        path: &Path,
        scan: impl FnOnce() -> Option<(Option<String>, Vec<CallRecord>)>,
    ) -> Option<(Option<String>, Vec<CallRecord>)> {
        let (entry, dirty) = cached_calls(&mut self.files, path, scan);
        self.dirty |= dirty;
        entry.map(|e| (e.session, e.calls))
    }

    pub fn finish(self) {
        if self.dirty {
            save_cache(&self.path, &self.files);
        }
    }
}

pub fn provider_calls(
    provider: &str,
    paths: &AppPaths,
    cache_path: Option<&Path>,
    registry: &ProviderRegistry,
) -> HashMap<String, Vec<CallRecord>> {
    crate::t3_usage::Ledger::read(paths, cache_path, Some(provider), registry).calls(provider)
}

fn collect_agent_jsonl_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_agent_jsonl_recursive(&path, out);
        } else if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
            if name.starts_with("agent-") && name.ends_with(".jsonl") {
                out.push(path);
            }
        }
    }
}

// Only collapse byte-identical copies. Same session ID alone is insufficient.
pub(crate) fn collapse_copies(files: &mut Vec<PathBuf>) {
    use std::io::Read;
    fn same(a: &Path, b: &Path) -> std::io::Result<bool> {
        let (mut a, mut b) = (File::open(a)?, File::open(b)?);
        let mut left = [0; 16384];
        let mut right = [0; 16384];
        loop {
            let n = a.read(&mut left)?;
            if n == 0 { return Ok(b.read(&mut right)? == 0); }
            b.read_exact(&mut right[..n])?;
            if left[..n] != right[..n] { return Ok(false); }
        }
    }
    if files.len() > 1 {
        files.sort();
        if files[1..].iter().all(|p| same(&files[0], p).unwrap_or(false)) {
            files.truncate(1);
        }
    }
}

pub fn claude_session_files(
    paths: &AppPaths,
) -> (HashMap<String, Vec<PathBuf>>, HashMap<String, Vec<PathBuf>>) {
    let projects = paths.claude_projects_dir();
    let mut main_files: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let mut subagents: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let Ok(proj_entries) = fs::read_dir(&projects) else {
        return (main_files, subagents);
    };
    for proj in proj_entries.flatten() {
        let proj_path = proj.path();
        if !proj_path.is_dir() {
            continue;
        }
        let Ok(children) = fs::read_dir(&proj_path) else {
            continue;
        };
        for child in children.flatten() {
            let cp = child.path();
            if cp.is_file() && cp.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                if let Some(stem) = cp.file_stem().and_then(|s| s.to_str()) {
                    main_files.entry(stem.to_string()).or_default().push(cp);
                }
            } else if cp.is_dir() {
                let sub_dir = cp.join("subagents");
                if sub_dir.is_dir() {
                    if let Some(parent_name) = cp.file_name().and_then(|s| s.to_str()) {
                        let list = subagents.entry(parent_name.to_string()).or_default();
                        collect_agent_jsonl_recursive(&sub_dir, list);
                    }
                }
            }
        }
    }
    for files in main_files.values_mut() {
        collapse_copies(files);
    }
    for files in subagents.values_mut() {
        // A copied project can also include the helper transcripts.
        files.sort_by_key(|p| (p.file_name().map(|n| n.to_owned()), p.clone()));
        files.dedup_by(|a, b| {
            if a.file_name() != b.file_name() { return false; }
            let mut copies = vec![a.clone(), b.clone()];
            collapse_copies(&mut copies);
            copies.len() == 1
        });
    }
    (main_files, subagents)
}

pub(crate) fn claude_helper_role(transcript: &Path) -> Option<String> {
    let meta_path = transcript.with_extension("meta.json");
    let bytes = fs::read(meta_path).ok()?;
    let val: Value = serde_json::from_slice(&bytes).ok()?;
    val.get("agentType").and_then(Value::as_str).map(str::to_string)
}

pub fn fmt_compact_tokens(n: i64) -> String {
    let n = n.max(0);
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

pub fn round_n(val: f64, decimals: i32) -> f64 {
    let factor = 10f64.powi(decimals);
    (val * factor).round() / factor
}

pub fn classify_call_driver(
    call: &CallRecord,
    split: (f64, f64, f64, f64),
    catalog: &PricingCatalog,
) -> CostDriver {
    let (total, unc_cost, cac_cost, out_cost) = split;
    let inp = call.input.max(0);
    let cr = call.cr.max(0);
    let cw = call.cw.max(0);
    let out = call.output.max(0);
    let fresh = inp + cw;
    let prompt = fresh + cr;

    let spd = match call.speed.as_str() {
        "fast" => " · Fast",
        "ultrafast" => " · Ultrafast",
        _ => "",
    };
    let threshold = pricing::model_tier_info(Some(&call.model), catalog).map(|t| t.threshold);

    let (kind, label) = if unc_cost >= out_cost && unc_cost >= cac_cost {
        let lbl = if threshold.is_some_and(|th| prompt > th) {
            format!(
                ">{}k tier · {} new{}",
                threshold.unwrap() / 1000,
                fmt_compact_tokens(fresh),
                spd
            )
        } else {
            format!("New input · {}{}", fmt_compact_tokens(fresh), spd)
        };
        ("uncached", lbl)
    } else if out_cost >= cac_cost {
        ("output", format!("Long output · {}{}", fmt_compact_tokens(out), spd))
    } else {
        let lbl = if threshold.is_some_and(|th| prompt > th) {
            format!(
                ">{}k tier · {} ctx{}",
                threshold.unwrap() / 1000,
                fmt_compact_tokens(prompt),
                spd
            )
        } else {
            format!("Large ctx · {}{}", fmt_compact_tokens(prompt), spd)
        };
        ("cached", lbl)
    };

    CostDriver {
        ts: call.ts,
        cost: round_n(total, 5),
        kind: kind.to_string(),
        label,
    }
}

pub fn build_hourly_buckets(split_events: &[(f64, f64, f64, f64, f64)], now: f64) -> Vec<[f64; 5]> {
    let bucket_sec = 300.0;
    let end_ts = now;
    let start_ts = end_ts - 12.0 * bucket_sec;
    let mut buckets: Vec<[f64; 5]> = (0..12)
        .map(|i| [round_n(start_ts + (i as f64) * bucket_sec, 1), 0.0, 0.0, 0.0, 0.0])
        .collect();
    let mut any_nonzero = false;

    for &(ts, unc, cac, out, sub) in split_events {
        if ts < start_ts || ts > end_ts + 60.0 {
            continue;
        }
        let idx = (((ts - start_ts) / bucket_sec).floor() as isize).clamp(0, 11) as usize;
        if unc + cac + out + sub > 0.0 {
            any_nonzero = true;
        }
        buckets[idx][1] += unc;
        buckets[idx][2] += cac;
        buckets[idx][3] += out;
        buckets[idx][4] += sub;
    }

    if !any_nonzero {
        return Vec::new();
    }
    buckets
        .into_iter()
        .map(|b| [b[0], round_n(b[1], 5), round_n(b[2], 5), round_n(b[3], 5), round_n(b[4], 5)])
        .collect()
}

/// Every recent total covers the last 24 hours, not a calendar day. A chat
/// that runs past midnight keeps its cost, and old calls age out one by one.
pub const RECENT_SECONDS: f64 = 24.0 * 3600.0;

pub fn recent_start(now: Option<f64>) -> f64 {
    now.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    }) - RECENT_SECONDS
}

/// Local hour at which a new day starts, so work past midnight stays together.
pub const DAY_START_HOUR: u32 = 3;

/// Start of the current local day, rolling over at `reset_hour`:00 local time (e.g., 3 = 03:00 AM).
pub fn day_start_at_hour(now: Option<f64>, reset_hour: u32) -> f64 {
    use chrono::{Duration, Local, TimeZone, Timelike};
    let ts = now.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    });
    let Some(local_now) = Local.timestamp_opt(ts.floor() as i64, 0).single() else {
        return ts - RECENT_SECONDS;
    };
    let day = if local_now.hour() < reset_hour {
        local_now.date_naive() - Duration::days(1)
    } else {
        local_now.date_naive()
    };
    let Some(naive) = day.and_hms_opt(reset_hour, 0, 0) else {
        return ts - RECENT_SECONDS;
    };
    Local
        .from_local_datetime(&naive)
        .earliest()
        .or_else(|| Local.from_local_datetime(&naive).latest())
        .map(|dt| dt.timestamp() as f64)
        .unwrap_or(ts - RECENT_SECONDS)
}

pub fn select_top_drivers(
    candidates: &[CostDriver],
    now: f64,
    limit: usize,
    lifetime_fallback: Option<&[CostDriver]>,
) -> Vec<CostDriver> {
    let since = recent_start(Some(now));
    let positive: Vec<CostDriver> = candidates.iter().filter(|c| c.cost > 0.0).cloned().collect();
    let recent_positive: Vec<CostDriver> = positive
        .iter()
        .filter(|c| c.ts.is_some_and(|t| t >= since))
        .cloned()
        .collect();

    let mut pool = if !recent_positive.is_empty() {
        let filtered: Vec<_> = recent_positive
            .iter()
            .filter(|c| c.cost >= 0.005)
            .cloned()
            .collect();
        if filtered.is_empty() {
            recent_positive
        } else {
            filtered
        }
    } else {
        let source = lifetime_fallback.unwrap_or(&positive);
        let all_positive: Vec<_> = source.iter().filter(|c| c.cost > 0.0).cloned().collect();
        if all_positive.is_empty() {
            return Vec::new();
        }
        let filtered: Vec<_> = all_positive
            .iter()
            .filter(|c| c.cost >= 0.005)
            .cloned()
            .collect();
        if filtered.is_empty() {
            all_positive
        } else {
            filtered
        }
    };

    pool.sort_by(|a, b| {
        b.cost
            .partial_cmp(&a.cost)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                b.ts.unwrap_or(0.0)
                    .partial_cmp(&a.ts.unwrap_or(0.0))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    pool.truncate(limit);
    pool
}

pub(crate) fn summarize_calls(
    calls: &[CallRecord],
    catalog: &PricingCatalog,
    since: Option<f64>,
    sub_calls: Option<&[CallRecord]>,
    mut hours: Option<&mut [f64; 24]>,
) -> Option<Usage> {
    let mut total_cost = 0.0;
    let mut uncached_cost = 0.0;
    let mut cached_cost = 0.0;
    let mut output_cost = 0.0;
    let mut subagent_cost = 0.0;
    let mut cache_miss_overhead = 0.0;
    let mut models = BTreeMap::<String, ModelCost>::new();
    let mut priced_calls: i64 = 0;
    let mut total_calls: i64 = 0;
    let mut unpriced_calls: i64 = 0;
    let mut in_sum: i64 = 0;
    let mut out_sum: i64 = 0;
    let mut cr_sum: i64 = 0;
    let mut cw_sum: i64 = 0;
    let mut latest_ts: Option<f64> = None;
    let mut active = 0.0;

    let mut latest: Option<&CallRecord> = None;
    // A helper finishing later must not replace the main agent's cache signal.
    for call in calls {
        if !call.estimated && since.is_none_or(|ds| call.ts.is_some_and(|t| t >= ds))
            && latest.is_none_or(|prev| prev.ts <= call.ts)
        {
            latest = Some(call);
        }
    }
    let mut accumulate = |items: &[CallRecord], is_sub: bool| {
        for call in items {
            if call.estimated {
                continue;
            }
            if let Some(ds) = since {
                if call.ts.is_none_or(|t| t < ds) {
                    continue;
                }
            }
            total_calls += 1;
            in_sum += call.input;
            out_sum += call.output;
            cr_sum += call.cr;
            cw_sum += call.cw;
            if let Some(ts) = call.ts {
                latest_ts = Some(latest_ts.map_or(ts, |prev| prev.max(ts)));
            }
            if let Some(split) = call.cost_split(catalog) {
                total_cost += split.0;
                if let (Some(ts), Some(start)) = (call.ts, since) {
                    active += split.0 * 0.5f64.powf((start + RECENT_SECONDS - ts).max(0.0) / 600.0);
                }
                if split.0 > 0.0 {
                    let model = models.entry(call.model.clone()).or_default();
                    model.uncached += split.1;
                    model.cached += split.2;
                    model.output += split.3;
                }
                // Oldest hour first, ending now. Clock skew stays in the last one.
                if let (Some(buckets), Some(ts), Some(start)) = (hours.as_deref_mut(), call.ts, since) {
                    buckets[(((ts - start) / 3600.0) as usize).min(23)] += split.0;
                }
                if call.billing == BillingMode::EstimatedUsd {
                    cache_miss_overhead += pricing::cache_miss_overhead(
                        Some(&call.model),
                        call.input,
                        call.cr,
                        call.cw,
                        call.cw1h,
                        &call.speed,
                        catalog,
                    );
                }
                if is_sub {
                    subagent_cost += split.0;
                } else {
                    uncached_cost += split.1;
                    cached_cost += split.2;
                    output_cost += split.3;
                }
                priced_calls += 1;
            } else if call.billing == BillingMode::EstimatedUsd
                && !call.model.is_empty()
                && !matches!(call.model.as_str(), "<synthetic>" | "codex-auto-review")
            {
                unpriced_calls += 1;
            }
        }
    };

    accumulate(calls, false);
    if let Some(subs) = sub_calls {
        accumulate(subs, true);
    }

    if total_calls == 0 {
        return None;
    }
    let partial = priced_calls > 0 && unpriced_calls > 0;
    Some(Usage {
        unresolved: false,
        has_unpriced: unpriced_calls > 0,
        models,
        agents: Vec::new(),
        latest: latest.map(|call| {
            let mut prompt = LatestPrompt::from_call(call, catalog, &call.billing_provider);
            // Count every main request in the chat, excluding helpers.
            let main: Vec<_> = calls.iter().filter(|c| !c.estimated).collect();
            prompt.idle_after = (call.billing_provider == "claude")
                .then(|| crate::timeline::recorded_lifetime(&main))
                .flatten();
            prompt.first = calls.iter().filter(|c| !c.estimated).nth(1).is_none();
            prompt
        }),
        cost: if priced_calls > 0 { Some(total_cost) } else { None },
        active,
        ended: latest_ts,
        calls: Some(total_calls),
        input_tokens: Some(in_sum),
        output_tokens: Some(out_sum),
        cache_read_tokens: Some(cr_sum),
        cache_write_tokens: Some(cw_sum),
        partial_cost: if partial { Some(true) } else { None },
        uncached_cost: if priced_calls > 0 { Some(uncached_cost) } else { None },
        cached_cost: if priced_calls > 0 { Some(cached_cost) } else { None },
        output_cost: if priced_calls > 0 { Some(output_cost) } else { None },
        subagent_cost: if priced_calls > 0 && subagent_cost > 0.0 {
            Some(subagent_cost)
        } else {
            None
        },
        cache_miss_overhead: if priced_calls > 0 && cache_miss_overhead > 0.0 {
            Some(round_n(cache_miss_overhead, 4))
        } else {
            None
        },
    })
}

pub fn session_report(
    provider: &str,
    paths: &AppPaths,
    period: &str,
    now: Option<f64>,
    catalog: &PricingCatalog,
    cache_path: Option<&Path>,
) -> HashMap<String, Usage> {
    session_report_with_hours(provider, paths, period, now, catalog, cache_path, None)
}

pub(crate) fn session_report_with_hours(
    provider: &str,
    paths: &AppPaths,
    period: &str,
    now: Option<f64>,
    catalog: &PricingCatalog,
    cache_path: Option<&Path>,
    hours: Option<&mut [f64; 24]>,
) -> HashMap<String, Usage> {
    let start = (period == "24h").then(|| recent_start(now));
    let registry = ProviderRegistry::discover(paths, &BTreeMap::new());
    crate::t3_usage::Ledger::read(paths, cache_path, Some(provider), &registry)
        .report(provider, start, catalog, hours)
}

pub fn daily_summary(
    paths: &AppPaths,
    now: Option<f64>,
    catalog: &PricingCatalog,
    cache_path: Option<&Path>,
) -> DailySummary {
    crate::t3_usage::daily_activity(paths, now, catalog, cache_path).summary
}

pub fn claude_spend(
    session: &str,
    paths: &AppPaths,
    now: Option<f64>,
    catalog: &PricingCatalog,
    cache_path: Option<&Path>,
    registry: &ProviderRegistry,
) -> SpendDetail {
    let Some(canonical) = crate::t3_usage::Ledger::read(paths, cache_path, Some("claude"), registry)
        .into_sessions("claude")
        .remove(session)
    else {
        return SpendDetail::default();
    };

    let now_ts = now.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    });
    let since = recent_start(Some(now_ts));

    let mut recent_events: Vec<(f64, f64)> = Vec::new();
    let mut split_events: Vec<(f64, f64, f64, f64, f64)> = Vec::new();
    let mut recent_drivers: Vec<CostDriver> = Vec::new();
    let mut lifetime_drivers: Vec<CostDriver> = Vec::new();
    let mut turn_totals: HashMap<i64, f64> = HashMap::new();
    let mut turn_times: HashMap<i64, f64> = HashMap::new();
    let mut turn_unpriced: HashSet<i64> = HashSet::new();

    for call in &canonical.main {
        let split = call.cost_split(catalog);
        let turn = call.turn.unwrap_or(0);
        match split {
            None => {
                turn_unpriced.insert(turn);
            }
            Some(sp) => {
                let (amt, unc_c, cac_c, out_c) = sp;
                *turn_totals.entry(turn).or_insert(0.0) += amt;
                let drv = classify_call_driver(call, sp, catalog);
                if call.ts.is_some_and(|t| t >= since) {
                    recent_drivers.push(drv.clone());
                }
                lifetime_drivers.push(drv);
                if let Some(ts) = call.ts {
                    let prev = turn_times.entry(turn).or_insert(ts);
                    if ts > *prev {
                        *prev = ts;
                    }
                    if ts > now_ts - 3600.0 && ts <= now_ts + 60.0 && amt > 0.0 {
                        recent_events.push((ts, amt));
                        split_events.push((ts, unc_c, cac_c, out_c, 0.0));
                    }
                }
            }
        }
    }

    let mut helpers: Vec<SessionHelper> = Vec::new();
    let mut helper_total = 0.0;
    for (sub, sub_calls) in canonical.helpers {
        let role = claude_helper_role(&sub);
        let reviewer = is_reviewer(&[role.as_deref()]);
        let stem = sub
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let clean_role = if !reviewer {
            role.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        } else {
            None
        };

        let mut sub_cost = 0.0;
        let mut sub_recent_cost = 0.0;
        let mut sub_latest_ts: Option<f64> = None;
        let mut sub_recent_ts: Option<f64> = None;
        let mut priced = 0usize;
        let mut sub_model: Option<String> = None;

        for call in &sub_calls {
            if !call.model.is_empty() {
                sub_model = Some(
                    call.model
                        .rsplit('/')
                        .next()
                        .unwrap_or(&call.model)
                        .to_string(),
                );
            }
            let amt = call.cost(catalog);
            if let Some(a) = amt {
                sub_cost += a;
                priced += 1;
                if let Some(ts) = call.ts {
                    sub_latest_ts = Some(sub_latest_ts.map_or(ts, |p| p.max(ts)));
                    if ts >= since {
                        sub_recent_cost += a;
                        sub_recent_ts = Some(sub_recent_ts.map_or(ts, |p| p.max(ts)));
                    }
                    if ts > now_ts - 3600.0 && ts <= now_ts + 60.0 && a > 0.0 {
                        recent_events.push((ts, a));
                        split_events.push((ts, 0.0, 0.0, 0.0, a));
                    }
                }
            }
        }

        let mut item = SessionHelper {
            id: stem,
            reviewer,
            cost: None,
            calls: None,
            role: clean_role.clone(),
            model: if !reviewer { sub_model } else { None },
        };
        if !sub_calls.is_empty() {
            item.calls = Some(sub_calls.len() as i64);
            if priced == sub_calls.len() {
                item.cost = Some(sub_cost);
                helper_total += sub_cost;
                if !reviewer && sub_cost > 0.0 {
                    let lbl = format!(
                        "Subagent · {}",
                        clean_role.as_deref().unwrap_or("helper")
                    );
                    lifetime_drivers.push(CostDriver {
                        ts: sub_latest_ts,
                        cost: round_n(sub_cost, 5),
                        kind: "subagent".to_string(),
                        label: lbl.clone(),
                    });
                    if sub_recent_cost > 0.0 && sub_recent_ts.is_some() {
                        recent_drivers.push(CostDriver {
                            ts: sub_recent_ts,
                            cost: round_n(sub_recent_cost, 5),
                            kind: "subagent".to_string(),
                            label: lbl,
                        });
                    }
                }
            }
        }
        helpers.push(item);
    }

    let mut priced_turns: Vec<(f64, f64)> = turn_totals
        .into_iter()
        .filter(|(t, _)| !turn_unpriced.contains(t))
        .map(|(t, c)| (turn_times.get(&t).copied().unwrap_or(t as f64), c))
        .collect();
    priced_turns.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut result = SpendDetail::default();
    if !priced_turns.is_empty() {
        let amounts: Vec<f64> = priced_turns.iter().map(|(_, c)| *c).collect();
        let sum: f64 = amounts.iter().sum();
        let peak = amounts.iter().copied().fold(0.0f64, f64::max);
        let last = *amounts.last().unwrap();
        let score: f64 = priced_turns
            .iter()
            .map(|(w, c)| c * 0.5f64.powf((now_ts - w).max(0.0) / 150.0))
            .sum();
        let start = amounts.len().saturating_sub(12);
        result.average = Some(sum / amounts.len() as f64);
        result.peak = Some(peak);
        result.last = Some(last);
        result.unit = Some("turns".to_string());
        result.as_of = Some(now_ts);
        result.score = Some(score);
        result.turns = Some(amounts[start..].iter().map(|c| round_n(*c, 5)).collect());
    }

    recent_events.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    result.recent = Some(recent_events.into_iter().map(|(ts, a)| [ts, a]).collect());
    let buckets = build_hourly_buckets(&split_events, now_ts);
    if !buckets.is_empty() {
        result.buckets = Some(buckets);
    }
    let drivers = select_top_drivers(&recent_drivers, now_ts, 3, Some(&lifetime_drivers));
    if !drivers.is_empty() {
        result.drivers = Some(drivers);
    }
    if !helpers.is_empty() {
        result.helpers = Some(helpers);
        result.agent_cost = Some(helper_total);
    }
    result
}

pub fn antigravity_detail(
    session: &str,
    paths: &AppPaths,
    cache_path: Option<&Path>,
) -> Option<TokenDetail> {
    let sid = session.to_lowercase();
    let db = antigravity_dbs(paths).into_iter().find(|(id, _)| *id == sid)?.1;
    conversation_detail(&sid, paths, cache_path, &db)
}

pub(crate) fn conversation_detail(
    sid: &str,
    paths: &AppPaths,
    cache_path: Option<&Path>,
    db: &Path,
) -> Option<TokenDetail> {
    if !db.is_file() {
        return None;
    }
    let cpath = cache_path
        .map(PathBuf::from)
        .unwrap_or_else(|| paths.usage_cache_path());
    let mut cache = load_cache(&cpath);
    let (entry, changed) = cached_calls(&mut cache, db, || {
        antigravity_context::parse_calls(db)
            .ok()
            .map(|c| (Some(sid.to_owned()), c))
    });
    if changed {
        save_cache(&cpath, &cache);
    }
    let calls: Vec<CallRecord> = entry
        .map(|e| e.calls)
        .unwrap_or_default()
        .into_iter()
        .filter(|c| !c.estimated)
        .collect();
    if calls.is_empty() {
        return None;
    }
    let latest = calls
        .iter()
        .enumerate()
        .max_by(|(i, a), (j, b)| {
            a.ts.unwrap_or(-1.0)
                .partial_cmp(&b.ts.unwrap_or(-1.0))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| i.cmp(j))
        })?
        .1;
    let cached = latest.cr;
    let fresh = latest.input + latest.cw;
    let context = fresh + cached;
    Some(TokenDetail {
        context: Some(context),
        cached_input: Some(cached),
        fresh_input: Some(fresh),
        model: Some(latest.model.clone()),
        context_window: latest.window.filter(|&w| w > 0),
        tier_threshold: None,
        tier_multiplier: None,
    })
}
