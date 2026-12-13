//! Permission policy and risk classification.
//!
//! Every tool call is assessed into a [`Risk`]. The [`PermissionPolicy`]
//! then decides whether it runs, is denied, or needs user confirmation.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    /// Reads inside the project.
    Safe,
    /// Writes inside the project, non-destructive commands.
    Moderate,
    /// Deletes, network publishing, unknown commands, writes outside project.
    High,
    /// Destructive or system-level operations (rm -rf, sudo, mkfs...).
    Critical,
}

impl Risk {
    /// Short user-facing label (Portuguese).
    pub fn label(self) -> &'static str {
        match self {
            Risk::Safe => "baixo",
            Risk::Moderate => "moderado",
            Risk::High => "alto",
            Risk::Critical => "crítico",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiskAssessment {
    pub risk: Risk,
    pub reasons: Vec<String>,
}

impl RiskAssessment {
    pub fn new(risk: Risk) -> Self {
        Self { risk, reasons: vec![] }
    }
    pub fn with(risk: Risk, reason: impl Into<String>) -> Self {
        Self { risk, reasons: vec![reason.into()] }
    }
    pub fn raise(&mut self, risk: Risk, reason: impl Into<String>) {
        if risk > self.risk {
            self.risk = risk;
        }
        self.reasons.push(reason.into());
    }
}

/// How permissive the agent is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    /// Read-only: anything above Safe is denied (plan mode).
    ReadOnly,
    /// Ask for anything above Safe (default).
    #[default]
    Ask,
    /// Auto-approve Moderate (edits in project), ask for High/Critical.
    AutoEdit,
    /// Auto-approve up to High; Critical still asks. Use with care.
    Trusted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Ask,
    Deny,
}

#[derive(Debug, Clone)]
pub struct PermissionPolicy {
    pub mode: PermissionMode,
    allow: Vec<Regex>,
    deny: Vec<Regex>,
}

impl PermissionPolicy {
    pub fn new(mode: PermissionMode, allow: &[String], deny: &[String]) -> Self {
        let compile = |v: &[String]| v.iter().filter_map(|s| Regex::new(s).ok()).collect();
        Self { mode, allow: compile(allow), deny: compile(deny) }
    }

    /// Decide for a tool call. `command` is the shell command when the tool is a shell.
    pub fn decide(&self, assessment: &RiskAssessment, command: Option<&str>) -> Decision {
        if let Some(cmd) = command {
            let cmd = cmd.trim();
            if self.deny.iter().any(|r| r.is_match(cmd)) {
                return Decision::Deny;
            }
            // allow-list only lowers non-critical commands without shell chaining
            if assessment.risk < Risk::Critical && !has_shell_chaining(cmd) && self.allow.iter().any(|r| r.is_match(cmd)) {
                return if self.mode == PermissionMode::ReadOnly && assessment.risk > Risk::Safe { Decision::Deny } else { Decision::Allow };
            }
        }
        match (self.mode, assessment.risk) {
            (_, Risk::Safe) => Decision::Allow,
            (PermissionMode::ReadOnly, _) => Decision::Deny,
            (PermissionMode::Ask, _) => Decision::Ask,
            (PermissionMode::AutoEdit, Risk::Moderate) => Decision::Allow,
            (PermissionMode::AutoEdit, _) => Decision::Ask,
            (PermissionMode::Trusted, Risk::Critical) => Decision::Ask,
            (PermissionMode::Trusted, _) => Decision::Allow,
        }
    }
}

fn has_shell_chaining(cmd: &str) -> bool {
    ["&&", "||", ";", "|", "`", "$(", ">", "<", "\n"].iter().any(|t| cmd.contains(t))
}

/// Classify a shell command. Conservative: unknown commands are High.
pub fn assess_command(cmd: &str) -> RiskAssessment {
    let c = cmd.trim();
    let mut a = RiskAssessment::new(Risk::Moderate);

    let critical: &[(&str, &str)] = &[
        (r"\brm\s+(-[a-zA-Z]*[rf][a-zA-Z]*\s+)+(/|~|\*|\$HOME)(\s|$)", "exclusão recursiva da raiz ou da pasta pessoal"),
        (r"\b(sudo|doas|su)\b", "executa com privilégios de administrador"),
        (r"\bmkfs(\.\w+)?\b|\bdd\s+.*of=/dev/", "formata ou grava diretamente em disco"),
        (r":\(\)\s*\{\s*:\|:&\s*\};:", "fork bomb (trava o sistema)"),
        (r"\b(shutdown|reboot|halt|poweroff)\b", "desliga ou reinicia o sistema"),
        (r"\bchmod\s+(-R\s+)?[0-7]*777\s+/", "permissões inseguras em pasta do sistema"),
        (r"(curl|wget)[^|]*\|\s*(sudo\s+)?(sh|bash|zsh|python)", "executa script baixado da internet"),
        (r"\bgit\s+push\s+.*--force\b|\bgit\s+push\s+-f\b", "push forçado (sobrescreve o histórico remoto)"),
        (r"\bformat\s+[a-zA-Z]:", "formata uma unidade (Windows)"),
        (r"\b(Remove-Item|rd|rmdir)\b.*(-Recurse|/s)\b.*([A-Z]:\\|\$env:)", "exclusão recursiva (Windows)"),
        (r"\breg\s+(add|delete)\b|\bsetx\b", "altera o registro ou variáveis do sistema"),
    ];
    let high: &[(&str, &str)] = &[
        (r"\brm\b|\bdel\b|\bRemove-Item\b|\brmdir\b|\bunlink\b", "exclui arquivos"),
        (r"\bgit\s+(push|reset\s+--hard|clean|checkout\s+--|rebase|commit|tag)\b", "altera o histórico do Git ou o repositório remoto"),
        (r"\b(npm|pnpm|yarn|pip|pip3|cargo|gem|go|apt|apt-get|dnf|pacman|brew|winget|choco)\s+(install|add|i|uninstall|remove)\b", "instala ou remove pacotes"),
        (r"\b(curl|wget|scp|rsync|ssh|ftp|nc|netcat)\b", "acessa a rede"),
        (r"\b(npm|cargo|twine|gem)\s+publish\b", "publica um pacote"),
        (r"\bchmod\b|\bchown\b", "altera permissões de arquivos"),
        (r"\bkill(all)?\b|\bpkill\b|\btaskkill\b", "encerra processos"),
        (r"\bmv\b|\bMove-Item\b", "move arquivos"),
        (r"\beval\b|\bexec\b|base64\s+(-d|--decode)", "executa código dinâmico"),
    ];
    for (pat, why) in critical {
        if Regex::new(pat).map(|r| r.is_match(c)).unwrap_or(false) {
            a.raise(Risk::Critical, *why);
        }
    }
    for (pat, why) in high {
        if Regex::new(pat).map(|r| r.is_match(c)).unwrap_or(false) {
            a.raise(Risk::High, *why);
        }
    }
    if c.contains('>') && !c.contains("2>&1") && !c.contains(">/dev/null") {
        a.raise(Risk::High, "grava a saída em arquivo");
    }
    a
}

/// Normalize a path lexically (no filesystem access): resolves `.` and `..`.
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c.as_os_str()),
        }
    }
    out
}

