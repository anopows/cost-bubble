use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, ClassType};
use objc2_app_kit::{
    NSEvent, NSEventMask,
    NSFloatingWindowLevel, NSPanel, NSRunningApplication, NSScreen, NSWindow,
    NSWindowAnimationBehavior, NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize};
use tauri::WebviewWindow;
use uuid::Uuid;
use window_vibrancy::{apply_vibrancy, NSVisualEffectMaterial, NSVisualEffectState};

use super::{DesktopPlatform, HotkeyAction, PickerStepOutcome, Provider, Rect, Surface};

mod codex_footer;
pub mod access_helper;
mod toolbar;

const BUNDLE_T3: &str = "com.t3tools.t3code";
const BUNDLE_CODEX: &str = "com.openai.codex";
const BUNDLE_AGY: &str = "com.google.antigravity";
const BUNDLE_CLAUDE: &str = "com.anthropic.claudefordesktop";

/// Whether macOS knows an app, whatever its file is called.
pub fn app_installed(app: &str) -> bool {
    let bundle = match app {
        "codex" => BUNDLE_CODEX,
        "claude" => BUNDLE_CLAUDE,
        "antigravity" => BUNDLE_AGY,
        "t3code" => BUNDLE_T3,
        _ => return false,
    };
    objc2::rc::autoreleasepool(|_| {
        objc2_app_kit::NSWorkspace::sharedWorkspace()
            .URLForApplicationWithBundleIdentifier(&objc2_foundation::NSString::from_str(bundle))
            .and_then(|url| url.path())
            .is_some_and(|path| !path.to_string().contains("/.Trash/"))
    })
}

type CFTypeRef = *const c_void;
type CFTypeID = usize;
type CFStringRef = *const c_void;
type CFArrayRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFURLRef = *const c_void;
type AXUIElementRef = *const c_void;
type AXValueRef = *const c_void;
type AXError = i32;

const K_AX_ERROR_SUCCESS: AXError = 0;
const K_AX_VALUE_CGPOINT_TYPE: i32 = 1;
const K_AX_VALUE_CGSIZE_TYPE: i32 = 2;
const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_CF_NUMBER_SINT32_TYPE: isize = 3;
const K_CF_NUMBER_FLOAT64_TYPE: isize = 6;
const K_CG_WINDOW_LIST_OPTION_ON_SCREEN_ONLY: u32 = 1 << 0;
const K_CG_WINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS: u32 = 1 << 4;

// Carbon HotKey types
type EventTargetRef = *mut c_void;
type EventHandlerRef = *mut c_void;
type EventHandlerCallRef = *mut c_void;
type EventRef = *mut c_void;
type EventHotKeyRef = *mut c_void;
type OSStatus = i32;

#[repr(C)]
#[derive(Clone, Copy)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

const K_EVENT_CLASS_KEYBOARD: u32 = 0x6B65_7962; // 'keyb'
const K_EVENT_HOT_KEY_PRESSED: u32 = 5;
const K_EVENT_PARAM_DIRECT_OBJECT: u32 = 0x2D2D_2D2D; // '----'
const TYPE_EVENT_HOT_KEY_ID: u32 = 0x686B_6964; // 'hkid'

const CMD_KEY: u32 = 1 << 8;
const K_VK_ANSI_EQUAL: u32 = 24;
const K_VK_ANSI_MINUS: u32 = 27;
const K_VK_ANSI_0: u32 = 29;
const K_VK_ANSI_KEYPAD_PLUS: u32 = 69;
const K_VK_ANSI_KEYPAD_MINUS: u32 = 78;
const K_VK_ANSI_KEYPAD_0: u32 = 82;
const K_VK_ESCAPE: u32 = 53;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
    fn CFRelease(cf: CFTypeRef);
    fn CFEqual(cf1: CFTypeRef, cf2: CFTypeRef) -> bool;
    fn CFGetTypeID(cf: CFTypeRef) -> CFTypeID;
    fn CFStringGetTypeID() -> CFTypeID;
    fn CFURLGetTypeID() -> CFTypeID;
    fn CFArrayGetTypeID() -> CFTypeID;
    fn CFDictionaryGetTypeID() -> CFTypeID;
    fn CFNumberGetTypeID() -> CFTypeID;
    fn CFDictionaryGetValue(the_dict: CFDictionaryRef, key: CFTypeRef) -> CFTypeRef;
    fn CFNumberGetValue(number: CFTypeRef, the_type: isize, value_ptr: *mut c_void) -> bool;
    fn CFStringCreateWithCString(
        alloc: CFTypeRef,
        c_str: *const c_char,
        encoding: u32,
    ) -> CFStringRef;
    fn CFStringGetLength(the_string: CFStringRef) -> isize;
    fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
    fn CFStringGetCString(
        the_string: CFStringRef,
        buffer: *mut c_char,
        buffer_size: isize,
        encoding: u32,
    ) -> bool;
    fn CFURLGetString(an_url: CFURLRef) -> CFStringRef;
    fn CFArrayGetCount(the_array: CFArrayRef) -> isize;
    fn CFArrayGetValueAtIndex(the_array: CFArrayRef, idx: isize) -> CFTypeRef;
    fn CFDictionaryCreate(
        allocator: CFTypeRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        num_values: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFDictionaryRef;
    static kCFBooleanTrue: CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
    fn AXUIElementGetTypeID() -> CFTypeID;
    fn AXValueGetTypeID() -> CFTypeID;
    fn AXUIElementCreateApplication(pid: c_int) -> AXUIElementRef;
    fn AXUIElementSetMessagingTimeout(element: AXUIElementRef, timeout_in_seconds: f32) -> AXError;
    fn AXUIElementCopyElementAtPosition(
        app: AXUIElementRef,
        x: f32,
        y: f32,
        element: *mut AXUIElementRef,
    ) -> AXError;
    fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        value: *mut CFTypeRef,
    ) -> AXError;
    fn AXUIElementSetAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        value: CFTypeRef,
    ) -> AXError;
    fn AXUIElementPerformAction(element: AXUIElementRef, action: CFStringRef) -> AXError;
    fn AXValueGetValue(value: AXValueRef, the_type: i32, value_ptr: *mut c_void) -> bool;
    static kAXTrustedCheckOptionPrompt: CFStringRef;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventCreateKeyboardEvent(
        source: CFTypeRef,
        virtual_key: u16,
        key_down: bool,
    ) -> CFTypeRef;
    fn CGEventSetFlags(event: CFTypeRef, flags: u64);
    fn CGEventPostToPid(pid: c_int, event: CFTypeRef);
    fn CGWindowListCopyWindowInfo(option: u32, relative_to_window: u32) -> CFArrayRef;
    fn CGRectMakeWithDictionaryRepresentation(dict: CFDictionaryRef, rect: *mut CGRect) -> bool;
}

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn GetApplicationEventTarget() -> EventTargetRef;
    fn InstallEventHandler(
        in_target: EventTargetRef,
        in_handler: extern "C" fn(EventHandlerCallRef, EventRef, *mut c_void) -> OSStatus,
        in_num_types: u32,
        in_list: *const EventTypeSpec,
        in_user_data: *mut c_void,
        out_ref: *mut EventHandlerRef,
    ) -> OSStatus;
    fn GetEventParameter(
        in_event: EventRef,
        in_name: u32,
        in_desired_type: u32,
        out_actual_type: *mut u32,
        in_buffer_size: usize,
        out_actual_size: *mut usize,
        out_data: *mut c_void,
    ) -> OSStatus;
    fn RegisterEventHotKey(
        in_hot_key_code: u32,
        in_hot_key_modifiers: u32,
        in_hot_key_id: EventHotKeyID,
        in_target: EventTargetRef,
        in_options: u32,
        out_ref: *mut EventHotKeyRef,
    ) -> OSStatus;
    fn UnregisterEventHotKey(in_hot_key: EventHotKeyRef) -> OSStatus;
}

extern "C" {
    fn object_getClass(obj: *const AnyObject) -> *const objc2::runtime::AnyClass;
    fn class_getInstanceSize(cls: *const objc2::runtime::AnyClass) -> usize;
    fn object_setClass(
        obj: *mut AnyObject,
        cls: *const objc2::runtime::AnyClass,
    ) -> *const objc2::runtime::AnyClass;
}

struct CfOwned(CFTypeRef);

unsafe impl Send for CfOwned {}

impl CfOwned {
    unsafe fn retain(raw: CFTypeRef) -> Option<Self> {
        if raw.is_null() {
            None
        } else {
            CFRetain(raw);
            Some(Self(raw))
        }
    }

    fn as_ptr(&self) -> CFTypeRef {
        self.0
    }
}

impl Clone for CfOwned {
    fn clone(&self) -> Self {
        unsafe {
            CFRetain(self.0);
        }
        Self(self.0)
    }
}

impl Drop for CfOwned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) };
        }
    }
}

impl PartialEq for CfOwned {
    fn eq(&self, other: &Self) -> bool {
        unsafe { CFEqual(self.0, other.0) }
    }
}

