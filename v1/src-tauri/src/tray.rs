#[cfg(target_os = "macos")]
pub mod dropdown;
#[cfg(target_os = "macos")]
pub mod chatgpt;

use cost_bubble_core::DailySummary;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Manager};

use crate::controller::Signals;
use crate::prefs::{SessionOrder, Theme};

#[cfg(target_os = "macos")]
const TRAY_ICON_PNG: &[u8] = include_bytes!("../icons/tray-mac.png");
#[cfg(not(target_os = "macos"))]
const TRAY_ICON_PNG: &[u8] = include_bytes!("../icons/tray-template.png");

pub const TRAY_ID: &str = "cost-bubble-tray";

pub fn build_tray(app: &AppHandle) -> tauri::Result<TrayIcon> {
    let icon = Image::from_bytes(TRAY_ICON_PNG)?;
    let builder = TrayIconBuilder::with_id(TRAY_ID).tooltip("Cost Bubble");
    #[cfg(target_os = "macos")]
    let builder = {
        dropdown::create(app)?;
        builder.icon_templated(icon)
            .show_menu_on_left_click(false)
            .show_menu_on_right_click(false)
            .on_tray_icon_event(dropdown::on_click)
    };
    #[cfg(not(target_os = "macos"))]
    let builder = builder.icon(icon)
        .menu(&build_tray_menu(app, None, &Signals::default(), false, 1.0)?)
        .show_menu_on_left_click(true);

    let tray = builder.build(app)?;
    #[cfg(target_os = "macos")]
    tray.with_inner_tray_icon(|inner| {
        use objc2_app_kit::NSFont;
        use objc2_foundation::{MainThreadMarker, NSSize};

        let Some(mtm) = MainThreadMarker::new() else { return };
        let Some(button) = inner.ns_status_item().and_then(|item| item.button(mtm)) else {
            return;
        };
        // Size in points so AppKit can use the full template on Retina displays.
        if let Some(image) = button.image() {
            image.setSize(NSSize::new(16.0, 16.0));
            button.setImage(Some(&image));
        }
        button.setFont(Some(&NSFont::menuBarFontOfSize(12.0)));
    })?;
    Ok(tray)
}

#[cfg(target_os = "macos")]
fn status_price(cost: Option<f64>, partial: bool) -> String {
    if partial {
        // A lower bound must never round up, including sub-dollar totals.
        return match cost {
            Some(v) if v >= 1.0 => format!("≥${:.0}", v.floor()),
            Some(v) if v >= 0.01 => format!("≥${:.2}", (v * 100.0).floor() / 100.0),
            Some(v) if v > 0.0 => ">$0".into(),
            _ => "—".into(),
        };
    }
    match cost {
        Some(value) if value > 0.0 && value < 1.0 => "<$1".into(),
        Some(value) => format!("${:.0}", value.round()),
        None => "—".to_owned(),
    }
}

#[cfg(not(target_os = "macos"))]
pub fn build_tray_menu(
    app: &AppHandle,
    summary: Option<&DailySummary>,
    signals: &Signals,
    hud_hidden: bool,
    zoom: f64,
) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::new(app)?;

    if let Some(s) = summary {
        let header = MenuItem::with_id(
            app,
            "info_total",
            format!("Last 24 hours   {}", s.total.display()),
            false,
            None::<&str>,
        )?;
        menu.append(&header)?;
        for (id, label, entry) in [
            ("info_codex", "  Codex", s.codex.as_ref()),
            ("info_claude", "  Claude Code", s.claude.as_ref()),
            ("info_agy", "  Antigravity", s.antigravity.as_ref()),
            ("info_t3code", "  T3 Code", s.t3code.as_ref()),
        ] {
            let text = match entry {
                Some(e) if e.cost == Some(0.0) && !e.partial => continue,
                Some(e) => format!("{label}: {}", e.display()),
                None => format!("{label}: unavailable"),
            };
            let item = MenuItem::with_id(app, id, text, false, None::<&str>)?;
            menu.append(&item)?;
        }
        if signals.total_burn.hot {
            let text = format!("High burn rate: ${:.0}/h", signals.total_burn.recent * 4.0);
            menu.append(&MenuItem::with_id(app, "info_burn", text, false, None::<&str>)?)?;
        }
        for plan in &signals.limits {
            let name = if plan.provider == "codex" { "Codex" } else { "Claude Code" };
            let used: Vec<_> = plan.windows.iter().map(|w| format!("{} {}", w.label, w.left())).collect();
            menu.append(&MenuItem::with_id(
                app, format!("info_limits_{}", plan.provider),
                format!("{name} limits: {}", used.join(" · ")), false, None::<&str>,
            )?)?;
        }
        menu.append(&PredefinedMenuItem::separator(app)?)?;
    } else {
        let title = MenuItem::with_id(app, "info_name", "Cost Bubble", false, None::<&str>)?;
        menu.append(&title)?;
        menu.append(&PredefinedMenuItem::separator(app)?)?;
    }

    let toggle = MenuItem::with_id(
        app,
        "toggle_hud",
        if hud_hidden {
            "Show in chat"
        } else {
            "Hide in chat"
        },
        true,
        None::<&str>,
    )?;
    menu.append(&toggle)?;

    let zin = MenuItem::with_id(app, "zoom_in", "Zoom In", true, None::<&str>)?;
    let zout = MenuItem::with_id(app, "zoom_out", "Zoom Out", true, None::<&str>)?;
    let zreset = MenuItem::with_id(
        app,
        "zoom_reset",
        format!("Actual Size ({}%)", (zoom * 100.0).round() as i32),
        true,
        None::<&str>,
    )?;
    menu.append(&zin)?;
    menu.append(&zout)?;
    menu.append(&zreset)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;

    let update = crate::updates::status(app);
    menu.append(&MenuItem::with_id(
        app, "update", update.label(), !update.checking || update.available.is_some(), None::<&str>,
    )?)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Cost Bubble", true, None::<&str>)?;
    menu.append(&quit)?;
    Ok(menu)
}

