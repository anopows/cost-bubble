//! An AppKit popover anchored to the actual status item. AppKit
//! handles Spaces, multiple display scales, edge clamping.
use block2::RcBlock;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSEvent, NSEventMask, NSPopoverWillCloseNotification};
use objc2_foundation::NSNotificationCenter;
use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ptr::NonNull;

use cost_bubble_core::limits::{Burn, PlanLimits};
use cost_bubble_core::{DailyTotal, SessionEngine, SpendDetail, Usage};
use objc2::rc::Retained;
use objc2_app_kit::{NSPopover, NSPopoverBehavior, NSView, NSViewController};
use objc2_foundation::{MainThreadMarker, NSRect, NSRectEdge, NSSize};
use serde::Serialize;
use tauri::tray::{MouseButtonState, TrayIcon, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

use crate::SharedController;

const WIDTH: f64 = 324.;
const HEIGHT: f64 = 433.;

thread_local! {
    static MONITORS: RefCell<Vec<Retained<AnyObject>>> = const { RefCell::new(Vec::new()) };
    static POPOVER: OnceCell<Retained<NSPopover>> = const { OnceCell::new() };
}

fn dismiss() {
    POPOVER.with(|slot| {
        if let Some(popup) = slot.get() {
            popup.close();
        }
    });
}

// Transient popovers can dismiss on the status-item press before Tauri
// handles it and then reopen. Give the item exclusive control of that press.
// Track outside clicks only while open. Never consume or record events.
fn watch_outside(status: isize, menu: isize, frame: NSRect) {
    // macOS can report the same menu bar press via SystemUIServer before
    // forwarding it to the status window. Its window number differs.
    let over_item = move || {
        let pt = NSEvent::mouseLocation();
        (frame.origin.x - 4.0..=frame.origin.x + frame.size.width + 4.0).contains(&pt.x)
            && (frame.origin.y..=frame.origin.y + frame.size.height).contains(&pt.y)
    };
    let mask =
        NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown;
    let outside = RcBlock::new(move |_: NonNull<NSEvent>| {
        if !over_item() {
            dismiss();
        }
    });
    let local = RcBlock::new(move |event: NonNull<NSEvent>| {
        // SAFETY: AppKit supplies a valid event for this callback only.
        let number = unsafe { event.as_ref() }.windowNumber();
        if number != status && number != menu && !over_item() {
            dismiss();
        }
        event.as_ptr()
    });
    MONITORS.with_borrow_mut(|tokens| {
        tokens.extend(NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
            mask, &outside,
        ));
        // SAFETY: the block returns the original event unmodified and
        // AppKit invokes both handlers on the main thread.
        tokens
            .extend(unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &local) });
    });
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    // Use a hidden Tauri host for asset loading, IPC and the WKWebView lifetime.
    let host = WebviewWindowBuilder::new(app, "tray", WebviewUrl::App("tray.html".into()))
        .title("Cost Bubble Menu")
        .inner_size(WIDTH, HEIGHT)
        .decorations(false)
        .resizable(false)
        .transparent(true)
        .visible(false)
        .focused(false)
        .skip_taskbar(true)
        .build()?;
    let app = app.clone();
    host.with_webview(move |webview| {
        let mtm = MainThreadMarker::new().expect("AppKit webview thread");
        let controller = NSViewController::new(mtm);
        // SAFETY: Tauri supplies a live WKWebView (NSView subclass) on
        // the main thread. The controller retains it before reparenting.
        let view = unsafe { &*webview.inner().cast::<NSView>() };
        controller.setView(view);
        view.removeFromSuperview();
        let popup = NSPopover::new(mtm);
        popup.setContentViewController(Some(&controller));
        popup.setContentSize(NSSize::new(WIDTH, HEIGHT));
        popup.setBehavior(NSPopoverBehavior::ApplicationDefined);
        popup.setAnimates(false);
        let handle = app.clone();
        let closing = RcBlock::new(move |_| {
            let _ = handle.emit_to("tray", "tray-closed", ());
            MONITORS.with_borrow_mut(|tokens| {
                for token in tokens.drain(..) {
                    // SAFETY: each retained token is removed exactly once.
                    unsafe {
                        NSEvent::removeMonitor(&token);
                    }
                }
            });
        });
        // SAFETY: the observer is scoped to this process-lifetime popover.
        // NotificationCenter retains the block and its app handle.
        unsafe {
            let _observer = NSNotificationCenter::defaultCenter()
                .addObserverForName_object_queue_usingBlock(
                    Some(NSPopoverWillCloseNotification),
                    Some(&popup),
                    None,
                    &closing,
                );
        }
        POPOVER.with(|slot| {
            let _ = slot.set(popup);
        });
    })
}

