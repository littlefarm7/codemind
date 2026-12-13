//! Core building blocks shared by every CodeMind crate.
//!
//! * [`paths`]: where configuration, data, models and caches live.
//! * [`config`]: user settings (TOML), providers, inference parameters.
//! * [`permissions`]: risk classification and the permission policy.
//! * [`secrets`]: credential storage (never plain text on disk).
//! * [`platform`]: OS abstractions (shell, executables, sandbox detection).

pub mod config;
pub mod paths;
pub mod permissions;
pub mod platform;
pub mod secrets;

pub use config::{ProviderConfig, ProviderKind, Settings};
pub use paths::AppPaths;
pub use permissions::{PermissionMode, PermissionPolicy, Risk, RiskAssessment};

/// Application name used for directories and user agent strings.
pub const APP_NAME: &str = "CodeMind";
/// Application version (from Cargo).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// User-Agent used for every outbound HTTP request. Generic on purpose: no user data.
pub fn user_agent() -> String {
    format!("CodeMind/{VERSION}")
}
