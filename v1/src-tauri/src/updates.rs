//! Check the public release feed off the HUD thread. Mac users can also opt into following global npm updates.
use std::{io::Read, sync::Mutex, thread, time::Duration};

use semver::Version;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const FEED: &str = "https://api.github.com/repos/anopows/cost-bubble/releases/latest";
const HOUR: Duration = Duration::from_secs(60 * 60);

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
    installing: bool,
    error: Option<String>,
}

impl Status {
    fn finish(&mut self, latest: Option<Version>) {
        self.checking = false;
        self.failed = latest.is_none();
        if let Some(latest) = latest {
            self.checked = true;
            if self.available.as_deref() != Some(&latest.to_string()) {
                self.error = None;
            }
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
        if s.checking || s.installing {
            return HOUR;
        }
        s.checking = true;
    }
    notify(app);
    let latest = fetch();
    app.state::<Mutex<Status>>().lock().unwrap().finish(latest);
    notify(app);
    HOUR
}

pub fn start(app: &AppHandle) {
    let app = app.clone();
    thread::spawn(move || {
        #[cfg(target_os = "macos")]
        if let Some(root) = std::env::var_os("COST_BUBBLE_NPM_PACKAGE") {
            follow_npm(&app, std::path::Path::new(&root));
            return;
        }
        loop {
            let started = std::time::Instant::now();
            thread::sleep(check(&app).saturating_sub(started.elapsed()));
        }
    });
}

#[tauri::command]
pub fn update_action(app: AppHandle) {
    release_action(app);
}

// Only the opted-in login agent gets a package path. Keep the normal hourly
// GitHub check for menu updates and back off after a failed installation.
#[cfg(target_os = "macos")]
fn follow_npm(app: &AppHandle, root: &std::path::Path) {
    use std::time::Instant;
    let mut next_check = Instant::now();
    let mut retry = Instant::now();
    loop {
        if Instant::now() >= next_check {
            next_check = Instant::now() + check(app);
        }
        if Instant::now() >= retry {
            if let Some(target) = mac_update::npm_target(root, CURRENT) {
                let state = app.state::<Mutex<Status>>();
                let mut s = state.lock().unwrap();
                if !s.checking && !s.installing {
                    s.installing = true;
                    s.error = None;
                    drop(s);
                    notify(app);
                    let error = mac_update::install_npm(root, &target);
                    install_failed(app, error);
                    retry = Instant::now() + HOUR;
                }
            }
        }
        thread::sleep(Duration::from_secs(60));
    }
}

#[cfg(target_os = "macos")]
fn install_failed(app: &AppHandle, error: &str) {
    {
        let state = app.state::<Mutex<Status>>();
        let mut s = state.lock().unwrap();
        s.installing = false;
        s.error = Some(error.into());
    }
    notify(app);
}

// Keep the in-panel “View” action a release notes link.
#[cfg(target_os = "macos")]
#[tauri::command]
pub fn install_update(app: AppHandle, version: String) {
    let should_install = {
        let state = app.state::<Mutex<Status>>();
        let mut s = state.lock().unwrap();
        s.begin_install(&version)
    };
    if !should_install {
        return;
    }
    notify(&app);
    thread::spawn(move || {
        // The new binary handles the fresh-process restart before AppKit starts.
        install_failed(&app, mac_update::install(&version));
    });
}

impl Status {
    #[cfg(target_os = "macos")]
    fn begin_install(&mut self, version: &str) -> bool {
        if self.checking || self.installing || self.available.as_deref() != Some(version) {
            return false;
        }
        self.installing = true;
        self.error = None;
        true
    }
}

#[cfg(target_os = "macos")]
mod mac_update;

#[cfg(target_os = "macos")]
pub use mac_update::restart_after_update;

fn release_action(app: AppHandle) {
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

    #[cfg(target_os = "macos")]
    #[test]
    fn installs_only_the_offered_version_once() {
        assert_eq!(HOUR.as_secs(), 3600);
        let mut status = Status::default();
        assert!(!status.begin_install("99.0.0"));
        status.finish(Some(Version::new(99, 0, 0)));
        assert!(!status.begin_install("99.0.1"));
        assert!(status.begin_install("99.0.0"));
        assert!(!status.begin_install("99.0.0"));
    }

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
