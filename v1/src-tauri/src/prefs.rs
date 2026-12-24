use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Auto,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum SessionOrder {
    Decay,
    Cost,
    Recent,
}

impl SessionOrder {
    // The stored names predate the labels. Keep them so saved choices survive.
    pub const ALL: [(Self, &'static str, &'static str); 3] = [
        (Self::Cost, "sort_cost", "Cost"),
        (Self::Recent, "sort_recent", "Most recent"),
        (Self::Decay, "sort_active", "Active now"),
    ];

    pub fn as_str(&self) -> &'static str {
        Self::ALL.iter().find(|(o, ..)| o == self).map_or("", |(.., label)| label)
    }

    pub fn next(&self) -> Self {
        match self {
            SessionOrder::Decay => SessionOrder::Cost,
            SessionOrder::Cost => SessionOrder::Recent,
            SessionOrder::Recent => SessionOrder::Decay,
        }
    }
}

impl Default for SessionOrder {
    fn default() -> Self {
        SessionOrder::Decay
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct DragOffset {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub theme: Theme,
    pub pill_width: f64,
    pub fit_titles: bool,
    pub show_all_chats: bool,
    pub hud_hidden: bool,
    pub session_order: SessionOrder,
    pub list_zoom_steps: i32,
    pub accessibility_available: bool,
    pub did_request_accessibility: bool,
    #[cfg(target_os = "macos")]
    pub remember_codex_position: bool,
    #[cfg(target_os = "macos")]
    pub remember_claude_position: bool,
    #[cfg(target_os = "macos")]
    pub remember_antigravity_position: bool,
    #[cfg(target_os = "macos")]
    pub remember_t3code_position: bool,
    pub drag_offsets: HashMap<String, DragOffset>,
    /// The user allowed asking Antigravity's local server for its limits.
    pub antigravity_limits: bool,
    /// The user allowed asking GitHub for Copilot limits using their local token.
    pub copilot_limits: bool,
    /// Monthly dollars by app, for gateways and API keys without a plan.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub budgets: BTreeMap<String, f64>,
    /// User overrides for discovered or custom model providers.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub provider_overrides: BTreeMap<String, cost_bubble_core::ProviderOverride>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: Theme::Auto,
            pill_width: 336.0,
            fit_titles: false,
            show_all_chats: false,
            hud_hidden: false,
            session_order: SessionOrder::Decay,
            list_zoom_steps: 0,
            accessibility_available: false,
            did_request_accessibility: false,
            #[cfg(target_os = "macos")]
            remember_codex_position: false,
            #[cfg(target_os = "macos")]
            remember_claude_position: false,
            #[cfg(target_os = "macos")]
            remember_antigravity_position: false,
            #[cfg(target_os = "macos")]
            remember_t3code_position: false,
            drag_offsets: HashMap::new(),
            antigravity_limits: false,
            copilot_limits: false,
            budgets: BTreeMap::new(),
            provider_overrides: BTreeMap::new(),
        }
    }
}

#[cfg(target_os = "macos")]
use crate::platform::Provider;

#[cfg(target_os = "macos")]
impl Prefs {
    pub fn remembers_position(&self, provider: Provider) -> bool {
        match provider {
            Provider::Codex => self.remember_codex_position,
            Provider::Claude => self.remember_claude_position,
            Provider::Antigravity => self.remember_antigravity_position,
            Provider::T3Code => self.remember_t3code_position,
        }
    }

    pub fn set_remember_position(&mut self, provider: Provider, remember: bool) {
        match provider {
            Provider::Codex => self.remember_codex_position = remember,
            Provider::Claude => self.remember_claude_position = remember,
            Provider::Antigravity => self.remember_antigravity_position = remember,
            Provider::T3Code => self.remember_t3code_position = remember,
        }
    }
}

impl Prefs {
    pub fn path() -> PathBuf {
        let base = dirs::config_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("io.github.anopows.cost-bubble").join("prefs.json")
    }

    pub fn load_for_startup(path: &Path, trusted: bool) -> Self {
        let mut prefs = Self::load_from(path);
        // Leave existing files intact when a new release adds defaulted fields.
        if prefs.accessibility_available != trusted {
            prefs.did_request_accessibility = trusted;
            prefs.accessibility_available = trusted;
            prefs.save_to(path);
        } else if !path.exists() {
            prefs.save_to(path);
        }
        prefs
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(bytes) = fs::read(path) else {
            return Self::default();
        };
        let mut prefs: Self = serde_json::from_slice(&bytes).unwrap_or_default();
        prefs.budgets.retain(|_, v| v.is_finite() && *v > 0.0);
        prefs.list_zoom_steps = prefs.list_zoom_steps.clamp(-2, 4);
        if !(240.0..=520.0).contains(&prefs.pill_width) {
            prefs.pill_width = 336.0;
        }
        prefs
    }

    pub fn save(&self) {
        self.save_to(&Self::path());
    }

    pub fn save_to(&self, path: &Path) {
        let Some(parent) = path.parent() else { return };
        if fs::create_dir_all(parent).is_err() {
            return;
        }
        let tmp = parent.join("prefs.json.tmp");
        if let Ok(mut file) = fs::File::create(&tmp) {
            if serde_json::to_writer_pretty(&mut file, self).is_ok() {
                let _ = file.flush();
                let _ = fs::rename(&tmp, path);
            }
        }
    }

    pub fn zoom(&self) -> f64 {
        1.12f64.powi(self.list_zoom_steps.clamp(-2, 4))
    }

    pub fn preferred_width(&self) -> f64 {
        if (240.0..=520.0).contains(&self.pill_width) {
            self.pill_width
        } else {
            336.0
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn startup_preserves_legacy_file_until_access_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prefs.json");
    let legacy = br#"{"accessibility_available":true,"did_request_accessibility":true}"#;
    fs::write(&path, legacy).unwrap();
    let prefs = Prefs::load_for_startup(&path, true);
    assert!(!prefs.remembers_position(Provider::T3Code));
    assert_eq!(fs::read(&path).unwrap(), legacy);

    Prefs::load_for_startup(&path, false);
    let revoked = Prefs::load_from(&path);
    assert!(!revoked.accessibility_available && !revoked.did_request_accessibility);
    Prefs::load_for_startup(&path, true);
    let granted = Prefs::load_from(&path);
    assert!(granted.accessibility_available && granted.did_request_accessibility);
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn t3_position_is_opt_in_for_existing_preferences() {
    let mut prefs: Prefs = serde_json::from_str(r#"{"remember_codex_position":true}"#).unwrap();
    assert!(prefs.remembers_position(Provider::Codex));
    assert!(!prefs.remembers_position(Provider::T3Code));
    prefs.set_remember_position(Provider::T3Code, true);
    let restored: Prefs = serde_json::from_str(&serde_json::to_string(&prefs).unwrap()).unwrap();
    assert!(restored.remembers_position(Provider::T3Code));
}