fn cf_str(s: &str) -> Option<CfOwned> {
    let c = CString::new(s).ok()?;
    let ptr = unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), K_CF_STRING_ENCODING_UTF8) };
    if ptr.is_null() {
        None
    } else {
        Some(CfOwned(ptr))
    }
}

unsafe fn cf_string_to_rust(cf: CFStringRef) -> Option<String> {
    if cf.is_null() {
        return None;
    }
    let len = CFStringGetLength(cf);
    let max_size = CFStringGetMaximumSizeForEncoding(len, K_CF_STRING_ENCODING_UTF8) + 1;
    let mut buf = vec![0u8; max_size.max(1) as usize];
    if CFStringGetCString(cf, buf.as_mut_ptr() as *mut c_char, max_size, K_CF_STRING_ENCODING_UTF8) {
        CStr::from_ptr(buf.as_ptr() as *const c_char)
            .to_str()
            .ok()
            .map(str::to_string)
    } else {
        None
    }
}

fn ax_attr(element: &CfOwned, key: &str) -> Option<CfOwned> {
    let k = cf_str(key)?;
    let mut out: CFTypeRef = std::ptr::null();
    let err = unsafe { AXUIElementCopyAttributeValue(element.as_ptr(), k.as_ptr(), &mut out) };
    if err == K_AX_ERROR_SUCCESS && !out.is_null() {
        Some(CfOwned(out))
    } else {
        None
    }
}

fn ax_string(element: &CfOwned, key: &str) -> Option<String> {
    let val = ax_attr(element, key)?;
    unsafe {
        if CFGetTypeID(val.as_ptr()) == CFStringGetTypeID() {
            cf_string_to_rust(val.as_ptr())
        } else {
            None
        }
    }
}

fn cf_dict_i32(dict: CFDictionaryRef, key: &CfOwned) -> Option<i32> {
    let raw = unsafe { CFDictionaryGetValue(dict, key.as_ptr()) };
    if raw.is_null() || unsafe { CFGetTypeID(raw) != CFNumberGetTypeID() } {
        return None;
    }
    let mut val: i32 = 0;
    let ok = unsafe { CFNumberGetValue(raw, K_CF_NUMBER_SINT32_TYPE, &mut val as *mut _ as *mut c_void) };
    ok.then_some(val)
}

fn cf_dict_f64(dict: CFDictionaryRef, key: &CfOwned) -> Option<f64> {
    let raw = unsafe { CFDictionaryGetValue(dict, key.as_ptr()) };
    if raw.is_null() || unsafe { CFGetTypeID(raw) != CFNumberGetTypeID() } {
        return None;
    }
    let mut val: f64 = 0.0;
    let ok = unsafe { CFNumberGetValue(raw, K_CF_NUMBER_FLOAT64_TYPE, &mut val as *mut _ as *mut c_void) };
    ok.then_some(val)
}

fn cf_dict_rect(dict: CFDictionaryRef, key: &CfOwned) -> Option<Rect> {
    let raw = unsafe { CFDictionaryGetValue(dict, key.as_ptr()) };
    if raw.is_null() || unsafe { CFGetTypeID(raw) != CFDictionaryGetTypeID() } {
        return None;
    }
    let mut cg = CGRect::default();
    let ok = unsafe { CGRectMakeWithDictionaryRepresentation(raw, &mut cg) };
    ok.then_some(Rect {
        x: cg.origin.x,
        y: cg.origin.y,
        width: cg.size.width,
        height: cg.size.height,
    })
}

fn bundle_id_for_pid(pid: i32) -> Option<String> {
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
    Some(app.bundleIdentifier()?.to_string())
}

fn rect_close(a: Rect, b: Rect) -> bool {
    (a.x - b.x).abs() <= 4.0
        && (a.y - b.y).abs() <= 4.0
        && (a.width - b.width).abs() <= 4.0
        && (a.height - b.height).abs() <= 4.0
}

fn ax_window_matching(ax: &CfOwned, target: Rect) -> Option<CfOwned> {
    if let Some(arr) = ax_attr(ax, "AXWindows") {
        if unsafe { CFGetTypeID(arr.as_ptr()) == CFArrayGetTypeID() } {
            let count = unsafe { CFArrayGetCount(arr.as_ptr()) };
            let ax_tid = unsafe { AXUIElementGetTypeID() };
            for i in 0..count {
                let item = unsafe { CFArrayGetValueAtIndex(arr.as_ptr(), i) };
                if !item.is_null() && unsafe { CFGetTypeID(item) == ax_tid } {
                    if let Some(owned) = unsafe { CfOwned::retain(item) } {
                        if ax_bounds(&owned).is_some_and(|r| rect_close(r, target)) {
                            return Some(owned);
                        }
                    }
                }
            }
        }
    }
    for attr in ["AXMainWindow", "AXFocusedWindow"] {
        if let Some(win) = ax_attr(ax, attr) {
            if ax_bounds(&win).is_some_and(|r| rect_close(r, target)) {
                return Some(win);
            }
        }
    }
    None
}

fn ax_url(element: &CfOwned, key: &str) -> Option<String> {
    let val = ax_attr(element, key)?;
    unsafe {
        let tid = CFGetTypeID(val.as_ptr());
        if tid == CFURLGetTypeID() {
            let s = CFURLGetString(val.as_ptr());
            cf_string_to_rust(s)
        } else if tid == CFStringGetTypeID() {
            cf_string_to_rust(val.as_ptr())
        } else {
            None
        }
    }
}

fn ax_children(element: &CfOwned) -> Vec<CfOwned> {
    read_ax_children(element, false).unwrap_or_default()
}

fn ax_children_checked(element: &CfOwned) -> Option<Vec<CfOwned>> {
    read_ax_children(element, true)
}

fn read_ax_children(element: &CfOwned, require_all: bool) -> Option<Vec<CfOwned>> {
    let arr = ax_attr(element, "AXChildren")?;
    unsafe {
        if CFGetTypeID(arr.as_ptr()) != CFArrayGetTypeID() {
            return None;
        }
        let count = CFArrayGetCount(arr.as_ptr());
        let ax_tid = AXUIElementGetTypeID();
        let mut out = Vec::with_capacity(count.max(0) as usize);
        for i in 0..count {
            let item = CFArrayGetValueAtIndex(arr.as_ptr(), i);
            if item.is_null() || CFGetTypeID(item) != ax_tid {
                if require_all {
                    return None;
                }
                continue;
            }
            out.push(CfOwned::retain(item)?);
        }
        Some(out)
    }
}

fn ax_bounds(element: &CfOwned) -> Option<Rect> {
    let pos = ax_attr(element, "AXPosition")?;
    let size = ax_attr(element, "AXSize")?;
    unsafe {
        let vtid = AXValueGetTypeID();
        if CFGetTypeID(pos.as_ptr()) != vtid || CFGetTypeID(size.as_ptr()) != vtid {
            return None;
        }
        let mut pt = CGPoint::new(0.0, 0.0);
        let mut sz = CGSize::new(0.0, 0.0);
        if AXValueGetValue(
            pos.as_ptr(),
            K_AX_VALUE_CGPOINT_TYPE,
            &mut pt as *mut CGPoint as *mut c_void,
        ) && AXValueGetValue(
            size.as_ptr(),
            K_AX_VALUE_CGSIZE_TYPE,
            &mut sz as *mut CGSize as *mut c_void,
        ) {
            Some(Rect {
                x: pt.x,
                y: pt.y,
                width: sz.width,
                height: sz.height,
            })
        } else {
            None
        }
    }
}

fn ax_app(pid: i32) -> Option<CfOwned> {
    let raw = unsafe { AXUIElementCreateApplication(pid) };
    if raw.is_null() {
        return None;
    }
    unsafe { AXUIElementSetMessagingTimeout(raw, 0.25) };
    Some(CfOwned(raw))
}

fn t3_visible_route(route: Option<String>, has_composer: bool) -> Option<String> {
    route.filter(|id| id != "new" || has_composer)
}

fn t3_side_region(frame: Rect, region: Rect, subrole: &str) -> bool {
    subrole == "AXLandmarkRegion" && region.x >= frame.x + frame.width * 0.4
        && region.max_x() >= frame.max_x() - 24.0
}

// Codex and T3 Code open side chat to the right. AX order and focus can change
// independently of the main conversation's URL.
fn prefer_composer(provider: Provider, current: Option<Rect>, candidate: Rect) -> bool {
    current.is_none_or(|old| matches!(provider, Provider::Codex | Provider::T3Code) && candidate.x < old.x)
}

