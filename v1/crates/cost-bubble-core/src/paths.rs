use std::env;
use std::path::{Path, PathBuf};

/// Cross-platform filesystem locations for Cost Bubble caches and provider data.
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub home: PathBuf,
    pub support_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub codex_home: PathBuf,
    pub codex_logs_dir: PathBuf,
    pub claude_config_dir: PathBuf,
}

impl AppPaths {
    pub fn system() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let support_dir = Self::default_support_dir(&home);
        let cache_dir = Self::default_cache_dir(&home);
        let codex_home = env::var_os("CODEX_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".codex"));
        let codex_logs_dir = Self::default_codex_logs_dir(&home, &support_dir);
        let claude_config_dir = env::var_os("CLAUDE_CONFIG_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".claude"));
        Self {
            home,
            support_dir,
            cache_dir,
            codex_home,
            codex_logs_dir,
            claude_config_dir,
        }
    }

    /// Build paths rooted at a synthetic home directory (for deterministic unit/parity tests).
    pub fn for_test_home(home: impl AsRef<Path>) -> Self {
        let home = home.as_ref().to_path_buf();
        let support_dir = home.join("Library").join("Application Support");
        let cache_dir = home
            .join("Library")
            .join("Caches")
            .join("io.github.anopows.cost-bubble");
        let codex_home = home.join(".codex");
        let codex_logs_dir = home.join("Library").join("Logs").join("com.openai.codex");
        let claude_config_dir = home.join(".claude");
        Self {
            home,
            support_dir,
            cache_dir,
            codex_home,
            codex_logs_dir,
            claude_config_dir,
        }
    }

    fn default_support_dir(home: &Path) -> PathBuf {
        #[cfg(target_os = "macos")]
        {
            home.join("Library").join("Application Support")
        }
        #[cfg(target_os = "windows")]
        {
            dirs::config_dir().unwrap_or_else(|| home.join("AppData").join("Roaming"))
        }
        #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
        {
            dirs::config_dir().unwrap_or_else(|| home.join(".config"))
        }
    }

    fn default_cache_dir(home: &Path) -> PathBuf {
        #[cfg(target_os = "macos")]
        {
            home.join("Library")
                .join("Caches")
                .join("io.github.anopows.cost-bubble")
        }
        #[cfg(target_os = "windows")]
        {
            dirs::cache_dir()
                .unwrap_or_else(|| home.join("AppData").join("Local"))
                .join("cost-bubble")
                .join("cache")
        }
        #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
        {
            dirs::cache_dir()
                .unwrap_or_else(|| home.join(".cache"))
                .join("cost-bubble")
        }
    }

    fn default_codex_logs_dir(home: &Path, support_dir: &Path) -> PathBuf {
        #[cfg(target_os = "macos")]
        {
            let _ = support_dir;
            home.join("Library").join("Logs").join("com.openai.codex")
        }
        #[cfg(target_os = "windows")]
        {
            let _ = home;
            let roaming = support_dir.join("Codex").join("logs");
            if roaming.is_dir() {
                return roaming;
            }
            if let Some(local) = dirs::data_local_dir() {
                let local_logs = local.join("Codex").join("logs");
                if local_logs.is_dir() {
                    return local_logs;
                }
            }
            roaming
        }
        #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
        {
            let logs = dirs::state_dir()
                .unwrap_or_else(|| home.join(".local/state"))
                .join("codex/logs");
            let legacy = support_dir.join("Codex/logs");
            if !logs.is_dir() && legacy.is_dir() {
                legacy
            } else {
                logs
            }
        }
    }

    pub fn pricing_cache_path(&self) -> PathBuf {
        self.cache_dir.join("litellm-pricing.json")
    }

    pub fn usage_cache_path(&self) -> PathBuf {
        self.cache_dir.join("usage-v2.json")
    }

    pub fn review_index_path(&self) -> PathBuf {
        self.cache_dir.join("review-index-v2.json")
    }

    pub fn claude_projects_dir(&self) -> PathBuf {
        self.claude_config_dir.join("projects")
    }

    pub fn claude_desktop_sessions_dir(&self) -> PathBuf {
        self.support_dir.join("Claude").join("claude-code-sessions")
    }

    pub fn antigravity_root_dir(&self) -> PathBuf {
        self.home.join(".gemini").join("antigravity")
    }

    pub fn antigravity_summaries_db(&self) -> PathBuf {
        self.antigravity_root_dir()
            .join("conversation_summaries.db")
    }

    pub fn antigravity_app_storage(&self) -> PathBuf {
        self.support_dir
            .join("Antigravity")
            .join("app_storage.json")
    }

    pub fn antigravity_conversation_dirs(&self) -> Vec<PathBuf> {
        let base = self.home.join(".gemini");
        ["antigravity", "antigravity-cli", "antigravity-ide"]
            .into_iter()
            .map(|app| base.join(app).join("conversations"))
            .collect()
    }
}
