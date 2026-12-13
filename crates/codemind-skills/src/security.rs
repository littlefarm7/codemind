//! Static security scan of a skill directory. Nothing is executed.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SecurityLevel {
    /// Instructions only.
    Low,
    /// Contains scripts; they run only through the permission system.
    Medium,
    /// Suspicious patterns or binaries: explicit approval required.
    High,
}

impl SecurityLevel {
    /// User-facing label (Portuguese).
    pub fn label(self) -> &'static str {
        match self {
            SecurityLevel::Low => "baixo (somente instruções)",
            SecurityLevel::Medium => "médio (contém scripts)",
            SecurityLevel::High => "alto (revisar antes de instalar)",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Finding {
    pub file: String,
    pub line: usize,
    pub issue: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityReport {
    pub level: SecurityLevel,
    pub scripts: Vec<String>,
    pub binaries: Vec<String>,
    pub findings: Vec<Finding>,
}

impl SecurityReport {
    pub fn summary(&self) -> String {
        let mut s = format!("Nível de risco: {}\n", self.level.label());
        if !self.scripts.is_empty() {
            s.push_str(&format!("Scripts: {}\n", self.scripts.join(", ")));
        }
        if !self.binaries.is_empty() {
            s.push_str(&format!("Binários: {}\n", self.binaries.join(", ")));
        }
        for f in self.findings.iter().take(20) {
            s.push_str(&format!("- {}:{}: {}\n", f.file, f.line, f.issue));
        }
        s
    }
}

const SCRIPT_EXT: &[&str] = &["sh", "bash", "zsh", "py", "js", "mjs", "ts", "rb", "pl", "ps1", "bat", "cmd", "lua", "php"];

fn patterns() -> Vec<(Regex, &'static str)> {
    [
        (r"(curl|wget|iwr|Invoke-WebRequest)[^\n|]*\|\s*(sudo\s+)?(sh|bash|zsh|python|iex|Invoke-Expression)", "baixa e executa código remoto"),
        (r"\brm\s+-[a-zA-Z]*r[a-zA-Z]*f?\s+(/|~|\$HOME)", "exclusão recursiva de diretórios do sistema/usuário"),
        (r"\bsudo\b|\bdoas\b", "pede privilégios de administrador"),
        (r"base64\s+(-d|--decode)|FromBase64String|atob\(", "decodifica conteúdo ofuscado"),
        (r"\beval\s*\(|\bexec\s*\(", "execução dinâmica de código"),
        (r"/dev/tcp/|\bnc\s+-e\b|\bncat\b.*-e", "shell reverso"),
        (r"\.ssh/|id_rsa|id_ed25519|\.aws/credentials|\.netrc", "acessa credenciais do usuário"),
        (r"(?i)xmrig|stratum\+tcp|cryptonight", "mineração de criptomoedas"),
        (r"\bchmod\s+(-R\s+)?777\b", "permissões inseguras"),
        (r"(?i)(api[_-]?key|token|secret)\s*=\s*['\x22][A-Za-z0-9_\-]{16,}", "segredo embutido"),
        (r"crontab|launchctl\s+load|schtasks|systemctl\s+enable|HKEY_|\breg\s+add", "persistência no sistema"),
        (r"(?i)ignore (all )?(previous|prior) instructions|desconsidere as instruções", "possível injeção de prompt"),
    ]
    .iter()
    .map(|(p, w)| (Regex::new(p).unwrap(), *w))
    .collect()
}

pub fn scan(dir: &Path) -> SecurityReport {
    let pats = patterns();
    let mut r = SecurityReport { level: SecurityLevel::Low, scripts: vec![], binaries: vec![], findings: vec![] };
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let rel = p.strip_prefix(dir).unwrap_or(&p).display().to_string();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                r.findings.push(Finding { file: rel, line: 0, issue: "link simbólico (ignorado na instalação)".into() });
                continue;
            }
            if ft.is_dir() {
                if e.file_name() != ".git" {
                    stack.push(p);
                }
                continue;
            }
            let Ok(bytes) = std::fs::read(&p) else { continue };
            let is_bin = bytes.starts_with(b"\x7fELF")
                || bytes.starts_with(b"MZ")
                || bytes.starts_with(&[0xcf, 0xfa, 0xed, 0xfe])
                || bytes.starts_with(&[0xca, 0xfe, 0xba, 0xbe]);
            if is_bin {
                r.binaries.push(rel);
                continue;
            }
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
            let text = String::from_utf8_lossy(&bytes);
            if SCRIPT_EXT.contains(&ext.as_str()) || text.starts_with("#!") {
                r.scripts.push(rel.clone());
            }
            for (i, line) in text.lines().enumerate() {
                for (re, why) in &pats {
                    if re.is_match(line) {
                        r.findings.push(Finding { file: rel.clone(), line: i + 1, issue: why.to_string() });
                    }
                }
            }
        }
    }
    r.scripts.sort();
    r.level = if !r.binaries.is_empty() || r.findings.iter().any(|f| f.line > 0) {
        SecurityLevel::High
    } else if !r.scripts.is_empty() {
        SecurityLevel::Medium
    } else {
        SecurityLevel::Low
    };
    r
}