// Follow the enclosing input card, not the text inside it. Split panes can
// put the editor well left of the window center. Prune the sidebar, message
// history and embedded browser trees before looking for a native text area.
// Claude's new-session page centers its composer vertically with no history.
fn find_composer(
    web: &CfOwned, frame: Rect, provider: Provider, centered: bool, cached: Option<(CfOwned, Rect)>,
) -> Option<CfOwned> {
    // During the sidebar animation AX can report the entire chat pane as
    // the sidebar. The editor and its card are a stronger signal.
    let sidebar = frame.x;
    // Keep a live main card if AX temporarily exposes only the side pane.
    let (mut best, mut best_bounds) = cached.unzip();
    let mut stack = vec![web.clone()];
    for _ in 0..120 {
        let Some(node) = stack.pop() else { break };
        let Some(r) = ax_bounds(&node) else { continue };
        let min_bottom = if centered { frame.y + 100.0 } else { frame.max_y() - 220.0 };
        // Once a card is found, skip panes entirely to its right.
        if best_bounds.is_some_and(|b: Rect| r.x >= b.x)
            || r.width < 100.0 || r.max_x() <= sidebar + 120.0
            || r.max_y() < min_bottom || r.y >= frame.max_y()
        {
            continue;
        }
        let role = ax_string(&node, "AXRole").unwrap_or_default();
        if provider == Provider::T3Code && role == "AXGroup" {
            let subrole = ax_string(&node, "AXSubrole").unwrap_or_default();
            if subrole == "AXLandmarkNavigation" || t3_side_region(frame, r, &subrole) {
                continue;
            }
        }
        if role == "AXTextArea" {
            // A multiline editor can itself be taller than the input card
            // minimum. Check enclosing groups until the controls also fit.
            let mut ancestor = node;
            for _ in 0..10 {
                let Some(card) = ax_attr(&ancestor, "AXParent") else { break };
                let Some(bounds) = ax_bounds(&card) else { break };
                if bounds.height > frame.height * 0.75 {
                    break;
                }
                if is_composer(provider, frame, sidebar, bounds, r, centered) {
                    if !matches!(provider, Provider::Codex | Provider::T3Code) {
                        return Some(card);
                    }
                    if prefer_composer(provider, best_bounds, bounds) {
                        best = Some(card);
                        best_bounds = Some(bounds);
                    }
                    break;
                }
                ancestor = card;
            }
            continue;
        }
        if node != *web && !matches!(role.as_str(), "AXGroup" | "AXSplitGroup" | "AXScrollArea") {
            continue;
        }
        // The input follows the conversation in document order.
        for child in ax_children(&node).into_iter().rev().take(32).rev() {
            stack.push(child);
        }
    }
    best
}

fn is_composer(
    provider: Provider, frame: Rect, sidebar: f64, card: Rect, field: Rect, centered: bool,
) -> bool {
    let padding = card.width - field.width;
    let stacked = card.height >= 60.0 && field.width >= 180.0 && padding <= 100.0
        && card.max_y() - field.max_y() >= 20.0;
    let controls = match provider {
        // Active Claude chats keep send controls inline beside the field.
        // New sessions use a centered card with controls stacked below the field
        // and outer horizontal padding (skipping the zero-padding inner wrapper).
        Provider::Claude => {
            let inline = card.height >= 40.0 && (40.0..=240.0).contains(&padding)
                && field.x >= card.x + 20.0 && card.max_x() >= field.max_x() + 6.0
                && field.y >= card.y + 4.0 && card.max_y() >= field.max_y() + 4.0;
            let draft_card = centered && stacked
                && field.x >= card.x + 6.0 && card.max_x() >= field.max_x() + 4.0
                && field.y >= card.y + 4.0;
            inline || draft_card
        }
        // Codex and Antigravity put their controls below the text.
        _ => stacked,
    };
    let in_vertical_band = if centered && provider == Provider::Claude {
        card.y >= frame.y + 80.0 && card.max_y() <= frame.max_y() + 2.0
    } else {
        card.max_y() <= frame.max_y() + 2.0 && card.max_y() >= frame.max_y() - 100.0
    };
    controls && card.x >= sidebar - 2.0 && card.max_x() <= frame.max_x() + 2.0
        && in_vertical_band
        && field.x >= card.x && field.max_x() <= card.max_x() + 2.0 && field.y >= card.y
}

// Claude can attach a dismissible notice immediately above the editor.
// Include only a matching sibling row, never the conversation pane.
fn attached_to_editor(card: Rect, row: Rect) -> bool {
    (row.x - card.x).abs() <= 3.0 && (row.width - card.width).abs() <= 4.0
        && (24.0..=160.0).contains(&row.height) && (card.y - row.max_y()).abs() <= 10.0
}

// Claude's new-session card sits inside a same-bounds wrapper before the container
// holding its attached notice and lower toolbar row.
fn claude_sibling(
    editor: &CfOwned,
    card: Rect,
    matches: impl Fn(Rect, Rect) -> bool,
) -> Option<CfOwned> {
    let mut current = editor.clone();
    for _ in 0..3 {
        let parent = ax_attr(&current, "AXParent")?;
        if let Some(row) = ax_children(&parent)
            .into_iter()
            .rev()
            .take(24)
            .find(|n| n != &current && ax_bounds(n).is_some_and(|r| matches(card, r)))
        {
            return Some(row);
        }
        current = parent;
    }
    None
}

fn claude_notice(editor: &CfOwned) -> Option<CfOwned> {
    let card = ax_bounds(editor)?;
    claude_sibling(editor, card, attached_to_editor)
}

// Ask the provider's own AX tree, so our floating window cannot hide the
// underlying controls. Only inspect geometry, never the text.
fn ax_hit(app: &CfOwned, x: f64, y: f64) -> Option<CfOwned> {
    let mut hit = std::ptr::null();
    let err = unsafe { AXUIElementCopyElementAtPosition(app.as_ptr(), x as f32, y as f32, &mut hit) };
    if err != K_AX_ERROR_SUCCESS || hit.is_null() {
        return None;
    }
    Some(CfOwned(hit))
}

fn codex_header_gap(app: &CfOwned, frame: Rect, sidebar: f64) -> Option<Rect> {
    let mut last_hit: Option<(CfOwned, Rect)> = None;
    measure_header(frame, sidebar, |x, y| {
        let element = ax_hit(app, x, y)?;
        // Consecutive hits in the same blank strip share their bounds.
        if let Some((previous, rect)) = &last_hit {
            if previous == &element {
                return Some(*rect);
            }
        }
        let mut rect = ax_bounds(&element)?;
        if rect.height <= 48.0 && rect.width <= 480.0 {
            // Include the whole button when its label was hit.
            if let Some(parent) = ax_attr(&element, "AXParent").as_ref().and_then(ax_bounds) {
                if parent.contains(x, y)
                    && parent.height <= 48.0
                    && parent.width <= rect.width + 80.0
                {
                    rect = parent;
                }
            }
        }
        last_hit = Some((element, rect));
        Some(rect)
    })
}

fn measure_header(
    frame: Rect,
    sidebar: f64,
    mut hit_at: impl FnMut(f64, f64) -> Option<Rect>,
) -> Option<Rect> {
    let y = frame.y + 24.0;
    let start = if sidebar > frame.x + 100.0 {
        sidebar
    } else {
        frame.x + 150.0
    };
    let right = frame.max_x() - 12.0;
    let mut left = start + 12.0;
    let mut x = start + 24.0;
    let mut found_title = false;
    let mut end = right;
    // Probe across the title row, skipping the full width of each control.
    // Bound the work even on ultrawide displays. Stop once the widest
    // normal bubble and its warning have space.
    for _ in 0..36 {
        if x >= right {
            break;
        }
        let bounds = hit_at(x, y)?;
        // A web area or full-width toolbar can also be the hit target.
        // Do not mistake that container for a title or button.
        if bounds.height <= 48.0
            && !bounds.is_empty()
            && bounds.contains(x, y)
            && bounds.width < (frame.max_x() - start) * 0.8
            && bounds.x >= left - 24.0
            && bounds.width <= 480.0
        {
            if found_title && bounds.x - left >= 60.0 {
                end = bounds.x - 10.0;
                break;
            }
            found_title = true;
            left = bounds.max_x() + 12.0;
            x = left;
        } else {
            if !found_title && x > start + 64.0 {
                return None;
            }
            if x - left >= 440.0 {
                break;
            }
            x += 16.0;
        }
    }
    if !found_title {
        return None;
    }
    end = end.min(x);
    Some(Rect {
        x: left.ceil(),
        y: frame.y,
        width: (end.floor() - left.ceil()).max(0.0),
        height: 48.0,
    })
}

fn first_match<F>(root: &CfOwned, mut predicate: F, enter_web: bool) -> Option<CfOwned>
where
    F: FnMut(&CfOwned, &str) -> bool,
{
    let mut queue = VecDeque::new();
    queue.push_back(root.clone());
    let mut visited = 0usize;
    while let Some(e) = queue.pop_front() {
        if visited >= 350 {
            break;
        }
        visited += 1;
        let role = ax_string(&e, "AXRole").unwrap_or_default();
        if predicate(&e, &role) {
            return Some(e);
        }
        if matches!(
            role.as_str(),
            "AXWindow" | "AXGroup" | "AXScrollArea" | "AXSplitGroup" | "AXTabGroup" | "AXUnknown"
        ) || (role == "AXWebArea" && enter_web)
        {
            for child in ax_children(&e) {
                queue.push_back(child);
            }
        }
    }
    None
}

fn matching_controls<F>(root: &CfOwned, mut predicate: F) -> Vec<CfOwned>
where
    F: FnMut(&CfOwned) -> bool,
{
    let mut queue = VecDeque::new();
    queue.push_back(root.clone());
    let mut visited = 0usize;
    let mut out = Vec::new();
    while let Some(e) = queue.pop_front() {
        if visited >= 1400 {
            break;
        }
        visited += 1;
        if predicate(&e) {
            out.push(e.clone());
        }
        for child in ax_children(&e) {
            queue.push_back(child);
        }
    }
    out
}

