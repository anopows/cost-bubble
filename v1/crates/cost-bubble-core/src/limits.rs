//! Subscription limits. Codex and Claude Code save theirs locally, so a reading
//! is only as recent as their last update. Antigravity keeps them in its own
//! local server, which is asked only after the user allows it.
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::allowance::Estimate;
use crate::local_usage::{self, parse_timestamp_str, parse_timestamp_value};
use crate::AppPaths;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Ok,
    Warning,
    Critical,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LimitWindow {
    pub label: String,
    /// Percent of the allowance used, 0 to 100.
    pub used: f64,
    pub resets_at: Option<f64>,
    /// Set only when the average pace so far would exhaust the window early.
    pub runs_out_at: Option<f64>,
    pub level: Level,
    /// Dollars spent and allowed, for a budget the user set.
    pub budget: Option<[f64; 2]>,
    /// Separate quota pool inside a provider (e.g., Antigravity "gemini" vs "3p").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Length of the window, when known.
    pub seconds: Option<f64>,
    /// What the whole window is worth at API prices, once there is enough usage.
    pub estimate: Option<Estimate>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanLimits {
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    pub observed_at: f64,
    pub windows: Vec<LimitWindow>,
    /// Paid credits keep the provider working after a window is used up.
    pub credits: bool,
}

/// Maps a provider's model ID to its separate quota pool, when a provider splits limits by family.
pub fn model_group(provider: &str, model: &str) -> Option<&'static str> {
    let m = model.trim().to_lowercase();
    if m.is_empty() {
        return None;
    }
    match provider {
        "antigravity" => {
            if m.contains("claude") || m.contains("gpt") || m.starts_with("o1") || m.starts_with("o3") || m.starts_with("o4") {
                Some("3p")
            } else if m.contains("gemini") || m.contains("orchestrator") {
                Some("gemini")
            } else {
                None
            }
        }
        "claude" => {
            if m.contains("opus") {
                Some("opus")
            } else if m.contains("sonnet") {
                Some("sonnet")
            } else if m.contains("haiku") {
                Some("haiku")
            } else {
                None
            }
        }
        _ => None,
    }
}

impl LimitWindow {
    /// What is left, in dollars when known: "$188 left" or "8% left".
    pub fn left(&self) -> String {
        if let Some([spent, limit]) = self.budget {
            let rem = (limit - spent).max(0.0);
            if spent < limit && rem.round() < 1.0 {
                return "<$1 left".into();
            }
            return format!("${rem:.0} left");
        }
        if let Some(e) = &self.estimate {
            let rem = round_estimate(e.total * (100.0 - self.used) / 100.0);
            if self.used < 100.0 && rem < 1.0 {
                return "<$1 left".into();
            }
            return format!("${rem} left");
        }
        // Never say nothing is left before the limit is reached.
        let left = if self.used < 100.0 { (100.0 - self.used).round().max(1.0) } else { 0.0 };
        format!("{left:.0}% left")
    }
}

/// Two leading digits. More would suggest a precision the estimate lacks.
fn round_estimate(v: f64) -> f64 {
    let unit = 10f64.powf(v.max(1.0).log10().floor() - 1.0).max(1.0);
    (v / unit).round() * unit
}

fn tighter<'a>(a: &'a LimitWindow, b: &'a LimitWindow) -> std::cmp::Ordering {
    a.level.cmp(&b.level).then(a.used.total_cmp(&b.used))
}

impl PlanLimits {
    /// The window most worth showing when there is room for one.
    /// For a provider with independent model pools (such as Antigravity Gemini vs
    /// Claude/GPT) and no active model specified, avoid flagging the whole plan as
    /// exhausted while another pool still has headroom.
    pub fn tightest(&self) -> Option<&LimitWindow> {
        self.tightest_for_model(None)
    }

    /// Tightest window relevant to `model` (or plan-wide if `model` is `None`).
    pub fn tightest_for_model(&self, model: Option<&str>) -> Option<&LimitWindow> {
        if let Some(target) = model.and_then(|m| model_group(&self.provider, m)) {
            let matching = self
                .windows
                .iter()
                .filter(|w| w.group.is_none() || w.group.as_deref() == Some(target))
                .max_by(|a, b| tighter(a, b));
            if matching.is_some() {
                return matching;
            }
        }
        // Account-wide or unknown model: ungrouped windows always apply, while
        // independent named pools only alert when every pool is under pressure.
        let ungrouped = self
            .windows
            .iter()
            .filter(|w| w.group.is_none())
            .max_by(|a, b| tighter(a, b));
        let mut by_group: std::collections::BTreeMap<&str, &LimitWindow> = std::collections::BTreeMap::new();
        for w in self.windows.iter().filter(|w| w.group.is_some()) {
            let key = w.group.as_deref().unwrap_or_default();
            by_group
                .entry(key)
                .and_modify(|cur| {
                    if tighter(w, cur).is_gt() {
                        *cur = w;
                    }
                })
                .or_insert(w);
        }
        let pooled = if by_group.len() <= 1 {
            by_group.into_values().next()
        } else {
            // Multiple independent pools: use the healthiest pool so an exhausted
            // third-party pool does not override an available primary pool.
            by_group.into_values().min_by(|a, b| tighter(a, b))
        };
        match (ungrouped, pooled) {
            (Some(u), Some(p)) => Some(if tighter(u, p).is_ge() { u } else { p }),
            (Some(u), None) => Some(u),
            (None, Some(p)) => Some(p),
            (None, None) => None,
        }
    }
}