pub fn update_tray(
    app: &AppHandle,
    summary: Option<&DailySummary>,
    signals: &Signals,
    hud_hidden: bool,
    zoom: f64,
) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let update = crate::updates::status(app);
    let mut tooltip = summary.map_or_else(|| "Cost Bubble".to_string(), |s| {
        let today = s.today_total.as_ref().unwrap_or(&s.total);
        format!("Cost Bubble · Today (since 03:00): {} · Last 24h: {}", today.display(), s.total.display())
    });
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    let alert = signals.alert(now);
    if let Some(text) = &alert {
        tooltip.push_str(&format!(" · {text}"));
    }
    if update.available.is_some() {
        tooltip.push_str(&format!(" · {}", update.label()));
    }
    let _ = tray.set_tooltip(Some(tooltip));
    #[cfg(target_os = "macos")]
    {
        use tauri::Emitter;
        let mut title = summary.map_or_else(String::new, |s| {
            let today = s.today_total.as_ref().unwrap_or(&s.total);
            format!(" {}", status_price(today.cost, today.partial))
        });
        if let Some(text) = &alert {
            title.push_str(&format!(" · {text}"));
        }
        if update.available.is_some() {
            title.push_str(" ↑");
        }
        let _ = tray.set_title(Some(title));
        let _ = app.emit_to("tray", "tray-settings", (hud_hidden, zoom));
        // An open popover must not disagree with the number above it.
        let _ = app.emit_to("tray", "tray-data", ());
    }
    #[cfg(not(target_os = "macos"))]
    if let Ok(menu) = build_tray_menu(app, summary, signals, hud_hidden, zoom) {
        let _ = tray.set_menu(Some(menu));
    }
}

pub struct OptionsMenu {
    pub show_all: bool,
    pub order: SessionOrder,
    pub pinned: bool,
    pub fit_titles: bool,
    pub theme: Theme,
    #[cfg(not(target_os = "macos"))]
    pub antigravity_limits: bool,
    #[cfg(not(target_os = "macos"))]
    pub copilot_limits: bool,
}

