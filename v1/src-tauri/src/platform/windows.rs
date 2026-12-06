mod accessibility;
mod input;

use super::{DesktopPlatform, HotkeyAction, PickerStepOutcome, Provider, Rect, Surface};
use crate::prefs::Theme;
use accessibility::{Action, Inspection, Worker};
use input::Listener;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::WebviewWindow;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::{
    DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
struct Target {
    window: isize,
    pid: u32,
    provider: Provider,
    title: String,
    bounds: RECT,
    dpi: u32,
}

impl Target {
    fn hwnd(&self) -> HWND {
        HWND(self.window as _)
    }
    fn foreground(&self) -> bool {
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(self.hwnd(), Some(&mut pid));
            GetForegroundWindow() == self.hwnd() && pid == self.pid
        }
    }
}

fn provider(exe: &str) -> Option<Provider> {
    match exe
        .rsplit(['/', '\\'])
        .next()?
        .to_ascii_lowercase()
        .as_str()
    {
        "codex.exe" | "chatgpt.exe" => Some(Provider::Codex),
        "claude.exe" | "claude-desktop.exe" => Some(Provider::Claude),
        "antigravity.exe" => Some(Provider::Antigravity),
        _ => None,
    }
}

fn cursor(pt: POINT, dpi: u32) -> (f64, f64) {
    let scale = dpi as f64 / 96.;
    (pt.x as f64 / scale, pt.y as f64 / scale)
}

fn rect(r: RECT, dpi: u32) -> Rect {
    let scale = dpi as f64 / 96.;
    Rect {
        x: r.left as f64 / scale,
        y: r.top as f64 / scale,
        width: (r.right - r.left) as f64 / scale,
        height: (r.bottom - r.top) as f64 / scale,
    }
}

unsafe fn target() -> Option<(Target, RECT)> {
    let hwnd = GetForegroundWindow();
    if hwnd.is_invalid() || IsIconic(hwnd).as_bool() {
        return None;
    }
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut exe = [0u16; 32768];
    let mut len = exe.len() as u32;
    let path = QueryFullProcessImageNameW(
        process,
        PROCESS_NAME_WIN32,
        PWSTR(exe.as_mut_ptr()),
        &mut len,
    );
    let _ = CloseHandle(process);
    path.ok()?;
    let provider = provider(&String::from_utf16_lossy(&exe[..len as usize]))?;
    let mut bounds = RECT::default();
    GetWindowRect(hwnd, &mut bounds).ok()?;
    let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !GetMonitorInfoW(monitor, &mut info).as_bool() {
        return None;
    }
    let mut dx = 0;
    let mut dy = 0;
    let dpi = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() && dx > 0 {
        dx
    } else {
        GetDpiForWindow(hwnd).max(96)
    };
    let mut title = [0u16; 1024];
    let len = GetWindowTextW(hwnd, &mut title) as usize;
    Some((
        Target {
            window: hwnd.0 as isize,
            pid,
            provider,
            title: String::from_utf16_lossy(&title[..len]),
            bounds,
            dpi,
        },
        info.rcWork,
    ))
}

unsafe fn theme(t: &Target) -> Theme {
    // Sample the provider's exposed right-hand content, away from the HUD and caption controls.
    let dc = GetDC(None);
    if dc.is_invalid() {
        return Theme::Auto;
    }
    let mut light = 0;
    let mut dark = 0;
    for dy in [62, 91, 120] {
        let pt = POINT {
            x: t.bounds.right - (36 * t.dpi / 96) as i32,
            y: t.bounds.top + (dy * t.dpi / 96) as i32,
        };
        if GetAncestor(WindowFromPoint(pt), GA_ROOT) != t.hwnd() {
            continue;
        }
        let c = GetPixel(dc, pt.x, pt.y).0;
        if c == u32::MAX {
            continue;
        }
        let lum = (54 * (c & 255) + 183 * ((c >> 8) & 255) + 19 * ((c >> 16) & 255)) / 256;
        light += usize::from(lum >= 165);
        dark += usize::from(lum <= 90);
    }
    ReleaseDC(None, dc);
    if light >= 2 {
        Theme::Light
    } else if dark >= 2 {
        Theme::Dark
    } else {
        Theme::Auto
    }
}

