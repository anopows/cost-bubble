use std::cell::Cell;
use std::path::Path;
use std::process::Command;

use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSCursor, NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession,
    NSDraggingSource, NSEvent, NSPasteboardWriting,
    NSScreen, NSView, NSWindow, NSWindowCollectionBehavior, NSWorkspace,
};
use objc2_foundation::{MainThreadMarker, NSArray, NSPoint, NSRect, NSSize, NSString, NSURL};
use serde::Serialize;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use window_vibrancy::{apply_vibrancy, NSVisualEffectMaterial, NSVisualEffectState};

const ACCESS_WINDOW_LABEL: &str = "access";
const ACCESS_WIDTH: f64 = 328.0;
const ACCESS_HEIGHT: f64 = 344.0;
const DRAG_THRESHOLD_PT: f64 = 3.0;
const DRAG_ICON_SIZE: f64 = 48.0;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppBundleInfo {
    pub name: String,
    pub path: String,
}

struct DragCardIvars {
    down_point: Cell<Option<NSPoint>>,
    dragged: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DragCardIvars]
    #[name = "CostBubbleDragCardView"]
    struct DragCardView;

    unsafe impl NSObjectProtocol for DragCardView {}

    unsafe impl NSDraggingSource for DragCardView {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn dragging_session_source_operation_mask(
            &self,
            _session: &NSDraggingSession,
            _context: NSDraggingContext,
        ) -> NSDragOperation {
            NSDragOperation::Copy | NSDragOperation::Link | NSDragOperation::Generic
        }
    }

    impl DragCardView {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let pt = self.convertPoint_fromView(event.locationInWindow(), None);
            self.ivars().down_point.set(Some(pt));
            self.ivars().dragged.set(false);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            self.ivars().down_point.set(None);
            self.ivars().dragged.set(false);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            if self.ivars().dragged.get() {
                return;
            }
            let pt = self.convertPoint_fromView(event.locationInWindow(), None);
            let Some(down) = self.ivars().down_point.get() else {
                return;
            };
            if (pt.x - down.x).hypot(pt.y - down.y) < DRAG_THRESHOLD_PT {
                return;
            }
            self.ivars().dragged.set(true);

            let mtm = self.mtm();
            let info = app_bundle_info();
            let ns_path = NSString::from_str(&info.path);
            let file_url = NSURL::fileURLWithPath_isDirectory(&ns_path, true);
            // The URL writes every file type a drop target may ask for.
            let writer: &ProtocolObject<dyn NSPasteboardWriting> =
                ProtocolObject::from_ref(&*file_url);

            let item = NSDraggingItem::initWithPasteboardWriter(mtm.alloc(), writer);
            let icon = NSWorkspace::sharedWorkspace().iconForFile(&ns_path);
            icon.setSize(NSSize::new(DRAG_ICON_SIZE, DRAG_ICON_SIZE));

            let drag_frame = NSRect::new(
                NSPoint::new(
                    pt.x - DRAG_ICON_SIZE / 2.0,
                    pt.y - DRAG_ICON_SIZE / 2.0,
                ),
                NSSize::new(DRAG_ICON_SIZE, DRAG_ICON_SIZE),
            );
            // SAFETY: icon is a valid NSImage owned for the duration of this call.
            unsafe {
                item.setDraggingFrame_contents(drag_frame, Some(&icon));
            }

            let items = NSArray::from_retained_slice(&[item]);
            let source_proto: &ProtocolObject<dyn NSDraggingSource> =
                ProtocolObject::from_ref(self);
            self.beginDraggingSessionWithItems_event_source(&items, event, source_proto);
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            let cursor = NSCursor::openHandCursor();
            self.addCursorRect_cursor(self.bounds(), &cursor);
        }
    }
);

impl DragCardView {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = mtm.alloc().set_ivars(DragCardIvars {
            down_point: Cell::new(None),
            dragged: Cell::new(false),
        });
        // SAFETY: Calling -[NSView initWithFrame:] on a freshly allocated DragCardView.
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

fn dom_rect_to_appkit(
    content_height: f64,
    is_flipped: bool,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> NSRect {
    let width = width.max(0.0);
    let height = height.max(0.0);
    let appkit_y = if is_flipped {
        y
    } else {
        content_height - y - height
    };
    NSRect::new(NSPoint::new(x, appkit_y), NSSize::new(width, height))
}

pub(crate) fn resolve_app_bundle(exe: &Path) -> AppBundleInfo {
    for ancestor in exe.ancestors() {
        if ancestor
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
        {
            if let Some(name) = ancestor.file_name().and_then(|n| n.to_str()) {
                return AppBundleInfo {
                    name: name.to_owned(),
                    path: ancestor.to_string_lossy().into_owned(),
                };
            }
        }
    }
    AppBundleInfo {
        name: "Cost Bubble.app".to_owned(),
        path: exe.to_string_lossy().into_owned(),
    }
}

fn position_helper_window(ns_win: &NSWindow, mtm: MainThreadMarker) {
    let Some(screen) = NSScreen::mainScreen(mtm) else {
        return;
    };
    let vf = screen.visibleFrame();
    let x = (vf.origin.x + vf.size.width - ACCESS_WIDTH - 28.0).max(vf.origin.x + 12.0);
    let y = (vf.origin.y + vf.size.height - ACCESS_HEIGHT - 48.0).max(vf.origin.y + 12.0);
    ns_win.setFrameOrigin(NSPoint::new(x, y));
}

pub fn show_access_helper(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(existing) = handle.get_webview_window(ACCESS_WINDOW_LABEL) {
            let _ = existing.show();
            let _ = existing.set_focus();
            return;
        }

        let Ok(win) = WebviewWindowBuilder::new(
            &handle,
            ACCESS_WINDOW_LABEL,
            WebviewUrl::App("access.html".into()),
        )
        .title("Allow Accessibility")
        .inner_size(ACCESS_WIDTH, ACCESS_HEIGHT)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .resizable(false)
        .skip_taskbar(true)
        .shadow(true)
        .visible(false)
        .build()
        else {
            return;
        };

        let _ = apply_vibrancy(
            &win,
            NSVisualEffectMaterial::HudWindow,
            Some(NSVisualEffectState::Active),
            Some(12.0),
        );

        if let (Some(mtm), Ok(ptr)) = (MainThreadMarker::new(), win.ns_window()) {
            // SAFETY: Tauri supplies a valid NSWindow pointer on the main thread.
            let ns_win = unsafe { &*(ptr as *const NSWindow) };
            ns_win.setHidesOnDeactivate(false);
            ns_win.setCollectionBehavior(
                NSWindowCollectionBehavior::MoveToActiveSpace
                    | NSWindowCollectionBehavior::FullScreenAuxiliary,
            );
            position_helper_window(ns_win, mtm);
        }

        let _ = win.show();
        let _ = win.set_focus();
    });
}