pub fn on_click(tray: &TrayIcon, event: TrayIconEvent) {
    if !matches!(
        event,
        TrayIconEvent::Click {
            button_state: MouseButtonState::Down,
            ..
        }
    ) {
        return;
    }
    show(tray, true);
}

fn show(tray: &TrayIcon, toggle: bool) {
    let app = tray.app_handle().clone();
    let _ = tray.with_inner_tray_icon(move |inner| {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(button) = inner.ns_status_item().and_then(|s| s.button(mtm)) else {
            return;
        };
        POPOVER.with(|slot| {
            let Some(popup) = slot.get() else { return };
            if popup.isShown() {
                if toggle {
                    popup.close();
                }
            } else {
                let _ = app.emit_to("tray", "tray-open", ());
                popup.showRelativeToRect_ofView_preferredEdge(
                    button.bounds(),
                    &button,
                    NSRectEdge::MinY,
                );
                let menu = popup
                    .contentViewController()
                    .and_then(|c| c.view().window());
                if let (Some(status), Some(menu)) = (button.window(), menu) {
                    watch_outside(status.windowNumber(), menu.windowNumber(), status.frame());
                }
            }
        });
    });
}

/// Open the popover on its settings page, from the chip's own menu.
pub fn open_settings(app: &AppHandle) {
    let app = app.clone();
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(tray) = handle.tray_by_id(super::TRAY_ID) {
            show(&tray, false);
            let _ = handle.emit_to("tray", "tray-show-settings", ());
        }
    });
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    theme: crate::prefs::Theme,
    fit_titles: bool,
    remember_position: bool,
    antigravity_limits: bool,
    copilot_limits: bool,
    budgets: std::collections::BTreeMap<String, f64>,
    providers: Vec<cost_bubble_core::ProviderInfo>,
    provider_overrides: std::collections::BTreeMap<String, cost_bubble_core::ProviderOverride>,
    installed_apps: Vec<String>,
    version: &'static str,
}

#[tauri::command]
pub fn tray_preferences(state: tauri::State<'_, SharedController>) -> Result<Preferences, String> {
    let (
        theme,
        fit_titles,
        remember_position,
        antigravity_limits,
        copilot_limits,
        budgets,
        provider_overrides,
        paths,
        prefix_parents,
    ) = {
        let ctrl = state.0.lock().map_err(|_| "Controller unavailable")?;
        (
            ctrl.prefs.theme,
            ctrl.prefs.fit_titles,
            ctrl.remembers_position(),
            ctrl.prefs.antigravity_limits,
            ctrl.prefs.copilot_limits,
            ctrl.prefs.budgets.clone(),
            ctrl.prefs.provider_overrides.clone(),
            ctrl.paths.clone(),
            ctrl.model_prefix_parents().clone(),
        )
    };
    let providers =
        cost_bubble_core::ProviderRegistry::discover(&paths, &provider_overrides)
            .choices_with_parents(&prefix_parents);
    let installed_apps = paths.installed_apps(crate::platform::macos::app_installed);
    Ok(Preferences {
        theme,
        fit_titles,
        remember_position,
        antigravity_limits,
        copilot_limits,
        budgets,
        providers,
        provider_overrides,
        installed_apps,
        version: env!("CARGO_PKG_VERSION"),
    })
}

#[tauri::command]
pub fn set_budget(app: AppHandle, provider: String, amount: f64) {
    crate::dispatch_action(&app, crate::HudAction::SetBudget(provider, amount));
}

#[tauri::command]
pub fn set_provider_override(
    app: AppHandle,
    provider: String,
    override_cfg: cost_bubble_core::ProviderOverride,
) {
    crate::dispatch_action(
        &app,
        crate::HudAction::SetProviderOverride(provider, override_cfg),
    );
}