unsafe extern "system" fn no_activate(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(no_activate), id);
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

pub struct WindowsPlatform {
    dpi: Arc<AtomicU32>,
    worker: Worker,
    current: Option<Target>,
    inspection: Inspection,
    busy: bool,
    next_probe: Instant,
    theme: Theme,
    clicks: Option<Listener>,
    keys: Option<Listener>,
}

impl WindowsPlatform {
    pub fn new() -> Self {
        Self {
            dpi: Arc::new(AtomicU32::new(96)),
            worker: Worker::new(),
            current: None,
            inspection: Inspection::default(),
            busy: false,
            next_probe: Instant::now(),
            theme: Theme::Auto,
            clicks: None,
            keys: None,
        }
    }

    fn invoke_control(&self, action: Action) -> bool {
        self.current
            .as_ref()
            .is_some_and(|t| t.provider == Provider::Antigravity && self.worker.invoke(t, action))
    }
}

impl DesktopPlatform for WindowsPlatform {
    fn host_theme(&self) -> Theme {
        self.theme
    }
    fn is_accessibility_trusted(&self) -> bool {
        true
    }
    fn prompt_accessibility(&self) {}
    fn open_accessibility_settings(&self) {}

    fn frontmost_surface(&mut self) -> Option<Surface> {
        let active = unsafe { target() };
        let next = active.as_ref().map(|(t, _)| t);
        if next != self.current.as_ref() {
            self.inspection = Inspection::default();
            self.next_probe = Instant::now();
            self.current = next.cloned();
        }
        for (probe, result) in self.worker.results.try_iter() {
            self.busy = false;
            if self.current.as_ref() == Some(&probe) {
                self.inspection = result;
            }
        }
        let (target, work) = active?;
        self.dpi.store(target.dpi, Ordering::Relaxed);
        let frame = rect(target.bounds, target.dpi);
        if frame.width < 300. {
            return None;
        }
        if !self.busy && Instant::now() >= self.next_probe {
            self.theme = unsafe { theme(&target) };
            self.busy = self.worker.inspect(target.clone());
            self.next_probe = Instant::now() + Duration::from_millis(900);
        }
        Some(Surface {
            provider: target.provider,
            app_id: format!("windows.{}", target.provider.as_str()),
            frame,
            screen_visible: rect(work, target.dpi),
            route: self.inspection.route.clone(),
            sidebar_edge: self
                .inspection
                .sidebar_right
                .map_or(frame.x + 260., |r| r as f64 * 96. / target.dpi as f64),
        })
    }