#[tauri::command]
pub fn app_bundle_info() -> AppBundleInfo {
    match std::env::current_exe() {
        Ok(exe) => resolve_app_bundle(&exe),
        Err(_) => AppBundleInfo {
            name: "Cost Bubble.app".to_owned(),
            path: "/Applications/Cost Bubble.app".to_owned(),
        },
    }
}

#[tauri::command]
pub fn reveal_app_in_finder() {
    let info = app_bundle_info();
    let _ = Command::new("/usr/bin/open")
        .arg("-R")
        .arg(&info.path)
        .spawn();
}

#[tauri::command]
pub fn open_accessibility_settings(app: AppHandle) {
    crate::dispatch_action(&app, crate::HudAction::OpenAccessibility);
}

#[tauri::command]
pub fn close_access_helper(app: AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = handle.get_webview_window(ACCESS_WINDOW_LABEL) {
            let _ = win.close();
        }
    });
}

#[tauri::command]
pub fn set_drag_card_rect(
    window: WebviewWindow,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<(), String> {
    let win = window.clone();
    window
        .run_on_main_thread(move || {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let Ok(ptr) = win.ns_window() else {
                return;
            };
            // SAFETY: Tauri supplies a valid NSWindow pointer on the main thread.
            let ns_win = unsafe { &*(ptr as *const NSWindow) };
            let Some(content_view) = ns_win.contentView() else {
                return;
            };

            let frame = dom_rect_to_appkit(
                content_view.bounds().size.height,
                content_view.isFlipped(),
                x,
                y,
                width,
                height,
            );

            for subview in content_view.subviews() {
                if let Some(existing) = subview.downcast_ref::<DragCardView>() {
                    existing.setFrame(frame);
                    ns_win.invalidateCursorRectsForView(existing);
                    return;
                }
            }

            let view = DragCardView::new(mtm, frame);
            content_view.addSubview(&view);
            ns_win.invalidateCursorRectsForView(&view);
        })
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn resolves_packaged_app_bundle_from_executable() {
        let exe = PathBuf::from("/Applications/Cost Bubble.app/Contents/MacOS/cost-bubble");
        assert_eq!(
            resolve_app_bundle(&exe),
            AppBundleInfo {
                name: "Cost Bubble.app".to_owned(),
                path: "/Applications/Cost Bubble.app".to_owned(),
            }
        );
    }

    #[test]
    fn resolves_local_variant_bundle_name() {
        let exe = PathBuf::from(
            "/Users/dev/Applications/Cost Bubble Local.app/Contents/MacOS/cost-bubble",
        );
        assert_eq!(
            resolve_app_bundle(&exe),
            AppBundleInfo {
                name: "Cost Bubble Local.app".to_owned(),
                path: "/Users/dev/Applications/Cost Bubble Local.app".to_owned(),
            }
        );
    }

    #[test]
    fn falls_back_to_default_name_when_unpackaged() {
        let exe = PathBuf::from("/Users/dev/repo/target/debug/cost-bubble");
        assert_eq!(
            resolve_app_bundle(&exe),
            AppBundleInfo {
                name: "Cost Bubble.app".to_owned(),
                path: "/Users/dev/repo/target/debug/cost-bubble".to_owned(),
            }
        );
    }

    #[test]
    fn converts_dom_top_left_rect_to_appkit_bottom_left() {
        let rect = dom_rect_to_appkit(344.0, false, 16.0, 72.0, 296.0, 64.0);
        assert_eq!(rect.origin.x, 16.0);
        assert_eq!(rect.origin.y, 208.0);
        assert_eq!(rect.size.width, 296.0);
        assert_eq!(rect.size.height, 64.0);
    }

    #[test]
    fn preserves_y_for_flipped_content_view() {
        let rect = dom_rect_to_appkit(344.0, true, 16.0, 72.0, 296.0, 64.0);
        assert_eq!(rect.origin.y, 72.0);
    }
}
