//! Operating-system abstractions: shell invocation, executable names,
//! sandbox detection. Everything OS-specific should go through here.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Linux,
    Windows,
    MacOs,
    Other,
}

pub fn current_os() -> Os {
    if cfg!(target_os = "linux") {
        Os::Linux
    } else if cfg!(target_os = "windows") {
        Os::Windows
    } else if cfg!(target_os = "macos") {
        Os::MacOs
    } else {
        Os::Other
    }
}

/// Program and arguments that run `command` in the platform shell.
pub fn shell_command(command: &str) -> (String, Vec<String>) {
    if cfg!(windows) {
        // PowerShell is available on every supported Windows version.
        (
            "powershell.exe".into(),
            vec!["-NoProfile".into(), "-NonInteractive".into(), "-Command".into(), command.into()],
        )
    } else {
        let sh = std::env::var("SHELL").ok().filter(|s| s.ends_with("bash") || s.ends_with("zsh"));
        (sh.unwrap_or_else(|| "/bin/sh".into()), vec!["-c".into(), command.into()])
    }
}

/// `name` with the platform executable suffix.
pub fn exe_name(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// Find an executable in PATH.
pub fn which(name: &str) -> Option<PathBuf> {
    let exe = exe_name(name);
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(&exe)).find(|p| p.is_file())
}

/// Running inside a Flatpak sandbox.
pub fn is_flatpak() -> bool {
    Path::new("/.flatpak-info").exists() || std::env::var_os("FLATPAK_ID").is_some()
}

/// Running as an AppImage.
pub fn is_appimage() -> bool {
    std::env::var_os("APPIMAGE").is_some()
}

/// Short platform tag used to pick release assets, e.g. `linux-x86_64`.
pub fn platform_tag() -> String {
    let os = match current_os() {
        Os::Linux => "linux",
        Os::Windows => "windows",
        Os::MacOs => "macos",
        Os::Other => std::env::consts::OS,
    };
    format!("{os}-{}", std::env::consts::ARCH)
}

/// Mark a file as executable (no-op on Windows).
pub fn make_executable(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perm = std::fs::metadata(path)?.permissions();
        perm.set_mode(perm.mode() | 0o755);
        std::fs::set_permissions(path, perm)?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Restrict a file to the current user (0600 on Unix).
pub fn make_private(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn shell() {
        let (p, a) = super::shell_command("echo hi");
        assert!(!p.is_empty());
        assert_eq!(a.last().unwrap(), "echo hi");
        assert!(super::platform_tag().contains('-'));
    }
}