#[tauri::command]
pub fn open_chat(app: AppHandle, provider: crate::platform::Provider, id: String, route: Option<String>) {
    let _ = app.run_on_main_thread(dismiss);
    crate::dispatch_action(&app, crate::HudAction::OpenChat(provider, id, route));
}

#[tauri::command]
pub fn tray_height(app: AppHandle, height: u32) {
    let _ = app.run_on_main_thread(move || {
        POPOVER.with(|slot| {
            if let Some(popup) = slot.get() {
                // Four provider rows, both plans and the optional focus action.
                popup.setContentSize(NSSize::new(WIDTH, f64::from(height.clamp(300, 780))));
            }
        });
    });
}

#[tauri::command]
pub fn tray_action(app: AppHandle, action: String) {
    if matches!(action.as_str(), "welcome" | "setup" | "retry_setup" | "menu_only" | "focus_chip") {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            let state = handle.state::<SharedController>();
            let Ok(mut ctrl) = state.0.lock() else { return };
            if action == "welcome" {
                if ctrl.prefs.did_request_accessibility || ctrl.prefs.hud_hidden || ctrl.platform.is_accessibility_trusted() { return; }
                ctrl.prefs.did_request_accessibility = true;
                ctrl.prefs.save();
                drop(ctrl);
                if let Some(tray) = handle.tray_by_id(super::TRAY_ID) {
                    show(&tray, false);
                }
                return;
            }
            if action == "focus_chip" {
                drop(ctrl);
                dismiss();
                if let Some(w) = handle.get_webview_window("pill") {
                    crate::platform::macos::focus_chip(&w);
                }
                return;
            }
            let hide = action == "menu_only";
            if hide != ctrl.prefs.hud_hidden { ctrl.toggle_hud_visible(&handle); }
            if !hide && !ctrl.platform.is_accessibility_trusted() {
                drop(ctrl);
                dismiss();
                crate::platform::macos::access_helper::show_access_helper(&handle);
                // The first request makes macOS list the app, so it only needs switching on.
                crate::dispatch_action(&handle, if action == "retry_setup" {
                    crate::HudAction::OpenAccessibility
                } else {
                    crate::HudAction::RequestAccessibility
                });
            }
        });
        return;
    }
    if matches!(action.as_str(), "dismiss" | "open_accessibility" | "quit") {
        if action == "open_accessibility" {
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                dismiss();
                let untrusted = handle
                    .try_state::<SharedController>()
                    .and_then(|s| s.0.lock().ok().map(|c| !c.platform.is_accessibility_trusted()))
                    .unwrap_or(false);
                if untrusted {
                    crate::platform::macos::access_helper::show_access_helper(&handle);
                }
            });
            super::handle_tray_menu_event(&app, &action);
            return;
        }
        let _ = app.run_on_main_thread(dismiss);
        super::handle_tray_menu_event(&app, &action);
    }
}

#[derive(Serialize)]
struct Row {
    title: String,
    amount: String,
    cost: Option<f64>,
    id: String,
    route: Option<String>,
    opens: bool,
}

#[derive(Serialize)]
struct Group {
    name: &'static str,
    provider: crate::platform::Provider,
    amount: String,
    rows: Vec<Row>,
}

#[derive(Serialize)]
pub struct Snapshot {
    period: String,
    caption: String,
    axis: [String; 3],
    #[serde(rename = "barLabels", skip_serializing_if = "Vec::is_empty")]
    bar_labels: Vec<String>,
    amount: String,
    groups: Vec<Group>,
    hours: Vec<f64>,
    limits: Vec<PlanLimits>,
    #[serde(rename = "inactiveLimits", skip_serializing_if = "Vec::is_empty")]
    inactive_limits: Vec<String>,
    #[serde(rename = "chatgptAvailable")]
    chatgpt_available: bool,
    burn: Burn,
    #[serde(rename = "antigravityLimits")]
    antigravity_limits: bool,
    #[serde(rename = "installedApps")]
    installed_apps: Vec<String>,
    hidden: bool,
    zoom: f64,
}

fn amount(total: &DailyTotal) -> String {
    if total.partial && total.cost.is_some() {
        format!("≥{}", total.display())
    } else {
        total.display()
    }
}

