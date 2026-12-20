//! Windows may pump messages while activating a protocol handler. Keep that work
//! off the HUD thread, which holds the controller lock while handling a row click.
use super::Provider;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use windows::core::{w, PCWSTR};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub(super) struct Links {
    requests: Sender<(Provider, String)>,
    pub errors: Receiver<(Provider, String)>,
}

impl Links {
    pub fn new() -> Self {
        let (requests, rx) = mpsc::channel::<(Provider, String)>();
        let (tx, errors) = mpsc::channel();
        thread::spawn(move || unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            for (provider, url) in rx {
                let wide: Vec<u16> = url.encode_utf16().chain(Some(0)).collect();
                let mut info = SHELLEXECUTEINFOW {
                    cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                    fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
                    lpVerb: w!("open"),
                    lpFile: PCWSTR(wide.as_ptr()),
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                };
                if let Err(e) = com.ok().and_then(|_| ShellExecuteExW(&mut info)) {
                    let _ = tx.send((
                        provider,
                        format!(
                            "Could not open the {} link: {}",
                            provider.display_name(),
                            e.message()
                        ),
                    ));
                }
            }
            if com.is_ok() {
                CoUninitialize();
            }
        });
        Self { requests, errors }
    }

    pub fn open(&self, provider: Provider, url: &str) -> Result<(), String> {
        let valid = match provider {
            Provider::T3Code => super::super::routes::valid_t3_link(url),
            Provider::Codex => url.strip_prefix("codex://threads/")
                .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok()),
            Provider::Claude => url.strip_prefix("claude://claude.ai/epitaxy/local_")
                .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok()),
            _ => return Err("Unsupported chat link".into()),
        };
        if !valid {
            return Err("Invalid chat link".into());
        }
        self.requests
            .send((provider, url.into()))
            .map_err(|_| "Chat navigation is unavailable".into())
    }
}