/// A provider's reading before it is compared with the current time.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub(crate) observed_at: f64,
    pub(crate) windows: Vec<RawWindow>,
    pub(crate) credits: bool,
    /// The plan's own name, to notice when it changes.
    pub(crate) plan: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RawWindow {
    pub(crate) label: String,
    /// Dollars used and allowed, when the provider reports them.
    pub(crate) dollars: Option<[f64; 2]>,
    pub(crate) used: f64,
    pub(crate) resets_at: Option<f64>,
    pub(crate) seconds: Option<f64>,
    pub(crate) group: Option<String>,
}

fn window_label(minutes: i64) -> String {
    match minutes {
        10_080 => "Weekly".into(),
        m if m >= 1440 && m % 1440 == 0 => format!("{}-day", m / 1440),
        m if m >= 60 && m % 60 == 0 => format!("{}-hour", m / 60),
        m => format!("{m}-minute"),
    }
}

impl RawWindow {
    fn at(&self, observed_at: f64, now: f64) -> LimitWindow {
        // Usage only grows within a window, so an old reading stays a lower
        // bound until the reset. Afterwards it says nothing about the new one.
        if self.resets_at.is_some_and(|r| r <= now) {
            return LimitWindow {
                label: self.label.clone(),
                used: 0.0,
                resets_at: None,
                runs_out_at: None,
                level: Level::Ok,
                budget: None,
                group: self.group.clone(),
                seconds: self.seconds,
                estimate: None,
            };
        }
        let used = self.used.clamp(0.0, 100.0);
        let runs_out_at = self.resets_at.zip(self.seconds).and_then(|(reset, seconds)| {
            let start = reset - seconds;
            let elapsed = observed_at - start;
            // A single burst at the start of a window is not a pace.
            if used <= 0.0 || used >= 100.0 || elapsed < seconds * 0.1 {
                return None;
            }
            let end = start + elapsed * 100.0 / used;
            (end > now && end < reset).then_some(end)
        });
        let level = if used >= 90.0 {
            Level::Critical
        } else if used >= 75.0 || (used >= 50.0 && runs_out_at.is_some()) {
            Level::Warning
        } else {
            Level::Ok
        };
        LimitWindow { label: self.label.clone(), used, resets_at: self.resets_at, runs_out_at, level, budget: self.dollars, group: self.group.clone(), seconds: self.seconds, estimate: None }
    }
}

impl Reading {
    pub fn at(&self, provider: &str, now: f64) -> PlanLimits {
        PlanLimits {
            provider: provider.to_string(),
            display_name: None,
            observed_at: self.observed_at,
            windows: self.windows.iter().map(|w| w.at(self.observed_at, now)).collect(),
            credits: self.credits,
        }
    }
}

// Deserialize only these fields. The file also holds account details.
#[derive(Deserialize)]
struct ClaudeState {
    #[serde(rename = "cachedUsageUtilization")]
    usage: Option<ClaudeUsage>,
    #[serde(rename = "oauthAccount")]
    account: Option<ClaudeAccount>,
}

#[derive(Deserialize)]
struct ClaudeAccount {
    #[serde(rename = "accountUuid")]
    id: Option<String>,
    #[serde(rename = "organizationType")]
    plan: Option<String>,
    #[serde(rename = "organizationRateLimitTier")]
    tier: Option<String>,
    #[serde(rename = "userRateLimitTier")]
    user_tier: Option<String>,
}

#[derive(Deserialize)]
struct ClaudeUsage {
    #[serde(rename = "fetchedAtMs")]
    fetched_at_ms: f64,
    #[serde(rename = "accountUuid")]
    account: Option<String>,
    utilization: Value,
}

/// `Err` means the file could not be read right now, so keep the last reading.
pub fn claude(paths: &AppPaths) -> Result<Option<Reading>, ()> {
    let path = paths.claude_state_file();
    if !path.exists() {
        return Ok(None);
    }
    let bytes = std::fs::read(path).map_err(|_| ())?;
    let state: ClaudeState = serde_json::from_slice(&bytes).map_err(|_| ())?;
    let Some(usage) = state.usage else { return Ok(None) };
    // Never show one account's limits after switching to another.
    let plan = state.account.as_ref()
        .map(|a| [&a.plan, &a.tier, &a.user_tier].into_iter().flatten().map(String::as_str).collect::<Vec<_>>().join("/"))
        .filter(|p| !p.is_empty());
    let current = state.account.and_then(|a| a.id);
    if usage.account.is_some() && current.is_some() && usage.account != current {
        return Ok(None);
    }
    let u = &usage.utilization;
    let reset = |v: &Value| v["resets_at"].as_str().and_then(parse_timestamp_str);
    let seconds = |group: &str| match group {
        "session" => Some(5.0 * 3600.0),
        "weekly" => Some(7.0 * 86_400.0),
        _ => None,
    };
    let mut windows = Vec::new();
    for limit in u["limits"].as_array().into_iter().flatten() {
        let Some(used) = limit["percent_precise"].as_f64().or_else(|| limit["percent"].as_f64()) else {
            continue;
        };
        let group = limit["group"].as_str().unwrap_or_default();
        let (label, pool) = match (limit["kind"].as_str(), group) {
            (_, "session") => ("5-hour".to_string(), None),
            (Some("weekly_all"), _) => ("Weekly".to_string(), None),
            (_, "weekly") => {
                let scope = &limit["scope"];
                let name = scope["model"]["display_name"].as_str()
                    .or_else(|| scope["display_name"].as_str())
                    .or_else(|| scope.as_str());
                let pool = name.and_then(|n| model_group("claude", n)).map(str::to_string);
                (name.map_or_else(|| "Weekly, other".to_string(), |n| format!("Weekly {n}")), pool)
            }
            _ => continue,
        };
        windows.push(RawWindow { label, dollars: None, used, resets_at: reset(limit), seconds: seconds(group), group: pool });
    }
    if windows.is_empty() {
        for (key, label, group, pool) in [
            ("five_hour", "5-hour", "session", None),
            ("seven_day", "Weekly", "weekly", None),
            ("seven_day_opus", "Weekly Opus", "weekly", Some("opus")),
            ("seven_day_sonnet", "Weekly Sonnet", "weekly", Some("sonnet")),
        ] {
            let w = &u[key];
            if let Some(used) = w["utilization_precise"].as_f64().or_else(|| w["utilization"].as_f64()) {
                windows.push(RawWindow { label: label.into(), dollars: None, used, resets_at: reset(w), seconds: seconds(group), group: pool.map(str::to_string) });
            }
        }
    }
    // Paid usage beyond the plan has a limit of its own. Show it once it is in use.
    let extra = &u["extra_usage"];
    if extra["is_enabled"].as_bool() == Some(true) {
        let scale = 10f64.powi(extra["decimal_places"].as_i64().unwrap_or(2).clamp(0, 6) as i32);
        let (spent, limit) = (extra["used_credits"].as_f64(), extra["monthly_limit"].as_f64());
        if let (Some(spent), Some(limit)) = (spent.filter(|v| *v > 0.0), limit.filter(|v| *v > 0.0)) {
            windows.push(RawWindow {
                label: "Extra usage".into(), dollars: Some([spent / scale, limit / scale]),
                used: 100.0 * spent / limit, resets_at: None, seconds: None, group: None,
            });
        }
    }
    Ok((!windows.is_empty()).then(|| Reading {
        observed_at: usage.fetched_at_ms / 1000.0,
        windows,
        credits: u["extra_usage"]["is_enabled"].as_bool() == Some(true)
            && u["extra_usage"]["spend_limit_reached"].as_bool() != Some(true),
        plan,
    }))
}