fn picker_label_matches(value: &str, title: &str) -> bool {
    if title.is_empty() || !value.starts_with(title) {
        return false;
    }
    let suffix = &value[title.len()..];
    if suffix.is_empty() {
        return true;
    }
    let Some(rest) = suffix.strip_prefix(' ') else {
        return false;
    };
    if rest == "now" || rest == "just now" {
        return true;
    }
    let digits_end = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits_end == 0 {
        return false;
    }
    matches!(&rest[digits_end..], "s" | "m" | "h" | "d" | "w" | "mo" | "y")
}

fn conversation_picker(pid: i32) -> Option<CfOwned> {
    let app = ax_app(pid)?;
    let focus = ax_attr(&app, "AXFocusedUIElement")?;
    unsafe {
        if CFGetTypeID(focus.as_ptr()) != AXUIElementGetTypeID() {
            return None;
        }
    }
    let mut current = focus;
    for _ in 0..12 {
        if ax_string(&current, "AXSubrole").as_deref() == Some("AXApplicationDialog") {
            let fields = matching_controls(&current, |e| {
                ax_string(e, "AXRole").as_deref() == Some("AXComboBox")
                    && ax_string(e, "AXPlaceholderValue")
                        .is_some_and(|p| p.to_lowercase().contains("conversation"))
            });
            return if fields.is_empty() { None } else { Some(current) };
        }
        let parent = ax_attr(&current, "AXParent")?;
        unsafe {
            if CFGetTypeID(parent.as_ptr()) != AXUIElementGetTypeID() {
                return None;
            }
        }
        current = parent;
    }
    None
}

fn parse_url_parts(raw: &str) -> Option<(String, String, Vec<String>)> {
    let url = tauri::Url::parse(raw).ok()?;
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let mut parts = vec!["/".to_string()];
    parts.extend(url.path_segments()?.filter(|s| !s.is_empty()).map(str::to_owned));
    Some((url.scheme().into(), url.host_str().unwrap_or_default().into(), parts))
}

// ChatGPT can expose app://-/index.html for both chats and pages like Dot.
// Only use the saved selection or draft fallback with an actual composer.
// An explicit local thread can still use the title bar while its editor is absent.
fn codex_route(path: &[String], has_composer: bool) -> Option<String> {
    if path.len() >= 3 && path[1] == "local" {
        if let Ok(id) = Uuid::parse_str(&path[2]) {
            return Some(id.to_string());
        }
    }
    has_composer.then(|| "current".to_string())
}

// Antigravity desktop can serve its embedded UI over HTTP or HTTPS.
// The window still has to belong to the app and use its loopback host.
fn antigravity_origin(scheme: &str, host: &str) -> bool {
    matches!(scheme, "http" | "https") && host == "127.0.0.1"
}

fn primary_screen_height() -> f64 {
    let Some(mtm) = MainThreadMarker::new() else {
        return 0.0;
    };
    let screens = NSScreen::screens(mtm);
    if let Some(first) = screens.firstObject() {
        first.frame().size.height
    } else {
        0.0
    }
}

fn visible_rect_for_frame(frame: Rect) -> Rect {
    let Some(mtm) = MainThreadMarker::new() else {
        return frame;
    };
    let screens = NSScreen::screens(mtm);
    let primary_h = screens
        .firstObject()
        .map(|s| s.frame().size.height)
        .unwrap_or(0.0);
    let center_x = frame.x + frame.width * 0.5;
    let center_y = frame.y + frame.height * 0.5;

    let mut fallback: Option<Rect> = None;
    for screen in screens.iter() {
        let sf = screen.frame();
        let vf = screen.visibleFrame();
        let screen_rect = Rect {
            x: sf.origin.x,
            y: primary_h - (sf.origin.y + sf.size.height),
            width: sf.size.width,
            height: sf.size.height,
        };
        let vis_rect = Rect {
            x: vf.origin.x,
            y: primary_h - (vf.origin.y + vf.size.height),
            width: vf.size.width,
            height: vf.size.height,
        };
        if fallback.is_none() {
            fallback = Some(vis_rect);
        }
        if screen_rect.contains(center_x, center_y) {
            return vis_rect;
        }
    }
    fallback.unwrap_or(frame)
}

define_class!(
    #[unsafe(super(NSPanel))]
    #[name = "CostBubbleHUDPanel"]
    struct CostBubbleHudPanel;

    impl CostBubbleHudPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            KEY_REQUEST.get()
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main_window(&self) -> bool {
            false
        }
    }
);

thread_local! {
    static KEY_REQUEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// A keyboard user explicitly selected the chip from the menu. Normal mouse
// interaction must never take focus away from the host editor.
pub(crate) fn focus_chip(window: &WebviewWindow) {
    use tauri::Emitter;
    let w = window.clone();
    let _ = window.with_webview(move |webview| {
        // SAFETY: Tauri owns the live WKWebView for this main-thread callback.
        unsafe {
            let view = webview.inner() as *mut AnyObject;
            let win: *mut AnyObject = msg_send![view, window];
            if win.is_null() { return; }
            KEY_REQUEST.set(true);
            let _: () = msg_send![win, makeKeyWindow];
            let _: bool = msg_send![win, makeFirstResponder: view];
            KEY_REQUEST.set(false);
        }
        let _ = w.emit("pill-focus", ());
    });
}

pub(crate) fn release_chip_focus(window: &WebviewWindow) {
    if let Ok(ptr) = window.ns_window() {
        // SAFETY: called on the AppKit thread with the live pill window.
        let panel = unsafe { &*(ptr as *const NSWindow) };
        if panel.isKeyWindow() {
            panel.resignKeyWindow();
        }
    }
}

fn hud_panel_class() -> &'static objc2::runtime::AnyClass {
    CostBubbleHudPanel::class()
}

static HOTKEY_CALLBACK: OnceLock<Mutex<Option<Arc<dyn Fn(HotkeyAction) + Send + Sync>>>> =
    OnceLock::new();

extern "C" fn carbon_hotkey_handler(
    _next: EventHandlerCallRef,
    event_ref: EventRef,
    _user_data: *mut c_void,
) -> OSStatus {
    if event_ref.is_null() {
        return 0;
    }
    let mut hk_id = EventHotKeyID::default();
    let status = unsafe {
        GetEventParameter(
            event_ref,
            K_EVENT_PARAM_DIRECT_OBJECT,
            TYPE_EVENT_HOT_KEY_ID,
            std::ptr::null_mut(),
            std::mem::size_of::<EventHotKeyID>(),
            std::ptr::null_mut(),
            &mut hk_id as *mut EventHotKeyID as *mut c_void,
        )
    };
    if status != 0 {
        return 0;
    }
    let action = match hk_id.id {
        1 | 4 => Some(HotkeyAction::ZoomIn),
        2 | 5 => Some(HotkeyAction::ZoomOut),
        3 | 6 => Some(HotkeyAction::ZoomReset),
        7 => Some(HotkeyAction::Escape),
        _ => None,
    };
    if let Some(act) = action {
        let cb = HOTKEY_CALLBACK
            .get()
            .and_then(|slot| slot.lock().ok())
            .and_then(|guard| guard.clone());
        if let Some(cb) = cb {
            cb(act);
        }
    }
    0
}

struct MonitorToken(*mut AnyObject);
unsafe impl Send for MonitorToken {}

pub struct MacPlatform {
    last_window: Option<CfOwned>,
    last_web: Option<CfOwned>,
    last_sidebar: Option<CfOwned>,
    last_claude_header: Option<CfOwned>,
    header_gap: Option<Rect>,
    composer: Option<CfOwned>,
    editor_notice: Option<CfOwned>,
    codex_footer: codex_footer::Footer,
    toolbar: toolbar::Toolbar,
    recent_card: Option<(Rect, bool, Instant)>,
    layout_key: Option<(f64, String)>,
    last_frame: Rect,
    last_scan: Instant,
    last_pid: Option<i32>,
    last_frontmost: bool,
    last_picker_shortcut: Instant,
    outside_monitor: Option<MonitorToken>,
    hotkey_handler_installed: bool,
    hotkey_refs: Vec<EventHotKeyRef>,
    hotkeys_active: bool,
}

unsafe impl Send for MacPlatform {}

impl MacPlatform {
    pub fn new() -> Self {
        Self {
            last_window: None,
            last_web: None,
            last_sidebar: None,
            last_claude_header: None,
            header_gap: None,
            composer: None,
            editor_notice: None,
            codex_footer: Default::default(),
            toolbar: Default::default(),
            recent_card: None,
            layout_key: None,
            last_frame: Rect {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            },
            last_scan: Instant::now() - Duration::from_secs(60),
            last_pid: None,
            last_frontmost: false,
            last_picker_shortcut: Instant::now() - Duration::from_secs(60),
            outside_monitor: None,
            hotkey_handler_installed: false,
            hotkey_refs: Vec::new(),
            hotkeys_active: false,
        }
    }

