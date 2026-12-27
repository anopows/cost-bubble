mod controller;
mod platform;
mod prefs;
mod tray;
mod updates;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use controller::{HudController, RowPart};
use tauri::{AppHandle, Manager, State};

pub struct SharedController(pub Arc<Mutex<HudController>>);

#[derive(Debug, Clone)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub enum HudAction {
    Tick,
    RefreshTray,
    RefreshAfterPrefs,
    FrontendReady(String),
    ClickRow(String, RowPart),
    HoverRow(Option<String>),
    ClickSubagent(String),
    DismissDetail,
    GlobalClick(f64, f64),
    SetTheme(prefs::Theme),
    ToggleOrder,
    SetOrder(prefs::SessionOrder),
    SetBudget(String, f64),
    SetProviderOverride(String, cost_bubble_core::ProviderOverride),
    ToggleAntigravityLimits,
    ToggleCopilotLimits,
    OpenChat(platform::Provider, String, Option<String>),
    ToggleHistory,
    TogglePin,
    ToggleFit,
    ZoomStep(i32),
    ZoomReset,
    #[cfg(target_os = "macos")]
    ToggleRememberPosition,
    ResetPosition,
    ToggleHudVisible,
    OpenOptionsMenu,
    CloseList,
    Escape,
    OpenAccessibility,
    RequestAccessibility,
    StartDrag,
    MoveDrag,
    EndDrag,
    StartResize,
    MoveResize,
    EndResize,
    ReportDetailHeight(f64),
}

pub fn dispatch_action(app: &AppHandle, action: HudAction) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(state) = handle.try_state::<SharedController>() else {
            return;
        };
        let Ok(mut ctrl) = state.0.lock() else {
            return;
        };
        match action {
            HudAction::Tick => ctrl.tick(&handle),
            HudAction::RefreshTray => ctrl.update_tray_ui(&handle),
            HudAction::RefreshAfterPrefs => ctrl.refresh_after_prefs(&handle),
            HudAction::FrontendReady(label) => ctrl.reemit_state(&handle, &label),
            HudAction::ClickRow(row_id, part) => ctrl.on_click_row(&handle, row_id, part),
            HudAction::HoverRow(row_id) => ctrl.on_hover_row(&handle, row_id),
            HudAction::ClickSubagent(id) => ctrl.on_click_subagent(&handle, id),
            HudAction::DismissDetail => ctrl.dismiss_locked_detail(&handle),
            HudAction::GlobalClick(x, y) => ctrl.on_global_click(&handle, x, y),
            HudAction::SetTheme(theme) => ctrl.set_theme(&handle, theme),
            HudAction::ToggleOrder => ctrl.toggle_order(&handle),
            HudAction::SetOrder(order) => ctrl.set_order(&handle, order),
            HudAction::ToggleAntigravityLimits => ctrl.toggle_antigravity_limits(&handle),
            HudAction::ToggleCopilotLimits => ctrl.toggle_copilot_limits(&handle),
            HudAction::SetBudget(app, amount) => ctrl.set_budget(&handle, &app, amount),
            HudAction::SetProviderOverride(provider, override_cfg) => {
                ctrl.set_provider_override(&handle, provider, override_cfg)
            }
            HudAction::OpenChat(provider, id, route) => {
                if let Some(url) = controller::chat_url(provider, &id, route.as_deref()) {
                    let _ = ctrl.platform.open_deep_link(provider, &url);
                }
            }
            HudAction::ToggleHistory => ctrl.toggle_history(&handle),
            HudAction::TogglePin => ctrl.toggle_pin(&handle),
            HudAction::ToggleFit => ctrl.toggle_fit(&handle),
            HudAction::ZoomStep(delta) => ctrl.change_zoom(&handle, delta),
            HudAction::ZoomReset => ctrl.zoom_reset(&handle),
            #[cfg(target_os = "macos")]
            HudAction::ToggleRememberPosition => ctrl.toggle_remember_position(&handle),
            HudAction::ResetPosition => ctrl.reset_position(&handle),
            HudAction::ToggleHudVisible => ctrl.toggle_hud_visible(&handle),
            HudAction::OpenOptionsMenu => {
                // AppKit runs a nested event loop while tracking the menu. Callbacks
                // on this same thread must be able to lock the controller again.
                let Some(options) = ctrl.begin_options_menu(&handle) else {
                    return;
                };
                drop(ctrl);
                tray::popup_options_menu(&handle, options);
                if let Ok(mut ctrl) = state.0.lock() {
                    ctrl.end_options_menu(&handle);
                }
            }
            HudAction::CloseList => ctrl.close_list(&handle),
            HudAction::Escape => ctrl.handle_escape(&handle),
            HudAction::RequestAccessibility => ctrl.platform.prompt_accessibility(),
            HudAction::OpenAccessibility => ctrl.platform.open_accessibility_settings(),
            HudAction::StartDrag => ctrl.start_drag(&handle),
            HudAction::MoveDrag => ctrl.move_drag(&handle),
            HudAction::EndDrag => ctrl.end_drag(&handle),
            HudAction::StartResize => ctrl.start_resize(),
            HudAction::MoveResize => ctrl.move_resize(&handle),
            HudAction::EndResize => ctrl.end_resize(&handle),
            HudAction::ReportDetailHeight(h) => ctrl.on_report_detail_height(&handle, h),
        }
    });
}

