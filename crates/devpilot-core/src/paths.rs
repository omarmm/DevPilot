//! Locations of every file DevPilot reads or writes, rooted at an injectable home.

use std::path::{Path, PathBuf};

/// Legacy-compatible names (ADR-0003): shared with the Tkinter app until it is retired.
pub const LEGACY_APP_DIR: &str = ".config/linux-work-setup";
pub const GIT_BEGIN: &str = "# >>> Linux Work Setup managed Git profiles >>>";
pub const GIT_END: &str = "# <<< Linux Work Setup managed Git profiles <<<";
pub const SSH_BEGIN: &str = "# >>> Linux Work Setup managed SSH aliases >>>";
pub const SSH_END: &str = "# <<< Linux Work Setup managed SSH aliases <<<";

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub home: PathBuf,
}

impl AppPaths {
    pub fn new(home: impl Into<PathBuf>) -> Self {
        Self { home: home.into() }
    }
    /// Uses `$HOME`; DevPilot refuses to run without one.
    pub fn from_env() -> Option<Self> {
        std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(|h| Self::new(PathBuf::from(h)))
    }
    pub fn home(&self) -> &Path {
        &self.home
    }
    pub fn config_file(&self) -> PathBuf {
        self.home.join(LEGACY_APP_DIR).join("config.json")
    }
    pub fn profile_dir(&self) -> PathBuf {
        self.home.join(LEGACY_APP_DIR).join("git-profiles")
    }
    pub fn backup_dir(&self) -> PathBuf {
        self.home.join(".local/share/linux-work-setup/backups")
    }
    pub fn state_dir(&self) -> PathBuf {
        self.home.join(".local/state/devpilot")
    }
    pub fn gitconfig(&self) -> PathBuf {
        self.home.join(".gitconfig")
    }
    pub fn ssh_dir(&self) -> PathBuf {
        self.home.join(".ssh")
    }
    pub fn ssh_config(&self) -> PathBuf {
        self.ssh_dir().join("config")
    }
    /// User-level binary directories that GUI sessions frequently miss on PATH.
    pub fn extra_bin_dirs(&self) -> Vec<PathBuf> {
        [
            ".local/bin",
            ".opencode/bin",
            ".claude/bin",
            ".cargo/bin",
            ".npm-global/bin",
        ]
        .iter()
        .map(|d| self.home.join(d))
        .collect()
    }
    /// Expand a leading `~/`.
    pub fn expand(&self, path: &str) -> PathBuf {
        match path.strip_prefix("~/") {
            Some(rest) => self.home.join(rest),
            None if path == "~" => self.home.clone(),
            None => PathBuf::from(path),
        }
    }
}