    fn frontmost_app(&self) -> Option<(String, i32)> {
        let workspace = NSWorkspace::sharedWorkspace();
        let app = workspace.frontmostApplication()?;
        let bundle = app.bundleIdentifier()?.to_string();
        let pid = app.processIdentifier();
        Some((bundle, pid))
    }

    fn provider_for_bundle(bundle_id: &str) -> Option<Provider> {
        match bundle_id {
            BUNDLE_T3 => Some(Provider::T3Code),
            BUNDLE_CODEX => Some(Provider::Codex),
            BUNDLE_AGY => Some(Provider::Antigravity),
            BUNDLE_CLAUDE => Some(Provider::Claude),
            _ => None,
        }
    }

    /// Find the topmost visible supported AI window on the active Space when
    /// another app (such as a browser) is frontmost, along with every on-screen
    /// window above it in z-order so the controller can hide if the chip area is covered.
    fn visible_background_target(&self) -> Option<(String, Provider, i32, Rect, Vec<Rect>)> {
        let own_pid = std::process::id() as i32;
        let k_layer = cf_str("kCGWindowLayer")?;
        let k_pid = cf_str("kCGWindowOwnerPID")?;
        let k_alpha = cf_str("kCGWindowAlpha")?;
        let k_bounds = cf_str("kCGWindowBounds")?;
        let raw_list = unsafe {
            CGWindowListCopyWindowInfo(
                K_CG_WINDOW_LIST_OPTION_ON_SCREEN_ONLY | K_CG_WINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS,
                0,
            )
        };
        if raw_list.is_null() {
            return None;
        }
        let list = CfOwned(raw_list);
        let count = unsafe { CFArrayGetCount(list.as_ptr()) };
        let mut occluders = Vec::new();
        for i in 0..count {
            let entry = unsafe { CFArrayGetValueAtIndex(list.as_ptr(), i) };
            if entry.is_null() || unsafe { CFGetTypeID(entry) != CFDictionaryGetTypeID() } {
                continue;
            }
            let pid = cf_dict_i32(entry, &k_pid).unwrap_or(0);
            if pid <= 0 || pid == own_pid {
                continue;
            }
            let layer = cf_dict_i32(entry, &k_layer).unwrap_or(-1);
            // Ignore desktop wallpaper (< 0) and system menu bar (24). Keep normal
            // windows (0), floating panels/sheets (3..23), and pop-up menus (101).
            if layer < 0 || layer == 24 || layer > 101 {
                continue;
            }
            let alpha = cf_dict_f64(entry, &k_alpha).unwrap_or(1.0);
            if alpha <= 0.01 {
                continue;
            }
            let Some(rect) = cf_dict_rect(entry, &k_bounds) else {
                continue;
            };
            if rect.width <= 1.0 || rect.height <= 1.0 {
                continue;
            }
            if layer == 0 && rect.width > 300.0 {
                if let Some(bundle_id) = bundle_id_for_pid(pid) {
                    if let Some(provider) = Self::provider_for_bundle(&bundle_id) {
                        // Skip a completely covered AI window so a visible AI window
                        // on another monitor or side pane can still be found.
                        if !occluders.iter().any(|o: &Rect| o.contains_rect(rect)) {
                            return Some((bundle_id, provider, pid, rect, occluders));
                        }
                    }
                }
            }
            occluders.push(rect);
        }
        None
    }

    fn ensure_hotkey_handler(&mut self) {
        if self.hotkey_handler_installed {
            return;
        }
        let spec = EventTypeSpec {
            event_class: K_EVENT_CLASS_KEYBOARD,
            event_kind: K_EVENT_HOT_KEY_PRESSED,
        };
        let mut handler_ref: EventHandlerRef = std::ptr::null_mut();
        unsafe {
            let target = GetApplicationEventTarget();
            let status = InstallEventHandler(
                target,
                carbon_hotkey_handler,
                1,
                &spec,
                std::ptr::null_mut(),
                &mut handler_ref,
            );
            if status == 0 {
                self.hotkey_handler_installed = true;
            }
        }
    }
}

impl Drop for MacPlatform {
    fn drop(&mut self) {
        for r in self.hotkey_refs.drain(..) {
            unsafe {
                UnregisterEventHotKey(r);
            }
        }
        if let Some(tok) = self.outside_monitor.take() {
            unsafe {
                if let Some(obj) = Retained::from_raw(tok.0) {
                    NSEvent::removeMonitor(&obj);
                }
            }
        }
    }
}

// The WebKit background alone cannot hide the native HUD blur and shadow.
// Called on the main thread when the compact toolbar or panel is laid out.
pub fn set_inline_chrome(window: &WebviewWindow, transparent: bool) {
    let Ok(ptr) = window.ns_window() else { return };
    let ns_win = unsafe { &*(ptr as *const NSWindow) };
    if transparent {
        let _ = window_vibrancy::clear_vibrancy(window);
    } else {
        apply_hud_blur(window);
    }
    ns_win.setHasShadow(!transparent);
}

fn apply_hud_blur(window: &WebviewWindow) {
    let _ = apply_vibrancy(
        window,
        NSVisualEffectMaterial::HudWindow,
        Some(NSVisualEffectState::Active),
        Some(12.0),
    );
}

impl DesktopPlatform for MacPlatform {
    fn is_accessibility_trusted(&self) -> bool {
        unsafe { AXIsProcessTrusted() }
    }

    fn prompt_accessibility(&self) {
        unsafe {
            let key: CFTypeRef = kAXTrustedCheckOptionPrompt as CFTypeRef;
            let val: CFTypeRef = kCFBooleanTrue;
            let dict = CFDictionaryCreate(
                std::ptr::null(),
                &key,
                &val,
                1,
                &kCFTypeDictionaryKeyCallBacks,
                &kCFTypeDictionaryValueCallBacks,
            );
            if !dict.is_null() {
                let _ = AXIsProcessTrustedWithOptions(dict);
                CFRelease(dict);
            }
        }
    }