#[tauri::command]
fn frontend_ready(app: AppHandle, label: String) {
    dispatch_action(&app, HudAction::FrontendReady(label));
}

#[tauri::command]
fn click_row(app: AppHandle, row_id: String, part: RowPart) {
    dispatch_action(&app, HudAction::ClickRow(row_id, part));
}

#[tauri::command]
fn hover_row(app: AppHandle, row_id: Option<String>) {
    dispatch_action(&app, HudAction::HoverRow(row_id));
}

#[tauri::command]
fn click_subagent(app: AppHandle, sub_id: String) {
    dispatch_action(&app, HudAction::ClickSubagent(sub_id));
}

#[tauri::command]
fn dismiss_detail(app: AppHandle) {
    dispatch_action(&app, HudAction::DismissDetail);
}

#[tauri::command]
fn hud_command(app: AppHandle, cmd: String, value: Option<f64>) {
    let action = match cmd.as_str() {
        "toggle_order" => HudAction::ToggleOrder,
        "toggle_history" => HudAction::ToggleHistory,
        "toggle_pin" => HudAction::TogglePin,
        "toggle_fit" => HudAction::ToggleFit,
        "toggle_antigravity_limits" => HudAction::ToggleAntigravityLimits,
        "toggle_copilot_limits" => HudAction::ToggleCopilotLimits,
        "theme_auto" => HudAction::SetTheme(prefs::Theme::Auto),
        "theme_light" => HudAction::SetTheme(prefs::Theme::Light),
        "theme_dark" => HudAction::SetTheme(prefs::Theme::Dark),
        #[cfg(target_os = "macos")]
        "toggle_remember_position" => HudAction::ToggleRememberPosition,
        "zoom_step" => HudAction::ZoomStep(value.unwrap_or(0.0) as i32),
        "zoom_reset" => HudAction::ZoomReset,
        "reset_position" => HudAction::ResetPosition,
        "toggle_hud_visible" => HudAction::ToggleHudVisible,
        "open_options" => HudAction::OpenOptionsMenu,
        "close_list" => HudAction::CloseList,
        "escape" => HudAction::Escape,
        "start_drag" => HudAction::StartDrag,
        "move_drag" => HudAction::MoveDrag,
        "end_drag" => HudAction::EndDrag,
        "start_resize" => HudAction::StartResize,
        "move_resize" => HudAction::MoveResize,
        "end_resize" => HudAction::EndResize,
        "detail_height" => HudAction::ReportDetailHeight(value.unwrap_or(0.0)),
        _ => return,
    };
    dispatch_action(&app, action);
}

