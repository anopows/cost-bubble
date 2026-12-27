use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cost_bubble_core::limits::{Burn, Level, PlanLimits};
use cost_bubble_core::presentation::{
    self, formatted_cost, inline_tokens,
    row_opacity, token_fill, token_tone, usage_tip, DisplayRow,
};
use cost_bubble_core::timeline::Timeline;
use cost_bubble_core::{
    AppPaths, DailySummary, DailyTotal, RecentChat, SessionEngine, SessionHelper, SessionIdentity,
    SpendDetail, TokenDetail, Usage,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::platform::{
    DesktopPlatform, HotkeyAction, PickerStepOutcome, Provider, Rect, Surface,
};
use crate::prefs::{DragOffset, Prefs, SessionOrder, Theme};
use crate::tray;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RowPart {
    Title,
    Tokens,
    Cache,
    Today,
    Price,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowTarget {
    pub part: RowPart,
    pub revision: u64,
    pub chat_id: String,
    pub chat_title: String,
    pub chat_route: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct HudAppearance {
    pub theme: Theme,
    pub opaque: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PillState {
    pub appearance: HudAppearance,
    pub visible: bool,
    pub expanded: bool,
    pub zoom: f64,
    pub width: f64,
    #[serde(rename = "compactWidth")]
    pub compact_width: f64,
    pub composer: bool,
    pub inline: bool,
    pub minimized: bool,
    #[serde(rename = "stripOffset")]
    pub strip_offset: f64,
    #[serde(rename = "opensUp")]
    pub opens_up: bool,
    pub order: String,
    pub pinned: bool,
    #[serde(rename = "fitTitles")]
    pub fit_titles: bool,
    #[serde(rename = "showAll")]
    pub show_all: bool,
    #[serde(rename = "headerTotal")]
    pub header_total: String,
    pub provider: Provider,
    pub partial: bool,
    #[serde(rename = "headerSuffix")]
    pub header_suffix: String,
    pub notice: Option<String>,
    pub update: Option<String>,
    pub rows: Vec<DisplayRow>,
    #[serde(rename = "activeDetailRowId")]
    pub active_detail_row_id: Option<String>,
    #[serde(rename = "activeDetailPart")]
    pub active_detail_part: Option<RowPart>,
    #[serde(rename = "hoveredRowId")]
    pub hovered_row_id: Option<String>,
    pub breakdown: Option<ChatDetail>,
    /// Plans and budgets behind the chat, largest spend first.
    pub limits: Vec<PlanLimits>,
    #[serde(rename = "activePlan")]
    pub active_plan: Option<String>,
    #[serde(rename = "antigravityLimits")]
    pub antigravity_limits: bool,
    pub burn: Option<Burn>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChatDetail {
    pub lifetime: String,
    pub model: Option<String>,
    pub clickable_agents: bool,
    pub timeline: Option<Timeline>,
}

// The report owns membership. Recent chats supply titles and navigation routes,
// but can omit archived sessions or lag behind a newly billed call.
fn session_candidates(
    recent: &[RecentChat],
    scope: Option<&str>,
    ids: &HashSet<String>,
    daily: &HashMap<String, Usage>,
    show_recent: bool,
) -> Vec<RecentChat> {
    let mut seen = HashSet::new();
    let mut chats = Vec::new();
    for chat in recent {
        if Some(chat.id.as_str()) != scope
            && (ids.contains(&chat.id) || (show_recent && !daily.contains_key(&chat.id)))
            && seen.insert(chat.id.as_str())
        {
            chats.push(chat.clone());
        }
    }
    for id in ids {
        if Some(id.as_str()) != scope && !seen.contains(id.as_str()) {
            chats.push(RecentChat {
                id: id.clone(),
                title: format!("Session {}", id.chars().take(8).collect::<String>()),
                updated: daily.get(id).and_then(|u| u.ended),
                route: None,
            });
        }
    }
    chats.sort_by(|a, b| b.updated.partial_cmp(&a.updated).unwrap_or(std::cmp::Ordering::Equal)
        .then_with(|| a.id.cmp(&b.id)));
    chats
}

// Read every descendant from the direct report, never from another folded row.
pub(crate) fn inclusive_report(
    raw: &HashMap<String, Usage>,
    sessions: &HashMap<String, SpendDetail>,
) -> HashMap<String, Usage> {
    let mut result = raw.clone();
    for (parent, detail) in sessions {
        let helpers = detail.helpers.as_deref().unwrap_or_default();
        if helpers.iter().any(|h| raw.contains_key(&h.id)) {
            let own = raw.get(parent).cloned().unwrap_or_default();
            result.insert(parent.clone(), own.including_helpers(helpers, raw));
        }
    }
    result
}

/// A link that opens this chat in its app. Antigravity has none.
pub(crate) fn chat_url(provider: Provider, id: &str, route: Option<&str>) -> Option<String> {
    let uuid = |s: &str| uuid::Uuid::parse_str(s).ok().map(|_| s.to_string());
    match provider {
        Provider::Codex => Some(format!("codex://threads/{}", uuid(id)?)),
        Provider::Claude => Some(format!("claude://claude.ai/epitaxy/local_{}", uuid(route?)?)),
        Provider::T3Code => crate::platform::routes::t3_link(&AppPaths::system(), id),
        Provider::Antigravity => None,
    }
}

fn now_unix() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Subscription and spend signals shared by the chip, panel and menu bar.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Signals {
    pub limits: Vec<PlanLimits>,
    pub burn: HashMap<&'static str, Burn>,
    pub total_burn: Burn,
    pub model_prefixes: Vec<String>,
    pub model_prefix_parents: std::collections::BTreeMap<String, String>,
    pub provider_last_seen: HashMap<String, f64>,
}

impl Signals {
    fn read(engine: &mut SessionEngine, daily: &cost_bubble_core::t3_usage::DailyActivity, now: f64) -> Self {
        Self {
            limits: engine.limits(now),
            burn: daily.burn.clone(),
            total_burn: daily.total_burn.clone(),
            model_prefixes: engine.model_prefixes.clone(),
            model_prefix_parents: engine.model_prefix_parents.clone(),
            provider_last_seen: engine.provider_last_seen.clone(),
        }
    }

    /// Menu bar text for the most urgent signal. An app that has been idle for
    /// a whole session window stays in the menu but no longer needs attention.
    pub fn alert(&self, now: f64) -> Option<String> {
        let tightest = self.limits.iter()
            .filter(|p| now - p.observed_at < 5.0 * 3600.0 && is_provider_recently_active(&self.provider_last_seen, &p.provider, now))
            .filter_map(|p| p.tightest().map(|w| (p, w)))
            .filter(|(_, w)| w.level > Level::Ok)
            .max_by(|(_, a), (_, b)| a.level.cmp(&b.level).then(a.used.total_cmp(&b.used)));
        if let Some((plan, w)) = tightest {
            if self.limits.len() > 1 {
                return Some(format!("{} {}", short_plan_name(plan, w), w.left()));
            }
            return Some(w.left());
        }
        self.total_burn.hot.then(|| format!("${:.0}/h", self.total_burn.recent * 4.0))
    }
}

const COPILOT: &str = "copilot";
const COPILOT_PREFIX: &str = "copilot/";

pub(crate) fn is_provider_recently_active(provider_last_seen: &HashMap<String, f64>, provider: &str, now: f64) -> bool {
    if provider_last_seen.is_empty() {
        return true;
    }
    let seen = |id: &str| provider_last_seen.get(id).is_some_and(|ts| now - ts <= 1800.0);
    // Copilot has no app of its own here. Its calls carry a model prefix.
    seen(provider) || (provider == COPILOT && seen(COPILOT_PREFIX))
}

pub(crate) fn short_plan_name(plan: &PlanLimits, window: &cost_bubble_core::limits::LimitWindow) -> String {
    let raw = plan
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| Provider::ALL.into_iter()
            .find(|app| window.label == "Monthly budget" && app.as_str() == plan.provider)
            .map(|app| app.display_name()))
        .unwrap_or_else(|| match plan.provider.as_str() {
            "copilot" => "Copilot",
            "codex" => "ChatGPT",
            "claude" => "Claude",
            "antigravity" => "Gemini",
            "t3code" => "T3 Code",
            other => other,
        });
    const MAX_CHARS: usize = 16;
    if raw.chars().count() <= MAX_CHARS {
        raw.to_string()
    } else {
        let mut s: String = raw.chars().take(MAX_CHARS - 1).collect();
        s.push('…');
        s
    }
}

/// The limits and budgets that apply to one chat.
fn chat_limits(all: &[PlanLimits], used: &[&str], gateways: &[String], app: &str) -> Vec<PlanLimits> {
    let find = |id: &str| all.iter().find(|l| l.provider == id);
    let mut limits: Vec<PlanLimits> = used.iter().filter_map(|p| find(p)).cloned().collect();
    // A budget belongs to the app the chat runs in, whatever provider it uses.
    if !used.contains(&app) {
        limits.extend(find(app).filter(|l| l.windows.iter().all(|w| w.budget.is_some())).cloned());
    }
    // A shared gateway has its own budget across every app that uses it.
    limits.extend(gateways.iter().filter_map(|id| {
        find(id).or_else(|| find(COPILOT).filter(|_| id == COPILOT_PREFIX))
    }).cloned());
    limits
}

fn twin_width(warning: bool, total: Option<&DailyTotal>) -> f64 {
    let base = if warning { 252.0 } else { 180.0 };
    let Some(total) = total else { return base };
    let chars = total.display().len() + if total.partial { 2 } else { 0 };
    base + 8.0 * chars.saturating_sub(6) as f64
}

fn uses_composer(s: &Surface) -> bool {
    #[cfg(target_os = "macos")]
    { s.composer.is_some() }
    #[cfg(not(target_os = "macos"))]
    { let _ = s; false }
}

// The editor can be substantially narrower than the window with side panes open.
// Shrink only the strip. Its detail panel needs room for labels and amounts.
fn composer_strip(s: &Surface, panel: f64, zoom: f64) -> (f64, bool) {
    #[cfg(target_os = "macos")]
    if let Some(card) = s.composer {
        let left = card.x.max(s.frame.x).max(s.screen_visible.x) + 8.0;
        let right = card.max_x().min(s.frame.max_x()).min(s.screen_visible.max_x()) - 8.0;
        let available = (right.floor() - left.ceil()).max(1.0);
        let minimized = available.min(panel) < (420.0 * zoom).round();
        let target = if minimized { (260.0 * zoom).round() } else { panel };
        return (target.min(available).min(panel), minimized);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (s, zoom);
    (panel, false)
}

fn draft_width(total: Option<&DailyTotal>, zoom: f64) -> f64 {
    let extra = total.map_or(0, |t| {
        t.display().len().saturating_sub(6) + if t.partial { 2 } else { 0 }
    });
    ((112.0 + 8.0 * extra as f64) * zoom).round()
}

// Align the new-chat total with the Codex or Antigravity picker.
// Clear the entire row when the available space is too narrow.
#[cfg(target_os = "macos")]
fn draft_origin(s: &Surface, compact: f64, height: f64, zoom: f64) -> Option<(f64, f64)> {
    let card = s.composer?;
    let right = card.max_x().min(s.screen_visible.max_x()) - 25.0;
    let x = (right - compact).max(s.frame.x.max(s.screen_visible.x) + 6.0);
    let fits = x >= card.x + 340.0 && height <= 32.0;
    let y = if fits {
        let center = if s.provider == Provider::Antigravity { 21.0 } else { 20.0 };
        card.y - center - height / 2.0
    } else {
        card.y - 48.0 * zoom.max(1.0) - height
    };
    Some((x.round(), y.round()))
}

fn target_x(s: &Surface, width: f64) -> f64 {
    (s.sidebar_edge + 6.0)
        .min(s.frame.max_x() - width - 6.0)
        .max(s.frame.x + 6.0)
        .round()
}

fn position_anchor_x(s: &Surface, width: f64) -> f64 {
    #[cfg(target_os = "macos")]
    if s.provider == Provider::Codex || uses_composer(s) {
        return s.frame.x;
    }
    target_x(s, width)
}

fn target_y(s: &Surface, header_h: f64) -> f64 {
    (s.frame.y + 10.0)
        .max(s.screen_visible.y + header_h)
        .round()
}

// Use the compact width to choose a slot. Expanding on hover must not
// move the bubble down or pull it away from the pointer.
#[cfg(target_os = "macos")]
fn automatic_origin(
    s: &Surface,
    offset: Option<&DragOffset>,
    compact: f64,
    height: f64,
    panel: f64,
) -> Option<(f64, f64)> {
    // An attached question or queue takes priority over a remembered position.
    // The stored position is untouched and resumes when the controls disappear.
    if !s.codex_controls && offset.is_some_and(|d| d.x.abs() > 2.0 || d.y.abs() > 2.0) {
        return None;
    }
    let left = s.frame.x.max(s.screen_visible.x) + 6.0;
    let right = s.frame.max_x().min(s.screen_visible.max_x()) - 6.0;
    let top = s.frame.y.max(s.screen_visible.y);
    if let Some(card) = s.composer {
        let x = (card.max_x().min(right + 6.0) - 8.0 - compact).max(left);
        let y = card.y - height - 10.0;
        if s.codex_controls && y < top + 52.0 {
            // When the input occupies virtually the whole window, only use
            // a measured title-bar gap. Never guess a slot over a question.
            let gap = s.codex_header_gap?;
            let x = gap.x.max(left);
            let y = (gap.mid_y() - height / 2.0).round();
            return (x + compact <= gap.max_x().min(right) && height <= gap.height
                && y >= top && y + height <= card.y).then_some((x.round(), y));
        }
        if y >= top {
            return Some((x.round(), y.round()));
        }
    }
    if s.provider != Provider::Codex {
        return None;
    }
    let gap = s.codex_header_gap.unwrap_or_else(|| {
        // Some versions expose only the web area. Leave space on both
        // sides for the chat title, window navigation and toolbar.
        let x = s.sidebar_edge.max(s.frame.x + 150.0) + 240.0;
        Rect {
            x,
            y: s.frame.y,
            width: s.frame.max_x() - 210.0 - x,
            height: 48.0,
        }
    });
    let x = gap.x.max(left);
    if x + compact <= gap.max_x().min(right) && height <= gap.height && gap.y >= top {
        return Some((x.round(), (gap.mid_y() - height / 2.0).round()));
    }
    // A narrow window, long title or large zoom can leave no safe slot.
    // Clear the entire title row and align to the chat's leading edge.
    let x = (s.sidebar_edge + 14.0).min(right - panel).max(left);
    Some((x.round(), (top + 52.0).round()))
}

/// Which background read a failure belongs to.
pub enum Read {
    Identity(u64),
    List(u64),
    Reports(Provider),
    DailySummary,
    TokenDetails(Provider, Vec<String>),
    Timeline,
    PickerTitle,
}

/// Use the reader without letting a crash inside it stop every later read.
/// Its state is only caches, so it stays usable after an interrupted call.
pub(crate) fn read_engine<T>(engine: &Mutex<SessionEngine>, read: impl FnOnce(&mut SessionEngine) -> T) -> Option<T> {
    let mut guard = engine.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(&mut guard))).ok()
}

pub enum WorkerResult {
    Identity {
        generation: u64,
        provider: Provider,
        app_id: String,
        identity: Option<SessionIdentity>,
        plan: Option<&'static str>,
    },
    List {
        generation: u64,
        chats: Vec<RecentChat>,
    },
    Reports {
        provider: Provider,
        lifetime: HashMap<String, Usage>,
        daily: cost_bubble_core::t3_usage::DailyActivity,
        overview: HashMap<String, SpendDetail>,
        signals: Signals,
    },
    DailySummary(DailySummary, Signals),
    TokenDetails {
        provider: Provider,
        requested: Vec<String>,
        values: HashMap<String, TokenDetail>,
    },
    Timeline {
        provider: Provider,
        chat_id: String,
        value: Timeline,
    },
    /// A reader crashed. Clear its pending flag so the next refresh tries again.
    Failed(Read),
    PickerTitle {
        ticket: u64,
        revision: u64,
        source_route: String,
        chat_title: String,
        picker_title: Option<String>,
    },
}

// A temporary drag belongs to this layout only. Store the position relative
// to the window so moving a window between screens does not change the offset.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq)]
struct WindowLayout {
    width: f64,
    height: f64,
    sidebar: f64,
    composer: Option<Rect>,
}

#[cfg(target_os = "macos")]
impl From<&Surface> for WindowLayout {
    fn from(s: &Surface) -> Self {
        Self {
            width: s.frame.width,
            height: s.frame.height,
            sidebar: s.sidebar_edge - s.frame.x,
            composer: s.composer.map(|r| Rect {
                x: r.x - s.frame.x,
                y: r.y - s.frame.y,
                ..r
            }),
        }
    }
}

#[cfg(target_os = "macos")]
#[derive(Default)]
struct Placement {
    temporary: HashMap<Provider, (WindowLayout, DragOffset)>,
}

#[cfg(target_os = "macos")]
impl Placement {
    fn update(&mut self, s: &Surface) {
        if self.temporary.get(&s.provider).is_some_and(|(layout, _)| *layout != s.into()) {
            self.temporary.remove(&s.provider);
        }
    }

    fn offset(&self, prefs: &Prefs, s: &Surface) -> Option<DragOffset> {
        if prefs.remembers_position(s.provider) {
            prefs.drag_offsets.get(&s.app_id).copied()
        } else {
            self.temporary.get(&s.provider).map(|(_, offset)| *offset)
        }
    }

    fn store(&mut self, prefs: &mut Prefs, s: &Surface, offset: DragOffset) {
        if prefs.remembers_position(s.provider) {
            prefs.drag_offsets.insert(s.app_id.clone(), offset);
        } else {
            self.temporary.insert(s.provider, (s.into(), offset));
        }
    }

    fn set(&mut self, prefs: &mut Prefs, s: &Surface, remember: bool) {
        prefs.set_remember_position(s.provider, remember);
        prefs.drag_offsets.remove(&s.app_id);
        if let Some((_, offset)) = self.temporary.remove(&s.provider) {
            if remember {
                prefs.drag_offsets.insert(s.app_id.clone(), offset);
            }
        }
    }
}

struct PendingPickerNav {
    ticket: u64,
    revision: u64,
    source_route: String,
    chat_title: String,
    title_verified: bool,
    attempts_left: u8,
    next_attempt: Instant,
}

// A thread may be selected several seconds before its first usage is written.
// Keep empty detail reads short-lived, but only expedite one provider-wide scan.
struct FirstUsage {
    since: Instant,
    requested: bool,
}

impl FirstUsage {
    fn new() -> Self {
        Self { since: Instant::now(), requested: false }
    }

    fn waiting(&self, current: bool, recorded: bool) -> bool {
        current && !recorded && self.since.elapsed() < Duration::from_secs(45)
    }

    fn expedite(&mut self, tokens: Option<i64>) -> bool {
        if self.requested || tokens.unwrap_or_default() <= 0 {
            return false;
        }
        self.requested = true;
        true
    }
}

fn detail_ttl(provider: Provider, current: bool, waiting: bool, tokens: Option<i64>) -> Duration {
    if !current {
        Duration::from_secs(60)
    } else if waiting && tokens.unwrap_or_default() <= 0 {
        // Antigravity reads the shared usage cache as well as its conversation DB.
        Duration::from_millis(if provider == Provider::Antigravity { 1000 } else { 250 })
    } else {
        Duration::from_secs(12)
    }
}

pub struct HudController {
    pub platform: Box<dyn DesktopPlatform>,
    pub prefs: Prefs,
    pub paths: AppPaths,
    pub engine: Arc<Mutex<SessionEngine>>,
    engine_sync_lock: Arc<Mutex<()>>,
    prefs_sync_version: Arc<AtomicU64>,

    // Live surface & navigation state
    active: Option<String>,
    active_provider: Option<Provider>,
    active_app_id: Option<String>,
    last_surface: Option<Surface>,
    #[cfg(target_os = "macos")]
    placement: Placement,
    #[cfg(target_os = "macos")]
    last_poll: Instant,
    #[cfg(target_os = "macos")]
    last_valid_surface: Instant,
    #[cfg(target_os = "macos")]
    last_surface_frontmost: bool,
    scope: Option<String>,
    /// Provider whose subscription pays for the selected chat.
    plan: Option<&'static str>,
    first_usage: FirstUsage,
    idle_surface: bool,
    current_title: String,
    revision: u64,
    navigation_ticket: u64,

    // Visibility & geometry (top-left screen coords)
    pub(crate) panel_visible: bool,
    panel_expanded: bool,
    #[cfg(target_os = "macos")]
    panel_transparent: bool,
    pill_frame: Rect,
    panel_frame: Rect,
    detail_measured_height: Option<f64>,

    // Interaction state
    pinned: bool,
    suppress_hover: bool,
    hover_active: bool,
    collapse_deadline: Option<Instant>,
    locked_detail: Option<RowTarget>,
    last_pill_cursor: Option<(i32, i32)>,
    notice: Option<(String, Instant)>,

    // Drag & left-edge resize state
    dragging: bool,
    drag_start_cursor: (f64, f64),
    drag_start_origin: (f64, f64),
    resizing_left: bool,
    resize_start_width: f64,
    resize_start_right_edge: f64,
    resize_start_cursor_x: f64,

    // Cached session data
    recent_chats: Vec<RecentChat>,
    row_chats: Vec<RecentChat>,
    reports: HashMap<Provider, HashMap<String, Usage>>,
    daily_reports: HashMap<Provider, HashMap<String, Usage>>,
    raw_daily_total: HashMap<Provider, DailyTotal>,
    daily_ids: HashMap<Provider, HashSet<String>>,
    activity: HashMap<Provider, HashMap<String, SpendDetail>>,
    timelines: HashMap<String, (Instant, Timeline, Option<(u64, u64)>)>,
    token_details: HashMap<String, (Instant, Option<TokenDetail>)>,
    daily_summary: Option<DailySummary>,
    signals: Signals,

    // Refresh scheduling & deduplication
    pending_identity: Option<u64>,
    next_identity: Instant,
    pending_list: Option<u64>,
    next_list: Instant,
    report_pending: HashSet<Provider>,
    report_time: HashMap<Provider, Instant>,
    daily_summary_pending: bool,
    last_daily_summary: Instant,
    detail_pending: HashSet<String>,
    timeline_pending: bool,
    timeline_retry: Instant,

    // Outbound worker queue & last emitted UI payloads
    inbox: Arc<Mutex<Vec<WorkerResult>>>,
    pending_picker: Option<PendingPickerNav>,
    last_pill_state: Option<PillState>,
    outside_monitor_active: bool,
    hotkeys_active: bool,
    tracking_options: bool,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn valid_provider_id(provider: &str) -> bool {
    let trimmed = provider.trim();
    !trimmed.is_empty()
        && trimmed == provider
        && trimmed.len() <= 64
        && !trimmed.chars().any(char::is_control)
}

impl HudController {
    pub fn new(platform: Box<dyn DesktopPlatform>) -> Self {
        let prefs = Prefs::load_for_startup(&Prefs::path(), platform.is_accessibility_trusted());

        let paths = AppPaths::system();
        let mut engine = SessionEngine::new(paths.clone(), true);
        engine.budgets = prefs.budgets.clone();
        engine.provider_overrides = prefs.provider_overrides.clone();
        engine.antigravity_allowed = prefs.antigravity_limits;
        engine.copilot_allowed = prefs.copilot_limits;
        let engine = Arc::new(Mutex::new(engine));
        let past = Instant::now() - Duration::from_secs(3600);
        let zero = Rect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        };

        Self {
            platform,
            prefs,
            paths,
            engine,
            engine_sync_lock: Arc::new(Mutex::new(())),
            prefs_sync_version: Arc::new(AtomicU64::new(0)),
            active: None,
            active_provider: None,
            active_app_id: None,
            last_surface: None,
            #[cfg(target_os = "macos")]
            placement: Placement::default(),
            #[cfg(target_os = "macos")]
            last_poll: past,
            #[cfg(target_os = "macos")]
            last_valid_surface: past,
            #[cfg(target_os = "macos")]
            last_surface_frontmost: true,
            scope: None,
            plan: None,
            first_usage: FirstUsage::new(),
            idle_surface: false,
            current_title: String::new(),
            revision: 0,
            navigation_ticket: 0,
            panel_visible: false,
            panel_expanded: false,
            #[cfg(target_os = "macos")]
            panel_transparent: false,
            pill_frame: zero,
            panel_frame: zero,
            detail_measured_height: None,
            pinned: false,
            suppress_hover: false,
            hover_active: false,
            collapse_deadline: None,
            locked_detail: None,
            last_pill_cursor: None,
            notice: None,
            dragging: false,
            drag_start_cursor: (0.0, 0.0),
            drag_start_origin: (0.0, 0.0),
            resizing_left: false,
            resize_start_width: 336.0,
            resize_start_right_edge: 0.0,
            resize_start_cursor_x: 0.0,
            recent_chats: Vec::new(),
            row_chats: Vec::new(),
            reports: HashMap::new(),
            daily_reports: HashMap::new(),
            raw_daily_total: HashMap::new(),
            daily_ids: HashMap::new(),
            activity: HashMap::new(),
            timelines: HashMap::new(),
            token_details: HashMap::new(),
            daily_summary: None,
            signals: Signals::default(),
            pending_identity: None,
            next_identity: past,
            pending_list: None,
            next_list: past,
            report_pending: HashSet::new(),
            report_time: HashMap::new(),
            daily_summary_pending: false,
            last_daily_summary: past,
            detail_pending: HashSet::new(),
            timeline_pending: false,
            timeline_retry: past,
            inbox: Arc::new(Mutex::new(Vec::new())),
            pending_picker: None,
            last_pill_state: None,
            outside_monitor_active: false,
            hotkeys_active: false,
            tracking_options: false,
        }
    }

    pub fn configure_windows(&self, app: &AppHandle) {
        if let Some(w) = app.get_webview_window("pill") {
            self.platform.configure_hud_window(&w);
        }
    }

    pub fn reemit_state(&self, app: &AppHandle, label: &str) {
        if label == "pill" {
            if let Some(ref st) = self.last_pill_state {
                let _ = app.emit_to("pill", "pill-state", st);
            }
        }
    }

    fn drain_inbox(&mut self, app: &AppHandle) {
        let items: Vec<WorkerResult> = {
            let Ok(mut guard) = self.inbox.lock() else {
                return;
            };
            std::mem::take(&mut *guard)
        };

        for item in items {
            match item {
                WorkerResult::Identity {
                    generation,
                    provider,
                    app_id,
                    identity,
                    plan,
                } => {
                    if self.revision != generation {
                        continue;
                    }
                    self.pending_identity = None;
                    self.plan = plan;
                    if self.prefs.hud_hidden || self.active_app_id.as_deref() != Some(app_id.as_str())
                    {
                        self.next_identity = Instant::now() + Duration::from_millis(350);
                        self.scope = None;
                        self.idle_surface = false;
                        self.hide_panel(app);
                        continue;
                    }
                    match identity {
                        Some(ident) => {
                            if self.scope.as_deref() != Some(ident.id.as_str()) || self.idle_surface
                            {
                                self.navigation_ticket += 1;
                                self.first_usage = FirstUsage::new();
                                self.locked_detail = None;
                                self.next_list = Instant::now() - Duration::from_secs(60);
                            }
                            self.idle_surface = false;
                            self.scope = Some(ident.id);
                            self.current_title = ident.title;
                            self.refresh_list(provider);
                            self.update_report(provider);
                        }
                        None => {
                            let delay = if provider == Provider::Claude { 3000 } else { 700 };
                            self.next_identity = Instant::now() + Duration::from_millis(delay);
                            self.scope = None;
                            // Only explicit T3 drafts can show the daily total.
                            if provider == Provider::T3Code {
                                self.idle_surface = false;
                                self.hide_panel(app);
                                continue;
                            }
                            self.idle_surface = true;
                            self.current_title.clear();
                            self.refresh_list(provider);
                            self.update_report(provider);
                        }
                    }
                }
                WorkerResult::List { generation, chats } => {
                    if self.revision != generation {
                        continue;
                    }
                    self.pending_list = None;
                    self.next_list = Instant::now() + Duration::from_secs(10);
                    self.recent_chats = chats;
                }
                WorkerResult::Reports {
                    provider,
                    lifetime,
                    daily,
                    overview,
                    signals,
                } => {
                    self.apply_reports(app, provider, lifetime, daily, overview, signals);
                    self.report_pending.remove(&provider);
                    self.report_time.insert(provider, Instant::now());
                }
                WorkerResult::DailySummary(summary, signals) => {
                    self.daily_summary_pending = false;
                    self.last_daily_summary = Instant::now();
                    self.apply_summary(app, summary, signals);
                }
                WorkerResult::TokenDetails {
                    provider,
                    requested,
                    values,
                } => {
                    let now = Instant::now();
                    for id in requested {
                        let key = format!("{}/{}", provider.as_str(), id);
                        self.detail_pending.remove(&key);
                        let next_val = values
                            .get(&id)
                            .cloned()
                            .or_else(|| self.token_details.get(&key).and_then(|(_, v)| v.clone()));
                        self.token_details.insert(key, (now, next_val));
                    }
                }
                WorkerResult::Timeline {
                    provider,
                    chat_id,
                    value,
                } => {
                    let key = format!("{}/{}", provider.as_str(), chat_id);
                    let sig = self.daily_reports.get(&provider)
                        .and_then(|m| m.get(&chat_id))
                        .map(|u| (u.calls.unwrap_or(0) as u64, u.ended.unwrap_or(0.0).to_bits()));
                    self.timelines.insert(key, (Instant::now(), value, sig));
                    self.timeline_pending = false;
                }
                WorkerResult::Failed(read) => {
                    let now = Instant::now();
                    match read {
                        Read::Identity(gen) if self.pending_identity == Some(gen) => self.pending_identity = None,
                        Read::List(gen) if self.pending_list == Some(gen) => {
                            self.pending_list = None;
                            self.next_list = now + Duration::from_secs(10);
                        }
                        Read::Reports(provider) => {
                            self.report_pending.remove(&provider);
                            self.report_time.insert(provider, now);
                        }
                        Read::DailySummary => {
                            self.daily_summary_pending = false;
                            self.last_daily_summary = now;
                        }
                        Read::TokenDetails(provider, ids) => {
                            for id in ids {
                                let key = format!("{}/{}", provider.as_str(), id);
                                self.detail_pending.remove(&key);
                                let last = self.token_details.get(&key).and_then(|(_, v)| v.clone());
                                self.token_details.insert(key, (now, last));
                            }
                        }
                        Read::Timeline => {
                            self.timeline_pending = false;
                            self.timeline_retry = now + Duration::from_secs(20);
                        }
                        Read::Identity(_) | Read::List(_) | Read::PickerTitle => {}
                    }
                }
                WorkerResult::PickerTitle {
                    ticket,
                    revision,
                    source_route,
                    chat_title,
                    picker_title,
                } => {
                    if self.navigation_ticket != ticket || self.revision != revision {
                        continue;
                    }
                    let current_route = self.last_surface.as_ref().and_then(|s| s.route.as_deref());
                    if self.active_provider != Some(Provider::Antigravity)
                        || current_route != Some(source_route.as_str())
                    {
                        continue;
                    }
                    let verified = picker_title.as_deref() == Some(chat_title.as_str());
                    if self.platform.trigger_antigravity_picker() {
                        self.pending_picker = Some(PendingPickerNav {
                            ticket,
                            revision,
                            source_route,
                            chat_title,
                            title_verified: verified,
                            attempts_left: 6,
                            next_attempt: Instant::now(),
                        });
                    }
                }
            }
        }
    }

    fn apply_reports(
        &mut self,
        app: &AppHandle,
        provider: Provider,
        lifetime: HashMap<String, Usage>,
        daily: cost_bubble_core::t3_usage::DailyActivity,
        overview: HashMap<String, SpendDetail>,
        signals: Signals,
    ) {
        let recent = &daily.sessions[provider.as_str()];
        let fold = |raw: &HashMap<String, Usage>| {
            if provider == Provider::Claude { raw.clone() } else { inclusive_report(raw, &overview) }
        };
        self.reports.insert(provider, fold(&lifetime));
        let folded_recent = fold(recent);
        self.activity.insert(provider, overview);
        let child_ids: HashSet<String> = if provider != Provider::Claude {
            self.activity
                .get(&provider)
                .map(|m| {
                    m.values()
                        .flat_map(|s| s.helpers.as_deref().unwrap_or(&[]).iter().map(|h| h.id.clone()))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            HashSet::new()
        };
        // Descendant costs are already folded into their top-level session.
        let ids: HashSet<_> = folded_recent.keys()
            .filter(|id| !child_ids.contains(*id))
            .cloned()
            .collect();
        if self.daily_ids.get(&provider) != Some(&ids) {
            self.next_list = Instant::now();
        }
        for app in Provider::ALL {
            if let Some(total) = app.daily(&daily.summary) {
                self.raw_daily_total.insert(app, total.clone());
            }
        }
        self.daily_ids.insert(provider, ids);
        self.daily_reports.insert(provider, folded_recent);

        // Attribution can move between apps after an import. Replace all
        // subtotals together so a newly claimed call cannot count twice.
        self.apply_summary(app, daily.summary, signals);
    }

    fn apply_summary(&mut self, app: &AppHandle, summary: DailySummary, signals: Signals) {
        if self.daily_summary.as_ref() != Some(&summary) || self.signals != signals {
            self.daily_summary = Some(summary);
            self.signals = signals;
            self.update_tray_ui(app);
        }
    }

    pub(crate) fn update_tray_ui(&self, app: &AppHandle) {
        tray::update_tray(
            app,
            self.daily_summary.as_ref(),
            &self.signals,
            self.prefs.hud_hidden,
            self.prefs.zoom(),
        );
    }

    fn show_panel(&mut self, app: &AppHandle) {
        if !self.panel_visible {
            if let Some(w) = app.get_webview_window("pill") {
                self.platform.show_hud_window(&w);
                self.panel_visible = true;
            }
        }
    }

    fn hide_panel(&mut self, app: &AppHandle) {
        if self.panel_visible {
            if let Some(w) = app.get_webview_window("pill") {
                self.platform.hide_hud_window(&w);
            }
            self.panel_visible = false;
        }
        self.panel_expanded = false;
        self.last_pill_state = None;
        if self.last_pill_cursor.take().is_some() {
            let _ = app.emit_to("pill", "pill-cursor", Option::<serde_json::Value>::None);
        }
    }

    fn set_active(&mut self, app: &AppHandle, next: Option<String>, provider: Option<Provider>, app_id: Option<String>) {
        if self.active == next && self.active_provider == provider && self.active_app_id == app_id {
            return;
        }
        self.active = next;
        self.detail_measured_height = None;
        self.active_provider = provider;
        self.active_app_id = app_id;
        self.revision += 1;
        self.scope = None;
        self.plan = None;
        self.idle_surface = false;
        self.pending_identity = None;
        self.pending_list = None;
        let past = Instant::now() - Duration::from_secs(60);
        self.next_identity = past;
        self.next_list = past;
        self.recent_chats.clear();
        self.row_chats.clear();
        self.locked_detail = None;
        self.hover_active = false;
        self.collapse_deadline = None;
        self.notice = None;
        self.pending_picker = None;
        self.suppress_hover = false;
        self.sync_hotkeys(app, false);
        self.sync_outside_monitor(app, false);
        self.hide_panel(app);
    }

    fn sync_outside_monitor(&mut self, app: &AppHandle, active: bool) {
        if active == self.outside_monitor_active {
            return;
        }
        self.outside_monitor_active = active;
        let handle = app.clone();
        self.platform.sync_outside_click_monitor(
            active,
            Box::new(move |x, y| {
                crate::dispatch_action(&handle, crate::HudAction::GlobalClick(x, y));
            }),
        );
    }

    fn sync_hotkeys(&mut self, app: &AppHandle, active: bool) {
        // Let the native menu own Escape and keyboard navigation.
        let active = active && !self.tracking_options;
        if active == self.hotkeys_active {
            return;
        }
        self.hotkeys_active = active;
        let handle = app.clone();
        self.platform.sync_zoom_hotkeys(
            active,
            Box::new(move |action| {
                let act = match action {
                    HotkeyAction::ZoomIn => crate::HudAction::ZoomStep(1),
                    HotkeyAction::ZoomOut => crate::HudAction::ZoomStep(-1),
                    HotkeyAction::ZoomReset => crate::HudAction::ZoomReset,
                    HotkeyAction::Escape => crate::HudAction::Escape,
                };
                crate::dispatch_action(&handle, act);
            }),
        );
    }

    fn pointer_inside_hud(&self) -> bool {
        let Some((mx, my)) = self.platform.cursor_position() else {
            return false;
        };
        if self.panel_visible && self.panel_frame.contains(mx, my) {
            return true;
        }
        false
    }

    fn spawn_read(&self, on_failure: Read, read: impl FnOnce(&mut SessionEngine) -> WorkerResult + Send + 'static) {
        let engine = Arc::clone(&self.engine);
        let inbox = Arc::clone(&self.inbox);
        thread::spawn(move || {
            let result = read_engine(&engine, read).unwrap_or(WorkerResult::Failed(on_failure));
            inbox.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(result);
        });
    }

    fn refresh_daily_summary(&mut self) {
        if self.daily_summary_pending || self.last_daily_summary.elapsed() < Duration::from_secs(60)
        {
            return;
        }
        self.daily_summary_pending = true;
        self.spawn_read(Read::DailySummary, |eng| {
            let now = now_unix();
            let daily = eng.daily_activity(now);
            let signals = Signals::read(eng, &daily, now);
            WorkerResult::DailySummary(daily.summary, signals)
        });
    }

    fn update_identity(&mut self, provider: Provider, route: &str, app_id: &str) {
        if matches!(provider, Provider::Antigravity | Provider::Claude | Provider::T3Code) && route == "new" {
            if !self.idle_surface || self.scope.is_some() {
                self.scope = None;
                // A T3 draft can still pick any provider.
                self.plan = (provider == Provider::Claude).then_some("claude");
                self.idle_surface = true;
                self.current_title.clear();
                self.locked_detail = None;
                self.next_list = Instant::now() - Duration::from_secs(60);
            }
            self.refresh_list(provider);
            return;
        }

        let now = Instant::now();
        let gen = self.revision;
        if self.pending_identity == Some(gen) || now < self.next_identity {
            return;
        }
        self.pending_identity = Some(gen);
        let cooldown = if provider == Provider::Claude { 3000 } else { 700 };
        self.next_identity = now + Duration::from_millis(cooldown);

        let route = route.to_string();
        let app_id = app_id.to_string();
        self.spawn_read(Read::Identity(gen), move |eng| {
            let identity = eng.identity(provider.as_str(), &route);
            let plan = eng.plan_for(provider.as_str(), identity.as_ref().map(|i| i.id.as_str()));
            WorkerResult::Identity { generation: gen, provider, app_id, identity, plan }
        });
    }

    fn waiting_for_usage(&self, provider: Provider, id: &str) -> bool {
        self.first_usage.waiting(
            self.scope.as_deref() == Some(id),
            self.reports.get(&provider).is_some_and(|m| m.contains_key(id))
                || self.daily_reports.get(&provider).is_some_and(|m| m.contains_key(id)),
        )
    }

    fn recent_amount(&self, provider: Provider, id: &str, stats: Option<&Usage>) -> String {
        match stats {
            Some(usage) => usage.display_cost(),
            None if !self.daily_reports.contains_key(&provider) || self.waiting_for_usage(provider, id) =>
                formatted_cost(None, true),
            None => "$0.00".to_string(),
        }
    }

    fn update_report(&mut self, provider: Provider) {
        if self.report_pending.contains(&provider) {
            return;
        }
        // Recheck after any in-flight report finishes. It may have started
        // before the first call landed, even if it just updated report_time.
        let tokens = self.scope.as_deref()
            .filter(|id| self.waiting_for_usage(provider, id))
            .and_then(|id| self.token_details.get(&format!("{}/{}", provider.as_str(), id)))
            .and_then(|(_, detail)| detail.as_ref()?.context);
        let expedite = self.first_usage.expedite(tokens);
        if !expedite && self
            .report_time
            .get(&provider)
            .is_some_and(|t| t.elapsed() < Duration::from_secs(20))
        {
            return;
        }
        self.report_pending.insert(provider);
        self.spawn_read(Read::Reports(provider), move |eng| {
            let p = provider.as_str();
            // Also learns how long each model's cache lasts.
            let now = now_unix();
            let daily = eng.daily_activity(now);
            let lifetime = eng.report(p, "lifetime");
            let overview = eng.overview(p, true);
            let signals = Signals::read(eng, &daily, now);
            WorkerResult::Reports { provider, lifetime, daily, overview, signals }
        });
    }

    fn refresh_list(&mut self, provider: Provider) {
        let gen = self.revision;
        if Instant::now() < self.next_list || self.pending_list == Some(gen) {
            return;
        }
        let Some(route) = self
            .active
            .as_deref()
            .and_then(|s| s.split_once('/').map(|(_, route)| route))
            .map(str::to_string)
        else {
            return;
        };
        let extra_ids = self.daily_ids.get(&provider).cloned().unwrap_or_default();
        self.pending_list = Some(gen);
        self.spawn_read(Read::List(gen), move |eng| WorkerResult::List {
            generation: gen,
            chats: eng.list(provider.as_str(), &route, &extra_ids),
        });
    }

    fn refresh_token_details(&mut self, provider: Provider, chats: &[RecentChat]) {
        let now = Instant::now();
        let mut missing = Vec::new();
        for chat in chats {
            if chat.id == "__idle__" {
                continue;
            }
            let key = format!("{}/{}", provider.as_str(), chat.id);
            if self.detail_pending.contains(&key) {
                continue;
            }
            let fresh = self.token_details.get(&key).is_some_and(|(t, detail)| {
                let ttl = detail_ttl(
                    provider,
                    self.scope.as_deref() == Some(chat.id.as_str()),
                    self.waiting_for_usage(provider, &chat.id),
                    detail.as_ref().and_then(|d| d.context),
                );
                now.duration_since(*t) < ttl
            });
            if !fresh {
                self.detail_pending.insert(key);
                missing.push(chat.id.clone());
            }
        }
        if missing.is_empty() {
            return;
        }
        self.spawn_read(Read::TokenDetails(provider, missing.clone()), move |eng| WorkerResult::TokenDetails {
            provider,
            values: eng.details(provider.as_str(), &missing),
            requested: missing,
        });
    }

    fn request_timeline(&mut self, provider: Provider, chat_id: &str) -> Option<Timeline> {
        let key = format!("{}/{}", provider.as_str(), chat_id);
        let sig = self.daily_reports.get(&provider)
            .and_then(|m| m.get(chat_id))
            .map(|u| (u.calls.unwrap_or(0) as u64, u.ended.unwrap_or(0.0).to_bits()));
        let cached = self.timelines.get(&key).cloned();
        // Read again as soon as a newer report has seen this chat's calls.
        let fresh = cached.as_ref().is_some_and(|(t, _, seen)| {
            t.elapsed() < Duration::from_secs(20) && *seen == sig
        });
        if !self.timeline_pending && !fresh && Instant::now() >= self.timeline_retry {
            self.timeline_pending = true;
            let chat_id = chat_id.to_string();
            self.spawn_read(Read::Timeline, move |eng| {
                let value = eng.timeline(provider.as_str(), &chat_id, now_unix());
                WorkerResult::Timeline { provider, chat_id, value }
            });
        }
        cached.map(|(_, v, _)| v)
    }

    fn helpers_for(&self, provider: Provider, id: &str) -> Vec<SessionHelper> {
        self.activity.get(&provider).and_then(|m| m.get(id))
            .and_then(|s| s.helpers.clone()).unwrap_or_default()
    }

    fn active_score(&self, provider: Provider, id: &str) -> f64 {
        self.daily_reports.get(&provider).and_then(|m| m.get(id)).map_or(0.0, |u| u.active)
    }

    fn bounded_origin(
        surface: &Surface,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        header_h: f64,
        strip_h: f64,
    ) -> (f64, f64) {
        let bx = x
            .max(surface.frame.x)
            .min((surface.frame.max_x() - width).max(surface.frame.x));
        #[cfg(target_os = "macos")]
        let header_h = if surface.provider == Provider::Codex || uses_composer(surface) { 0.0 } else { header_h };
        let min_y = surface.frame.y.max(surface.screen_visible.y + header_h);
        let max_y = (surface.frame.max_y() - height)
            .min(surface.screen_visible.max_y() - height - strip_h);
        let by = if max_y >= min_y {
            y.clamp(min_y, max_y)
        } else {
            let screen_max_y = (surface.screen_visible.max_y() - height - strip_h)
                .max(surface.screen_visible.y);
            let screen_min_y = (surface.screen_visible.y + header_h).min(screen_max_y);
            y.clamp(screen_min_y, screen_max_y)
        };
        (bx, by)
    }

    fn step_pending_picker(&mut self, current_route: &str) {
        let Some(mut nav) = self.pending_picker.take() else {
            return;
        };
        if self.revision != nav.revision
            || self.navigation_ticket != nav.ticket
            || self.active_provider != Some(Provider::Antigravity)
            || current_route != nav.source_route
        {
            return;
        }
        if Instant::now() < nav.next_attempt {
            self.pending_picker = Some(nav);
            return;
        }
        match self.platform.step_antigravity_picker(
            &nav.chat_title,
            nav.title_verified,
            nav.attempts_left,
        ) {
            PickerStepOutcome::Opened => {}
            PickerStepOutcome::Message(msg) => {
                self.notice = Some((msg, Instant::now() + Duration::from_secs(2)));
            }
            PickerStepOutcome::Pending => {
                if nav.attempts_left > 0 {
                    nav.attempts_left -= 1;
                    nav.next_attempt = Instant::now() + Duration::from_millis(130);
                    self.pending_picker = Some(nav);
                }
            }
        }
    }

    // A picker can open without moving the editor. Yield even on the fast
    // position poll and prevent hover or measurement events from reopening
    // the HUD until the picker closes. Retain the session and drag offset.
    #[cfg(target_os = "macos")]
    fn yield_to_composer_menu(&mut self, app: &AppHandle) -> bool {
        if self.active_provider.is_none() || !self.platform.composer_menu_open() {
            return false;
        }
        self.hover_active = false;
        self.collapse_deadline = None;
        self.hide_panel(app);
        self.sync_hotkeys(app, false);
        self.sync_outside_monitor(app, false);
        true
    }

    pub fn poll(&mut self, app: &AppHandle) -> bool {
        // Keep the anchor and provider stable when the pointer moves into a submenu.
        if self.tracking_options {
            return false;
        }
        #[cfg(target_os = "macos")]
        {
            let tracking = self.panel_visible && self.last_surface.as_ref().is_some_and(uses_composer);
            if tracking && self.last_poll.elapsed() < Duration::from_millis(120) {
                let card = self.last_surface.as_ref().and_then(|s| s.composer);
                if card == self.platform.composer_bounds() {
                    return !self.yield_to_composer_menu(app);
                }
            }
            self.last_poll = Instant::now();
        }
        self.tick(app);
        self.panel_visible && self.last_surface.as_ref().is_some_and(uses_composer)
    }

    fn offset_for(&self, surface: &Surface) -> Option<DragOffset> {
        #[cfg(target_os = "macos")]
        return self.placement.offset(&self.prefs, surface);
        #[cfg(not(target_os = "macos"))]
        self.prefs.drag_offsets.get(&surface.app_id).copied()
    }

    fn store_position(&mut self, surface: &Surface) {
        let offset = DragOffset {
            x: self.pill_frame.x - position_anchor_x(surface, self.pill_frame.width),
            y: self.pill_frame.y - target_y(surface, (29.0 * self.prefs.zoom()).round()),
        };
        #[cfg(target_os = "macos")]
        self.placement.store(&mut self.prefs, surface, offset);
        #[cfg(not(target_os = "macos"))]
        self.prefs.drag_offsets.insert(surface.app_id.clone(), offset);
    }

    pub fn tick(&mut self, app: &AppHandle) {
        self.refresh_daily_summary();
        let link_error = self.platform.take_deep_link_error();

        if self.prefs.hud_hidden {
            self.drain_inbox(app);
            self.set_active(app, None, None, None);
            return;
        }

        let Some(surface) = self.platform.frontmost_surface() else {
            // The app can briefly detach its web area during a pane transition.
            // Never bridge across an application switch or a closed window.
            #[cfg(target_os = "macos")]
            if self.last_valid_surface.elapsed() < Duration::from_millis(350)
                && self.active_app_id.as_deref().is_some_and(|id| self.platform.window_still_front(id))
            {
                return;
            }
            self.drain_inbox(app);
            self.set_active(app, None, None, None);
            return;
        };

        if !self.prefs.accessibility_available {
            self.prefs.accessibility_available = true;
            self.prefs.save();
        }

        let Some(route) = surface.route.clone() else {
            self.drain_inbox(app);
            self.set_active(app, None, None, None);
            return;
        };

        #[cfg(target_os = "macos")]
        {
            if self.last_surface_frontmost && !surface.frontmost {
                self.locked_detail = None;
                self.hover_active = false;
                self.collapse_deadline = None;
                self.sync_outside_monitor(app, false);
                self.sync_hotkeys(app, false);
            }
            self.last_surface_frontmost = surface.frontmost;
            self.last_valid_surface = Instant::now();
            if !self.dragging && !self.resizing_left {
                self.placement.update(&surface);
            }
        }
        let provider = surface.provider;
        let app_id = surface.app_id.clone();
        let key = format!("{}/{}", provider.as_str(), route);
        self.set_active(app, Some(key), Some(provider), Some(app_id.clone()));
        if let Some((_, message)) = link_error.filter(|(source, _)| *source == provider) {
            self.notice = Some((message, Instant::now() + Duration::from_secs(2)));
        }
        self.last_surface = Some(surface.clone());
        self.drain_inbox(app);
        self.step_pending_picker(&route);

        let z = self.prefs.zoom();
        let longest = if self.prefs.fit_titles {
            let max_chars = std::iter::once(self.current_title.chars().count())
                .chain(self.recent_chats.iter().map(|c| c.title.chars().count()))
                .max()
                .unwrap_or(0);
            (max_chars as f64) * 7.2
        } else {
            0.0
        };
        let fit_min = if self.prefs.fit_titles {
            (longest + 145.0).max(344.0)
        } else {
            0.0
        };
        let draft = uses_composer(&surface) && self.idle_surface;
        let min_width = if uses_composer(&surface) && !draft { 420.0 } else { 310.0 };
        let width = ((self.prefs.preferred_width().max(fit_min).max(min_width)) * z)
            .min(surface.frame.width - 12.0)
            .round();
        let pad_y = (6.0 * z).round();
        let row_h = (27.0 * z).round();
        let header_h = (29.0 * z).round();
        let strip_h = (25.0 * z).round();
        let height = if draft {
            (26.0 * z).round()
        } else if uses_composer(&surface) {
            let (_, minimized) = composer_strip(&surface, width, z);
            (if minimized { 30.0 } else { 36.0 } * z).round()
        } else {
            (row_h + 2.0 * pad_y).round()
        };
        let anchor_x = position_anchor_x(&surface, width);
        let anchor_y = target_y(&surface, header_h);

        let (ox, oy) = self
            .offset_for(&surface)
            .map(|d| (d.x, d.y))
            .unwrap_or((0.0, 0.0));
        let (x, y) = if self.dragging || self.resizing_left {
            (self.pill_frame.x, self.pill_frame.y)
        } else {
            Self::bounded_origin(
                &surface,
                anchor_x + ox,
                anchor_y + oy,
                if draft { draft_width(self.raw_daily_total.get(&provider), z).min(width) } else { width },
                height,
                header_h,
                strip_h,
            )
        };
        let frame = Rect {
            x,
            y,
            width: if self.resizing_left {
                self.pill_frame.width
            } else {
                width
            },
            height,
        };
        self.pill_frame = frame;
        self.last_surface = Some(surface);

        if self.scope.is_none() && !self.idle_surface && self.panel_frame != frame {
            self.panel_frame = frame;
            if let Some(w) = app.get_webview_window("pill") {
                self.platform.set_hud_window_frame(&w, frame);
            }
        }

        self.update_identity(provider, &route, &app_id);
        if self.scope.is_some() || self.idle_surface {
            self.update_report(provider);
        }
        self.update_hover(app);
    }

    pub fn update_hover(&mut self, app: &AppHandle) {
        #[cfg(target_os = "macos")]
        if self.yield_to_composer_menu(app) {
            return;
        }
        let Some(provider) = self.active_provider else {
            self.sync_hotkeys(app, false);
            self.sync_outside_monitor(app, false);
            return;
        };
        if (self.scope.is_none() && !self.idle_surface)
            || self.pill_frame.is_empty()
            || self.prefs.hud_hidden
        {
            self.sync_hotkeys(app, false);
            self.sync_outside_monitor(app, false);
            return;
        }

        // A toolbar chip sits on the path to the model and send buttons.
        // Only expand it on click, so passing the pointer never covers them.
        #[cfg(target_os = "macos")]
        let slot = if let Some(s) = self.last_surface.as_ref().filter(|s| {
            // Keep the floating placement when Claude or Antigravity has no
            // usable toolbar. Codex must hide to clear its attached controls.
            (s.provider == Provider::Codex || s.toolbar_slot.is_some())
                && uses_composer(s) && !self.dragging && self.offset_for(s).is_none()
        }) {
            let Some(slot) = s.toolbar_slot.filter(|r| r.x >= s.screen_visible.x && r.y >= s.screen_visible.y
                && r.max_x() <= s.screen_visible.max_x() && r.max_y() <= s.screen_visible.max_y())
            else {
                self.hide_panel(app);
                self.sync_hotkeys(app, false);
                self.sync_outside_monitor(app, false);
                return;
            };
            Some(slot)
        } else {
            None
        };
        #[cfg(not(target_os = "macos"))]
        let slot: Option<Rect> = None;
        let inside = self.pointer_inside_hud();
        if inside {
            self.collapse_deadline = None;
            self.hover_active = true;
        } else if self.hover_active {
            match self.collapse_deadline {
                None => {
                    self.collapse_deadline = Some(Instant::now() + Duration::from_millis(240));
                }
                Some(dl) if Instant::now() >= dl => {
                    self.collapse_deadline = None;
                    self.hover_active = false;
                    self.suppress_hover = false;
                }
                _ => {}
            }
        }
        if !inside && !self.hover_active {
            self.suppress_hover = false;
        }

        if let Some(ref locked) = self.locked_detail {
            let valid = (self.idle_surface && locked.chat_id == "__idle__")
                || self.scope.as_deref() == Some(locked.chat_id.as_str())
                || self.daily_ids.get(&provider).is_some_and(|ids| ids.contains(&locked.chat_id))
                || self.recent_chats.iter().any(|c| c.id == locked.chat_id);
            if !valid {
                self.locked_detail = None;
                self.detail_measured_height = None;
            }
        }
        self.sync_outside_monitor(app, self.locked_detail.is_some());

        let expanded = (((inside || self.hover_active) && slot.is_none())
            || self.pinned || self.locked_detail.is_some())
            && !self.suppress_hover
            && !self.dragging
            && self.panel_visible;

        #[cfg(target_os = "macos")]
        let allow_hotkeys = self.last_surface.as_ref().is_none_or(|s| s.frontmost)
            || self.locked_detail.is_some();
        #[cfg(not(target_os = "macos"))]
        let allow_hotkeys = true;
        self.sync_hotkeys(app, self.panel_visible && inside && allow_hotkeys);

        if expanded {
            self.refresh_list(provider);
        }

        let now = now_unix();
        let daily_ids = self.daily_ids.get(&provider);
        let mut others = match (expanded, daily_ids, self.daily_reports.get(&provider)) {
            (true, Some(ids), Some(daily)) => session_candidates(
                &self.recent_chats, self.scope.as_deref(), ids, daily, self.prefs.show_all_chats,
            ),
            _ => Vec::new(),
        };

        match self.prefs.session_order {
            SessionOrder::Decay => {
                others.sort_by(|a, b| {
                    let left = self.active_score(provider, &a.id);
                    let right = self.active_score(provider, &b.id);
                    if (left - right).abs() > 1e-6 {
                        return right
                            .partial_cmp(&left)
                            .unwrap_or(std::cmp::Ordering::Equal);
                    }
                    let lc = self
                        .daily_reports
                        .get(&provider)
                        .and_then(|d| d.get(&a.id))
                        .and_then(|u| u.cost)
                        .unwrap_or(-1.0);
                    let rc = self
                        .daily_reports
                        .get(&provider)
                        .and_then(|d| d.get(&b.id))
                        .and_then(|u| u.cost)
                        .unwrap_or(-1.0);
                    if (lc - rc).abs() > f64::EPSILON {
                        return rc.partial_cmp(&lc).unwrap_or(std::cmp::Ordering::Equal);
                    }
                    b.updated
                        .unwrap_or(0.0)
                        .partial_cmp(&a.updated.unwrap_or(0.0))
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            }
            SessionOrder::Cost => {
                others.sort_by(|a, b| {
                    let lc = self
                        .daily_reports
                        .get(&provider)
                        .and_then(|d| d.get(&a.id))
                        .and_then(|u| u.cost)
                        .unwrap_or(-1.0);
                    let rc = self
                        .daily_reports
                        .get(&provider)
                        .and_then(|d| d.get(&b.id))
                        .and_then(|u| u.cost)
                        .unwrap_or(-1.0);
                    if (lc - rc).abs() > f64::EPSILON {
                        rc.partial_cmp(&lc).unwrap_or(std::cmp::Ordering::Equal)
                    } else {
                        b.updated
                            .unwrap_or(0.0)
                            .partial_cmp(&a.updated.unwrap_or(0.0))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    }
                });
            }
            SessionOrder::Recent => {}
        }

        let z = self.prefs.zoom();
        let visible = self.last_surface.as_ref().map(|s| s.screen_visible).unwrap_or(self.pill_frame);
        // The idle surface is never attributed to a different, recently active chat.
        let mut chats = vec![if let Some(id) = &self.scope {
            let current = self.recent_chats.iter().find(|c| &c.id == id);
            RecentChat {
                id: id.clone(),
                title: self.current_title.clone(),
                updated: current.and_then(|c| c.updated),
                route: current.and_then(|c| c.route.clone()),
            }
        } else {
            RecentChat { id: "__idle__".into(), title: "New chat".into(), updated: None, route: None }
        }];
        if expanded {
            chats.extend(others.iter().cloned());
        }

        if let Some(ref locked) = self.locked_detail {
            if !chats.iter().any(|c| c.id == locked.chat_id) {
                self.locked_detail = None;
                self.detail_measured_height = None;
            }
        }

        let cursor_pos = self.platform.cursor_position();
        let locked_idx = self.locked_detail.as_ref()
            .and_then(|l| chats.iter().position(|c| c.id == l.chat_id));
        // Reading a full rollout for every row would make a busy day expensive.
        self.refresh_token_details(provider, &chats[..1]);
        if let Some(i) = locked_idx.filter(|i| *i != 0) {
            self.refresh_token_details(provider, &chats[i..=i]);
        }
        let inline_breakdown = if expanded {
            self.build_detail(provider, &chats[locked_idx.unwrap_or(0)])
        } else {
            self.detail_measured_height = None;
            None
        };

        let show_arrow = self.scope.is_some() && chats.len() > 1;
        let rows: Vec<DisplayRow> = chats
            .iter()
            .map(|chat| {
                if chat.id == "__idle__" {
                    return DisplayRow {
                        latest: None, cache_idle: false, partial: false,
                        id: chat.id.clone(),
                        amount: "$0.00".to_string(),
                        title: chat.title.clone(),
                        tooltip: "Hover to view recent sessions".to_string(),
                        current: false,
                        daily: false,
                        show_arrow: false,
                        context_fraction: None,
                        context_tokens: None,
                        token_tone: presentation::TokenTone::Mint,
                        token_fill: 0.0,
                        agent_count: 0,
                        opacity: row_opacity(false, expanded, 0.0, true),
                        burn_hot: false,
                        cache_warn_percent: None,
                        inline_tokens: None,
                        context_window: None,
                        cache_hit_percent: None,
                        calls: None,
                    };
                }
                let daily = self.daily_reports.get(&provider);
                let stats = daily.and_then(|d| d.get(&chat.id));
                let full_amount = self.recent_amount(provider, &chat.id, stats);
                let key = format!("{}/{}", provider.as_str(), chat.id);
                let detail = self.token_details.get(&key).and_then(|(_, d)| d.as_ref());
                let decay = self.active_score(provider, &chat.id);
                let is_current = self.scope.as_deref() == Some(chat.id.as_str());
                let helpers = self.helpers_for(provider, &chat.id);
                let agent_count = helpers.iter().filter(|h| !h.reviewer).count();
                let latest = Usage::latest_prompt(
                    stats,
                    self.reports.get(&provider).and_then(|m| m.get(&chat.id)),
                );
                let ctx_tokens = detail.and_then(|d| d.context)
                    .or_else(|| latest.map(|l| l.input).filter(|n| *n > 0));
                let ctx_frac = detail.and_then(|d| d.fraction());
                let fill = token_fill(ctx_tokens).or(ctx_frac).unwrap_or(0.0);
                let inline = Some(inline_tokens(
                    detail,
                    &helpers,
                    self.detail_pending.contains(&key),
                ));

                DisplayRow {
                    id: chat.id.clone(),
                    amount: full_amount.clone(),
                    latest: latest.cloned(),
                    partial: stats.is_some_and(|u| u.partial_cost == Some(true)),
                    cache_idle: latest.is_some_and(|l| l.idle(now)),
                    title: chat
                        .title
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" "),
                    tooltip: usage_tip(stats, &full_amount),
                    current: is_current,
                    daily: self.daily_ids.get(&provider).is_some_and(|ids| ids.contains(&chat.id)),
                    show_arrow,
                    context_fraction: ctx_frac,
                    context_tokens: ctx_tokens,
                    token_tone: token_tone(ctx_tokens),
                    token_fill: fill,
                    agent_count,
                    opacity: (row_opacity(is_current, expanded, decay, false) * 100.0).round() / 100.0,
                    burn_hot: false,
                    cache_warn_percent: latest.and_then(|l| l.low_hit()),
                    inline_tokens: inline,
                    context_window: detail.and_then(|d| d.context_window).or_else(|| latest.and_then(|l| l.window)),
                    cache_hit_percent: stats.and_then(|s| s.cache_hit_percent()),
                    calls: stats.and_then(|s| s.calls),
                }
            })
            .collect();

        // Keep the editor-facing edge stable on hover. An empty chat
        // expands leftward from its compact daily total.
        let composer = self.last_surface.as_ref().is_some_and(uses_composer);
        // A T3 chat can mix providers. Before its first call, assume the selected one.
        let timeline = self.scope.as_ref()
            .and_then(|id| self.timelines.get(&format!("{}/{}", provider.as_str(), id)))
            .map(|(_, t, _)| t);
        let used = timeline
            .map(|t| t.providers.iter().map(String::as_str).collect::<Vec<_>>())
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| self.plan.into_iter().collect());
        let gateways = timeline.map_or(&[][..], |t| t.gateways.as_slice());
        let limits = chat_limits(&self.signals.limits, &used, gateways, provider.as_str());
        let burn = self.signals.burn.get(provider.as_str()).cloned();
        let active_plan = self.plan.or_else(|| (provider != Provider::T3Code).then_some(provider.as_str()));
        let active_model = rows[0].latest.as_ref().map(|l| l.model.as_str());
        let warning = rows[0].cache_idle || rows[0].cache_warn_percent.is_some()
            || burn.as_ref().is_some_and(|b| b.hot)
            || limits.iter().filter_map(|p| {
                let model = if active_plan.is_none() || active_plan == Some(p.provider.as_str()) { active_model } else { None };
                p.tightest_for_model(model)
            }).any(|w| w.level > Level::Ok);
        let total = self.raw_daily_total.get(&provider);
        let draft = composer && self.idle_surface;
        let (strip_width, minimized) = self.last_surface.as_ref()
            .filter(|_| composer && !draft)
            .map(|s| composer_strip(s, self.pill_frame.width, z))
            .unwrap_or((self.pill_frame.width, false));
        let minimized = minimized && slot.is_none();
        let compact_width = if let Some(gap) = slot {
            let target = if draft { draft_width(total, z.min(1.0)) + 22.0 } else { 310.0 };
            let width = gap.width.min(target).min(self.pill_frame.width);
            self.pill_frame.x = (gap.x + (gap.width - width) * 0.5).round();
            self.pill_frame.y = gap.y;
            self.pill_frame.height = if draft { 26.0 } else { gap.height };
            width
        } else if draft {
            draft_width(total, z).min(self.pill_frame.width).min(visible.width)
        } else if composer {
            strip_width.min(visible.width)
        } else {
            (twin_width(warning, total) * z).round().min(self.pill_frame.width).min(visible.width)
        };
        #[cfg(target_os = "macos")]
        if slot.is_none() && !self.dragging && !self.resizing_left {
            if let Some(surface) = self.last_surface.as_ref() {
                let offset = self.offset_for(surface);
                let origin = if draft && !surface.codex_controls
                    && !matches!(surface.provider, Provider::Claude | Provider::T3Code) && offset.is_none()
                {
                    draft_origin(surface, compact_width, self.pill_frame.height, z)
                } else {
                    automatic_origin(surface, offset.as_ref(), compact_width,
                        self.pill_frame.height, self.pill_frame.width)
                };
                if let Some((x, y)) = origin {
                    self.pill_frame.x = x;
                    self.pill_frame.y = y;
                } else if surface.codex_controls {
                    self.hide_panel(app);
                    self.sync_hotkeys(app, false);
                    self.sync_outside_monitor(app, false);
                    return;
                }
            }
        }
        #[cfg(target_os = "macos")]
        if let Some(surface) = self.last_surface.as_ref().filter(|s| !s.frontmost) {
            let chip_rect = Rect {
                x: self.pill_frame.x,
                y: self.pill_frame.y,
                width: compact_width,
                height: self.pill_frame.height,
            };
            if crate::platform::is_occluded(chip_rect, &surface.occluders) {
                self.locked_detail = None;
                self.hover_active = false;
                self.hide_panel(app);
                self.sync_hotkeys(app, false);
                self.sync_outside_monitor(app, false);
                return;
            }
        }
        let opens_up = composer && self.pill_frame.y > visible.mid_y();
        #[cfg(target_os = "macos")]
        let opens_up = opens_up || self.last_surface.as_ref().is_some_and(|s| s.codex_controls);
        // The webview lays out at the requested width before we resize its
        // window. Hold the existing frame until the first measured height.
        let width = if expanded {
            let preferred = self.pill_frame.width.min(visible.width);
            if minimized {
                preferred.min((self.prefs.preferred_width().max(310.0) * z).round())
            } else {
                preferred
            }
        } else {
            compact_width
        };
        // Keep the strip under the pointer even when the panel has to expand
        // rightward near the left edge of a display or a provider window.
        let (left, right) = (visible.x, visible.max_x());
        #[cfg(target_os = "macos")]
        let (left, right) = self.last_surface.as_ref()
            .filter(|s| s.provider == Provider::Codex || uses_composer(s))
            .map_or((left, right), |s| {
                let bound = right.min(s.frame.max_x());
                (s.frame.x.min(bound - width).max(left), bound)
            });
        let x = if slot.is_some() {
            self.pill_frame.x + (compact_width - width) * 0.5
        } else if composer {
            self.pill_frame.x + compact_width - width
        } else {
            self.pill_frame.x
        };
        let panel_x = x.min(right - width).max(left).round();
        let strip_offset = (self.pill_frame.x - panel_x).clamp(0.0, (width - compact_width).max(0.0));
        let height = if expanded { self.detail_measured_height } else { Some(self.pill_frame.height) };
        if let Some(height) = height {
            // The open panel reaches past the chip so its underline clears the edge.
            // The chip itself must not move. Matches CHIP_GAP in pill.ts.
            let bottom = self.pill_frame.max_y() + if slot.is_some() && expanded && opens_up { 6.0 } else { 0.0 };
            let height = if opens_up {
                height.min(bottom - visible.y)
            } else {
                height.min(visible.height)
            }.round();
            let y = if opens_up { bottom - height } else { self.pill_frame.y };
            let frame = Rect {
                x: panel_x,
                y: y.min(visible.max_y() - height).max(visible.y).round(),
                width, height,
            };
            // Wait for the measured height before restoring the panel backdrop.
            #[cfg(target_os = "macos")]
            {
                let transparent = slot.is_some() && !expanded;
                if self.panel_transparent != transparent {
                    if let Some(w) = app.get_webview_window("pill") {
                        crate::platform::macos::set_inline_chrome(&w, transparent);
                        self.panel_transparent = transparent;
                    }
                }
            }
            if self.panel_frame != frame {
                self.panel_frame = frame;
                if let Some(w) = app.get_webview_window("pill") {
                    self.platform.set_hud_window_frame(&w, frame);
                }
            }
        }
        // Session refreshes must not briefly order a hidden window front
        // before placement can reject it. Restore it on the first safe frame.
        self.show_panel(app);
        self.panel_expanded = expanded;

        // Build header text
        let daily = self.daily_reports.get(&provider);
        let amount_text = if let Some(total) = self.raw_daily_total.get(&provider) {
            total.display()
        } else if let Some(d) = daily {
            let sum: f64 = chats
                .iter()
                .filter_map(|c| d.get(&c.id).and_then(|u| u.cost))
                .sum();
            formatted_cost(Some(sum), false)
        } else {
            "…".to_string()
        };
        let count = self.daily_ids.get(&provider).map_or(0, HashSet::len);
        let suffix = if count > 0 {
            format!(" · {}", count)
        } else {
            String::new()
        };
        let active_notice = self
            .notice
            .as_ref()
            .filter(|(_, until)| *until > Instant::now())
            .map(|(text, _)| text.clone());

        let pill_state = PillState {
            appearance: self.appearance(),
            visible: self.panel_visible,
            expanded,
            zoom: z,
            width,
            compact_width,
            composer,
            inline: slot.is_some(),
            minimized,
            strip_offset,
            opens_up,
            order: self.prefs.session_order.as_str().to_string(),
            pinned: self.pinned,
            fit_titles: self.prefs.fit_titles,
            show_all: self.prefs.show_all_chats,
            header_total: amount_text,
            provider,
            partial: self.raw_daily_total.get(&provider).is_some_and(|t| t.partial),
            header_suffix: suffix,
            notice: active_notice,
            update: crate::updates::status(app).available,
            rows,
            active_detail_row_id: locked_idx.map(|i| chats[i].id.clone()),
            active_detail_part: self.locked_detail.as_ref().map(|l| l.part),
            hovered_row_id: None,
            breakdown: inline_breakdown,
            limits,
            active_plan: active_plan.map(str::to_string),
            antigravity_limits: self.prefs.antigravity_limits,
            burn,
        };
        if self.last_pill_state.as_ref() != Some(&pill_state) {
            let _ = app.emit_to("pill", "pill-state", &pill_state);
            self.last_pill_state = Some(pill_state);
        }

        self.row_chats = chats.clone();


        // Push local cursor coords to pill window so hover tokens/subs & clickable hints work while unfocused
        let next_pill_cursor = if self.panel_visible && !self.dragging && !self.resizing_left {
            cursor_pos.and_then(|(mx, my)| {
                if self.panel_frame.contains(mx, my) {
                    Some((
                        (mx - self.panel_frame.x).round() as i32,
                        (my - self.panel_frame.y).round() as i32,
                    ))
                } else {
                    None
                }
            })
        } else {
            None
        };
        if next_pill_cursor != self.last_pill_cursor {
            self.last_pill_cursor = next_pill_cursor;
            let payload = next_pill_cursor.map(|(x, y)| serde_json::json!({ "x": x, "y": y }));
            let _ = app.emit_to("pill", "pill-cursor", payload);
        }
    }

    fn build_detail(&mut self, provider: Provider, chat: &RecentChat) -> Option<ChatDetail> {
        if chat.id == "__idle__" {
            return None;
        }
        let timeline = self.request_timeline(provider, &chat.id);
        let lifetime = self.reports.get(&provider).and_then(|m| m.get(&chat.id));
        let key = format!("{}/{}", provider.as_str(), chat.id);
        Some(ChatDetail {
            lifetime: lifetime
                .map(|u| if u.partial_cost == Some(true) { format!("≥ {}", u.display_cost()) } else { u.display_cost() })
                .unwrap_or_else(|| formatted_cost(None, !self.reports.contains_key(&provider))),
            model: self.token_details.get(&key).and_then(|(_, d)| d.as_ref()?.model.clone()),
            clickable_agents: provider == Provider::Codex,
            timeline,
        })
    }

    // --- Frontend & Tray Actions ---

    pub fn on_report_detail_height(&mut self, app: &AppHandle, content_height: f64) {
        if !self.panel_expanded || !content_height.is_finite() || content_height < 40.0 {
            return;
        }
        let next = content_height.ceil();
        if self.detail_measured_height.is_some_and(|prev| (prev - next).abs() < 1.0) {
            return;
        }
        self.detail_measured_height = Some(next);
        self.update_hover(app);
    }

    pub fn on_hover_row(&mut self, app: &AppHandle, _row_id: Option<String>) {
        if !self.panel_visible || self.dragging || self.resizing_left {
            return;
        }
        self.update_hover(app);
    }

    pub fn on_click_row(&mut self, app: &AppHandle, row_id: String, part: RowPart) {
        let Some(provider) = self.active_provider else {
            return;
        };
        let Some(chat) = self.row_chats.iter().find(|c| c.id == row_id).cloned() else {
            return;
        };
        if chat.id == "__idle__" && part != RowPart::Today {
            return;
        }
        self.navigation_ticket += 1;
        let ticket = self.navigation_ticket;

        let overview = self.last_pill_state.as_ref().is_some_and(|s| s.inline)
            && self.scope.as_deref() == Some(chat.id.as_str());
        if part != RowPart::Title || overview {
            self.suppress_hover = false;
            self.locked_detail = Some(RowTarget {
                part,
                revision: self.revision,
                chat_id: chat.id,
                chat_title: chat.title,
                chat_route: chat.route,
            });
            self.update_hover(app);
            return;
        }

        self.locked_detail = None;
        self.detail_measured_height = None;
        if self.scope.as_deref() == Some(chat.id.as_str()) {
            self.update_hover(app);
            return;
        }

        if provider == Provider::T3Code {
            let result = chat_url(provider, &chat.id, None)
                .ok_or_else(|| "Couldn’t resolve this T3 Code thread".to_string())
                .and_then(|url| self.platform.open_deep_link(provider, &url));
            if let Err(msg) = result {
                self.notice = Some((msg, Instant::now() + Duration::from_secs(2)));
            }
            self.update_hover(app);
            return;
        }

        if matches!(provider, Provider::Codex | Provider::Claude) {
            if let Some(url) = chat_url(provider, &chat.id, chat.route.as_deref()) {
                if let Err(msg) = self.platform.open_deep_link(provider, &url) {
                    self.notice = Some((msg, Instant::now() + Duration::from_secs(2)));
                }
            }
            self.update_hover(app);
            return;
        }

        // Antigravity: first try direct sidebar AXLink press; otherwise fetch unique picker title asynchronously.
        if self.platform.try_press_antigravity_sidebar(&chat.id) {
            self.update_hover(app);
            return;
        }
        let Some(source_route) = self.last_surface.as_ref().and_then(|s| s.route.clone()) else {
            return;
        };
        let revision = self.revision;
        self.spawn_read(Read::PickerTitle, move |eng| WorkerResult::PickerTitle {
            ticket,
            revision,
            source_route,
            picker_title: eng.picker_title(&chat.id),
            chat_title: chat.title,
        });
    }

    pub fn on_click_subagent(&mut self, app: &AppHandle, sub_id: String) {
        if self.active_provider != Some(Provider::Codex) || !self.panel_visible {
            return;
        }
        if uuid::Uuid::parse_str(&sub_id).is_err() {
            return;
        }
        self.locked_detail = None;
        let url = format!("codex://threads/{}", sub_id);
        if self.platform.open_deep_link(Provider::Codex, &url).is_err() {
            self.notice = Some((
                "Couldn’t open subagent".to_string(),
                Instant::now() + Duration::from_secs(2),
            ));
        }
        self.update_hover(app);
    }

    pub fn dismiss_locked_detail(&mut self, app: &AppHandle) {
        self.locked_detail = None;
        self.detail_measured_height = None;
        if !self.pointer_inside_hud() {
            self.hover_active = false;
        }
        self.sync_outside_monitor(app, false);
        self.update_hover(app);
    }

    pub fn on_global_click(&mut self, app: &AppHandle, x: f64, y: f64) {
        if self.locked_detail.is_none() {
            return;
        }
        let in_panel = self.panel_visible && self.panel_frame.contains(x, y);
        if !in_panel {
            self.dismiss_locked_detail(app);
        }
    }

    pub fn change_zoom(&mut self, app: &AppHandle, delta: i32) {
        self.prefs.list_zoom_steps = (self.prefs.list_zoom_steps + delta).clamp(-2, 4);
        self.prefs.save();
        self.detail_measured_height = None;
        self.update_tray_ui(app);
        self.tick(app);
    }

    pub fn zoom_reset(&mut self, app: &AppHandle) {
        let delta = -self.prefs.list_zoom_steps;
        self.change_zoom(app, delta);
    }

    fn appearance(&self) -> HudAppearance {
        HudAppearance {
            theme: match self.prefs.theme {
                Theme::Auto => self.platform.host_theme(),
                explicit => explicit,
            },
            opaque: !self.platform.translucent(),
        }
    }

    pub fn set_theme(&mut self, app: &AppHandle, theme: Theme) {
        self.prefs.theme = theme;
        self.prefs.save();
        self.tick(app);
    }

    pub fn begin_options_menu(&mut self, app: &AppHandle) -> Option<tray::OptionsMenu> {
        if self.tracking_options {
            return None;
        }
        self.tracking_options = true;
        self.sync_hotkeys(app, false);
        Some(tray::OptionsMenu {
            show_all: self.prefs.show_all_chats,
            order: self.prefs.session_order,
            pinned: self.pinned,
            fit_titles: self.prefs.fit_titles,
            theme: self.prefs.theme,
            #[cfg(not(target_os = "macos"))]
            antigravity_limits: self.prefs.antigravity_limits,
            #[cfg(not(target_os = "macos"))]
            copilot_limits: self.prefs.copilot_limits,
        })
    }

    pub fn end_options_menu(&mut self, app: &AppHandle) {
        self.tracking_options = false;
        self.update_hover(app);
    }

    pub fn set_order(&mut self, app: &AppHandle, order: SessionOrder) {
        self.prefs.session_order = order;
        self.prefs.save();
        self.update_hover(app);
    }

    pub fn toggle_order(&mut self, app: &AppHandle) {
        self.set_order(app, self.prefs.session_order.next());
    }

    pub fn toggle_antigravity_limits(&mut self, app: &AppHandle) {
        self.prefs.antigravity_limits = !self.prefs.antigravity_limits;
        self.prefs.save();
        self.sync_engine_prefs(app);
    }

    pub fn toggle_copilot_limits(&mut self, app: &AppHandle) {
        self.prefs.copilot_limits = !self.prefs.copilot_limits;
        self.prefs.save();
        self.sync_engine_prefs(app);
    }

    /// Zero removes the budget. Only the Mac popover can set one so far.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn set_budget(&mut self, app: &AppHandle, provider: &str, amount: f64) {
        let allowed = Provider::ALL.iter().any(|p| p.as_str() == provider)
            || valid_provider_id(provider);
        if !allowed || !amount.is_finite() {
            return;
        }
        self.prefs.budgets.remove(provider);
        if amount > 0.0 {
            self.prefs.budgets.insert(provider.into(), amount.min(1e9));
        }
        self.prefs.save();
        self.sync_engine_prefs(app);
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn set_provider_override(
        &mut self,
        app: &AppHandle,
        provider: String,
        mut override_cfg: cost_bubble_core::ProviderOverride,
    ) {
        if !valid_provider_id(&provider) {
            return;
        }
        override_cfg.display_name = override_cfg
            .display_name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let is_empty = override_cfg.display_name.is_none()
            && override_cfg.billing_mode.is_none()
            && override_cfg.same_as.is_none();
        if is_empty {
            self.prefs.provider_overrides.remove(&provider);
        } else {
            self.prefs.provider_overrides.insert(provider, override_cfg);
        }
        self.prefs.save();
        self.sync_engine_prefs(app);
    }

    fn sync_engine_prefs(&mut self, app: &AppHandle) {
        // Serialize engine preference updates so an older background write can never
        // overwrite a newer edit, and refresh only after the engine has the new prefs.
        let version = self.prefs_sync_version.fetch_add(1, Ordering::SeqCst) + 1;
        let engine = Arc::clone(&self.engine);
        let sync_lock = Arc::clone(&self.engine_sync_lock);
        let latest = Arc::clone(&self.prefs_sync_version);
        let budgets = self.prefs.budgets.clone();
        let overrides = self.prefs.provider_overrides.clone();
        let allowed = self.prefs.antigravity_limits;
        let copilot_allowed = self.prefs.copilot_limits;
        let handle = app.clone();
        thread::spawn(move || {
            let _guard = match sync_lock.lock() {
                Ok(g) => g,
                Err(e) => e.into_inner(),
            };
            if latest.load(Ordering::SeqCst) != version {
                return;
            }
            read_engine(&engine, |eng| {
                eng.budgets = budgets;
                eng.provider_overrides = overrides;
                eng.antigravity_allowed = allowed;
                eng.copilot_allowed = copilot_allowed;
            });
            drop(_guard);
            if latest.load(Ordering::SeqCst) == version {
                crate::dispatch_action(&handle, crate::HudAction::RefreshAfterPrefs);
            }
        });
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn model_prefixes(&self) -> &[String] {
        &self.signals.model_prefixes
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn model_prefix_parents(&self) -> &std::collections::BTreeMap<String, String> {
        &self.signals.model_prefix_parents
    }

    pub fn refresh_after_prefs(&mut self, app: &AppHandle) {
        self.last_daily_summary = Instant::now() - Duration::from_secs(3600);
        // Billing can have changed, so price the open chat again too.
        for entry in self.timelines.values_mut() {
            entry.0 = Instant::now() - Duration::from_secs(3600);
        }
        self.tick(app);
        self.update_tray_ui(app);
    }

    pub fn toggle_history(&mut self, app: &AppHandle) {
        self.prefs.show_all_chats = !self.prefs.show_all_chats;
        self.prefs.save();
        self.update_hover(app);
    }

    pub fn toggle_pin(&mut self, app: &AppHandle) {
        self.pinned = !self.pinned;
        self.suppress_hover = false;
        self.update_hover(app);
    }

    pub fn toggle_fit(&mut self, app: &AppHandle) {
        self.prefs.fit_titles = !self.prefs.fit_titles;
        self.prefs.save();
        self.tick(app);
    }

    #[cfg(target_os = "macos")]
    #[cfg(target_os = "macos")]
    pub fn remembers_position(&self) -> bool {
        Provider::ALL.into_iter().all(|p| self.prefs.remembers_position(p))
    }

    /// One setting for every app. Carry over where the bubble is right now.
    #[cfg(target_os = "macos")]
    pub fn toggle_remember_position(&mut self, app: &AppHandle) {
        let remember = !self.remembers_position();
        if let Some(surface) = self.last_surface.as_ref() {
            if self.prefs.remembers_position(surface.provider) != remember {
                self.placement.set(&mut self.prefs, surface, remember);
            }
        }
        for provider in Provider::ALL {
            self.prefs.set_remember_position(provider, remember);
        }
        if !remember {
            self.prefs.drag_offsets.clear();
        }
        self.prefs.save();
        self.tick(app);
    }

    pub fn reset_position(&mut self, app: &AppHandle) {
        #[cfg(target_os = "macos")]
        if let Some(provider) = self.active_provider {
            self.placement.temporary.remove(&provider);
        }
        self.prefs.pill_width = 336.0;
        if let Some(ref id) = self.active_app_id {
            self.prefs.drag_offsets.remove(id);
        }
        self.prefs.save();
        self.tick(app);
    }

    pub fn toggle_hud_visible(&mut self, app: &AppHandle) {
        self.prefs.hud_hidden = !self.prefs.hud_hidden;
        self.prefs.save();
        self.update_tray_ui(app);
        if self.prefs.hud_hidden {
            self.hide_panel(app);
            self.sync_hotkeys(app, false);
            self.sync_outside_monitor(app, false);
        } else {
            self.tick(app);
        }
    }

    pub fn close_list(&mut self, app: &AppHandle) {
        #[cfg(target_os = "macos")]
        if let Some(w) = app.get_webview_window("pill") {
            crate::platform::macos::release_chip_focus(&w);
        }
        self.pinned = false;
        self.locked_detail = None;
        self.detail_measured_height = None;
        self.suppress_hover = true;
        self.hover_active = false;
        self.collapse_deadline = None;
        self.update_hover(app);
    }

    pub fn handle_escape(&mut self, app: &AppHandle) {
        // The webview also knows about local pages such as agents and history.
        if self.last_pill_state.as_ref().is_some_and(|s| s.composer && s.expanded)
            && app.emit_to("pill", "pill-escape", ()).is_ok()
        {
            return;
        }
        self.close_list(app);
    }

    pub fn start_drag(&mut self, app: &AppHandle) {
        if let Some(cursor) = self.platform.cursor_position() {
            self.dragging = true;
            self.drag_start_cursor = cursor;
            let drag_x = if self.last_surface.as_ref().is_some_and(uses_composer) {
                self.pill_frame.x
            } else {
                self.panel_frame.x
            };
            self.drag_start_origin = (drag_x, if self.last_pill_state.as_ref().is_some_and(|s| s.opens_up) {
                self.pill_frame.y
            } else {
                self.panel_frame.y
            });
            self.update_hover(app);
        }
    }

    pub fn move_drag(&mut self, app: &AppHandle) {
        if !self.dragging {
            return;
        }
        let (Some(cursor), Some(surface), Some(_)) = (
            self.platform.cursor_position(),
            self.last_surface.clone(),
            self.active_app_id.clone(),
        ) else {
            return;
        };
        let dx = cursor.0 - self.drag_start_cursor.0;
        let dy = cursor.1 - self.drag_start_cursor.1;
        let z = self.prefs.zoom();
        let header_h = (29.0 * z).round();
        let strip_h = (25.0 * z).round();
        let (nx, ny) = Self::bounded_origin(
            &surface,
            self.drag_start_origin.0 + dx,
            self.drag_start_origin.1 + dy,
            if uses_composer(&surface) {
                self.panel_frame.width
            } else {
                self.pill_frame.width
            },
            self.pill_frame.height,
            header_h,
            strip_h,
        );
        self.pill_frame.x = nx.round();
        self.pill_frame.y = ny.round();
        self.panel_frame.x = self.pill_frame.x;
        self.panel_frame.y = self.pill_frame.y;
        if let Some(w) = app.get_webview_window("pill") {
            self.platform.set_hud_window_frame(&w, self.panel_frame);
        }
        self.store_position(&surface);
    }

    pub fn end_drag(&mut self, app: &AppHandle) {
        if self.dragging {
            self.dragging = false;
            self.prefs.save();
            self.update_hover(app);
        }
    }

    pub fn start_resize(&mut self) {
        if let Some(cursor) = self.platform.cursor_position() {
            let z = self.prefs.zoom().max(0.5);
            self.resizing_left = true;
            self.resize_start_width = self.pill_frame.width / z;
            self.resize_start_right_edge = self.panel_frame.max_x();
            self.resize_start_cursor_x = cursor.0;
        }
    }

    pub fn move_resize(&mut self, app: &AppHandle) {
        if !self.resizing_left {
            return;
        }
        let (Some(cursor), Some(surface), Some(_)) = (
            self.platform.cursor_position(),
            self.last_surface.clone(),
            self.active_app_id.clone(),
        ) else {
            return;
        };
        let z = self.prefs.zoom().max(0.5);
        let header_h = (29.0 * z).round();
        let strip_h = (25.0 * z).round();
        let delta = (self.resize_start_cursor_x - cursor.0) / z;
        let draft = uses_composer(&surface) && self.idle_surface;
        let min_width = if uses_composer(&surface) && !draft { 420.0 } else { 310.0 };
        let base_w = (self.resize_start_width + delta).round().clamp(min_width, 520.0);
        self.prefs.fit_titles = false;
        self.prefs.pill_width = base_w;
        let pixel_w = (base_w * z).min(surface.frame.width - 12.0).round();
        let desired_x = self.resize_start_right_edge - pixel_w;
        let (bx, by) = Self::bounded_origin(
            &surface,
            desired_x,
            self.pill_frame.y,
            pixel_w,
            self.pill_frame.height,
            header_h,
            strip_h,
        );
        self.pill_frame.x = if draft {
            (bx + pixel_w - draft_width(self.raw_daily_total.get(&surface.provider), z)).round()
        } else {
            bx.round()
        };
        self.pill_frame.y = by.round();
        self.pill_frame.width = pixel_w;
        self.store_position(&surface);
        self.update_hover(app);
    }

    pub fn end_resize(&mut self, app: &AppHandle) {
        if self.resizing_left {
            self.resizing_left = false;
            self.prefs.save();
            self.update_hover(app);
        }
    }
}

#[cfg(test)]
mod session_tests {
    use super::*;

    #[test]
    fn a_crash_in_one_read_does_not_stop_the_next() {
        let home = tempfile::tempdir().unwrap();
        let engine = Mutex::new(SessionEngine::new(AppPaths::for_test_home(home.path()), false));
        assert!(read_engine(&engine, |_| -> i32 { panic!("bad record") }).is_none());
        assert_eq!(read_engine(&engine, |e| e.daily_summary().total.cost), Some(Some(0.0)));
    }

    #[test]
    fn a_chat_shows_the_budget_of_the_gateway_behind_it() {
        use cost_bubble_core::limits::budget;
        let now = 1_800_000_000.0;
        let plan = |id: &str| PlanLimits {
            provider: id.into(), display_name: None, observed_at: now, credits: false,
            windows: vec![budget(90.0, 100.0, now)],
        };
        let all = [plan("codex"), plan("claude"), plan("t3code"), plan("gateway"), plan("copilot")];
        assert_eq!(short_plan_name(&all[0], &all[0].windows[0]), "Codex");
        let ids = |used: &[&str], gateways: &[&str], app| {
            let gateways: Vec<_> = gateways.iter().map(|g| g.to_string()).collect();
            chat_limits(&all, used, &gateways, app).into_iter().map(|p| p.provider).collect::<Vec<_>>()
        };
        assert_eq!(ids(&["codex"], &["gateway", "no-budget"], "codex"), ["codex", "gateway"]);
        assert_eq!(ids(&["claude"], &["gateway"], "t3code"), ["claude", "t3code", "gateway"]);
        assert_eq!(ids(&["codex"], &[], "codex"), ["codex"]);
        assert_eq!(ids(&[], &["copilot/"], "codex"), ["codex", "copilot"]);
        // Other prefixes never stand for the app's own plan.
        assert_eq!(ids(&[], &["claude/"], "codex"), ["codex"]);
    }

    #[test]
    fn menu_bar_alert_prefers_live_limits_then_burn_rate() {
        use cost_bubble_core::limits::LimitWindow;
        let now = 1_800_000_000.0;
        let plan = |provider, observed_at, used, level| PlanLimits {
            provider: String::from(provider), display_name: None, observed_at, credits: false,
            windows: vec![LimitWindow { label: "Weekly".into(), used, resets_at: None, runs_out_at: None, level, budget: None, group: None, seconds: None, estimate: None }],
        };
        let mut s = Signals {
            limits: vec![plan("claude", now, 20.0, Level::Ok)],
            total_burn: Burn { recent: 4.5, typical: Some(1.0), hot: true },
            ..Default::default()
        };
        assert_eq!(s.alert(now).as_deref(), Some("$18/h"));
        // Exhausted 3p pool inside Antigravity must not override healthy Gemini pool in the menu bar.
        s.limits.push(PlanLimits {
            provider: "antigravity".to_string(), display_name: None, observed_at: now, credits: false,
            windows: vec![
                LimitWindow { label: "5-hour (Gemini)".into(), used: 13.0, resets_at: None, runs_out_at: None, level: Level::Ok, budget: None, group: Some("gemini".into()), seconds: None, estimate: None },
                LimitWindow { label: "5-hour (Claude and GPT)".into(), used: 100.0, resets_at: None, runs_out_at: None, level: Level::Critical, budget: None, group: Some("3p".into()), seconds: None, estimate: None },
            ],
        });
        assert_eq!(s.alert(now).as_deref(), Some("$18/h"));
        s.limits.push(plan("codex", now, 91.6, Level::Critical));
        assert_eq!(s.alert(now).as_deref(), Some("ChatGPT 8% left"));
        assert_eq!(s.alert(now + 6.0 * 3600.0).as_deref(), Some("$18/h"));
        s.total_burn.hot = false;
        assert_eq!(s.alert(now + 6.0 * 3600.0), None);
        // Single plan keeps the short "XX% left" format without provider prefix.
        let single = Signals { limits: vec![plan("codex", now, 91.6, Level::Critical)], ..Default::default() };
        assert_eq!(single.alert(now).as_deref(), Some("8% left"));
    }

    #[test]
    fn menu_bar_alert_suppresses_inactive_exhausted_provider() {
        use cost_bubble_core::limits::LimitWindow;
        let now = 1_800_000_000.0;
        let plan = |provider, used, level| PlanLimits {
            provider: String::from(provider),
            display_name: None,
            observed_at: now,
            credits: false,
            windows: vec![LimitWindow {
                label: "Monthly".into(),
                used,
                resets_at: None,
                runs_out_at: None,
                level,
                budget: None,
                group: None,
                seconds: None,
                estimate: None,
            }],
        };
        let mut s = Signals {
            limits: vec![
                plan("copilot", 100.0, Level::Critical),
                plan("gateway", 54.0, Level::Ok),
            ],
            provider_last_seen: HashMap::from([
                ("gateway".to_string(), now - 60.0),
                ("copilot".to_string(), now - 7200.0),
            ]),
            ..Default::default()
        };
        assert_eq!(s.alert(now), None);

        // Also suppressed when copilot has never been seen in provider_last_seen.
        s.provider_last_seen.remove("copilot");
        assert_eq!(s.alert(now), None);
    }

    #[test]
    fn menu_bar_alert_names_recently_active_exhausted_provider() {
        use cost_bubble_core::limits::LimitWindow;
        let now = 1_800_000_000.0;
        let plan = |provider, used, level| PlanLimits {
            provider: String::from(provider),
            display_name: None,
            observed_at: now,
            credits: false,
            windows: vec![LimitWindow {
                label: "Monthly".into(),
                used,
                resets_at: None,
                runs_out_at: None,
                level,
                budget: None,
                group: None,
                seconds: None,
                estimate: None,
            }],
        };
        let s = Signals {
            limits: vec![
                plan("copilot", 100.0, Level::Critical),
                plan("gateway", 54.0, Level::Ok),
            ],
            provider_last_seen: HashMap::from([
                ("gateway".to_string(), now - 60.0),
                ("copilot".to_string(), now - 120.0),
            ]),
            ..Default::default()
        };
        assert_eq!(s.alert(now).as_deref(), Some("Copilot 0% left"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn background_occlusion_allows_side_by_side_and_second_monitor_but_hides_on_overlap() {
        let chip = Rect { x: 200.0, y: 890.0, width: 250.0, height: 28.0 };
        let chrome_right_pane = Rect { x: 735.0, y: 33.0, width: 735.0, height: 923.0 };
        let chrome_second_monitor = Rect { x: 1470.0, y: 0.0, width: 1920.0, height: 1080.0 };
        let chrome_overlapping = Rect { x: 400.0, y: 33.0, width: 900.0, height: 923.0 };
        let chrome_covering_all = Rect { x: 0.0, y: 33.0, width: 1470.0, height: 923.0 };
        assert!(!crate::platform::is_occluded(chip, &[chrome_right_pane, chrome_second_monitor]));
        assert!(crate::platform::is_occluded(chip, &[chrome_overlapping]));
        assert!(crate::platform::is_occluded(chip, &[chrome_covering_all]));
    }

    #[test]
    fn first_tokens_trigger_only_one_early_report() {
        let mut first = FirstUsage::new();
        let waiting = first.waiting(true, false);
        assert!(waiting);
        for tokens in [None, Some(0)] {
            assert_eq!(detail_ttl(Provider::Codex, true, waiting, tokens), Duration::from_millis(250));
            assert!(!first.expedite(tokens));
        }
        assert!(first.expedite(Some(1200)));
        assert!(!first.expedite(Some(1500)));
        assert_eq!(detail_ttl(Provider::Codex, true, waiting, Some(1200)), Duration::from_secs(12));
    }

    #[test]
    fn background_known_and_timed_out_chats_keep_normal_refresh() {
        let mut first = FirstUsage::new();
        assert!(!first.waiting(false, false));
        assert!(!first.waiting(true, true)); // Includes sessions with no recent spend.
        assert_eq!(detail_ttl(Provider::Claude, false, false, None), Duration::from_secs(60));
        first.since -= Duration::from_secs(46);
        assert!(!first.waiting(true, false));
        assert_eq!(detail_ttl(Provider::Codex, true, false, None), Duration::from_secs(12));
    }

    #[test]
    fn daily_list_includes_every_root_once_even_without_recent_metadata() {
        let ids: HashSet<_> = (0..40).map(|i| format!("chat-{i}")).collect();
        let mut daily: HashMap<_, _> = ids.iter().map(|id| (id.clone(), Usage::default())).collect();
        daily.insert("helper".into(), Usage::default());
        let recent: Vec<_> = ["chat-2", "chat-2", "chat-3", "helper", "old"].iter()
            .map(|id| RecentChat {
                id: id.to_string(), title: "Named".into(), updated: Some(42.), route: None,
            }).collect();
        let rows = session_candidates(&recent, Some("chat-3"), &ids, &daily, false);
        assert_eq!(rows.len(), 39);
        assert_eq!(rows[0].title, "Named");
        assert!(rows.iter().all(|c| ids.contains(&c.id) && c.id != "chat-3"));
        assert!(rows.iter().any(|c| c.id == "chat-39"));
        let draft = session_candidates(&recent, None, &ids, &daily, true);
        assert_eq!(draft.len(), 41);
        assert!(draft.iter().any(|c| c.id == "old"));
        assert!(!draft.iter().any(|c| c.id == "helper"));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod placement_tests {
    use super::*;

    fn codex() -> Surface {
        // 2x Retina screenshot: window starts at pixel 66 and the
        // sidebar ends at 614. The title and menu end near pixel 890.
        let frame = Rect {
            x: 0.0,
            y: 33.0,
            width: 1009.0,
            height: 820.0,
        };
        Surface {
            frame,
            screen_visible: frame,
            sidebar_edge: 307.0,
            provider: Provider::Codex,
            app_id: "com.openai.codex".into(),
            route: None,
            composer: None,
            frontmost: true,
            occluders: Vec::new(),
            toolbar_slot: None,
            codex_controls: false,
            codex_header_gap: Some(Rect {
                x: 457.0,
                y: 33.0,
                width: 290.0,
                height: 48.0,
            }),
        }
    }

    #[test]
    fn question_and_queue_temporarily_clear_saved_positions() {
        let mut s = codex();
        let moved = DragOffset { x: 360., y: 570. };
        s.composer = Some(Rect { x: 160., y: 326., width: 736., height: 502. });
        s.codex_controls = true;
        assert_eq!(automatic_origin(&s, Some(&moved), 420., 36., 420.), Some((468., 280.)));
        s.codex_controls = false;
        assert_eq!(automatic_origin(&s, Some(&moved), 420., 36., 420.), None);
    }

    #[test]
    fn tall_question_uses_only_a_measured_clear_header_slot() {
        let mut s = codex();
        s.composer = Some(Rect { x: 160., y: 91., width: 736., height: 737. });
        s.codex_controls = true;
        assert_eq!(automatic_origin(&s, None, 260., 30., 336.), Some((457., 42.)));
        assert_eq!(automatic_origin(&s, None, 420., 36., 420.), None);
        s.codex_header_gap = None;
        assert_eq!(automatic_origin(&s, None, 260., 30., 336.), None);
    }

    #[test]
    fn compact_strip_fits_visible_composer_and_restores_at_threshold() {
        let mut s = codex();
        let card = Rect { x: 187., y: 730., width: 288., height: 98. };
        s.composer = Some(card);
        let (width, mini) = composer_strip(&s, 420., 1.);
        assert!(mini);
        assert_eq!(width, 260.);
        assert_eq!(automatic_origin(&s, None, width, 30., 420.), Some((207., 690.)));
        for (w, zoom, expected, mini) in [
            (220., 1., 204., true), (435., 1., 260., true),
            (436., 1., 420., false), (500., 1.4, 364., true),
            (680., 1.4, 588., false),
        ] {
            s.composer = Some(Rect { width: w, ..card });
            assert_eq!(composer_strip(&s, 420. * zoom, zoom), (expected, mini));
        }
        s.screen_visible.width = 424.;
        assert_eq!(composer_strip(&s, 420., 1.), (221., true));
    }

    #[test]
    fn draft_total_aligns_with_picker_and_clears_it_when_narrow() {
        let mut s = codex();
        let card = Rect { x: 160., y: 730., width: 736., height: 98. };
        s.composer = Some(card);
        assert_eq!(draft_origin(&s, 112., 26., 1.), Some((759., 697.)));
        s.composer = Some(Rect { width: 428., ..card });
        let (_, y) = draft_origin(&s, 112., 26., 1.).unwrap();
        assert!(y + 26. <= card.y - 48.);
        s.composer = Some(card);
        let (_, y) = draft_origin(&s, 157., 36., 1.4).unwrap();
        assert!(y + 36. <= card.y - 48.);
    }

    #[test]
    fn other_providers_follow_the_editor_and_keep_customizations_separate() {
        let mut s = codex();
        s.composer = Some(Rect { x: 312., y: 740., width: 600., height: 96. });
        let mut prefs = Prefs::default();
        let mut placement = Placement::default();
        let moved = DragOffset { x: 0., y: 54. };
        for provider in [Provider::Claude, Provider::T3Code, Provider::Antigravity] {
            s.provider = provider;
            s.app_id = provider.as_str().into();
            prefs.drag_offsets.insert(s.app_id.clone(), moved);
            assert!(uses_composer(&s));
            assert_eq!(placement.offset(&prefs, &s), None);
            assert_eq!(automatic_origin(&s, None, 420., 36., 420.), Some((484., 694.)));
            assert_eq!(automatic_origin(&s, Some(&moved), 420., 36., 420.), None);
            placement.store(&mut prefs, &s, moved);
            assert_eq!(placement.offset(&prefs, &s), Some(moved));
            let remember = !prefs.remembers_position(s.provider);
        placement.set(&mut prefs, &s, remember);
            assert_eq!(placement.offset(&prefs, &s), Some(moved));
        }
        assert!(!prefs.remembers_position(Provider::Codex));
        let remember = !prefs.remembers_position(s.provider);
        placement.set(&mut prefs, &s, remember);
        assert!(prefs.remembers_position(Provider::Claude));
        assert_eq!(placement.offset(&prefs, &s), None);
        assert_eq!(draft_origin(&s, 112., 26., 1.), Some((775., 706.)));
    }

    #[test]
    fn temporary_drag_resets_on_layout_changes_only() {
        let mut s = codex();
        s.composer = Some(Rect { x: 350., y: 740., width: 600., height: 96. });
        let mut prefs = Prefs::default();
        let mut placement = Placement::default();
        let offset = DragOffset { x: 380., y: 420. };
        for change in 0..5 {
            placement.store(&mut prefs, &s, offset);
            assert!(prefs.drag_offsets.is_empty());
            placement.update(&s);
            assert_eq!(placement.offset(&prefs, &s), Some(offset));
            let mut next = s.clone();
            match change {
                0 => next.frame.width -= 100.,
                1 => next.frame.height -= 20.,
                2 => next.sidebar_edge -= 100.,
                3 => next.composer.as_mut().unwrap().x -= 50.,
                _ => next.composer.as_mut().unwrap().width -= 50.,
            }
            placement.update(&next);
            assert_eq!(placement.offset(&prefs, &next), None);
            placement.update(&s);
            assert_eq!(placement.offset(&prefs, &s), None);
        }
    }

    #[test]
    fn opting_in_preserves_the_window_relative_position() {
        let mut s = codex();
        let mut prefs = Prefs::default();
        let mut placement = Placement::default();
        let offset = DragOffset { x: 424., y: 345. };
        placement.store(&mut prefs, &s, offset);
        let remember = !prefs.remembers_position(s.provider);
        placement.set(&mut prefs, &s, remember);
        let saved = serde_json::to_string(&prefs).unwrap();
        let mut prefs: Prefs = serde_json::from_str(&saved).unwrap();
        let mut placement = Placement::default();
        s.sidebar_edge += 50.;
        s.frame.width -= 100.;
        placement.update(&s);
        assert_eq!(placement.offset(&prefs, &s), Some(offset));
        assert_eq!(position_anchor_x(&s, 420.), s.frame.x);
        let remember = !prefs.remembers_position(s.provider);
        placement.set(&mut prefs, &s, remember);
        assert_eq!(placement.offset(&prefs, &s), None);
        assert!(prefs.drag_offsets.is_empty());
    }

    #[test]
    fn follows_composer_above_input_even_with_browser_and_negative_screen_coordinates() {
        let mut s = codex();
        s.frame = Rect { x: -2550., y: 30., width: 2550., height: 1410. };
        s.screen_visible = s.frame;
        s.sidebar_edge = -2212.;
        let mut card = Rect { x: -2098., y: 1314., width: 810., height: 109. };
        for growth in [0., 100.] {
            card.y -= growth;
            card.height += growth;
            s.composer = Some(card);
            assert!(uses_composer(&s));
            assert_eq!(automatic_origin(&s, None, 420., 36., 420.), Some((-1716., 1268. - growth)));
            let moved = DragOffset { x: 100., y: 50. };
            assert_eq!(automatic_origin(&s, Some(&moved), 420., 36., 420.), None);
        }
    }

    #[test]
    fn codex_aligns_with_title_even_at_menu_bar_and_ignores_roundoff() {
        let s = codex();
        let offset = DragOffset { x: -1.0, y: 0.0 };
        for width in [172.0, 260.0] {
            let pos = automatic_origin(&s, Some(&offset), width, 39.0, 336.0);
            assert_eq!(pos, Some((457.0, 38.0)));
        }
    }

    #[test]
    fn codex_falls_below_controls_only_when_needed() {
        let mut s = codex();
        s.codex_header_gap.as_mut().unwrap().width = 180.0;
        assert_eq!(
            automatic_origin(&s, None, 172.0, 39.0, 336.0),
            Some((457.0, 38.0))
        );
        for (w, h) in [(260.0, 39.0), (172.0, 49.0)] {
            assert_eq!(automatic_origin(&s, None, w, h, 336.0), Some((321.0, 85.0)));
        }
        s.codex_header_gap = None;
        assert_eq!(
            automatic_origin(&s, None, 172.0, 39.0, 336.0),
            Some((547.0, 38.0))
        );
    }

    #[test]
    fn codex_respects_manual_drag_and_other_providers() {
        let mut s = codex();
        let moved = DragOffset { x: 20.0, y: 35.0 };
        assert_eq!(automatic_origin(&s, Some(&moved), 164.0, 39.0, 336.0), None);
        for provider in [Provider::Claude, Provider::T3Code, Provider::Antigravity] {
            s.provider = provider;
            assert_eq!(automatic_origin(&s, None, 164.0, 39.0, 336.0), None);
        }
    }
}