    fn open_accessibility_settings(&self) {
        let _ = Command::new("/usr/bin/open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
            .spawn();
    }

    fn composer_menu_open(&self) -> bool {
        self.last_frontmost && self.toolbar.menu_open()
    }

    fn composer_bounds(&self) -> Option<Rect> {
        let mut card = ax_bounds(self.composer.as_ref()?).filter(|r| !r.is_empty())?;
        if let Some(row) = self.editor_notice.as_ref().and_then(ax_bounds)
            .filter(|r| attached_to_editor(card, *r))
        {
            card.height = card.max_y() - row.y;
            card.y = row.y;
        }
        Some(self.codex_footer.bounds(card, self.last_frame))
    }

    fn window_still_front(&self, app_id: &str) -> bool {
        self.frontmost_app().is_some_and(|(id, pid)| {
            id == app_id && Some(pid) == self.last_pid
                && ax_app(pid).and_then(|a| ax_attr(&a, "AXFocusedWindow")).as_ref()
                    == self.last_window.as_ref()
        })
    }

    fn frontmost_surface(&mut self) -> Option<Surface> {
        if !self.is_accessibility_trusted() {
            return None;
        }
        let (bundle_id, provider, pid, frontmost, target_cg_rect, occluders) =
            if let Some((bundle_id, pid)) = self.frontmost_app() {
                if let Some(provider) = Self::provider_for_bundle(&bundle_id) {
                    (bundle_id, provider, pid, true, None, Vec::new())
                } else {
                    let (b, p, bg_pid, cg_rect, occ) = self.visible_background_target()?;
                    (b, p, bg_pid, false, Some(cg_rect), occ)
                }
            } else {
                let (b, p, bg_pid, cg_rect, occ) = self.visible_background_target()?;
                (b, p, bg_pid, false, Some(cg_rect), occ)
            };
        self.last_frontmost = frontmost;

        let ax = ax_app(pid)?;
        if let Some(manual_key) = cf_str("AXManualAccessibility") {
            unsafe {
                AXUIElementSetAttributeValue(ax.as_ptr(), manual_key.as_ptr(), kCFBooleanTrue);
            }
        }
        let win = if let Some(cg_rect) = target_cg_rect {
            ax_window_matching(&ax, cg_rect)?
        } else {
            ax_attr(&ax, "AXFocusedWindow")?
        };
        unsafe {
            if CFGetTypeID(win.as_ptr()) != AXUIElementGetTypeID() {
                return None;
            }
        }
        let frame = ax_bounds(&win)?;
        if frame.width <= 300.0 {
            return None;
        }
        let window_changed = self.last_window.as_ref().is_none_or(|prev| prev != &win);
        if window_changed {
            self.codex_footer = Default::default();
            self.composer = None;
            self.editor_notice = None;
            self.last_claude_header = None;
            self.recent_card = None;
        }
        // Live resizing changes the frame every sample. Reuse valid AX
        // handles during the resize instead of walking the tree each time.
        if window_changed
            || self.last_web.is_none()
            || (self.last_frame != frame && self.composer.is_none())
            || self.last_scan.elapsed() >= Duration::from_secs(1)
        {
            self.layout_key = None;
            self.last_scan = Instant::now();
            self.last_frame = frame;
            self.last_window = Some(win.clone());
            self.last_pid = Some(pid);

            let bundle_ref = bundle_id.as_str();
            self.last_web = first_match(
                &win,
                |e, role| {
                    if role != "AXWebArea" {
                        return false;
                    }
                    // Use the outer document even when unsupported. An embedded
                    // preview must never replace the active T3 route.
                    if bundle_ref == BUNDLE_T3 {
                        return true;
                    }
                    let Some(raw_url) = ax_url(e, "AXURL") else {
                        return false;
                    };
                    let Some((scheme, host, _)) = parse_url_parts(&raw_url) else {
                        return false;
                    };
                    match bundle_ref {
                        BUNDLE_CODEX => scheme == "app",
                        BUNDLE_AGY => {
                            antigravity_origin(&scheme, &host)
                                && ax_string(e, "AXTitle")
                                    .unwrap_or_default()
                                    .contains("Antigravity")
                        }
                        BUNDLE_CLAUDE => scheme == "https" && host == "claude.ai",
                        _ => false,
                    }
                },
                false,
            );

            self.last_sidebar = self.last_web.as_ref().and_then(|web| {
                first_match(
                    web,
                    |e, role| {
                        if role != "AXGroup" {
                            return false;
                        }
                        let Some(rect) = ax_bounds(e) else {
                            return false;
                        };
                        if rect.width < 100.0
                            || rect.width >= frame.width * 0.7
                            || rect.height <= frame.height * 0.65
                            || (rect.x - frame.x).abs() >= 15.0
                        {
                            return false;
                        }
                        if bundle_ref == BUNDLE_T3 {
                            return ax_string(e, "AXSubrole").as_deref() == Some("AXLandmarkNavigation")
                                && ["AXDescription", "AXTitle"].iter()
                                    .any(|key| ax_string(e, key).as_deref() == Some("Threads"));
                        }
                        bundle_ref == BUNDLE_CODEX
                            || ax_string(e, "AXDescription").as_deref() == Some("Sidebar")
                            || ax_string(e, "AXTitle").as_deref() == Some("Sidebar")
                    },
                    true,
                )
            });

            self.last_claude_header = if bundle_ref == BUNDLE_CLAUDE {
                self.last_web.as_ref().and_then(|web| {
                    first_match(
                        web,
                        |e, role| {
                            role == "AXToolbar"
                                && ax_string(e, "AXDescription").as_deref()
                                    == Some("Session tools")
                        },
                        true,
                    )
                })
            } else {
                None
            };
        }

        let web = self.last_web.as_ref()?;
        let sidebar_edge = self
            .last_sidebar
            .as_ref()
            .and_then(ax_bounds)
            .map(|r| r.max_x())
            .unwrap_or(frame.x);

        let document = ax_url(web, "AXURL").filter(|s| !s.is_empty());
        let mut route = None;
        let (scheme, host, path) = if provider == Provider::T3Code {
            route = match document.as_deref() {
                Some(url) => super::routes::parse_url_route(provider, url),
                None => super::routes::fallback_route(provider, &ax_string(&win, "AXTitle").unwrap_or_default()),
            };
            (String::new(), String::new(), Vec::new())
        } else {
            let Some(url) = document.as_deref() else {
                self.last_scan = Instant::now() - Duration::from_secs(60);
                return None;
            };
            parse_url_parts(url)?
        };
        let raw_url = document.unwrap_or_else(|| route.clone().unwrap_or_default());
        if provider == Provider::Antigravity && antigravity_origin(&scheme, &host) {
            if path.len() == 3 && path[1] == "c" {
                if let Ok(u) = Uuid::parse_str(&path[2]) {
                    route = Some(u.to_string());
                }
            } else if path.len() <= 1
                || (path.len() == 2 && matches!(path[1].as_str(), "new" | "c"))
            {
                route = Some("new".to_string());
            }
        } else if provider == Provider::Claude
            && host == "claude.ai"
            && scheme == "https"
            && path.len() >= 2
            && matches!(path[1].as_str(), "epitaxy" | "code")
        {
            if path.len() == 3 {
                if let Some(rest) = path[2].strip_prefix("local_") {
                    if let Ok(u) = Uuid::parse_str(rest) {
                        route = Some(u.to_string());
                    }
                } else if path[2] == "new" {
                    route = Some("new".to_string());
                }
            } else if path.len() == 2 {
                route = Some("new".to_string());
            }
        }

        let mut card = None;
        let mut codex_controls = false;
        let mut toolbar_slot = None;
        self.toolbar = Default::default();
        if route.is_some() || (provider == Provider::Codex && scheme == "app") {
            let key = (sidebar_edge, raw_url);
            let refresh = self.layout_key.as_ref() != Some(&key);
            card = if provider == Provider::Codex {
                self.composer.as_ref().and_then(ax_bounds).filter(|r| !r.is_empty())
            } else {
                self.composer_bounds()
            };
            let rediscover = card.is_none() && (refresh || self.recent_card.is_some());
            // A cached side editor can stay valid after the main editor
            // remounts, and Claude swaps between centered draft and bottom cards.
            if rediscover || (matches!(provider, Provider::Codex | Provider::T3Code | Provider::Claude) && refresh) {
                let centered = provider == Provider::Claude && route.as_deref() == Some("new");
                // Only Codex uses cached bounds to prune side chat to the right.
                let cached = if provider == Provider::Codex { self.composer.clone().zip(card) } else { None };
                self.composer = find_composer(web, frame, provider, centered, cached);
                self.editor_notice = None;
                self.codex_footer = Default::default();
                card = self.composer_bounds();
            }
            if provider == Provider::Codex {
                self.last_frame = frame;
                if refresh || self.codex_footer.is_detached() {
                    self.codex_footer = self.composer.as_ref()
                        .map(|editor| codex_footer::Footer::discover(editor, frame))
                        .unwrap_or_default();
                }
                if let Some(editor) = card {
                    self.codex_footer.refresh_rows(&ax, editor, frame);
                    let occupied = self.codex_footer.bounds(editor, frame);
                    codex_controls = occupied.y < editor.y - 3.0;
                    card = Some(occupied);
                }
            }
            if provider == Provider::Claude && (refresh || rediscover) {
                self.editor_notice = self.composer.as_ref().and_then(claude_notice);
                card = self.composer_bounds();
            }
            if let Some(bounds) = card {
                toolbar_slot = self.composer.as_ref().and_then(|input| self.toolbar.measure(provider, input));
                if provider == Provider::Claude && toolbar_slot.is_none() {
                    if self.last_claude_header.as_ref().and_then(ax_bounds).is_none_or(|r| r.is_empty()) {
                        self.last_claude_header = first_match(
                            web,
                            |e, role| {
                                role == "AXToolbar"
                                    && ax_string(e, "AXDescription").as_deref() == Some("Session tools")
                            },
                            true,
                        );
                    }
                    if let Some(header) = self.last_claude_header.as_ref() {
                        toolbar_slot = self.toolbar.measure_claude_header(header);
                    }
                }
                if matches!(provider, Provider::T3Code | Provider::Claude) {
                    if let Some(slot) = toolbar_slot {
                        self.toolbar.check_overlay(&ax, bounds, Some(slot));
                    } else if provider == Provider::T3Code {
                        self.toolbar.check_overlay(&ax, bounds, None);
                    }
                }
                if provider != Provider::T3Code {
                    self.recent_card = Some((bounds, codex_controls, Instant::now()));
                }
            } else if let Some((last, had_controls, seen)) = self.recent_card {
                // The card can be detached and recreated between frames.
                if seen.elapsed() < Duration::from_millis(350) {
                    card = Some(last);
                    codex_controls = had_controls;
                } else {
                    self.recent_card = None;
                    self.layout_key = None;
                }
            }
            if provider == Provider::Codex {
                route = codex_route(&path, card.is_some());
            } else if provider == Provider::T3Code {
                route = t3_visible_route(route, card.is_some());
            }
            let crowded = codex_controls && card.is_some_and(|r| r.y < frame.y + 130.0);
            if refresh || self.layout_key.is_none() || (crowded && self.header_gap.is_none()) {
                self.header_gap = if provider == Provider::Codex && route.is_some()
                    && (card.is_none() || crowded)
                {
                    codex_header_gap(&ax, frame, sidebar_edge)
                } else {
                    None
                };
                self.layout_key = Some(key);
            }
        } else {
            self.composer = None;
            self.editor_notice = None;
            self.codex_footer = Default::default();
            self.recent_card = None;
            self.layout_key = None;
        }

        Some(Surface {
            codex_header_gap: self.header_gap,
            codex_controls,
            toolbar_slot,
            composer: card,
            frontmost,
            occluders,
            provider,
            app_id: bundle_id,
            frame,
            sidebar_edge,
            route,
            screen_visible: visible_rect_for_frame(frame),
        })
    }

    fn cursor_position(&self) -> Option<(f64, f64)> {
        let pt = NSEvent::mouseLocation();
        let primary_h = primary_screen_height();
        if primary_h <= 0.0 {
            return None;
        }
        Some((pt.x, primary_h - pt.y))
    }

    fn open_deep_link(&self, provider: Provider, url: &str) -> Result<(), String> {
        let bundle = match provider {
            Provider::T3Code => BUNDLE_T3,
            Provider::Codex => BUNDLE_CODEX,
            Provider::Claude => BUNDLE_CLAUDE,
            Provider::Antigravity => BUNDLE_AGY,
        };
        let status = Command::new("/usr/bin/open")
            .args(["-b", bundle, url])
            .stderr(std::process::Stdio::null())
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("Couldn’t open this chat".to_string())
        }
    }

