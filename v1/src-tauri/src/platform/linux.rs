use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use dbus::blocking::stdintf::org_freedesktop_dbus::Properties;
use dbus::blocking::Connection as DbusConnection;
use gtk::prelude::*;
use tauri::WebviewWindow;
use x11rb::connection::Connection as X11Connection;
use x11rb::protocol::xinput::{ConnectionExt as _, Device, EventMask, XIEventMask};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt, GrabMode, KeyButMask, ModMask, Window,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

use crate::prefs::Theme;

use super::routes::{fallback_route, parse_url_route};
use super::{DesktopPlatform, HotkeyAction, PickerStepOutcome, Provider, Rect, Surface};

const DEFAULT_SIDEBAR_WIDTH: f64 = 260.0;

struct X11Atoms {
    net_active_window: Atom,
    net_wm_pid: Atom,
    net_wm_name: Atom,
    net_workarea: Atom,
    utf8_string: Atom,
}

struct X11State {
    conn: RustConnection,
    root: Window,
    screen_width: f64,
    screen_height: f64,
    atoms: X11Atoms,
}

impl X11State {
    fn connect() -> Option<Self> {
        let (conn, screen_num) = RustConnection::connect(None).ok()?;
        let screen = conn.setup().roots.get(screen_num)?;
        let root = screen.root;
        let screen_width = screen.width_in_pixels as f64;
        let screen_height = screen.height_in_pixels as f64;

        let intern = |name: &[u8]| -> Option<Atom> {
            conn.intern_atom(false, name)
                .ok()?
                .reply()
                .ok()
                .map(|r| r.atom)
        };
        let atoms = X11Atoms {
            net_active_window: intern(b"_NET_ACTIVE_WINDOW")?,
            net_wm_pid: intern(b"_NET_WM_PID")?,
            net_wm_name: intern(b"_NET_WM_NAME")?,
            net_workarea: intern(b"_NET_WORKAREA")?,
            utf8_string: intern(b"UTF8_STRING")?,
        };
        Some(Self {
            conn,
            root,
            screen_width,
            screen_height,
            atoms,
        })
    }

    fn active_window(&self) -> Option<Window> {
        let reply = self
            .conn
            .get_property(
                false,
                self.root,
                self.atoms.net_active_window,
                AtomEnum::WINDOW,
                0,
                1,
            )
            .ok()?
            .reply()
            .ok()?;
        let win = reply.value32()?.next()?;
        if win == 0 {
            None
        } else {
            Some(win)
        }
    }

    fn chrome_theme(&self, win: Window, width: f64, scale: f64) -> Theme {
        use x11rb::protocol::xproto::{ImageFormat, ImageOrder, VisualClass};

        // Sample only three single pixels along the provider's top edge, above
        // the default HUD position. Never read or retain a screenshot.
        let setup = self.conn.setup();
        let mut light = 0;
        let mut dark = 0;
        for fraction in [0.15, 0.55, 0.85] {
            let Ok(cookie) = self.conn.get_image(
                ImageFormat::Z_PIXMAP,
                win,
                (width * fraction) as i16,
                (4.0 * scale) as i16,
                1,
                1,
                u32::MAX,
            ) else {
                continue;
            };
            let Ok(image) = cookie.reply() else { continue };
            let Some(visual) = setup
                .roots
                .iter()
                .flat_map(|s| &s.allowed_depths)
                .flat_map(|d| &d.visuals)
                .find(|v| v.visual_id == image.visual)
            else {
                continue;
            };
            let Some(format) = setup.pixmap_formats.iter().find(|f| f.depth == image.depth) else {
                continue;
            };
            let bytes = usize::from(format.bits_per_pixel.div_ceil(8));
            if visual.class != VisualClass::TRUE_COLOR || bytes > 4 || bytes > image.data.len() {
                continue;
            }
            let pixel = image.data[..bytes]
                .iter()
                .enumerate()
                .fold(0u32, |value, (i, &b)| {
                    let index = if setup.image_byte_order == ImageOrder::LSB_FIRST {
                        i
                    } else {
                        bytes - i - 1
                    };
                    value | (u32::from(b) << (8 * index))
                });
            let channel = |mask: u32| f64::from(pixel & mask) / f64::from(mask);
            let luma = 0.2126 * channel(visual.red_mask)
                + 0.7152 * channel(visual.green_mask)
                + 0.0722 * channel(visual.blue_mask);
            if luma > 0.68 {
                light += 1;
            }
            if luma < 0.32 {
                dark += 1;
            }
        }
        if light >= 2 {
            Theme::Light
        } else if dark >= 2 {
            Theme::Dark
        } else {
            Theme::Auto
        }
    }

