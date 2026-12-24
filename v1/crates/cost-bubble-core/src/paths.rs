use std::env;
use std::path::{Path, PathBuf};

/// Cross-platform filesystem locations for Cost Bubble caches and provider data.
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub home: PathBuf,
    pub support_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub t3_home: PathBuf,
    pub codex_home: PathBuf,
    pub codex_logs_dir: PathBuf,
    extra_codex_logs: Vec<PathBuf>,
    claude_package_stores: Vec<PathBuf>,
    pub claude_config_dir: PathBuf,
}

impl AppPaths {
    pub fn system() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let support_dir = Self::default_support_dir(&home);
        let cache_dir = Self::default_cache_dir(&home);
        let t3_home = env::var_os("T3CODE_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".t3"));
        let codex_home = env::var_os("CODEX_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".codex"));
        let codex_logs_dir = Self::default_codex_logs_dir(&home, &support_dir);
        let claude_config_dir = env::var_os("CLAUDE_CONFIG_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".claude"));
        #[cfg(windows)]
        let (extra_codex_logs, claude_package_stores) = dirs::data_local_dir()
            .map(|local| windows_stores(&local, &support_dir, &codex_logs_dir))
            .unwrap_or_default();
        #[cfg(not(windows))]
        let (extra_codex_logs, claude_package_stores) = (vec![], vec![]);
        Self {
            home,
            support_dir,
            cache_dir,
            t3_home,
            codex_home,
            codex_logs_dir,
            extra_codex_logs,
            claude_package_stores,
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
        let t3_home = home.join(".t3");
        let codex_home = home.join(".codex");
        let codex_logs_dir = home.join("Library").join("Logs").join("com.openai.codex");
        let claude_config_dir = home.join(".claude");
        Self {
            home,
            support_dir,
            cache_dir,
            t3_home,
            codex_home,
            codex_logs_dir,
            extra_codex_logs: vec![],
            claude_package_stores: vec![],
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

    pub fn limit_history_path(&self) -> PathBuf {
        self.cache_dir.join("limit-history-v1.json")
    }

    pub fn usage_cache_path(&self) -> PathBuf {
        self.cache_dir.join(format!("usage-v{}.json", crate::local_usage::CACHE_VERSION))
    }

    pub fn review_index_path(&self) -> PathBuf {
        self.cache_dir.join("review-index-v2.json")
    }

    pub fn t3_userdata(&self) -> PathBuf {
        self.t3_home.join("userdata")
    }

    pub fn t3_state_db(&self) -> PathBuf {
        self.t3_userdata().join("statev2.sqlite")
    }

    pub fn t3_codex_samples(&self) -> PathBuf {
        self.t3_userdata().join("usage/codex-samples")
    }

    // Scan the isolated stores by conversation ID. This also works for removed
    // instances and older projections without an instance ID.
    pub fn t3_acp_dirs(&self) -> Vec<PathBuf> {
        let root = self.t3_userdata().join("providers/antigravity");
        let mut dirs: Vec<_> = std::fs::read_dir(root).into_iter().flatten().flatten()
            .map(|e| e.path().join("antigravity-acp"))
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        dirs
    }

    /// Claude Code keeps this beside its default folder, but inside a custom one.
    pub fn claude_state_file(&self) -> PathBuf {
        if self.claude_config_dir == self.home.join(".claude") {
            self.home.join(".claude.json")
        } else {
            self.claude_config_dir.join(".claude.json")
        }
    }

    pub fn claude_projects_dir(&self) -> PathBuf {
        self.claude_config_dir.join("projects")
    }

    pub fn claude_desktop_sessions_dir(&self) -> PathBuf {
        self.support_dir.join("Claude").join("claude-code-sessions")
    }

    pub(crate) fn codex_log_roots(&self) -> impl Iterator<Item = &Path> {
        std::iter::once(self.codex_logs_dir.as_path())
            .chain(self.extra_codex_logs.iter().map(PathBuf::as_path))
    }

    pub(crate) fn claude_session_roots(&self) -> impl Iterator<Item = PathBuf> + '_ {
        std::iter::once(self.claude_desktop_sessions_dir())
            .chain(self.claude_package_stores.iter().cloned())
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

    /// Built-in apps to offer in Settings. `has_app` tells whether a desktop app
    /// is installed. Its data folder can stay behind after it is removed.
    pub fn installed_apps(&self, has_app: impl Fn(&str) -> bool) -> Vec<String> {
        let codex_cli = || ["config.toml", "sessions"].iter().any(|f| self.codex_home.join(f).exists());
        let claude_cli = || ["settings.json", "projects"].iter().any(|f| self.claude_config_dir.join(f).exists());
        [
            ("codex", has_app("codex") || codex_cli()),
            ("claude", has_app("claude") || claude_cli()),
            ("antigravity", has_app("antigravity")),
            ("t3code", has_app("t3code")),
            ("copilot", crate::limits::has_copilot_credentials(self)),
        ]
        .into_iter()
        .filter_map(|(id, found)| found.then(|| id.to_string()))
        .collect()
    }
}

#[cfg(any(windows, test))]
fn windows_stores(
    local: &Path,
    roaming: &Path,
    primary_log: &Path,
) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let codex = local.join("Packages/OpenAI.Codex_2p2nqsd0c76g0/LocalCache");
    let logs = [
        local.join("Codex/logs"),
        roaming.join("Codex/logs"),
        codex.join("Local/Codex/logs"),
        codex.join("Roaming/Codex/logs"),
    ]
    .into_iter()
    .filter(|p| p != primary_log)
    .collect();
    let mut stores = Vec::new();
    // Current direct-download Claude Desktop migrates its data out of the MSIX cache.
    let moved = local.join("Claude-Data/claude_pzs8sxrjxfjjc");
    if moved.is_dir() {
        stores.push(moved.join("claude-code-sessions"));
    } else {
        stores.push(
            local.join(
                "Packages/Claude_pzs8sxrjxfjjc/LocalCache/Roaming/Claude/claude-code-sessions",
            ),
        );
    }
    if let Ok(packages) = std::fs::read_dir(local.join("Packages")) {
        for package in packages.flatten() {
            if package
                .file_name()
                .to_string_lossy()
                .to_ascii_lowercase()
                .starts_with("anthropicpbc.claude_")
            {
                stores.push(
                    package
                        .path()
                        .join("LocalCache/Roaming/Claude/claude-code-sessions"),
                );
            }
        }
    }
    (logs, stores)
}

#[cfg(test)]
mod windows_layout_tests {
    use super::*;

    #[test]
    fn migrated_claude_store_supersedes_old_package_and_keeps_store_edition() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path();
        let moved = local.join("Claude-Data/claude_pzs8sxrjxfjjc");
        let store = local.join("Packages/AnthropicPBC.Claude_example");
        std::fs::create_dir_all(&moved).unwrap();
        std::fs::create_dir_all(&store).unwrap();
        let primary = local.join("Codex/logs");
        let (logs, stores) = windows_stores(local, &local.join("Roaming"), &primary);
        assert!(!logs.contains(&primary));
        assert!(logs.contains(
            &local.join("Packages/OpenAI.Codex_2p2nqsd0c76g0/LocalCache/Local/Codex/logs")
        ));
        assert_eq!(
            stores,
            [
                moved.join("claude-code-sessions"),
                store.join("LocalCache/Roaming/Claude/claude-code-sessions")
            ]
        );
    }
}