    fn try_press_antigravity_sidebar(&self, chat_id: &str) -> bool {
        let target_path = format!("/c/{}", chat_id);
        let Some(ref sidebar) = self.last_sidebar else {
            return false;
        };
        let links = matching_controls(sidebar, |e| {
            if ax_string(e, "AXRole").as_deref() != Some("AXLink") {
                return false;
            }
            let Some(raw) = ax_url(e, "AXURL") else {
                return false;
            };
            if let Some((scheme, host, comps)) = parse_url_parts(&raw) {
                let reconstructed = format!("/{}", comps[1..].join("/"));
                return antigravity_origin(&scheme, &host) && reconstructed == target_path;
            }
            false
        });
        if let Some(link) = links.first() {
            if let Some(press) = cf_str("AXPress") {
                let res = unsafe { AXUIElementPerformAction(link.as_ptr(), press.as_ptr()) };
                return res == K_AX_ERROR_SUCCESS;
            }
        }
        false
    }

    fn trigger_antigravity_picker(&mut self) -> bool {
        let Some((bundle, pid)) = self.frontmost_app() else {
            return false;
        };
        if bundle != BUNDLE_AGY {
            return false;
        }
        self.last_pid = Some(pid);
        if conversation_picker(pid).is_none()
            && self.last_picker_shortcut.elapsed() >= Duration::from_secs(1)
        {
            self.last_picker_shortcut = Instant::now();
            const K_CG_EVENT_FLAG_MASK_COMMAND: u64 = 0x0010_0000;
            for down in [true, false] {
                unsafe {
                    let ev = CGEventCreateKeyboardEvent(std::ptr::null(), 40, down);
                    if !ev.is_null() {
                        CGEventSetFlags(ev, K_CG_EVENT_FLAG_MASK_COMMAND);
                        CGEventPostToPid(pid, ev);
                        CFRelease(ev);
                    }
                }
            }
        }
        true
    }

    fn step_antigravity_picker(
        &self,
        chat_title: &str,
        title_verified: bool,
        attempt_remaining: u8,
    ) -> PickerStepOutcome {
        let Some((bundle, pid)) = self.frontmost_app() else {
            return PickerStepOutcome::Message("Conversation picker unavailable".to_string());
        };
        if bundle != BUNDLE_AGY {
            return PickerStepOutcome::Opened;
        }
        if let Some(dialog) = conversation_picker(pid) {
            if title_verified {
                let matches = matching_controls(&dialog, |e| {
                    ax_string(e, "AXRole").as_deref() == Some("AXStaticText")
                        && ax_string(e, "AXValue")
                            .is_some_and(|v| picker_label_matches(&v, chat_title))
                });
                if matches.len() == 1 {
                    if let Some(press) = cf_str("AXPress") {
                        let res = unsafe {
                            AXUIElementPerformAction(matches[0].as_ptr(), press.as_ptr())
                        };
                        if res == K_AX_ERROR_SUCCESS {
                            return PickerStepOutcome::Opened;
                        }
                    }
                }
            }
            if attempt_remaining == 3 {
                let search = matching_controls(&dialog, |e| {
                    ax_string(e, "AXRole").as_deref() == Some("AXComboBox")
                        && ax_string(e, "AXPlaceholderValue")
                            .is_some_and(|p| p.to_lowercase().contains("conversation"))
                });
                if search.len() == 1
                    && ax_string(&search[0], "AXValue").unwrap_or_default().is_empty()
                {
                    if let (Some(k), Some(v)) = (cf_str("AXValue"), cf_str(chat_title)) {
                        unsafe {
                            AXUIElementSetAttributeValue(
                                search[0].as_ptr(),
                                k.as_ptr(),
                                v.as_ptr(),
                            );
                        }
                    }
                }
            }
            if attempt_remaining == 0 {
                return PickerStepOutcome::Message(
                    "Choose the chat in Antigravity’s picker".to_string(),
                );
            }
        }
        if attempt_remaining == 0 {
            PickerStepOutcome::Message("Conversation picker unavailable".to_string())
        } else {
            PickerStepOutcome::Pending
        }
    }

    fn configure_hud_window(&self, window: &WebviewWindow) {
        let _ = window.set_focusable(false);
        apply_hud_blur(window);
        if let Ok(ns_win_ptr) = window.ns_window() {
            unsafe {
                let obj = ns_win_ptr as *mut AnyObject;
                // Convert to our non-activating NSPanel subclass only if ivar allocation is large enough.
                let orig_cls = object_getClass(obj);
                let panel_cls = hud_panel_class();
                if class_getInstanceSize(panel_cls) <= class_getInstanceSize(orig_cls) {
                    object_setClass(obj, panel_cls);
                }

                let ns_win = &*(ns_win_ptr as *const NSWindow);
                ns_win.setStyleMask(
                    NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
                );
                // Tauri creates an ordinary window before we apply the panel style.
                // Mirror the activation flag that NSPanel sets at construction so
                // clicking a breakdown keeps the provider's Space in front.
                // This AppKit selector is private and may not exist on every OS.
                if ns_win.class().responds_to(objc2::sel!(_setPreventsActivation:)) {
                    let _: () = msg_send![ns_win, _setPreventsActivation: true];
                }
                ns_win.setLevel(NSFloatingWindowLevel);
                ns_win.setHidesOnDeactivate(false);
                ns_win.setOpaque(false);
                ns_win.setHasShadow(true);
                ns_win.setAcceptsMouseMovedEvents(true);
                ns_win.setCollectionBehavior(
                    NSWindowCollectionBehavior::MoveToActiveSpace
                        | NSWindowCollectionBehavior::FullScreenAuxiliary
                        | NSWindowCollectionBehavior::IgnoresCycle,
                );
                let _: () = msg_send![ns_win, setBecomesKeyOnlyIfNeeded: true];
                let _: () = msg_send![ns_win, setFloatingPanel: true];
            }
        }
    }

    fn show_hud_window(&self, window: &WebviewWindow) {
        if let Ok(ns_win_ptr) = window.ns_window() {
            unsafe {
                let ns_win = &*(ns_win_ptr as *const NSWindow);
                ns_win.orderFrontRegardless();
            }
        } else {
            let _ = window.show();
        }
    }

    fn hide_hud_window(&self, window: &WebviewWindow) {
        if let Ok(ns_win_ptr) = window.ns_window() {
            unsafe {
                let ns_win = &*(ns_win_ptr as *const NSWindow);
                // AppKit otherwise leaves the strip fading over the first
                // menu row. Keep normal transitions for unrelated hides.
                if self.composer_menu_open() {
                    let previous = ns_win.animationBehavior();
                    ns_win.setAnimationBehavior(NSWindowAnimationBehavior::None);
                    ns_win.orderOut(None);
                    ns_win.setAnimationBehavior(previous);
                } else {
                    ns_win.orderOut(None);
                }
            }
        } else {
            let _ = window.hide();
        }
    }

    fn set_hud_window_frame(&self, window: &WebviewWindow, rect: Rect) {
        if let Ok(ns_win_ptr) = window.ns_window() {
            let primary_h = primary_screen_height();
            if primary_h > 0.0 {
                let cocoa_y = primary_h - (rect.y + rect.height);
                let ns_rect = NSRect::new(
                    NSPoint::new(rect.x, cocoa_y),
                    NSSize::new(rect.width, rect.height),
                );
                unsafe {
                    let ns_win = &*(ns_win_ptr as *const NSWindow);
                    ns_win.setFrame_display(ns_rect, true);
                }
                return;
            }
        }
        let _ = window.set_position(tauri::LogicalPosition::new(rect.x, rect.y));
        let _ = window.set_size(tauri::LogicalSize::new(rect.width, rect.height));
    }