    fn window_pid(&self, win: Window) -> Option<i32> {
        let reply = self
            .conn
            .get_property(false, win, self.atoms.net_wm_pid, AtomEnum::CARDINAL, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        let pid = reply.value32()?.next()?;
        i32::try_from(pid).ok()
    }

    fn window_wm_class(&self, win: Window) -> String {
        let Ok(cookie) =
            self.conn
                .get_property(false, win, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 128)
        else {
            return String::new();
        };
        let Ok(reply) = cookie.reply() else {
            return String::new();
        };
        String::from_utf8_lossy(&reply.value)
            .replace('\0', " ")
            .trim()
            .to_string()
    }

    fn window_title(&self, win: Window) -> String {
        if let Ok(cookie) = self.conn.get_property(
            false,
            win,
            self.atoms.net_wm_name,
            self.atoms.utf8_string,
            0,
            256,
        ) {
            if let Ok(reply) = cookie.reply() {
                if !reply.value.is_empty() {
                    return String::from_utf8_lossy(&reply.value).trim().to_string();
                }
            }
        }
        if let Ok(cookie) =
            self.conn
                .get_property(false, win, AtomEnum::WM_NAME, AtomEnum::STRING, 0, 256)
        {
            if let Ok(reply) = cookie.reply() {
                return String::from_utf8_lossy(&reply.value).trim().to_string();
            }
        }
        String::new()
    }

    fn window_frame(&self, win: Window) -> Option<Rect> {
        let geom = self.conn.get_geometry(win).ok()?.reply().ok()?;
        let trans = self
            .conn
            .translate_coordinates(win, self.root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        Some(Rect {
            x: trans.dst_x as f64,
            y: trans.dst_y as f64,
            width: geom.width as f64,
            height: geom.height as f64,
        })
    }

    fn workarea(&self) -> Rect {
        if let Ok(cookie) = self.conn.get_property(
            false,
            self.root,
            self.atoms.net_workarea,
            AtomEnum::CARDINAL,
            0,
            4,
        ) {
            if let Ok(reply) = cookie.reply() {
                if let Some(mut vals) = reply.value32() {
                    if let (Some(x), Some(y), Some(w), Some(h)) =
                        (vals.next(), vals.next(), vals.next(), vals.next())
                    {
                        if w > 0 && h > 0 {
                            return Rect {
                                x: x as f64,
                                y: y as f64,
                                width: w as f64,
                                height: h as f64,
                            };
                        }
                    }
                }
            }
        }
        Rect {
            x: 0.0,
            y: 0.0,
            width: self.screen_width,
            height: self.screen_height,
        }
    }

    fn query_pointer(&self) -> Option<(f64, f64, KeyButMask)> {
        let reply = self.conn.query_pointer(self.root).ok()?.reply().ok()?;
        Some((reply.root_x as f64, reply.root_y as f64, reply.mask))
    }
}

fn classify_provider(wm_class: &str, executable: &str) -> Option<(Provider, String)> {
    // Electron helpers and browser arguments can contain a provider's name.
    // Only match window class components or the process executable itself.
    let class = wm_class.to_lowercase();
    if class.split_whitespace().any(|s| {
        [
            "firefox", "chromium", "chrome", "brave", "vivaldi", "msedge",
        ]
        .iter()
        .any(|b| s.contains(b))
    }) {
        return None;
    }
    let exe = std::path::Path::new(executable)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    for id in class
        .split_whitespace()
        .chain(std::iter::once(exe.as_str()))
    {
        let provider = match id {
            "com.t3tools.t3code" | "t3code" => Provider::T3Code,
            "antigravity" | "com.google.antigravity" => Provider::Antigravity,
            "claude"
            | "claude-desktop"
            | "com.anthropic.claude"
            | "com.anthropic.claudefordesktop" => Provider::Claude,
            "chatgpt" | "codex" | "com.openai.codex" => Provider::Codex,
            _ => continue,
        };
        return Some((provider, format!("linux.{}", provider.as_str())));
    }
    None
}

type Accessible = (String, dbus::Path<'static>);
const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const TIMEOUT: Duration = Duration::from_millis(100);

fn accessibility_bus() -> Option<DbusConnection> {
    let session = DbusConnection::new_session().ok()?;
    let proxy = session.with_proxy("org.a11y.Bus", "/org/a11y/bus", TIMEOUT);
    let (address,): (String,) = proxy.method_call("org.a11y.Bus", "GetAddress", ()).ok()?;
    DbusConnection::new_address(&address).ok()
}

fn application(bus: &DbusConnection, pid: i32) -> Option<Accessible> {
    let registry = bus.with_proxy(
        "org.a11y.atspi.Registry",
        "/org/a11y/atspi/accessible/root",
        TIMEOUT,
    );
    let (apps,): (Vec<Accessible>,) = registry.method_call(ACCESSIBLE, "GetChildren", ()).ok()?;
    let daemon = bus.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", TIMEOUT);
    apps.into_iter().find(|(name, _)| {
        let reply: Result<(u32,), _> = daemon.method_call(
            "org.freedesktop.DBus",
            "GetConnectionUnixProcessID",
            (name.as_str(),),
        );
        reply.ok() == Some((pid as u32,))
    })
}

#[derive(Default)]
struct Inspection {
    route: Option<String>,
    saw_document_url: bool,
    sidebar: Option<f64>,
    links: std::collections::HashMap<String, Accessible>,
}

fn link_route(proxy: &dbus::blocking::Proxy<'_, &DbusConnection>) -> Option<String> {
    let (uri,): (String,) = proxy
        .method_call("org.a11y.atspi.Hyperlink", "GetURI", (0i32,))
        .ok()?;
    parse_url_route(Provider::Antigravity, &uri)
}

fn inspect_window(
    pid: i32,
    provider: Provider,
    frame: Rect,
    title: &str,
    scale: f64,
) -> Inspection {
    let mut result = Inspection::default();
    if let Some(bus) = accessibility_bus() {
        if let Some(root) = application(&bus, pid) {
            inspect_tree(&bus, root, provider, frame, title, scale, &mut result);
        }
    }
    if !result.saw_document_url {
        result.route = fallback_route(provider, title);
    }
    result
}

fn inspect_tree(
    bus: &DbusConnection,
    root: Accessible,
    provider: Provider,
    frame: Rect,
    title: &str,
    scale: f64,
    result: &mut Inspection,
) {
    let mut queue = std::collections::VecDeque::from([(root, false, 1.0)]);
    let deadline = Instant::now() + Duration::from_millis(700);
    for _ in 0..350 {
        let Some(((name, path), in_sidebar, mut pixel_ratio)) = queue.pop_front() else {
            break;
        };
        if Instant::now() >= deadline {
            break;
        }
        let proxy = bus.with_proxy(name.as_str(), path.clone(), TIMEOUT);
        let Ok((role,)): Result<(String,), _> = proxy.method_call(ACCESSIBLE, "GetRoleName", ())
        else {
            continue;
        };
        let label = proxy.get::<String>(ACCESSIBLE, "Name").unwrap_or_default();
        if matches!(role.as_str(), "frame" | "dialog" | "window")
            && !label.is_empty()
            && label != title
        {
            // Chromium sometimes decorates the X11 title with an application suffix.
            if !title.starts_with(&label) {
                continue;
            }
        }
        // GTK exposes AT-SPI extents in toolkit coordinates. Other providers
        // expose physical pixels. Compare the top-level width with the X11 client.
        if scale != 1.0 && matches!(role.as_str(), "frame" | "dialog" | "window") {
            let bounds: Result<((i32, i32, i32, i32),), _> =
                proxy.method_call("org.a11y.atspi.Component", "GetExtents", (0u32,));
            if let Ok(((_, _, w, _),)) = bounds {
                if (w as f64 * scale - frame.width).abs() < (w as f64 - frame.width).abs() {
                    pixel_ratio = scale;
                }
            }
        }
        if matches!(role.as_str(), "document web" | "document frame") {
            let attrs: Result<(std::collections::HashMap<String, String>,), _> =
                proxy.method_call("org.a11y.atspi.Document", "GetAttributes", ());
            if let Ok((attrs,)) = attrs {
                if let Some(url) = ["URI", "DocURL"]
                    .iter()
                    .find_map(|key| attrs.get(*key).filter(|s| !s.is_empty()))
                {
                    if result.route.is_none() && !(provider == Provider::T3Code && result.saw_document_url) {
                        result.route = parse_url_route(provider, url);
                    }
                    result.saw_document_url = true;
                }
            }
        }
        let named_sidebar = label.eq_ignore_ascii_case("sidebar")
            || (provider == Provider::T3Code && label.eq_ignore_ascii_case("threads"));
        if result.sidebar.is_none()
            && (named_sidebar
                || (provider == Provider::Codex
                    && matches!(role.as_str(), "panel" | "grouping" | "landmark")))
        {
            let extents: Result<((i32, i32, i32, i32),), _> =
                proxy.method_call("org.a11y.atspi.Component", "GetExtents", (0u32,));
            if let Ok(((x, _, w, h),)) = extents {
                let (x, w, h) = (
                    x as f64 * pixel_ratio,
                    w as f64 * pixel_ratio,
                    h as f64 * pixel_ratio,
                );
                if w >= 100.0
                    && w < frame.width * 0.7
                    && h > frame.height * 0.65
                    && (x - frame.x).abs() < 20.0
                {
                    result.sidebar = Some(x + w);
                }
            }
        }
        if provider == Provider::Antigravity && in_sidebar && role == "link" {
            if let Some(route) = link_route(&proxy) {
                result.links.insert(route, (name, path));
            }
            continue;
        }
        if result.route.is_some() && result.sidebar.is_some() && provider != Provider::Antigravity {
            break;
        }
        if matches!(
            role.as_str(),
            "text" | "paragraph" | "static" | "image" | "push button" | "link"
        ) {
            continue;
        }
        if let Ok((children,)) =
            proxy.method_call::<(Vec<Accessible>,), _, _, _>(ACCESSIBLE, "GetChildren", ())
        {
            queue.extend(
                children
                    .into_iter()
                    .take(80)
                    .map(|child| (child, in_sidebar || named_sidebar, pixel_ratio)),
            );
        }
    }
}

#[derive(Clone, PartialEq)]
struct ProbeTarget {
    window: Window,
    pid: i32,
    provider: Provider,
    frame: Rect,
    title: String,
}

fn logical_rect(r: Rect, scale: f64) -> Rect {
    Rect {
        x: r.x / scale,
        y: r.y / scale,
        width: r.width / scale,
        height: r.height / scale,
    }
}

struct Monitor {
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Monitor {
    fn new(run: impl FnOnce(X11State, Arc<AtomicBool>) + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker = thread::spawn(move || {
            if let Some(x11) = X11State::connect() {
                run(x11, worker_stop);
            }
        });
        Self {
            stop,
            worker: Some(worker),
        }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn poll_events(x11: &X11State, stop: &AtomicBool, mut handle: impl FnMut(Event)) {
    while !stop.load(Ordering::Relaxed) {
        match x11.conn.poll_for_event() {
            Ok(Some(event)) => handle(event),
            Ok(None) => thread::sleep(Duration::from_millis(12)),
            Err(_) => break,
        }
    }
}

// GDK regions use logical coordinates and are scaled by the X11 backend.
// With no compositing manager the bounding region supplies real cut-out
// corners. With a manager, let WebKit paint antialiased alpha at the edge.
fn shape_hud(window: &gtk::ApplicationWindow) {
    let width = window.allocated_width();
    let height = window.allocated_height();
    let radius = 12.min(width / 2).min(height / 2);
    if radius <= 0 {
        return;
    }
    let mut rows = Vec::with_capacity((2 * radius + 1) as usize);
    for y in 0..radius {
        let dy = f64::from(radius - y) - 0.5;
        let inset =
            (f64::from(radius) - (f64::from(radius * radius) - dy * dy).sqrt()).round() as i32;
        for line in [y, height - 1 - y] {
            rows.push(gtk::cairo::RectangleInt::new(
                inset,
                line,
                width - 2 * inset,
                1,
            ));
        }
    }
    rows.push(gtk::cairo::RectangleInt::new(
        0,
        radius,
        width,
        height - 2 * radius,
    ));
    let region = gtk::cairo::Region::create_rectangles(&rows);
    window.input_shape_combine_region(Some(&region));
    window.shape_combine_region(
        (!gtk::prelude::GtkWindowExt::screen(window).is_some_and(|s| s.is_composited()))
            .then_some(&region),
    );
}

pub struct LinuxPlatform {
    x11: Option<X11State>,
    target: Option<ProbeTarget>,
    probe: Option<thread::JoinHandle<(ProbeTarget, Inspection)>>,
    inspection: Inspection,
    next_probe: Instant,
    theme: Theme,
    next_theme_check: Instant,
    scale: f64,
    outside: Option<Monitor>,
    shortcuts: Option<Monitor>,
}

impl LinuxPlatform {
    pub fn new() -> Self {
        Self {
            x11: gdk::Display::default()
                .filter(|d| {
                    d.type_().name() == "GdkX11Display"
                        && std::env::var("XDG_SESSION_TYPE").as_deref() != Ok("wayland")
                })
                .and_then(|_| X11State::connect()),
            target: None,
            probe: None,
            inspection: Inspection::default(),
            next_probe: Instant::now(),
            theme: Theme::Auto,
            next_theme_check: Instant::now(),
            scale: gdk::Screen::default()
                .and_then(|s| s.root_window())
                .map_or(1.0, |w| w.scale_factor().max(1) as f64),
            outside: None,
            shortcuts: None,
        }
    }
}

impl DesktopPlatform for LinuxPlatform {
    fn host_theme(&self) -> Theme {
        self.theme
    }

    fn translucent(&self) -> bool {
        gdk::Screen::default()
            .is_some_and(|screen| screen.is_composited() && screen.rgba_visual().is_some())
    }

    fn is_accessibility_trusted(&self) -> bool {
        true
    }

    fn prompt_accessibility(&self) {}

    fn open_accessibility_settings(&self) {}

    fn frontmost_surface(&mut self) -> Option<Surface> {
        let x11 = self.x11.as_ref()?;
        let win = x11.active_window()?;
        let pid = x11.window_pid(win).unwrap_or(0);
        let wm_class = x11.window_wm_class(win);
        let executable = fs::read_link(format!("/proc/{pid}/exe")).unwrap_or_default();
        let (provider, app_id) = classify_provider(&wm_class, &executable.to_string_lossy())?;
        let pixels = x11.window_frame(win)?;
        let frame = logical_rect(pixels, self.scale);
        if frame.width <= 300.0 {
            return None;
        }
        let target = ProbeTarget {
            window: win,
            pid,
            provider,
            frame: pixels,
            title: x11.window_title(win),
        };
        if self.target.as_ref().map(|t| t.window) != Some(win)
            || Instant::now() >= self.next_theme_check
        {
            self.theme = x11.chrome_theme(win, pixels.width, self.scale);
            self.next_theme_check = Instant::now() + Duration::from_secs(2);
        }
        if self.target.as_ref() != Some(&target) {
            self.inspection = Inspection::default();
            self.target = Some(target.clone());
            self.next_probe = Instant::now();
        }
        if self.probe.as_ref().is_some_and(|p| p.is_finished()) {
            if let Some((completed, result)) = self.probe.take().and_then(|p| p.join().ok()) {
                if target == completed {
                    self.inspection = result;
                }
            }
        }
        if self.probe.is_none() && Instant::now() >= self.next_probe {
            self.next_probe = Instant::now() + Duration::from_secs(1);
            let scale = self.scale;
            self.probe = Some(thread::spawn(move || {
                let result = inspect_window(pid, provider, pixels, &target.title, scale);
                (target, result)
            }));
        }
        let workarea = logical_rect(x11.workarea(), self.scale);
        let sidebar_edge = self
            .inspection
            .sidebar
            .map(|edge| edge / self.scale)
            .unwrap_or_else(|| (frame.x + DEFAULT_SIDEBAR_WIDTH).min(frame.max_x() - 200.0));

        Some(Surface {
            provider,
            app_id,
            frame,
            sidebar_edge,
            route: self.inspection.route.clone(),
            screen_visible: workarea,
        })
    }

    fn cursor_position(&self) -> Option<(f64, f64)> {
        let (x, y, _) = self.x11.as_ref()?.query_pointer()?;
        Some((x / self.scale, y / self.scale))
    }

    fn open_deep_link(&self, provider: Provider, url: &str) -> Result<(), String> {
        gtk::gio::AppInfo::launch_default_for_uri(url, None::<&gtk::gio::AppLaunchContext>)
            .map_err(|_| format!("Couldn’t open the {} chat", provider.display_name()))
    }

    fn try_press_antigravity_sidebar(&self, chat_id: &str) -> bool {
        let Some(target) = &self.target else {
            return false;
        };
        if target.provider != Provider::Antigravity
            || self.x11.as_ref().and_then(|x| x.active_window()) != Some(target.window)
        {
            return false;
        }
        let Some((name, path)) = self.inspection.links.get(chat_id) else {
            return false;
        };
        let Some(bus) = accessibility_bus() else {
            return false;
        };
        let proxy = bus.with_proxy(name.as_str(), path.clone(), TIMEOUT);
        if link_route(&proxy).as_deref() != Some(chat_id) {
            return false;
        }
        proxy
            .method_call::<(bool,), _, _, _>("org.a11y.atspi.Action", "DoAction", (0i32,))
            .ok()
            == Some((true,))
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
        PickerStepOutcome::Message("Switch chats directly in Antigravity on Linux".to_string())
    }

    fn configure_hud_window(&self, window: &WebviewWindow) {
        let _ = window.set_focusable(false);
        if let Ok(gtk_win) = window.gtk_window() {
            gtk_win.set_accept_focus(false);
            gtk_win.set_focus_on_map(false);
            gtk_win.set_keep_above(true);
            gtk_win.set_skip_taskbar_hint(true);
            gtk_win.set_skip_pager_hint(true);
            gtk_win.set_decorated(false);
            gtk_win.set_type_hint(gdk::WindowTypeHint::Utility);
            gtk_win.stick();
            if self.x11.is_some() {
                // A managed utility window can still take focus on button-down
                // (Openbox), hiding the HUD before WebKit receives button-up.
                gtk_win.connect_size_allocate(|win, _| shape_hud(win));
                if let Some(screen) = gtk::prelude::GtkWindowExt::screen(&gtk_win) {
                    let weak = gtk_win.downgrade();
                    screen.connect_composited_changed(move |_| {
                        if let Some(win) = weak.upgrade() {
                            shape_hud(&win);
                        }
                    });
                }
                gtk_win.realize();
                if let Some(native) = gtk_win.window() {
                    native.set_override_redirect(true);
                }
            }
        }
    }

    fn show_hud_window(&self, window: &WebviewWindow) {
        if let Ok(gtk_win) = window.gtk_window() {
            gtk_win.set_accept_focus(false);
            gtk_win.set_focus_on_map(false);
            gtk_win.show_all();
            if self.x11.is_some() {
                if let Some(native) = gtk_win.window() {
                    native.raise();
                }
            }
        } else {
            let _ = window.show();
        }
    }

    fn hide_hud_window(&self, window: &WebviewWindow) {
        if let Ok(gtk_win) = window.gtk_window() {
            gtk_win.hide();
        } else {
            let _ = window.hide();
        }
    }

    fn set_hud_window_frame(&self, window: &WebviewWindow, rect: Rect) {
        if let Ok(gtk_win) = window.gtk_window() {
            gtk_win.move_(rect.x.round() as i32, rect.y.round() as i32);
            gtk_win.set_size_request(
                rect.width.round().max(1.0) as i32,
                rect.height.round().max(1.0) as i32,
            );
            return;
        }
        let _ = window.set_position(tauri::LogicalPosition::new(rect.x, rect.y));
        let _ = window.set_size(tauri::LogicalSize::new(rect.width, rect.height));
    }

    fn sync_outside_click_monitor(
        &mut self,
        active: bool,
        on_click: Box<dyn Fn(f64, f64) + Send + Sync>,
    ) {
        self.outside = None;
        if !active {
            return;
        }
        let scale = self.scale;
        self.outside = Some(Monitor::new(move |x11, stop| {
            let mask = EventMask {
                deviceid: Device::ALL_MASTER.into(),
                mask: vec![XIEventMask::RAW_BUTTON_PRESS],
            };
            if x11
                .conn
                .xinput_xi_query_version(2, 0)
                .ok()
                .and_then(|c| c.reply().ok())
                .is_none()
                || x11
                    .conn
                    .xinput_xi_select_events(x11.root, &[mask])
                    .ok()
                    .and_then(|c| c.check().ok())
                    .is_none()
            {
                return;
            }
            poll_events(&x11, &stop, |event| {
                if matches!(event, Event::XinputRawButtonPress(ref b) if matches!(b.detail, 1 | 3))
                {
                    if let Some((x, y, _)) = x11.query_pointer() {
                        on_click(x / scale, y / scale);
                    }
                }
            });
        }));
    }

    fn sync_zoom_hotkeys(
        &mut self,
        active: bool,
        on_action: Box<dyn Fn(HotkeyAction) + Send + Sync>,
    ) {
        self.shortcuts = None;
        if !active {
            return;
        }
        self.shortcuts = Some(Monitor::new(move |x11, stop| {
            let setup = x11.conn.setup();
            let first = setup.min_keycode;
            let count = setup.max_keycode - first + 1;
            let Some(mapping) = x11
                .conn
                .get_keyboard_mapping(first, count)
                .ok()
                .and_then(|c| c.reply().ok())
            else {
                return;
            };
            let mut actions = std::collections::HashMap::new();
            for (idx, symbols) in mapping
                .keysyms
                .chunks(usize::from(mapping.keysyms_per_keycode).max(1))
                .enumerate()
            {
                for (level, &symbol) in symbols.iter().take(2).enumerate() {
                    let (modifier, action) = match symbol {
                        0xff1b if level == 0 => (ModMask::default(), HotkeyAction::Escape),
                        0x2b | 0x3d => (ModMask::CONTROL, HotkeyAction::ZoomIn),
                        0x2d => (ModMask::CONTROL, HotkeyAction::ZoomOut),
                        0x30 => (ModMask::CONTROL, HotkeyAction::ZoomReset),
                        _ => continue,
                    };
                    let code = first + idx as u8;
                    let modifier = if level == 1 {
                        modifier | ModMask::SHIFT
                    } else {
                        modifier
                    };
                    // Ignore Caps Lock and the conventional X11 Num Lock modifier.
                    for locks in [
                        ModMask::default(),
                        ModMask::LOCK,
                        ModMask::M2,
                        ModMask::LOCK | ModMask::M2,
                    ] {
                        let mask = modifier | locks;
                        if x11
                            .conn
                            .grab_key(
                                false,
                                x11.root,
                                mask,
                                code,
                                GrabMode::ASYNC,
                                GrabMode::ASYNC,
                            )
                            .ok()
                            .and_then(|c| c.check().ok())
                            .is_some()
                        {
                            actions.insert((code, u16::from(mask)), action);
                        }
                    }
                }
            }
            poll_events(&x11, &stop, |event| {
                if let Event::KeyPress(key) = event {
                    if let Some(action) = actions.get(&(key.detail, u16::from(key.state) & 0xff)) {
                        on_action(*action);
                    }
                }
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_official_desktops_and_excludes_browsers() {
        for (class, expected) in [
            ("chatgpt (/tmp/config/Codex) Chatgpt", Provider::Codex),
            (
                "com.anthropic.claude com.anthropic.Claude",
                Provider::Claude,
            ),
            ("com.t3tools.t3code", Provider::T3Code),
            ("T3Code t3code", Provider::T3Code),
            ("antigravity antigravity", Provider::Antigravity),
        ] {
            assert_eq!(classify_provider(class, "").map(|v| v.0), Some(expected));
        }
        assert_eq!(classify_provider("", "/opt/bin/t3code").unwrap().0, Provider::T3Code);
        assert!(classify_provider("chromium t3code", "/opt/bin/t3code").is_none());
        assert!(classify_provider("t3code-helper", "").is_none());
        assert!(classify_provider("Navigator firefox", "/opt/claude").is_none());
        assert!(classify_provider("xterm XTerm", "/tmp/codex-build/xterm").is_none());
    }

    #[test]
    fn accepts_provider_routes_and_hides_unrelated_documents() {
        const ID: &str = "00000000-0000-4000-8000-000000000001";
        for (provider, url) in [
            (Provider::Codex, format!("app://-/local/{ID}")),
            (
                Provider::Claude,
                format!("https://claude.ai/code/local_{ID}"),
            ),
            (
                Provider::Antigravity,
                format!("https://127.0.0.1:4567/c/{ID}?test=1"),
            ),
        ] {
            assert_eq!(parse_url_route(provider, &url).as_deref(), Some(ID));
        }
        assert_eq!(
            parse_url_route(Provider::Claude, "https://claude.ai/code/new").as_deref(),
            Some("new")
        );
        assert!(parse_url_route(Provider::Claude, "https://claude.ai/chat/123").is_none());
        assert!(parse_url_route(Provider::Antigravity, "https://127.0.0.1/onboarding").is_none());
        assert!(parse_url_route(
            Provider::Antigravity,
            "https://127.0.0.1:123@example.com/new"
        )
        .is_none());
    }
}
