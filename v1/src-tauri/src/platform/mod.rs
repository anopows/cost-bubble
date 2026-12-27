use serde::{Deserialize, Serialize};
use tauri::WebviewWindow;

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "linux")]
pub mod linux;

#[cfg(target_os = "windows")]
pub mod windows;

pub(crate) mod routes;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Codex,
    Claude,
    Antigravity,
    T3Code,
}

impl Provider {
    pub const ALL: [Self; 4] = [Self::Codex, Self::Claude, Self::Antigravity, Self::T3Code];

    pub fn daily(self, summary: &cost_bubble_core::DailySummary) -> Option<&cost_bubble_core::DailyTotal> {
        match self {
            Self::Codex => summary.codex.as_ref(),
            Self::Claude => summary.claude.as_ref(),
            Self::Antigravity => summary.antigravity.as_ref(),
            Self::T3Code => summary.t3code.as_ref(),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Provider::Codex => "codex",
            Provider::Claude => "claude",
            Provider::Antigravity => "antigravity",
            Provider::T3Code => cost_bubble_core::t3_sessions::PROVIDER,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
            Self::Antigravity => "Antigravity",
            Self::T3Code => cost_bubble_core::t3_sessions::DISPLAY_NAME,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn is_empty(&self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    pub fn max_x(&self) -> f64 {
        self.x + self.width
    }

    pub fn max_y(&self) -> f64 {
        self.y + self.height
    }

    pub fn mid_y(&self) -> f64 {
        self.y + self.height * 0.5
    }

    pub fn contains(&self, px: f64, py: f64) -> bool {
        px >= self.x && px <= self.max_x() && py >= self.y && py <= self.max_y()
    }

    pub fn inset_by(&self, dx: f64, dy: f64) -> Rect {
        Rect {
            x: self.x + dx,
            y: self.y + dy,
            width: (self.width - 2.0 * dx).max(0.0),
            height: (self.height - 2.0 * dy).max(0.0),
        }
    }

    pub fn outset_by(&self, dx: f64, dy: f64) -> Rect {
        Rect {
            x: self.x - dx,
            y: self.y - dy,
            width: self.width + 2.0 * dx,
            height: self.height + 2.0 * dy,
        }
    }

    pub fn intersects(&self, other: Rect) -> bool {
        !self.is_empty()
            && !other.is_empty()
            && self.x < other.max_x()
            && self.max_x() > other.x
            && self.y < other.max_y()
            && self.max_y() > other.y
    }

    pub fn contains_rect(&self, inner: Rect) -> bool {
        !self.is_empty()
            && !inner.is_empty()
            && self.x <= inner.x
            && self.y <= inner.y
            && self.max_x() >= inner.max_x()
            && self.max_y() >= inner.max_y()
    }
}

#[cfg(target_os = "macos")]
pub fn is_occluded(target: Rect, occluders: &[Rect]) -> bool {
    let padded = target.outset_by(2.0, 2.0);
    occluders.iter().any(|o| o.intersects(padded))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Surface {
    pub provider: Provider,
    pub app_id: String,
    pub frame: Rect,
    pub sidebar_edge: f64,
    #[cfg(target_os = "macos")]
    pub codex_header_gap: Option<Rect>,
    #[cfg(target_os = "macos")]
    pub codex_controls: bool,
    #[cfg(target_os = "macos")]
    pub toolbar_slot: Option<Rect>,
    #[cfg(target_os = "macos")]
    pub composer: Option<Rect>,
    #[cfg(target_os = "macos")]
    pub frontmost: bool,
    #[cfg(target_os = "macos")]
    pub occluders: Vec<Rect>,
    pub route: Option<String>,
    pub screen_visible: Rect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Escape,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerStepOutcome {
    Opened,
    Pending,
    Message(String),
}

pub trait DesktopPlatform: Send {
    fn host_theme(&self) -> crate::prefs::Theme {
        crate::prefs::Theme::Auto
    }
    fn translucent(&self) -> bool {
        true
    }
    fn is_accessibility_trusted(&self) -> bool;
    fn prompt_accessibility(&self);
    fn open_accessibility_settings(&self);
    fn frontmost_surface(&mut self) -> Option<Surface>;
    #[cfg(target_os = "macos")]
    fn composer_bounds(&self) -> Option<Rect>;
    #[cfg(target_os = "macos")]
    fn composer_menu_open(&self) -> bool;
    #[cfg(target_os = "macos")]
    fn window_still_front(&self, app_id: &str) -> bool;
    fn cursor_position(&self) -> Option<(f64, f64)>;
    fn open_deep_link(&self, provider: Provider, url: &str) -> Result<(), String>;
    fn take_deep_link_error(&mut self) -> Option<(Provider, String)> {
        None
    }
    fn try_press_antigravity_sidebar(&self, chat_id: &str) -> bool;
    fn trigger_antigravity_picker(&mut self) -> bool;
    fn step_antigravity_picker(
        &self,
        chat_title: &str,
        title_verified: bool,
        attempt_remaining: u8,
    ) -> PickerStepOutcome;
    fn configure_hud_window(&self, window: &WebviewWindow);
    fn show_hud_window(&self, window: &WebviewWindow);
    fn hide_hud_window(&self, window: &WebviewWindow);
    fn set_hud_window_frame(&self, window: &WebviewWindow, rect: Rect);
    fn sync_outside_click_monitor(
        &mut self,
        active: bool,
        on_click: Box<dyn Fn(f64, f64) + Send + Sync>,
    );
    fn sync_zoom_hotkeys(
        &mut self,
        active: bool,
        on_action: Box<dyn Fn(HotkeyAction) + Send + Sync>,
    );
}

#[cfg(target_os = "macos")]
pub fn create_platform() -> Box<dyn DesktopPlatform> {
    Box::new(macos::MacPlatform::new())
}

#[cfg(target_os = "linux")]
pub fn create_platform() -> Box<dyn DesktopPlatform> {
    Box::new(linux::LinuxPlatform::new())
}

#[cfg(target_os = "windows")]
pub fn create_platform() -> Box<dyn DesktopPlatform> {
    Box::new(windows::WindowsPlatform::new())
}
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub fn create_platform() -> Box<dyn DesktopPlatform> {
    Box::new(StubPlatform)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
struct StubPlatform;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
impl DesktopPlatform for StubPlatform {
    fn is_accessibility_trusted(&self) -> bool {
        true
    }
    fn prompt_accessibility(&self) {}
    fn open_accessibility_settings(&self) {}
    fn frontmost_surface(&mut self) -> Option<Surface> {
        None
    }
    fn cursor_position(&self) -> Option<(f64, f64)> {
        None
    }
    fn open_deep_link(&self, _provider: Provider, _url: &str) -> Result<(), String> {
        Err("Not implemented on this OS yet".to_string())
    }
    fn try_press_antigravity_sidebar(&self, _chat_id: &str) -> bool {
        false
    }
    fn trigger_antigravity_picker(&mut self) -> bool {
        false
    }
    fn step_antigravity_picker(
        &self,
        _chat_title: &str,
        _title_verified: bool,
        _attempt_remaining: u8,
    ) -> PickerStepOutcome {
        PickerStepOutcome::Message("Not implemented on this OS yet".to_string())
    }
    fn configure_hud_window(&self, _window: &WebviewWindow) {}
    fn show_hud_window(&self, window: &WebviewWindow) {
        let _ = window.show();
    }
    fn hide_hud_window(&self, window: &WebviewWindow) {
        let _ = window.hide();
    }
    fn set_hud_window_frame(&self, window: &WebviewWindow, rect: Rect) {
        let _ = window.set_position(tauri::LogicalPosition::new(rect.x, rect.y));
        let _ = window.set_size(tauri::LogicalSize::new(rect.width, rect.height));
    }
    fn sync_outside_click_monitor(
        &mut self,
        _active: bool,
        _on_click: Box<dyn Fn(f64, f64) + Send + Sync>,
    ) {
    }
    fn sync_zoom_hotkeys(
        &mut self,
        _active: bool,
        _on_action: Box<dyn Fn(HotkeyAction) + Send + Sync>,
    ) {
    }
}