    fn sync_outside_click_monitor(
        &mut self,
        active: bool,
        on_click: Box<dyn Fn(f64, f64) + Send + Sync>,
    ) {
        if active {
            if self.outside_monitor.is_some() {
                return;
            }
            let cb = Arc::new(on_click);
            let block = RcBlock::new(move |_event: std::ptr::NonNull<NSEvent>| {
                let pt = NSEvent::mouseLocation();
                let primary_h = primary_screen_height();
                if primary_h > 0.0 {
                    cb(pt.x, primary_h - pt.y);
                }
            });
            let mask = NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown;
            let monitor =
                NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &block);
            if let Some(m) = monitor {
                let ptr = Retained::into_raw(m);
                self.outside_monitor = Some(MonitorToken(ptr));
            }
        } else if let Some(tok) = self.outside_monitor.take() {
            unsafe {
                let obj = Retained::from_raw(tok.0);
                if let Some(o) = obj {
                    NSEvent::removeMonitor(&o);
                }
            }
        }
    }

    fn sync_zoom_hotkeys(
        &mut self,
        active: bool,
        on_action: Box<dyn Fn(HotkeyAction) + Send + Sync>,
    ) {
        if active == self.hotkeys_active {
            return;
        }
        if active {
            self.ensure_hotkey_handler();
            let slot = HOTKEY_CALLBACK.get_or_init(|| Mutex::new(None));
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(Arc::from(on_action));
            }
            let sig: u32 = 0x4342_5A4D; // 'CBZM'
            let specs: [(u32, u32, u32); 7] = [
                (1, K_VK_ANSI_EQUAL, CMD_KEY),
                (2, K_VK_ANSI_MINUS, CMD_KEY),
                (3, K_VK_ANSI_0, CMD_KEY),
                (4, K_VK_ANSI_KEYPAD_PLUS, CMD_KEY),
                (5, K_VK_ANSI_KEYPAD_MINUS, CMD_KEY),
                (6, K_VK_ANSI_KEYPAD_0, CMD_KEY),
                (7, K_VK_ESCAPE, 0),
            ];
            let target = unsafe { GetApplicationEventTarget() };
            for (id, code, mods) in specs {
                let mut hk_ref: EventHotKeyRef = std::ptr::null_mut();
                let hk_id = EventHotKeyID { signature: sig, id };
                let status = unsafe {
                    RegisterEventHotKey(code, mods, hk_id, target, 0, &mut hk_ref)
                };
                if status == 0 && !hk_ref.is_null() {
                    self.hotkey_refs.push(hk_ref);
                }
            }
            self.hotkeys_active = true;
        } else {
            for r in self.hotkey_refs.drain(..) {
                unsafe {
                    UnregisterEventHotKey(r);
                }
            }
            if let Some(slot) = HOTKEY_CALLBACK.get() {
                if let Ok(mut guard) = slot.lock() {
                    *guard = None;
                }
            }
            self.hotkeys_active = false;
        }
    }
}

#[cfg(test)]
mod header_tests {
    use super::*;

    #[test]
    fn antigravity_accepts_both_local_transports_only() {
        for scheme in ["http", "https"] {
            let raw = format!("{scheme}://127.0.0.1:4567/c/session?view=1#anchor");
            let (scheme, host, parts) = parse_url_parts(&raw).unwrap();
            assert!(antigravity_origin(&scheme, &host));
            assert_eq!(parts, ["/", "c", "session"]);
        }
        assert!(!antigravity_origin("http", "example.com"));
        assert!(!antigravity_origin("file", "127.0.0.1"));
        assert!(parse_url_parts("http://127.0.0.1:4567@example.com/c/session").is_none());
        assert_eq!(parse_url_parts("app://-/local/session").unwrap().2, ["/", "local", "session"]);
    }

    #[test]
    fn codex_generic_window_needs_a_composer_before_using_saved_selection() {
        let route = |url, composer| codex_route(&parse_url_parts(url).unwrap().2, composer);
        for url in ["app://-/index.html", "app://-/", "app://-/dot", "app://-/plugins"] {
            assert_eq!(route(url, false), None);
        }
        for url in ["app://-/index.html", "app://-/", "app://-/local/client-new-thread%3Aexample"] {
            assert_eq!(route(url, true).as_deref(), Some("current"));
        }
        let id = "10000000-0000-4000-8000-000000000001";
        let thread = format!("app://-/local/{id}?panel=1");
        for composer in [false, true] {
            assert_eq!(route(&thread, composer).as_deref(), Some(id));
        }
    }

    #[test]
    fn t3_drafts_need_an_editor_but_resolved_threads_can_float() {
        assert!(t3_visible_route(None, true).is_none());
        assert!(t3_visible_route(Some("new".into()), false).is_none());
        assert_eq!(t3_visible_route(Some("new".into()), true).as_deref(), Some("new"));
        assert_eq!(t3_visible_route(Some("a:b".into()), false).as_deref(), Some("a:b"));
    }

    #[test]
    fn main_chat_wins_in_either_focus_order() {
        let main = Rect { x: -1100., y: 716., width: 380., height: 100. };
        let side = Rect { x: -680., width: 620., ..main };
        assert!(prefer_composer(Provider::Codex, None, side));
        assert!(prefer_composer(Provider::Codex, Some(side), main));
        assert!(!prefer_composer(Provider::Codex, Some(main), side));
        assert!(!prefer_composer(Provider::Claude, Some(side), main));
        for order in [[side, main], [main, side]] {
            let mut best = None;
            for card in order {
                if prefer_composer(Provider::T3Code, best, card) { best = Some(card); }
            }
            assert_eq!(best, Some(main));
        }
        let frame = Rect { x: -1400., width: 1340., ..main };
        assert!(t3_side_region(frame, side, "AXLandmarkRegion"));
        assert!(!t3_side_region(frame, main, "AXLandmarkRegion"));
    }

    #[test]
    fn distinguishes_editor_from_sidebar_and_message_text() {
        let frame = Rect { x: -2550., y: 30., width: 2550., height: 1410. };
        let card = Rect { x: -2098., y: 1314., width: 810., height: 109. };
        let field = Rect { x: -2085., y: 1330., width: 784., height: 45. };
        assert!(is_composer(Provider::Codex, frame, -2212., card, field, false));
        assert!(!is_composer(Provider::Codex, frame, -1900., card, field, false));
        assert!(!is_composer(Provider::Codex, frame, -2212., card, card, false));
        assert!(!is_composer(Provider::Codex, frame, -2212., Rect { y: 1100., ..card }, field, false));
    }

    #[test]
    fn recognizes_inline_claude_controls_and_attached_notices() {
        let frame = Rect { x: 0., y: 30., width: 2560., height: 1410. };
        let card = Rect { x: 543., y: 1348., width: 842., height: 49. };
        let field = Rect { x: 591., y: 1360., width: 707., height: 24. };
        assert!(is_composer(Provider::Claude, frame, 460., card, field, false));
        assert!(!is_composer(Provider::Claude, frame, 460., field, field, false));
        assert!(!is_composer(Provider::Antigravity, frame, 460., card, field, false));
        let compact = Rect { x: 495., y: 863., width: 590., height: 50. };
        let wide_field = Rect { x: 543., y: 876., width: 533., height: 24. };
        assert!(is_composer(Provider::Claude, Rect { height: 926., ..frame }, 460., compact, wide_field, false));
        let row = Rect { y: 1264., height: 85., ..card };
        assert!(attached_to_editor(card, row));
        assert!(!attached_to_editor(card, Rect { y: 1150., ..row }));
        assert!(!attached_to_editor(card, Rect { width: 1008., ..row }));
    }

    #[test]
    fn recognizes_centered_claude_new_session_card_and_skips_inner_wrapper() {
        let frame = Rect { x: 0., y: 33., width: 1470., height: 923. };
        let field = Rect { x: 623., y: 445., width: 693., height: 55. };
        let inner = Rect { x: 614., y: 441., width: 702., height: 95. };
        let card = Rect { x: 606., y: 432., width: 719., height: 113. };
        let notice = Rect { x: 606., y: 371., width: 719., height: 61. };
        // Active chats keep bottom-docked matching so mid-page editors never match.
        assert!(!is_composer(Provider::Claude, frame, 0., card, field, false));
        // Centered new sessions reject the zero-right-padding inner wrapper and pick the card.
        assert!(!is_composer(Provider::Claude, frame, 0., inner, field, true));
        assert!(is_composer(Provider::Claude, frame, 0., card, field, true));
        assert!(attached_to_editor(card, notice));
    }

    #[test]
    fn antigravity_uses_the_toolbar_card_even_for_a_multiline_field() {
        let frame = Rect { x: 0., y: 30., width: 2560., height: 1410. };
        for growth in [0., 100.] {
            let card = Rect { x: 969., y: 1314. - growth, width: 920., height: 97. + growth };
            let field = Rect { x: 974., y: 1318. - growth, width: 911., height: 49. + growth };
            assert!(is_composer(Provider::Antigravity, frame, 308., card, field, false));
            assert!(!is_composer(Provider::Antigravity, frame, 308., field, field, false));
        }
    }

    #[test]
    fn detect_title_gap_without_counting_the_toolbar_as_a_button() {
        let frame = Rect {
            x: 0.0,
            y: 33.0,
            width: 1009.0,
            height: 820.0,
        };
        let bar = Rect {
            x: 307.0,
            width: 702.0,
            height: 48.0,
            ..frame
        };
        let title = Rect {
            x: 320.0,
            y: 42.0,
            width: 125.0,
            height: 30.0,
        };
        let button = Rect {
            x: 757.0,
            width: 38.0,
            ..title
        };
        let gap = measure_header(frame, bar.x, |x, y| {
            [title, button, bar].into_iter().find(|r| r.contains(x, y))
        })
        .unwrap();
        assert_eq!((gap.x, gap.width), (457.0, 290.0));
        assert_eq!(measure_header(frame, bar.x, |_, _| Some(bar)), None);
        assert_eq!(measure_header(frame, bar.x, |_, _| None), None);
    }
}