const TAIL: u64 = 2 * 1024 * 1024;

fn codex_reading(line: &str) -> Option<Reading> {
    let event: Value = serde_json::from_str(line).ok()?;
    let limits = &event["payload"]["rate_limits"];
    // Other IDs are separate allowances for individual models or features.
    if !matches!(limits["limit_id"].as_str(), None | Some("codex")) {
        return None;
    }
    let windows: Vec<_> = ["primary", "secondary"].iter().filter_map(|slot| {
        let w = &limits[slot];
        // Plans put the weekly window in either slot. Trust its length.
        let minutes = w["window_minutes"].as_i64().filter(|m| *m > 0)?;
        Some(RawWindow {
            label: window_label(minutes),
            dollars: None,
            used: w["used_percent"].as_f64()?,
            resets_at: w["resets_at"].as_f64(),
            seconds: Some(minutes as f64 * 60.0),
            group: None,
        })
    }).collect();
    let credits = &limits["credits"];
    (!windows.is_empty()).then_some(Reading {
        observed_at: parse_timestamp_value(event.get("timestamp"))?,
        windows,
        credits: credits["unlimited"].as_bool() == Some(true) || credits["has_credits"].as_bool() == Some(true),
        plan: limits["plan_type"].as_str().map(str::to_string),
    })
}

fn last_codex_reading(path: &Path) -> Option<Reading> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL))).ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL).read_to_end(&mut bytes).ok()?;
    String::from_utf8_lossy(&bytes).lines().rev()
        .filter(|line| line.contains("\"rate_limits\":{"))
        .find_map(codex_reading)
}

