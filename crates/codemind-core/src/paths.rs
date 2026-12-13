//! Application directories.
//!
//! Respects platform conventions (XDG on Linux, `Application Support` on macOS,
//! `AppData` on Windows) through the `directories` crate. The environment
//! variable `CODEMIND_HOME` overrides everything (useful for portable installs
//! and tests).

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
}

impl AppPaths {
    /// Resolve paths from `CODEMIND_HOME` or the platform defaults.
    pub fn resolve() -> anyhow::Result<Self> {
        if let Ok(home) = std::env::var("CODEMIND_HOME") {
            return Ok(Self::rooted(Path::new(&home)));
        }
        let dirs = directories::ProjectDirs::from("dev", "CodeMind", "codemind")
            .ok_or_else(|| anyhow::anyhow!("could not determine a home directory"))?;
        Ok(Self {
            config_dir: dirs.config_dir().to_path_buf(),
            data_dir: dirs.data_dir().to_path_buf(),
            cache_dir: dirs.cache_dir().to_path_buf(),
        })
    }

    /// All directories under a single root.
    pub fn rooted(root: &Path) -> Self {
        Self {
            config_dir: root.join("config"),
            data_dir: root.join("data"),
            cache_dir: root.join("cache"),
        }
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config_dir.join("settings.toml")
    }
    pub fn default_models_dir(&self) -> PathBuf {
        self.data_dir.join("models")
    }
    pub fn runtimes_dir(&self) -> PathBuf {
        self.data_dir.join("runtimes")
    }
    pub fn skills_dir(&self) -> PathBuf {
        self.data_dir.join("skills")
    }
    pub fn sessions_dir(&self) -> PathBuf {
        self.data_dir.join("sessions")
    }
    pub fn checkpoints_dir(&self) -> PathBuf {
        self.data_dir.join("checkpoints")
    }
    pub fn secrets_file(&self) -> PathBuf {
        self.config_dir.join("secrets.enc")
    }
    pub fn secrets_key_file(&self) -> PathBuf {
        self.config_dir.join("secrets.key")
    }
    pub fn updates_dir(&self) -> PathBuf {
        self.cache_dir.join("updates")
    }

    /// Create every directory (idempotent).
    pub fn ensure(&self) -> std::io::Result<()> {
        for d in [
            &self.config_dir,
            &self.data_dir,
            &self.cache_dir,
            &self.sessions_dir(),
            &self.skills_dir(),
            &self.runtimes_dir(),
            &self.checkpoints_dir(),
        ] {
            std::fs::create_dir_all(d)?;
        }
        Ok(())
    }
}