pub fn popup_options_menu(app: &AppHandle, options: OptionsMenu) {
    let Some(window) = app.get_webview_window("pill") else {
        return;
    };
    // Checkmarks show the current state. Labels never change meaning.
    let build = || -> tauri::Result<Menu<tauri::Wry>> {
        let menu = Menu::new(app)?;
        let check = |id: &str, label: &str, on: bool, key: Option<&str>| {
            CheckMenuItem::with_id(app, id, label, true, on, key)
        };
        let item = |id: &str, label: &str| MenuItem::with_id(app, id, label, true, None::<&str>);
        menu.append(&check("opt_pin", "Keep open", options.pinned, None)?)?;
        let sort = Submenu::new(app, "Sort chats", true)?;
        for (order, id, label) in SessionOrder::ALL {
            sort.append(&check(id, label, options.order == order, None)?)?;
        }
        sort.append(&PredefinedMenuItem::separator(app)?)?;
        sort.append(&check("opt_history", "Include older chats", options.show_all, None)?)?;
        menu.append(&sort)?;
        let size = Submenu::new(app, "Size", true)?;
        for (id, label) in [("zoom_in", "Larger"), ("zoom_out", "Smaller"), ("zoom_reset", "Actual size")] {
            size.append(&item(id, label)?)?;
        }
        size.append(&PredefinedMenuItem::separator(app)?)?;
        size.append(&check("opt_fit", "Fit chat titles", options.fit_titles, None)?)?;
        menu.append(&size)?;
        #[cfg(not(target_os = "macos"))]
        {
            let appearance = Submenu::new(app, "Appearance", true)?;
            for (value, id, label) in [
                (Theme::Auto, "theme_auto", "Automatic"),
                (Theme::Light, "theme_light", "Light"),
                (Theme::Dark, "theme_dark", "Dark"),
            ] {
                appearance.append(&check(id, label, options.theme == value, None)?)?;
            }
            menu.append(&appearance)?;
            menu.append(&check("opt_antigravity_limits", "Read limits from the Antigravity app", options.antigravity_limits, None)?)?;
            menu.append(&check("opt_copilot_limits", "Read limits from GitHub Copilot", options.copilot_limits, None)?)?;
            menu.append(&item("opt_reset_pos", "Reset position and width")?)?;
        }
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        #[cfg(target_os = "macos")]
        menu.append(&item("opt_settings", "Settings…")?)?;
        menu.append(&item("toggle_hud", "Hide in chat")?)?;
        Ok(menu)
    };
    let Ok(menu) = build() else { return };
    #[cfg(target_os = "macos")]
    let _ = options.theme;
    let _ = window.popup_menu(&menu);
}

pub fn handle_tray_menu_event(app: &AppHandle, id: &str) {
    match id {
        "theme_auto" => crate::dispatch_action(app, crate::HudAction::SetTheme(Theme::Auto)),
        "theme_light" => crate::dispatch_action(app, crate::HudAction::SetTheme(Theme::Light)),
        "theme_dark" => crate::dispatch_action(app, crate::HudAction::SetTheme(Theme::Dark)),
        "toggle_hud" => crate::dispatch_action(app, crate::HudAction::ToggleHudVisible),
        "zoom_in" => crate::dispatch_action(app, crate::HudAction::ZoomStep(1)),
        "zoom_out" => crate::dispatch_action(app, crate::HudAction::ZoomStep(-1)),
        "zoom_reset" => crate::dispatch_action(app, crate::HudAction::ZoomReset),
        "open_accessibility" => crate::dispatch_action(app, crate::HudAction::OpenAccessibility),
        "opt_history" => crate::dispatch_action(app, crate::HudAction::ToggleHistory),
        "opt_antigravity_limits" => crate::dispatch_action(app, crate::HudAction::ToggleAntigravityLimits),
        "opt_copilot_limits" => crate::dispatch_action(app, crate::HudAction::ToggleCopilotLimits),
        "opt_pin" => crate::dispatch_action(app, crate::HudAction::TogglePin),
        "opt_fit" => crate::dispatch_action(app, crate::HudAction::ToggleFit),
        #[cfg(target_os = "macos")]
        "opt_settings" => dropdown::open_settings(app),
        "opt_reset_pos" => crate::dispatch_action(app, crate::HudAction::ResetPosition),
        "update" => crate::updates::update_action(app.clone()),
        "quit" => app.exit(0),
        _ => {
            if let Some((order, ..)) = SessionOrder::ALL.into_iter().find(|(_, key, _)| *key == id) {
                crate::dispatch_action(app, crate::HudAction::SetOrder(order));
            }
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn status_price_rounds_to_whole_dollars() {
    assert_eq!(status_price(None, false), "—");
    assert_eq!(status_price(Some(0.0), false), "$0");
    assert_eq!(status_price(Some(0.49), false), "<$1");
    assert_eq!(status_price(Some(88.30), false), "$88");
    assert_eq!(status_price(Some(88.50), false), "$89");
    assert_eq!(status_price(Some(99.99), false), "$100");
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn partial_status_never_rounds_up() {
    assert_eq!(status_price(Some(0.0), true), "—");
    assert_eq!(status_price(Some(0.008), true), ">$0");
    assert_eq!(status_price(Some(0.498), true), "≥$0.49");
    assert_eq!(status_price(Some(88.99), true), "≥$88");
}
