//! Check the public release feed off the HUD thread. Never execute a download.
use std::{io::Read, sync::Mutex, thread, time::Duration};

use semver::Version;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const FEED: &str = "https://api.github.com/repos/anopows/cost-bubble/releases/latest";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const RETRY: Duration = Duration::from_secs(60 * 60);

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

fn stable_release(body: impl Read) -> Option<Version> {
    let release: Release = serde_json::from_reader(body.take(512 * 1024)).ok()?;
    let v = Version::parse(release.tag_name.strip_prefix('v')?).ok()?;
    (!release.draft && !release.prerelease && v.pre.is_empty() && v.build.is_empty()).then_some(v)
}

fn fetch() -> Option<Version> {
    let response = ureq::get(FEED)
        .set("User-Agent", "Cost-Bubble")
        .timeout(Duration::from_secs(10))
        .call()
        .ok()?;
    stable_release(response.into_reader())
}

#[derive(Clone, Default, Serialize)]
pub struct Status {
    pub available: Option<String>,
    pub checking: bool,
    failed: bool,
    checked: bool,
}

impl Status {
    fn finish(&mut self, latest: Option<Version>) {
        self.checking = false;
        self.failed = latest.is_none();
        if let Some(latest) = latest {
            self.checked = true;
            self.available =
                (latest > Version::parse(CURRENT).unwrap()).then(|| latest.to_string());
        }
    }

    pub fn label(&self) -> String {
        if let Some(v) = &self.available {
            format!("Cost Bubble {v} available ↗")
        } else if self.checking {
            "Checking for updates…".into()
        } else if self.failed {
            "Check failed · Retry".into()
        } else if self.checked {
            format!("{CURRENT} is up to date · Check again")
        } else {
            "Check for updates".into()
        }
    }
}

#[tauri::command]
pub fn update_status(app: AppHandle) -> Status {
    status(&app)
}

pub fn status(app: &AppHandle) -> Status {
    app.state::<Mutex<Status>>().lock().unwrap().clone()
}

fn notify(app: &AppHandle) {
    let _ = app.emit_to("tray", "update-status", status(app));
    crate::dispatch_action(app, crate::HudAction::RefreshTray);
}

// Only one request at a time, including manual checks made during startup.
fn check(app: &AppHandle) -> Duration {
    {
        let state = app.state::<Mutex<Status>>();
        let mut s = state.lock().unwrap();
        if s.checking {
            return RETRY;
        }
        s.checking = true;
    }
    notify(app);
    let latest = fetch();
    let delay = if latest.is_some() { DAY } else { RETRY };
    app.state::<Mutex<Status>>().lock().unwrap().finish(latest);
    notify(app);
    delay
}

pub fn start(app: &AppHandle) {
    let app = app.clone();
    thread::spawn(move || loop {
        thread::sleep(check(&app));
    });
}

#[tauri::command]
pub fn update_action(app: AppHandle) {
    thread::spawn(move || {
        if let Some(version) = status(&app).available {
            // Construct the destination locally from a parsed stable version.
            let url = format!("https://github.com/anopows/cost-bubble/releases/tag/v{version}");
            #[cfg(target_os = "macos")]
            let _ = std::process::Command::new("/usr/bin/open")
                .arg(url)
                .status();
            #[cfg(target_os = "linux")]
            let _ = gtk::gio::AppInfo::launch_default_for_uri(
                &url,
                None::<&gtk::gio::AppLaunchContext>,
            );
            #[cfg(windows)]
            unsafe {
                use windows::core::{w, PCWSTR};
                use windows::Win32::System::Com::*;
                use windows::Win32::UI::Shell::ShellExecuteW;
                use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

                let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
                let wide: Vec<_> = url.encode_utf16().chain(Some(0)).collect();
                let _ = ShellExecuteW(
                    None,
                    w!("open"),
                    PCWSTR(wide.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                );
                if com.is_ok() {
                    CoUninitialize();
                }
            }
        } else {
            check(&app);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_stable_version_tags() {
        for (tag, draft, prerelease, valid) in [
            ("v3.1.1", false, false, true),
            ("v4.0.0", true, false, false),
            ("v4.0.0", false, true, false),
            ("v3.2.0-rc.1", false, false, false),
            ("v4.0.0+build", false, false, false),
            ("v3.3.0/other", false, false, false),
            ("latest", false, false, false),
        ] {
            let body = serde_json::json!({"tag_name":tag,"draft":draft,"prerelease":prerelease})
                .to_string();
            assert_eq!(stable_release(body.as_bytes()).is_some(), valid, "{tag}");
        }
        assert!(stable_release(b"{}".as_slice()).is_none());
    }

    #[test]
    fn checks_numerically_and_retains_known_update_when_offline() {
        let mut s = Status::default();
        s.finish(None);
        assert!(s.label().contains("Retry"));
        let mut v = Version::parse(CURRENT).unwrap();
        s.finish(Some(v.clone()));
        assert!(s.available.is_none() && s.label().contains("up to date"));
        v.minor += 10;
        s.finish(Some(v.clone()));
        s.finish(None);
        assert_eq!(s.available, Some(v.to_string()));
        s.finish(Some(Version::new(0, 1, 0)));
        assert_eq!(s.available, None);
    }

    #[test]
    #[ignore = "live public GitHub release feed"]
    fn live_release() {
        println!(
            "Stable Cost Bubble version {}",
            fetch().expect("public release")
        );
    }
}