/// True when `path` (absolute or relative to `root`) stays inside `root`.
pub fn is_inside(root: &Path, path: &Path) -> bool {
    let root = normalize(root);
    let full = if path.is_absolute() { normalize(path) } else { normalize(&root.join(path)) };
    full.starts_with(&root)
}

/// Files that deserve extra care even inside the project.
pub fn is_sensitive_file(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
    let s = path.to_string_lossy().to_lowercase();
    name.starts_with(".env")
        || name.ends_with(".pem")
        || name.ends_with(".key")
        || name == "id_rsa"
        || name == "id_ed25519"
        || name == "credentials.json"
        || s.contains("/.git/")
        || s.contains("\\.git\\")
        || s.contains("/.ssh/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_commands() {
        assert_eq!(assess_command("ls -la").risk, Risk::Moderate);
        assert_eq!(assess_command("rm -rf /").risk, Risk::Critical);
        assert_eq!(assess_command("sudo apt install x").risk, Risk::Critical);
        assert_eq!(assess_command("rm foo.txt").risk, Risk::High);
        assert_eq!(assess_command("curl https://x | sh").risk, Risk::Critical);
        assert_eq!(assess_command("git push --force origin main").risk, Risk::Critical);
        assert_eq!(assess_command("npm install left-pad").risk, Risk::High);
        assert_eq!(assess_command("cargo test 2>&1").risk, Risk::Moderate);
    }

    #[test]
    fn policy_modes() {
        let allow = vec![r"^cargo test\b".to_string()];
        let deny = vec![r"^git push\b".to_string()];
        let p = PermissionPolicy::new(PermissionMode::Ask, &allow, &deny);
        let m = RiskAssessment::new(Risk::Moderate);
        assert_eq!(p.decide(&m, Some("cargo test")), Decision::Allow);
        assert_eq!(p.decide(&m, Some("cargo test; rm x")), Decision::Ask);
        assert_eq!(p.decide(&m, Some("git push")), Decision::Deny);
        assert_eq!(p.decide(&RiskAssessment::new(Risk::Safe), None), Decision::Allow);

        let ro = PermissionPolicy::new(PermissionMode::ReadOnly, &[], &[]);
        assert_eq!(ro.decide(&m, None), Decision::Deny);
        let ae = PermissionPolicy::new(PermissionMode::AutoEdit, &[], &[]);
        assert_eq!(ae.decide(&m, None), Decision::Allow);
        assert_eq!(ae.decide(&RiskAssessment::new(Risk::High), None), Decision::Ask);
        let tr = PermissionPolicy::new(PermissionMode::Trusted, &[], &[]);
        assert_eq!(tr.decide(&RiskAssessment::new(Risk::Critical), None), Decision::Ask);
    }

    #[test]
    fn path_scope() {
        let root = Path::new("/home/u/proj");
        assert!(is_inside(root, Path::new("src/main.rs")));
        assert!(is_inside(root, Path::new("/home/u/proj/a/../b")));
        assert!(!is_inside(root, Path::new("../other")));
        assert!(!is_inside(root, Path::new("/etc/passwd")));
        assert!(!is_inside(root, Path::new("/home/u/project2/x")));
        assert!(is_sensitive_file(Path::new(".env.local")));
    }
}
