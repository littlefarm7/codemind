//! User hooks: shell commands run on agent events.
//!
//! The command receives a JSON document on stdin. Exit code 0 = continue,
//! exit code 2 = block (stderr is given to the model as the reason), any
//! other code = warning only.

use codemind_core::config::HookConfig;
use serde_json::Value;
use std::path::Path;
use std::process::Stdio;
use tokio::io::AsyncWriteExt;

#[derive(Debug, PartialEq)]
pub enum HookOutcome {
    Continue,
    Block(String),
    Warn(String),
}

pub struct Hooks {
    hooks: Vec<HookConfig>,
}

impl Hooks {
    pub fn new(hooks: Vec<HookConfig>) -> Self {
        Self { hooks }
    }

    pub async fn run(&self, event: &str, tool: Option<&str>, payload: &Value, cwd: &Path) -> HookOutcome {
        for h in self.hooks.iter().filter(|h| h.event == event) {
            if let (Some(m), Some(t)) = (&h.matcher, tool) {
                match regex::Regex::new(m) {
                    Ok(r) if !r.is_match(t) => continue,
                    Err(_) => continue,
                    _ => {}
                }
            }
            match run_one(h, payload, cwd).await {
                HookOutcome::Continue => {}
                other => return other,
            }
        }
        HookOutcome::Continue
    }
}

async fn run_one(h: &HookConfig, payload: &Value, cwd: &Path) -> HookOutcome {
    let (prog, args) = codemind_core::platform::shell_command(&h.command);
    let child = codemind_core::platform::command(prog)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return HookOutcome::Warn(format!("hook falhou ao iniciar: {e}")),
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(payload.to_string().as_bytes()).await;
    }
    let res = tokio::time::timeout(std::time::Duration::from_secs(h.timeout_secs), child.wait_with_output()).await;
    match res {
        Err(_) => HookOutcome::Warn(format!("hook excedeu {}s: {}", h.timeout_secs, h.command)),
        Ok(Err(e)) => HookOutcome::Warn(format!("hook falhou: {e}")),
        Ok(Ok(out)) => match out.status.code() {
            Some(0) => HookOutcome::Continue,
            Some(2) => HookOutcome::Block(String::from_utf8_lossy(&out.stderr).trim().to_string()),
            c => HookOutcome::Warn(format!("hook retornou {c:?}: {}", String::from_utf8_lossy(&out.stderr).trim())),
        },
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn block_and_match() {
        let d = tempfile::tempdir().unwrap();
        let h = Hooks::new(vec![HookConfig {
            event: "pre_tool_use".into(),
            matcher: Some("^run_command$".into()),
            command: "grep -q 'rm' && { echo proibido >&2; exit 2; } || exit 0".into(),
            timeout_secs: 5,
        }]);
        let p = serde_json::json!({"tool_input": {"command": "rm x"}});
        assert_eq!(h.run("pre_tool_use", Some("run_command"), &p, d.path()).await, HookOutcome::Block("proibido".into()));
        assert_eq!(h.run("pre_tool_use", Some("read_file"), &p, d.path()).await, HookOutcome::Continue);
        let ok = serde_json::json!({"tool_input": {"command": "ls"}});
        assert_eq!(h.run("pre_tool_use", Some("run_command"), &ok, d.path()).await, HookOutcome::Continue);
    }
}