    fn cursor_position(&self) -> Option<(f64, f64)> {
        let mut pt = POINT::default();
        unsafe {
            GetCursorPos(&mut pt).ok()?;
        }
        Some(cursor(pt, self.dpi.load(Ordering::Relaxed)))
    }
    fn open_deep_link(&self, provider: Provider, url: &str) -> Result<(), String> {
        let prefix = match provider {
            Provider::Codex => "codex://threads/",
            Provider::Claude => "claude://claude.ai/epitaxy/local_",
            _ => return Err("Unsupported chat link".into()),
        };
        if !url
            .strip_prefix(prefix)
            .is_some_and(|s| uuid::Uuid::parse_str(s).is_ok())
        {
            return Err("Invalid chat link".into());
        }
        let url: Vec<u16> = url.encode_utf16().chain(Some(0)).collect();
        let status = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(url.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if status.0 as isize > 32 {
            Ok(())
        } else {
            Err(format!(
                "Windows could not open the {} link ({})",
                provider.as_str(),
                status.0 as isize
            ))
        }
    }
    fn try_press_antigravity_sidebar(&self, id: &str) -> bool {
        self.invoke_control(Action::Link(id.into()))
    }
    fn trigger_antigravity_picker(&mut self) -> bool {
        let opened = self.invoke_control(Action::Picker);
        if opened {
            self.next_probe = Instant::now();
        }
        opened
    }
    fn step_antigravity_picker(
        &self,
        title: &str,
        verified: bool,
        remaining: u8,
    ) -> PickerStepOutcome {
        if verified && self.invoke_control(Action::Choice(title.into())) {
            PickerStepOutcome::Opened
        } else if remaining > 0 {
            PickerStepOutcome::Pending
        } else {
            PickerStepOutcome::Message("Select the conversation in the Antigravity picker".into())
        }
    }

    fn configure_hud_window(&self, win: &WebviewWindow) {
        let _ = win.set_shadow(false);
        let _ = win.set_focusable(false);
        if let Ok(h) = win.hwnd() {
            unsafe {
                let hwnd = HWND(h.0);
                let old = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                SetWindowLongPtrW(
                    hwnd,
                    GWL_EXSTYLE,
                    (old | (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) as isize)
                        & !(WS_EX_APPWINDOW.0 as isize),
                );
                let _ = SetWindowSubclass(hwnd, Some(no_activate), 1, 0);
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED,
                );
            }
        }
    }
    fn show_hud_window(&self, win: &WebviewWindow) {
        if let Ok(h) = win.hwnd() {
            unsafe {
                let _ = ShowWindow(HWND(h.0), SW_SHOWNOACTIVATE);
            }
        }
    }
    fn hide_hud_window(&self, win: &WebviewWindow) {
        // Pair native show/hide. Tao's visibility flag does not track ShowWindow calls.
        if let Ok(h) = win.hwnd() {
            unsafe {
                let _ = ShowWindow(HWND(h.0), SW_HIDE);
            }
        }
    }
    fn set_hud_window_frame(&self, win: &WebviewWindow, r: Rect) {
        let scale = self.dpi.load(Ordering::Relaxed) as f64 / 96.;
        let px = |v: f64| (v * scale).round() as i32;
        if let Ok(h) = win.hwnd() {
            unsafe {
                let _ = SetWindowPos(
                    HWND(h.0),
                    Some(HWND_TOPMOST),
                    px(r.x),
                    px(r.y),
                    px(r.width),
                    px(r.height),
                    SWP_NOACTIVATE,
                );
            }
        }
    }
    fn sync_outside_click_monitor(
        &mut self,
        active: bool,
        cb: Box<dyn Fn(f64, f64) + Send + Sync>,
    ) {
        self.clicks = if active {
            Listener::clicks(self.dpi.clone(), cb)
        } else {
            None
        };
    }
    fn sync_zoom_hotkeys(&mut self, active: bool, cb: Box<dyn Fn(HotkeyAction) + Send + Sync>) {
        self.keys = if active { Listener::keys(cb) } else { None };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_only_desktop_executables() {
        assert_eq!(provider(r"C:\Apps\Claude.exe"), Some(Provider::Claude));
        assert_eq!(provider("CODEX.EXE"), Some(Provider::Codex));
        assert_eq!(provider("Antigravity.exe"), Some(Provider::Antigravity));
        assert_eq!(provider(r"C:\Codex\msedge.exe"), None);
        assert_eq!(provider("claude-helper.exe"), None);
    }
    #[test]
    fn signed_coordinates_round_trip_at_mixed_dpi() {
        let r = rect(
            RECT {
                left: -1920,
                top: -150,
                right: -420,
                bottom: 900,
            },
            144,
        );
        assert_eq!(r.x, -1280.);
        assert_eq!(r.width, 1000.);
        assert_eq!(cursor(POINT { x: -750, y: 90 }, 144), (-500., 60.));
    }
}
