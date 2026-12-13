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
        // Prefer PowerShell 7 (supports `&&`/`||` like POSIX shells); Windows
        // PowerShell 5.1 is always present as a fallback.
        (shell_name().into(), vec!["-NoProfile".into(), "-NonInteractive".into(), "-Command".into(), command.into()])
    } else if flatpak_host_commands() {
        // Inside the Flatpak sandbox there are no compilers or project tools:
        // run on the host through the Flatpak portal (needs
        // --talk-name=org.freedesktop.Flatpak). The working directory is passed
        // along by flatpak-spawn. Set CODEMIND_FLATPAK_HOST=0 to stay sandboxed.
        ("flatpak-spawn".into(), vec!["--host".into(), "--watch-bus".into(), "/bin/sh".into(), "-c".into(), command.into()])
    } else {
        let sh = std::env::var("SHELL").ok().filter(|s| s.ends_with("bash") || s.ends_with("zsh"));
        (sh.unwrap_or_else(|| "/bin/sh".into()), vec!["-c".into(), command.into()])
    }
}

/// Name of the shell used for commands (shown to the model).
pub fn shell_name() -> &'static str {
    if cfg!(windows) {
        static PWSH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *PWSH.get_or_init(|| which("pwsh").is_some()) {
            "pwsh"
        } else {
            "powershell.exe"
        }
    } else {
        "sh"
    }
}

/// Path relative to `base`, always with `/` separators (stable tool output).
pub fn rel_slash(path: &Path, base: &Path) -> String {
    let r = path.strip_prefix(base).unwrap_or(path).to_string_lossy().to_string();
    if cfg!(windows) {
        r.replace('\\', "/")
    } else {
        r
    }
}

/// Whether shell commands should run on the host (Flatpak only).
pub fn flatpak_host_commands() -> bool {
    is_flatpak() && std::env::var("CODEMIND_FLATPAK_HOST").map(|v| v != "0").unwrap_or(true) && which("flatpak-spawn").is_some()
}

/// Windows `CREATE_NO_WINDOW`: child console programs get no visible window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A `std` command that never opens a console window on Windows.
pub fn std_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut c = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// A tokio command that never opens a console window on Windows.
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> tokio::process::Command {
    #[allow(unused_mut)]
    let mut c = tokio::process::Command::new(program);
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    c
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