fn group_sessions(
    raw: &HashMap<String, Usage>,
    metadata: HashMap<String, SpendDetail>,
) -> HashMap<String, DailyTotal> {
    let children: HashSet<_> = metadata.values()
        .flat_map(|detail| detail.helpers.iter().flatten().map(|h| &h.id))
        .collect();
    crate::controller::inclusive_report(raw, &metadata).into_iter()
        .filter(|(id, _)| !children.contains(id))
        .map(|(id, usage)| (id, DailyTotal {
            cost: usage.cost,
            partial: usage.partial_cost == Some(true),
        })).collect()
}

fn snapshot(engine: &mut SessionEngine, hidden: bool, zoom: f64) -> Snapshot {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    let daily = engine.daily_activity(now);
    let limits = engine.limits(now);
    snapshot_from_activity(engine, &daily, limits, hidden, zoom)
}

fn snapshot_for_period(
    engine: &mut SessionEngine,
    period: &str,
    hidden: bool,
    zoom: f64,
) -> Snapshot {
    if !matches!(period, "today" | "7d" | "week" | "month" | "all") {
        return snapshot(engine, hidden, zoom);
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    let activity = engine.period_activity(period, now);
    let limits = engine.limits(now);
    build_snapshot(
        engine,
        activity.period,
        activity.caption,
        activity.axis,
        activity.bar_labels,
        &activity.summary,
        &activity.sessions,
        activity.bars,
        activity.total_burn,
        limits,
        hidden,
        zoom,
    )
}

fn snapshot_from_activity(
    engine: &mut SessionEngine, daily: &cost_bubble_core::t3_usage::DailyActivity,
    limits: Vec<PlanLimits>, hidden: bool, zoom: f64,
) -> Snapshot {
    build_snapshot(
        engine,
        "24h".into(),
        "Last 24 hours".into(),
        ["24 h ago".into(), "12 h".into(), "Now".into()],
        Vec::new(),
        &daily.summary,
        &daily.sessions,
        daily.hours.to_vec(),
        daily.total_burn.clone(),
        limits,
        hidden,
        zoom,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_snapshot(
    engine: &mut SessionEngine,
    period: String,
    caption: String,
    axis: [String; 3],
    bar_labels: Vec<String>,
    summary: &cost_bubble_core::DailySummary,
    sessions_by_app: &HashMap<&'static str, HashMap<String, Usage>>,
    hours: Vec<f64>,
    burn: Burn,
    limits: Vec<PlanLimits>,
    hidden: bool,
    zoom: f64,
) -> Snapshot {
    use crate::platform::Provider;
    let mut groups = vec![];
    for app in Provider::ALL {
        let provider = app.as_str();
        let name = app.display_name();
        let raw = &sessions_by_app[provider];
        let metadata = if provider == "claude" || raw.is_empty() {
            HashMap::new()
        } else {
            engine.overview(provider, true)
        };
        let sessions = group_sessions(raw, metadata);
        let route = if provider == "codex" {
            "current"
        } else {
            "new"
        };
        let mut titles = HashMap::new();
        if !sessions.is_empty() {
            for chat in engine.list(provider, route, &sessions.keys().cloned().collect()) {
                titles.insert(chat.id, (chat.title, chat.route));
            }
        }
        let total = app.daily(summary);
        let rows = sessions
            .into_iter()
            .map(|(id, price)| {
                let (title, route) = titles.remove(&id).unwrap_or_default();
                Row {
                    title: if title.trim().is_empty() {
                        format!("Chat {}", id.chars().take(8).collect::<String>())
                    } else {
                        title
                    },
                    amount: amount(&price),
                    cost: price.cost,
                    opens: crate::controller::chat_url(app, &id, route.as_deref()).is_some(),
                    route,
                    id,
                }
            })
            .collect();
        groups.push(Group {
            name,
            provider: app,
            rows,
            amount: total.map(amount).unwrap_or_else(|| "—".into()),
        });
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    let inactive_limits = limits
        .iter()
        .filter(|p| !crate::controller::is_provider_recently_active(&engine.provider_last_seen, &p.provider, now))
        .map(|p| p.provider.clone())
        .collect();
    Snapshot {
        period,
        caption,
        axis,
        bar_labels,
        amount: amount(&summary.total),
        groups,
        hours,
        limits,
        inactive_limits,
        chatgpt_available: super::chatgpt::available(),
        burn,
        antigravity_limits: engine.antigravity_allowed,
        installed_apps: engine.paths.installed_apps(crate::platform::macos::app_installed),
        hidden,
        zoom,
    }
}

#[tauri::command]
pub fn access_status(state: tauri::State<'_, SharedController>) -> Result<(bool, bool, bool), String> {
    let ctrl = state.0.lock().map_err(|_| "Controller unavailable")?;
    Ok((ctrl.platform.is_accessibility_trusted(), ctrl.prefs.hud_hidden, ctrl.panel_visible))
}

#[tauri::command]
pub async fn tray_snapshot(
    state: tauri::State<'_, SharedController>,
    period: Option<String>,
) -> Result<Snapshot, String> {
    let period = period.unwrap_or_else(|| "today".into());
    let (engine, hidden, zoom) = {
        let ctrl = state.0.lock().map_err(|_| "Controller unavailable")?;
        (
            ctrl.engine.clone(),
            ctrl.prefs.hud_hidden,
            ctrl.prefs.zoom(),
        )
    };
    tauri::async_runtime::spawn_blocking(move || {
        crate::controller::read_engine(&engine, |engine| {
            snapshot_for_period(engine, &period, hidden, zoom)
        })
            .ok_or_else(|| "Reader unavailable".to_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use cost_bubble_core::SessionHelper;
    #[test]
    fn four_app_rows_and_hours_share_the_same_exclusive_snapshot() {
        use cost_bubble_core::{AppPaths, t3_usage::APPS};
        let home = tempfile::tempdir().unwrap();
        let mut engine = SessionEngine::new(AppPaths::for_test_home(home.path()), false);
        let mut daily = engine.daily_activity(1_800_000_000.);
        let total = |cost| DailyTotal { cost: Some(cost), partial: false };
        for (i, app) in APPS.into_iter().enumerate() {
            let cost = (i + 1) as f64;
            daily.hours[i] = cost;
            daily.sessions.get_mut(app).unwrap().insert(format!("thread-{i}"), Usage {
                cost: Some(cost), ..Default::default()
            });
        }
        daily.summary = cost_bubble_core::DailySummary {
            codex: Some(total(1.)), claude: Some(total(2.)), antigravity: Some(total(3.)),
            t3code: Some(total(4.)), total: total(10.),
            today_total: None,
        };
        let tray = snapshot_from_activity(&mut engine, &daily, vec![], false, 1.);
        assert_eq!(tray.groups.iter().map(|g| g.name).collect::<Vec<_>>(),
            ["Codex", "Claude Code", "Antigravity", "T3 Code"]);
        assert_eq!(tray.groups[3].amount, "$4.00");
        assert_eq!(tray.amount, "$10.00");
        assert_eq!(tray.groups.iter().flat_map(|g| &g.rows).filter_map(|r| r.cost).sum::<f64>(), 10.);
        assert_eq!(tray.hours.len(), 24);
        assert_eq!(tray.hours.iter().sum::<f64>(), 10.);
    }

    #[test]
    fn sessions_include_unpriced_and_nested_helpers_once() {
        let detail = |ids: &[&str]| SpendDetail {
            helpers: Some(
                ids.iter()
                    .map(|id| SessionHelper {
                        id: id.to_string(),
                        reviewer: false,
                        cost: None,
                        calls: None,
                        role: None,
                        model: None,
                    })
                    .collect(),
            ),
            ..Default::default()
        };
        let usage = |cost| Usage {
            cost,
            ..Default::default()
        };
        let sessions = group_sessions(
            &HashMap::from([
                ("a".into(), usage(Some(1.))),
                ("b".into(), usage(Some(2.))),
                ("c".into(), usage(None)),
            ]),
            HashMap::from([
                ("parent".into(), detail(&["a", "b", "b"])),
                ("a".into(), detail(&["b"])),
            ]),
        );
        assert_eq!(sessions.len(), 2);
        assert_eq!(amount(&sessions["parent"]), "$3.00");
        assert!(sessions["c"].cost.is_none());
    }
}