/// Every request reports the account's current usage, so the newest one wins.
pub fn codex(paths: &AppPaths) -> Option<Reading> {
    let mut files: Vec<_> = local_usage::codex_sources(&paths.codex_home).into_keys()
        .filter(|p| p.ends_with(".jsonl"))
        .filter_map(|p| {
            let modified = std::fs::metadata(&p).ok()?.modified().ok()?;
            Some((modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs_f64(), p))
        })
        .collect();
    files.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut best: Option<Reading> = None;
    for (modified, path) in files.into_iter().take(24) {
        if best.as_ref().is_some_and(|b| b.observed_at > modified + 2.0) {
            break;
        }
        if let Some(next) = last_codex_reading(Path::new(&path)) {
            if best.as_ref().is_none_or(|b| next.observed_at > b.observed_at) {
                best = Some(next);
            }
        }
    }
    best
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AntigravityHub {
    http_port: u16,
    csrf_token: String,
}

/// Ask Antigravity's own server on this machine for its quota summary. The
/// session token goes to the loopback address only and is never kept or logged.
/// `Err` means the app is not running or did not answer.
pub fn antigravity(paths: &AppPaths, now: f64) -> Result<Option<Reading>, ()> {
    let mut hubs: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(paths.antigravity_root_dir().join("daemon"))
        .into_iter().flatten().flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("hub_"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    hubs.sort_by(|a, b| b.cmp(a));
    let agent = ureq::AgentBuilder::new().redirects(0).timeout(Duration::from_millis(1500)).build();
    // A crash can leave an old file behind, so try the next newest as well.
    for (_, path) in hubs.into_iter().take(2) {
        let Some(hub) = std::fs::read(path).ok()
            .and_then(|b| serde_json::from_slice::<AntigravityHub>(&b).ok()).filter(|h| h.http_port > 0) else { continue };
        let url = format!(
            "http://127.0.0.1:{}/exa.language_server_pb.LanguageServerService/RetrieveUserQuotaSummary", hub.http_port);
        let Ok(response) = agent.post(&url).set("Connect-Protocol-Version", "1")
            .set("x-codeium-csrf-token", &hub.csrf_token).send_json(serde_json::json!({})) else { continue };
        let Ok(body) = response.into_json::<Value>() else { continue };
        return Ok(antigravity_reading(&body, now));
    }
    Err(())
}

fn antigravity_reading(body: &Value, now: f64) -> Option<Reading> {
    let mut groups: Vec<(String, Vec<RawWindow>)> = Vec::new();
    for group in body["response"]["groups"].as_array().into_iter().flatten() {
        let name = group["displayName"].as_str().unwrap_or("Other");
        let name = name.strip_suffix(" Models").or_else(|| name.strip_suffix(" models")).unwrap_or(name);
        let lower_name = name.to_lowercase();
        let mut windows: Vec<_> = group["buckets"].as_array().into_iter().flatten().filter_map(|b| {
            let (label, seconds) = match b["window"].as_str()? {
                "5h" => ("5-hour", 5.0 * 3600.0),
                "weekly" => ("Weekly", 7.0 * 86_400.0),
                _ => return None,
            };
            let bucket_id = b["bucketId"].as_str().unwrap_or_default().to_lowercase();
            let pool = if bucket_id.starts_with("gemini-") || lower_name.contains("gemini") {
                "gemini".to_string()
            } else if bucket_id.starts_with("3p-") || lower_name.contains("claude") || lower_name.contains("gpt") {
                "3p".to_string()
            } else {
                lower_name.clone()
            };
            Some(RawWindow {
                label: label.into(), dollars: None,
                // Zero is left out of the response, so a missing value means used up.
                used: 100.0 * (1.0 - b["remainingFraction"].as_f64().unwrap_or(0.0)),
                resets_at: b["resetTime"].as_str().and_then(parse_timestamp_str),
                seconds: Some(seconds),
                group: Some(pool),
            })
        }).collect();
        windows.sort_by(|a, b| a.seconds.partial_cmp(&b.seconds).unwrap_or(std::cmp::Ordering::Equal));
        if !windows.is_empty() { groups.push((name.to_string(), windows)); }
    }
    // Keep the primary Gemini pool even at 0% so a secondary pool (Claude/GPT)
    // never replaces it as the headline Antigravity limit. Leave out unused secondary pools.
    let primary = groups
        .iter()
        .position(|(_, w)| w.iter().any(|w| w.group.as_deref() == Some("gemini")))
        .unwrap_or(0);
    let mut index = 0;
    groups.retain(|(_, w)| {
        let keep = index == primary || w.iter().any(|w| w.used >= 0.5);
        index += 1;
        keep
    });
    let several = groups.len() > 1;
    let windows: Vec<_> = groups.into_iter().flat_map(|(name, windows)| windows.into_iter().map(move |mut w| {
        if several { w.label = format!("{} ({name})", w.label); }
        w
    })).collect();
    (!windows.is_empty()).then_some(Reading { observed_at: now, windows, credits: false, plan: None })
}

fn clean_copilot_host(raw: &str) -> Option<String> {
    let trimmed = raw
        .trim()
        .strip_prefix("https://")
        .or_else(|| raw.trim().strip_prefix("http://"))
        .unwrap_or_else(|| raw.trim());
    let host = trimmed.split('/').next().unwrap_or("").trim().trim_end_matches('/');
    if host.is_empty() || host.eq_ignore_ascii_case("github.com") {
        None
    } else {
        Some(host.to_ascii_lowercase())
    }
}

fn copilot_credentials(paths: &AppPaths) -> Option<(String, Option<String>)> {
    // 1. <codex_home>/copilot-auth.json: { "token": "...", "enterpriseUrl": "..." }
    let codex_auth = paths.codex_home.join("copilot-auth.json");
    if let Ok(bytes) = std::fs::read(&codex_auth) {
        if let Ok(val) = serde_json::from_slice::<Value>(&bytes) {
            if let Some(token) = val["token"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                let host = val["enterpriseUrl"]
                    .as_str()
                    .or_else(|| val["enterprise_url"].as_str())
                    .and_then(clean_copilot_host);
                return Some((token.to_string(), host));
            }
        }
    }
    // 2. apps.json and hosts.json, written by the Copilot editor plugins.
    let config = if cfg!(windows) { paths.home.join("AppData").join("Local") } else { paths.home.join(".config") };
    for name in ["apps.json", "hosts.json"] {
        let path = config.join("github-copilot").join(name);
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(&bytes) else { continue };
        for (key, entry) in map {
            if let Some(token) = entry["oauth_token"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                let raw_host = key.split(':').next().unwrap_or("");
                return Some((token.to_string(), clean_copilot_host(raw_host)));
            }
        }
    }
    None
}

pub fn has_copilot_credentials(paths: &AppPaths) -> bool {
    copilot_credentials(paths).is_some()
}

fn parse_copilot_reset(data: &Value) -> Option<f64> {
    if let Some(ts) = data["quota_reset_date_utc"].as_str().and_then(parse_timestamp_str) {
        return Some(ts);
    }
    let date = data["quota_reset_date"].as_str()?.trim();
    parse_timestamp_str(date).or_else(|| parse_timestamp_str(&format!("{date}T00:00:00Z")))
}

/// Parse GitHub Copilot's `/copilot_internal/user` response into a Reading.
pub fn parse_copilot_user(data: &Value, now: f64) -> Option<Reading> {
    let snap = data.get("quota_snapshots")?.get("premium_interactions")?;
    if snap["unlimited"].as_bool() == Some(true) {
        return None;
    }
    let resets_at = parse_copilot_reset(data);
    let token_based = snap["token_based_billing"].as_bool()
        .or_else(|| data["token_based_billing"].as_bool())
        .unwrap_or(false);
    let entitlement = snap["entitlement"].as_f64().filter(|v| v.is_finite() && *v > 0.0);
    let quota_remaining = snap["quota_remaining"].as_f64().filter(|v| v.is_finite());
    let percent_remaining = snap["percent_remaining"].as_f64().filter(|v| v.is_finite());
    let credits_used = snap["credits_used"].as_f64().filter(|v| v.is_finite());
    let overage_permitted = snap["overage_permitted"].as_bool().unwrap_or(false);

    let (used, dollars) = if token_based {
        let limit_usd = entitlement.map(|e| e / 100.0);
        let spent_usd = credits_used
            .map(|c| c.max(0.0) / 100.0)
            .or_else(|| entitlement.zip(quota_remaining).map(|(e, r)| (e - r).max(0.0) / 100.0));
        let used = percent_remaining
            .map(|p| (100.0 - p).clamp(0.0, 100.0))
            .or_else(|| {
                spent_usd
                    .zip(limit_usd)
                    .filter(|(_, l)| *l > 0.0)
                    .map(|(s, l)| (s / l * 100.0).clamp(0.0, 100.0))
            })?;
        (used, spent_usd.zip(limit_usd).map(|(s, l)| [s, l]))
    } else {
        let used = percent_remaining
            .map(|p| (100.0 - p).clamp(0.0, 100.0))
            .or_else(|| {
                entitlement
                    .zip(quota_remaining)
                    .map(|(e, r)| ((e - r).max(0.0) / e * 100.0).clamp(0.0, 100.0))
            })?;
        (used, None)
    };

    Some(Reading {
        observed_at: now,
        windows: vec![RawWindow {
            label: "Monthly".into(),
            dollars,
            used,
            resets_at,
            seconds: None,
            group: None,
        }],
        credits: overage_permitted,
        plan: None,
    })
}

/// Opt-in read-only query of GitHub Copilot's monthly allowance using a local token.
pub fn copilot(paths: &AppPaths, now: f64) -> Result<Option<Reading>, String> {
    let Some((token, host)) = copilot_credentials(paths) else {
        return Ok(None);
    };
    let url = match host {
        Some(h) => format!("https://api.{h}/copilot_internal/user"),
        None => "https://api.github.com/copilot_internal/user".to_string(),
    };
    let agent = ureq::AgentBuilder::new().redirects(0).timeout(Duration::from_secs(5)).build();
    let response = agent.get(&url)
        .set("Accept", "application/json")
        .set("Authorization", &format!("Bearer {token}"))
        .set("User-Agent", "cost-bubble")
        .set("X-GitHub-Api-Version", "2026-08-01")
        .call()
        .map_err(|e| e.to_string())?;
    let body: Value = response.into_json().map_err(|e| e.to_string())?;
    Ok(parse_copilot_user(&body, now))
}

/// A monthly budget the user set, for gateways and API keys that report no
/// limits. Compares it with spend on this machine and never projects ahead.
pub fn budget(spent: f64, limit: f64, now: f64) -> LimitWindow {
    use chrono::{Datelike, Local, TimeZone};
    let start = month_start(now);
    let first = Local.timestamp_opt(start as i64, 0).single().unwrap_or_else(Local::now);
    let (year, month) = if first.month() == 12 { (first.year() + 1, 1) } else { (first.year(), first.month() + 1) };
    let reset = Local.with_ymd_and_hms(year, month, 1, 0, 0, 0).earliest()
        .map_or(start + 30.0 * 86_400.0, |d| d.timestamp() as f64);
    let raw = RawWindow {
        label: "Monthly budget".into(), dollars: None, used: 100.0 * spent / limit,
        resets_at: Some(reset), seconds: Some(reset - start), group: None,
    };
    let window = raw.at(now, now);
    let level = if window.used >= 90.0 { Level::Critical } else if window.used >= 75.0 { Level::Warning } else { Level::Ok };
    LimitWindow { budget: Some([spent, limit]), runs_out_at: None, level, ..window }
}

pub fn month_start(now: f64) -> f64 {
    use chrono::{Datelike, Local, TimeZone};
    let day = Local.timestamp_opt(now as i64, 0).single().unwrap_or_else(Local::now);
    Local.with_ymd_and_hms(day.year(), day.month(), 1, 0, 0, 0).earliest()
        .map_or(now, |d| d.timestamp() as f64)
}

/// Spend during the last 15 minutes against the usual active quarter hour.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Burn {
    pub recent: f64,
    pub typical: Option<f64>,
    pub hot: bool,
}

pub const BURN_SECONDS: f64 = 900.0;

pub fn burn(costs: &[(f64, f64)], now: f64) -> Burn {
    let mut slots = [0.0; 96];
    for &(ts, cost) in costs {
        // Clock skew can put the newest call slightly in the future.
        let age = (now - ts).max(0.0) / BURN_SECONDS;
        if age < 96.0 {
            slots[age as usize] += cost;
        }
    }
    let mut active: Vec<_> = slots[1..].iter().copied().filter(|v| *v > 0.0).collect();
    active.sort_by(f64::total_cmp);
    let typical = (active.len() >= 4).then(|| active[active.len() / 2]);
    let recent = slots[0];
    // Small spikes are normal. Without a baseline only flag a clearly high rate.
    let hot = recent >= typical.map_or(10.0, |t| (3.0 * t).max(5.0));
    Burn { recent, typical, hot }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HOUR: f64 = 3600.0;

    fn window(used: f64, elapsed_hours: f64, now_offset: f64) -> LimitWindow {
        let (start, now) = (1_800_000_000.0, 1_800_000_000.0 + elapsed_hours * HOUR);
        RawWindow { label: "5-hour".into(), dollars: None, used, resets_at: Some(start + 5.0 * HOUR), seconds: Some(5.0 * HOUR), group: None }
            .at(now, now + now_offset)
    }

    #[test]
    fn warns_near_the_limit_or_when_the_pace_runs_out_early() {
        for (used, elapsed, level, early) in [
            (30.0, 2.5, Level::Ok, false),
            (60.0, 2.0, Level::Warning, true), // Runs out after 3h20.
            (60.0, 4.0, Level::Ok, false),
            (40.0, 1.0, Level::Ok, true), // Shown in the panel, too early to alert.
            (45.0, 0.2, Level::Ok, false),
            (80.0, 4.9, Level::Warning, false),
            (90.0, 4.9, Level::Critical, false),
            (100.0, 3.0, Level::Critical, false),
        ] {
            let w = window(used, elapsed, 0.0);
            assert_eq!((w.level, w.runs_out_at.is_some()), (level, early), "{used}% after {elapsed}h");
        }
        let end = window(60.0, 2.0, 0.0).runs_out_at.unwrap();
        assert!((end - 1_800_000_000.0 - 12_000.0).abs() < 1.0);
    }

    #[test]
    fn says_what_is_left_in_dollars_when_known() {
        let mut w = window(28.0, 2.5, 0.0);
        assert_eq!(w.left(), "72% left");
        w.used = 99.7;
        assert_eq!(w.left(), "1% left");
        w.used = 28.0;
        w.estimate = Some(Estimate { total: 568.0, spent: 159.0, points: 28.0, periods: 1 });
        assert_eq!(w.left(), "$410 left");
        w.used = 99.95;
        assert_eq!(w.left(), "<$1 left");
        w.used = 100.0;
        assert_eq!(w.left(), "$0 left");
        w.budget = Some([312.4, 500.0]);
        assert_eq!(w.left(), "$188 left");
        w.budget = Some([499.7, 500.0]);
        assert_eq!(w.left(), "<$1 left");
        assert_eq!([0.4, 7.4, 64.6, 1_234.0].map(round_estimate), [0.0, 7.0, 65.0, 1_200.0]);
    }

    #[test]
    fn a_stale_reading_holds_until_the_reset_only() {
        assert_eq!(window(95.0, 2.0, 2.9 * HOUR).level, Level::Critical);
        let after = window(95.0, 2.0, 3.0 * HOUR);
        assert_eq!((after.used, after.level, after.resets_at), (0.0, Level::Ok, None));
        // A projected time in the past is no longer a projection.
        assert_eq!(window(60.0, 2.0, 1.5 * HOUR).runs_out_at, None);
    }

    #[test]
    fn codex_uses_the_newest_reading_and_the_window_length() {
        let home = tempfile::tempdir().unwrap();
        let paths = AppPaths::for_test_home(home.path());
        let dir = paths.codex_home.join("sessions/2026/12/11");
        std::fs::create_dir_all(&dir).unwrap();
        let line = |ts: &str, id: &str, primary: Value, secondary: Value| json!({
            "type":"event_msg","timestamp":ts,"payload":{"type":"token_count","info":null,"rate_limits":{
                "limit_id":id,"primary":primary,"secondary":secondary,
                "credits":{"has_credits":true,"unlimited":false}}}}).to_string();
        let w = |used: f64, minutes: i64| json!({"used_percent":used,"window_minutes":minutes,"resets_at":1_797_000_000});
        std::fs::write(dir.join("a.jsonl"), [
            line("2026-12-11T10:00:00Z", "codex", w(10.0, 300), w(20.0, 10080)),
            line("2026-12-11T12:00:00Z", "codex", w(55.0, 300), w(21.0, 10080)),
            line("2026-12-11T12:01:00Z", "other_model", w(99.0, 300), Value::Null),
        ].join("\n")).unwrap();
        std::fs::write(dir.join("b.jsonl"), line("2026-12-11T11:00:00Z", "codex", w(90.0, 10080), Value::Null)).unwrap();
        let r = codex(&paths).unwrap().at("codex", 1_796_990_500.0);
        assert_eq!(r.windows.iter().map(|w| (w.label.as_str(), w.used)).collect::<Vec<_>>(),
            [("5-hour", 55.0), ("Weekly", 21.0)]);
        assert!(r.credits);
        std::fs::remove_file(dir.join("a.jsonl")).unwrap();
        assert_eq!(codex(&paths).unwrap().windows[0].label, "Weekly");
    }

    #[test]
    fn claude_reads_plan_usage_for_the_signed_in_account_only() {
        let home = tempfile::tempdir().unwrap();
        let paths = AppPaths::for_test_home(home.path());
        assert_eq!(claude(&paths), Ok(None));
        let mut state = json!({"oauthAccount":{"accountUuid":"a"},"cachedUsageUtilization":{
            "fetchedAtMs":1_797_000_000_000_i64,"accountUuid":"a","utilization":{
                "five_hour":{"utilization":81,"resets_at":"2026-12-11T15:00:00+00:00"},
                "seven_day":{"utilization":8,"utilization_precise":7.7,"resets_at":null},
                "seven_day_opus":null,"extra_usage":{"is_enabled":false}}}});
        let write = |v: &Value| std::fs::write(paths.claude_state_file(), v.to_string()).unwrap();
        write(&state);
        let r = claude(&paths).unwrap().unwrap();
        assert_eq!(r.windows.iter().map(|w| (w.label.as_str(), w.used)).collect::<Vec<_>>(),
            [("5-hour", 81.0), ("Weekly", 7.7)]);
        state["cachedUsageUtilization"]["utilization"]["limits"] = json!([
            {"kind":"session","group":"session","percent":82,"resets_at":null},
            {"kind":"weekly_scoped","group":"weekly","percent":40,"resets_at":null,"scope":{"model":{"display_name":"Opus"}}}]);
        write(&state);
        let r = claude(&paths).unwrap().unwrap();
        assert_eq!(r.windows.iter().map(|w| (w.label.as_str(), w.used)).collect::<Vec<_>>(),
            [("5-hour", 82.0), ("Weekly Opus", 40.0)]);
        state["cachedUsageUtilization"]["utilization"]["extra_usage"] =
            json!({"is_enabled":true,"monthly_limit":1500,"used_credits":300,"decimal_places":2});
        write(&state);
        let extra = claude(&paths).unwrap().unwrap().at("claude", 1_797_000_000.0).windows.pop().unwrap();
        assert_eq!((extra.label.as_str(), extra.used, extra.budget), ("Extra usage", 20.0, Some([3.0, 15.0])));
        state["oauthAccount"]["accountUuid"] = json!("b");
        write(&state);
        assert_eq!(claude(&paths), Ok(None));
        std::fs::write(paths.claude_state_file(), "{\"partial").unwrap();
        assert_eq!(claude(&paths), Err(()));
    }

    #[test]
    fn antigravity_is_asked_on_loopback_with_its_session_token() {
        use std::io::{BufRead, BufReader, Write};
        let home = tempfile::tempdir().unwrap();
        let paths = AppPaths::for_test_home(home.path());
        assert_eq!(antigravity(&paths, 5.0), Err(()));
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let dir = paths.antigravity_root_dir().join("daemon");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("hub_1.json"), json!({"pid":1,"httpPort":server.local_addr().unwrap().port(),
            "httpsPort":0,"csrfToken":"secret"}).to_string()).unwrap();
        let bucket = |window: &str, left: f64| json!({"window":window,"remainingFraction":left,"resetTime":"2026-12-28T19:07:29Z"});
        let body = json!({"response":{"groups":[
            {"displayName":"Gemini Models","buckets":[bucket("weekly", 0.8), bucket("5h", 0.05)]},
            {"displayName":"Claude and GPT models","buckets":[bucket("weekly", 1.0), bucket("5h", 1.0)]}]}}).to_string();
        let answer = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            // Read the whole request. Closing with unread data resets the connection.
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let head: Vec<_> = reader.by_ref().lines().map(Result::unwrap).take_while(|l| !l.is_empty()).collect();
            let length = head.iter().find_map(|l| l.to_lowercase().strip_prefix("content-length: ")?.parse().ok()).unwrap_or(0);
            reader.read_exact(&mut vec![0; length]).unwrap();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            head.join("\n")
        });
        let r = antigravity(&paths, 1_797_000_000.0).unwrap().unwrap().at("antigravity", 1_797_000_000.0);
        assert_eq!(r.windows.iter().map(|w| (w.label.as_str(), w.used.round(), w.level)).collect::<Vec<_>>(),
            [("5-hour", 95.0, Level::Critical), ("Weekly", 20.0, Level::Ok)]);
        let head = answer.join().unwrap();
        assert!(head.contains("RetrieveUserQuotaSummary") && head.contains("x-codeium-csrf-token: secret"));
    }

    #[test]
    fn antigravity_keeps_primary_pool_and_names_families_when_secondary_is_in_use() {
        let read = |a: f64, b: f64| antigravity_reading(&json!({"response":{"groups":[
            {"displayName":"Gemini Models","buckets":[{"window":"weekly","remainingFraction":a}]},
            {"displayName":"Claude and GPT models","buckets":[{"window":"weekly","remainingFraction":b}]}]}}), 0.0)
            .unwrap().windows.into_iter().map(|w| w.label).collect::<Vec<_>>();
        assert_eq!(read(1.0, 1.0), ["Weekly"]);
        assert_eq!(read(0.9, 1.0), ["Weekly"]);
        assert_eq!(read(1.0, 0.7), ["Weekly (Gemini)", "Weekly (Claude and GPT)"]);
        assert_eq!(read(0.9, 0.7), ["Weekly (Gemini)", "Weekly (Claude and GPT)"]);
        assert_eq!(antigravity_reading(&json!({"response":{}}), 0.0), None);
    }

    #[test]
    fn antigravity_alerts_only_for_active_model_family_or_when_all_pools_are_exhausted() {
        let now = 1_797_000_000.0;
        let bucket = |id: &str, window: &str, left: f64| json!({
            "bucketId": id, "window": window, "remainingFraction": left, "resetTime": "2026-12-28T19:07:29Z"
        });
        let plan = antigravity_reading(&json!({"response":{"groups":[
            {"displayName":"Gemini Models","buckets":[bucket("gemini-5h", "5h", 0.87), bucket("gemini-weekly", "weekly", 0.69)]},
            {"displayName":"Claude and GPT models","buckets":[bucket("3p-5h", "5h", 0.0), bucket("3p-weekly", "weekly", 0.5)]}
        ]}}), now).unwrap().at("antigravity", now);
        // Active Gemini model should not warn because 3p (Claude/GPT) is at 100%.
        let gemini = plan.tightest_for_model(Some("gemini-4-neon")).unwrap();
        assert_eq!(gemini.group.as_deref(), Some("gemini"));
        assert_eq!(gemini.level, Level::Ok);
        // Active Opus 5.5 inside Antigravity should hit the 3p 100% critical warning.
        let opus = plan.tightest_for_model(Some("claude-opus-5-5-high")).unwrap();
        assert_eq!(opus.group.as_deref(), Some("3p"));
        assert_eq!(opus.level, Level::Critical);
        assert_eq!(opus.used.round(), 100.0);
        // Plan-wide (menu bar / unknown model) should not alert while Gemini still has headroom.
        let overall = plan.tightest().unwrap();
        assert_eq!(overall.group.as_deref(), Some("gemini"));
        assert_eq!(overall.level, Level::Ok);
        // Once BOTH pools are under pressure, plan-wide does alert.
        let both_low = antigravity_reading(&json!({"response":{"groups":[
            {"displayName":"Gemini Models","buckets":[bucket("gemini-5h", "5h", 0.1)]},
            {"displayName":"Claude and GPT models","buckets":[bucket("3p-5h", "5h", 0.0)]}
        ]}}), now).unwrap().at("antigravity", now);
        assert_eq!(both_low.tightest().unwrap().level, Level::Critical);
    }

    #[test]
    fn a_budget_warns_like_any_other_window() {
        let noon = |d| chrono::TimeZone::with_ymd_and_hms(&chrono::Local, 2026, 12, d, 12, 0, 0).unwrap().timestamp() as f64;
        let w = budget(1_800.0, 2_000.0, noon(29));
        assert_eq!((w.used, w.level, w.budget), (90.0, Level::Critical, Some([1_800.0, 2_000.0])));
        assert!(w.resets_at.unwrap() - noon(31) <= 43_200.0);
        // Spending early in the month is not a forecast.
        let w = budget(1_400.0, 2_000.0, noon(10));
        assert_eq!((w.level, w.runs_out_at), (Level::Ok, None));
        assert_eq!(budget(200.0, 2_000.0, noon(10)).level, Level::Ok);
    }

    #[test]
    fn burn_compares_the_last_quarter_hour_with_active_ones() {
        let now = 1_800_000_000.0;
        let past: Vec<_> = (1..=8).map(|i| (now - i as f64 * 1000.0, 1.0)).collect();
        let with = |cost| [past.clone(), vec![(now - 60.0, cost)]].concat();
        assert!(!burn(&with(4.5), now).hot);
        assert!(burn(&with(5.0), now).hot);
        assert!(!burn(&past, now).hot);
        assert!(!burn(&[(now, 9.0)], now).hot);
        assert!(burn(&[(now + 5.0, 10.0)], now).hot);
        assert!(!burn(&[(now - 90_000.0, 50.0)], now).hot);
    }

    #[test]
    fn copilot_token_based_enterprise_payload() {
        let now = parse_timestamp_str("2026-12-24T12:00:00Z").unwrap();
        let payload = json!({
            "quota_reset_date_utc": "2027-01-01T00:00:00.000Z",
            "quota_snapshots": {
                "premium_interactions": {
                    "token_based_billing": true,
                    "entitlement": 30000,
                    "credits_used": 29929,
                    "percent_remaining": 0.2,
                    "overage_permitted": true,
                    "unlimited": false
                }
            }
        });
        let plan = parse_copilot_user(&payload, now).unwrap().at("copilot", now);
        assert_eq!(plan.provider, "copilot");
        assert!(plan.credits);
        assert_eq!(plan.windows.len(), 1);
        let w = &plan.windows[0];
        assert_eq!(w.label, "Monthly");
        assert_eq!(w.budget, Some([299.29, 300.0]));
        assert!((w.used - 99.8).abs() < 1e-6);
        assert_eq!(w.level, Level::Critical);
        assert_eq!(w.resets_at, parse_timestamp_str("2027-01-01T00:00:00.000Z"));
    }

    #[test]
    fn copilot_request_based_payload() {
        let now = parse_timestamp_str("2026-12-24T12:00:00Z").unwrap();
        let payload = json!({
            "quota_reset_date": "2027-01-01",
            "quota_snapshots": {
                "premium_interactions": {
                    "token_based_billing": false,
                    "percent_remaining": 42.5,
                    "overage_permitted": false,
                    "unlimited": false
                }
            }
        });
        let plan = parse_copilot_user(&payload, now).unwrap().at("copilot", now);
        assert!(!plan.credits);
        let w = &plan.windows[0];
        assert_eq!(w.budget, None);
        assert!((w.used - 57.5).abs() < 1e-6);
        assert_eq!(w.level, Level::Ok);
        assert_eq!(w.resets_at, parse_timestamp_str("2027-01-01T00:00:00Z"));
    }

    #[test]
    fn copilot_discovers_credentials_from_codex_auth_and_apps_json() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::for_test_home(tmp.path());
        assert_eq!(copilot_credentials(&paths), None);

        let config = if cfg!(windows) { paths.home.join("AppData").join("Local") } else { paths.home.join(".config") };
        let cfg_dir = config.join("github-copilot");
        std::fs::create_dir_all(&cfg_dir).unwrap();
        std::fs::write(
            cfg_dir.join("apps.json"),
            r#"{"github.com:Iv1.abc":{"oauth_token":"ghu_from_apps"}}"#,
        )
        .unwrap();
        assert_eq!(
            copilot_credentials(&paths),
            Some(("ghu_from_apps".to_string(), None))
        );

        // codex_home/copilot-auth.json takes precedence and supports enterpriseUrl.
        std::fs::create_dir_all(&paths.codex_home).unwrap();
        std::fs::write(
            paths.codex_home.join("copilot-auth.json"),
            r#"{"token":"ghu_from_codex","enterpriseUrl":"https://ghe.example.com/"}"#,
        )
        .unwrap();
        assert_eq!(
            copilot_credentials(&paths),
            Some(("ghu_from_codex".to_string(), Some("ghe.example.com".to_string())))
        );
    }
}
