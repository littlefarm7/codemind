//! Shell command execution with timeout and live output.

use crate::{arg_opt_str, arg_str, arg_u64, Tool, ToolContext, ToolOutput};
use async_trait::async_trait;
use codemind_core::permissions::{assess_command, RiskAssessment};
use codemind_core::platform::shell_command;
use serde_json::{json, Value};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};

pub struct RunCommand;

/// Result of running a command.
#[derive(Debug, Clone)]
pub struct CommandResult {
    pub output: String,
    pub code: Option<i32>,
    pub timed_out: bool,
}

/// Run `cmd` in the platform shell inside `cwd`, streaming lines to `ctx`.
pub async fn run_shell(ctx: &ToolContext, cmd: &str, cwd: &std::path::Path, timeout_secs: u64) -> anyhow::Result<CommandResult> {
    let (prog, args) = shell_command(cmd);
    let mut child = codemind_core::platform::command(prog)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("CODEMIND", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .kill_on_drop(true)
        .spawn()?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let tx2 = tx.clone();
    let r1 = tokio::spawn(async move {
        let mut l = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = l.next_line().await {
            let _ = tx.send(line);
        }
    });
    let r2 = tokio::spawn(async move {
        let mut l = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = l.next_line().await {
            let _ = tx2.send(line);
        }
    });
    let mut output = String::new();
    let deadline = tokio::time::sleep(std::time::Duration::from_secs(timeout_secs));
    tokio::pin!(deadline);
    let mut timed_out = false;
    let status = loop {
        tokio::select! {
            Some(line) = rx.recv() => {
                ctx.emit(line.clone());
                if output.len() < 4 * crate::MAX_OUTPUT {
                    output.push_str(&line);
                    output.push('\n');
                }
            }
            st = child.wait() => break Some(st?),
            _ = &mut deadline => {
                timed_out = true;
                let _ = child.kill().await;
                break None;
            }
        }
    };
    let _ = r1.await;
    let _ = r2.await;
    while let Ok(line) = rx.try_recv() {
        ctx.emit(line.clone());
        output.push_str(&line);
        output.push('\n');
    }
    Ok(CommandResult { output, code: status.and_then(|s| s.code()), timed_out })
}

#[async_trait]
impl Tool for RunCommand {
    fn name(&self) -> &str {
        "run_command"
    }
    fn description(&self) -> &str {
        "Executa um comando no shell do sistema (sh/bash no Linux e macOS, PowerShell no Windows) dentro do projeto. Use para compilar, testar e inspecionar. Comandos destrutivos exigem confirmação."
    }
    fn parameters(&self) -> Value {
        json!({"type":"object","properties":{
            "command":{"type":"string"},
            "cwd":{"type":"string","description":"Diretório de trabalho relativo à raiz (padrão: raiz)"},
            "timeout_secs":{"type":"integer","description":"Tempo limite (padrão 120, máximo 1800)"}
        },"required":["command"]})
    }
    fn assess(&self, ctx: &ToolContext, args: &Value) -> RiskAssessment {
        let mut a = assess_command(arg_opt_str(args, "command").unwrap_or(""));
        if let Some(cwd) = arg_opt_str(args, "cwd") {
            let p = ctx.resolve(cwd);
            if !ctx.inside(&p) {
                a.raise(codemind_core::Risk::High, "executa fora do projeto");
            }
        }
        a
    }
    fn command_of(&self, args: &Value) -> Option<String> {
        arg_opt_str(args, "command").map(String::from)
    }
    fn summarize(&self, args: &Value) -> String {
        format!("$ {}", arg_opt_str(args, "command").unwrap_or("?"))
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> anyhow::Result<ToolOutput> {
        let cmd = arg_str(&args, "command")?;
        let cwd = ctx.resolve(arg_opt_str(&args, "cwd").unwrap_or("."));
        let timeout = arg_u64(&args, "timeout_secs").unwrap_or(120).clamp(1, 1800);
        let r = run_shell(ctx, cmd, &cwd, timeout).await?;
        let mut text = r.output;
        if text.trim().is_empty() {
            text = "(sem saída)\n".into();
        }
        if r.timed_out {
            text.push_str(&format!("\n[tempo limite de {timeout}s excedido; processo encerrado]"));
            return Ok(ToolOutput::err(text));
        }
        let code = r.code.unwrap_or(-1);
        text.push_str(&format!("\n[código de saída: {code}]"));
        Ok(if code == 0 { ToolOutput::ok(text) } else { ToolOutput::err(text) })
    }
}
