//! Install desktop input listeners only while the controller needs them.
use super::{cursor, HotkeyAction};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

type Click = Box<dyn Fn(f64, f64) + Send + Sync>;
thread_local! {
    static CLICK: RefCell<Option<(Arc<AtomicU32>, Click)>> = const { RefCell::new(None) };
}

unsafe extern "system" fn mouse(code: i32, msg: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32
        && matches!(
            msg.0 as u32,
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN
        )
    {
        let pt = (*(data.0 as *const MSLLHOOKSTRUCT)).pt;
        CLICK.with_borrow(|handler| {
            if let Some((dpi, callback)) = handler {
                let (x, y) = cursor(pt, dpi.load(Ordering::Relaxed));
                callback(x, y);
            }
        });
    }
    CallNextHookEx(None, code, msg, data)
}

pub(super) struct Listener(u32);

impl Listener {
    fn start(run: impl FnOnce() + Send + 'static) -> Option<Self> {
        let (tx, rx) = mpsc::sync_channel(1);
        thread::spawn(move || unsafe {
            // PostThreadMessage requires the target thread to have a message queue.
            let mut msg = MSG::default();
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            if tx.send(GetCurrentThreadId()).is_ok() {
                run();
            }
        });
        rx.recv().ok().map(Self)
    }

    pub(super) fn clicks(dpi: Arc<AtomicU32>, callback: Click) -> Option<Self> {
        Self::start(move || unsafe {
            let module = GetModuleHandleW(None).ok().map(|m| HINSTANCE(m.0));
            let Ok(hook) = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), module, 0) else {
                return;
            };
            CLICK.set(Some((dpi, callback)));
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {}
            let _ = UnhookWindowsHookEx(hook);
            CLICK.set(None);
        })
    }

    pub(super) fn keys(callback: Box<dyn Fn(HotkeyAction) + Send + Sync>) -> Option<Self> {
        Self::start(move || unsafe {
            let keys = [
                (MOD_CONTROL, VK_OEM_PLUS, HotkeyAction::ZoomIn),
                (MOD_CONTROL | MOD_SHIFT, VK_OEM_PLUS, HotkeyAction::ZoomIn),
                (MOD_CONTROL, VK_ADD, HotkeyAction::ZoomIn),
                (MOD_CONTROL, VK_OEM_MINUS, HotkeyAction::ZoomOut),
                (MOD_CONTROL, VK_SUBTRACT, HotkeyAction::ZoomOut),
                (MOD_CONTROL, VK_0, HotkeyAction::ZoomReset),
                (HOT_KEY_MODIFIERS(0), VK_ESCAPE, HotkeyAction::Escape),
            ];
            let mut registered = Vec::new();
            for (i, (mods, key, _)) in keys.iter().enumerate() {
                if RegisterHotKey(None, i as i32 + 1, *mods | MOD_NOREPEAT, key.0.into()).is_ok() {
                    registered.push(i as i32 + 1);
                }
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                if msg.message == WM_HOTKEY {
                    if let Some((_, _, action)) = keys.get(msg.wParam.0.wrapping_sub(1)) {
                        callback(*action);
                    }
                }
            }
            for id in registered {
                let _ = UnregisterHotKey(None, id);
            }
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.0, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}