#[tauri::command]
fn check_bundle(state: State<'_, SharedController>) -> bool {
    state
        .0
        .lock()
        .ok()
        .and_then(|ctrl| ctrl.engine.lock().ok().map(|e| e.check_bundle()))
        .unwrap_or(false)
}

pub fn run() {
    // Support `--check-bundle` CLI self-check matching the v0.3 macOS release verification contract.
    if std::env::args().skip(1).any(|a| a == "--check-bundle") {
        let engine = cost_bubble_core::SessionEngine::new(cost_bubble_core::AppPaths::system(), false);
        std::process::exit(if engine.check_bundle() { 0 } else { 1 });
    }

    #[cfg(target_os = "macos")]
    updates::restart_after_update();

    tauri::Builder::default()
        .manage(Mutex::new(updates::Status::default()))
        .on_menu_event(|app, event| {
            tray::handle_tray_menu_event(app, event.id().as_ref());
        })
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let platform = platform::create_platform();
            let ctrl = HudController::new(platform);
            ctrl.configure_windows(app.handle());
            let shared = Arc::new(Mutex::new(ctrl));
            app.manage(SharedController(Arc::clone(&shared)));
            let _ = tray::build_tray(app.handle())?;
            updates::start(app.handle());

            // Keep full reads at 120 ms. While tracking a composer,
            // sample its cached AX frame in between, with no queued backlog.
            let handle = app.handle().clone();
            let tick_pending = Arc::new(AtomicBool::new(false));
            let following = Arc::new(AtomicBool::new(false));
            thread::spawn(move || loop {
                if tick_pending
                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                    .is_ok()
                {
                    let h = handle.clone();
                    let flag = Arc::clone(&tick_pending);
                    let tracking = Arc::clone(&following);
                    let res = handle.run_on_main_thread(move || {
                        if let Some(state) = h.try_state::<SharedController>() {
                            if let Ok(mut ctrl) = state.0.lock() {
                                tracking.store(ctrl.poll(&h), Ordering::Relaxed);
                            }
                        }
                        flag.store(false, Ordering::SeqCst);
                    });
                    if res.is_err() {
                        tick_pending.store(false, Ordering::SeqCst);
                    }
                }
                let interval = if following.load(Ordering::Relaxed) { 30 } else { 120 };
                thread::sleep(Duration::from_millis(interval));
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            frontend_ready,
            click_row,
            hover_row,
            click_subagent,
            dismiss_detail,
            hud_command,
            check_bundle,
            updates::update_action,
            #[cfg(target_os = "macos")]
            updates::install_update,
            updates::update_status,
            #[cfg(target_os = "macos")]
            tray::dropdown::tray_snapshot,
            #[cfg(target_os = "macos")]
            tray::chatgpt::chatgpt_quota,
            #[cfg(target_os = "macos")]
            tray::dropdown::access_status,
            #[cfg(target_os = "macos")]
            tray::dropdown::tray_action,
            #[cfg(target_os = "macos")]
            tray::dropdown::tray_height,
            #[cfg(target_os = "macos")]
            tray::dropdown::tray_preferences,
            #[cfg(target_os = "macos")]
            tray::dropdown::set_budget,
            #[cfg(target_os = "macos")]
            tray::dropdown::set_provider_override,
            #[cfg(target_os = "macos")]
            tray::dropdown::open_chat,
            #[cfg(target_os = "macos")]
            platform::macos::access_helper::app_bundle_info,
            #[cfg(target_os = "macos")]
            platform::macos::access_helper::reveal_app_in_finder,
            #[cfg(target_os = "macos")]
            platform::macos::access_helper::open_accessibility_settings,
            #[cfg(target_os = "macos")]
            platform::macos::access_helper::set_drag_card_rect,
            #[cfg(target_os = "macos")]
            platform::macos::access_helper::close_access_helper,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Cost Bubble");
}
