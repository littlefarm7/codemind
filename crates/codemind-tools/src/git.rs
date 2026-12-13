//! Git tool: structured access to common git operations.

use crate::shell::run_shell;
use crate::{arg_str, Tool, ToolContext, ToolOutput};
use async_trait::async_trait;
use codemind_core::permissions::{Risk, RiskAssessment};
use serde_json::{json, Value};

pub struct Git;

const READ: &[&str] = &["status", "diff", "log", "show", "branch", "blame", "rev-parse", "ls-files", "remote", "stash list", "tag --list"];

fn quote(a: &str) -> String {
    if cfg!(windows) {
        format!("'{}'", a.replace('\'', "''"))
    } else {
        format!("'{}'", a.replace('\'', r"'\''"))
    }
}

fn build(args: &Value) -> anyhow::Result<(String, String)> {
    let sub = arg_str(args, "subcommand")?.trim().to_string();
    let extra: Vec<String> =
        args.get("args").and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
    let mut cmd = format!("git --no-pager {sub}");
    for a in &extra {
        cmd.push(' ');
        cmd.push_str(&quote(a));
    }
    Ok((sub, cmd))
}

#[async_trait]
impl Tool for Git {
    fn name(&self) -> &str {
        "git"
    }
    fn description(&self) -> &str {
        "Executa um subcomando git no projeto. Ex.: subcommand=\"status\"; subcommand=\"diff\", args=[\"--stat\"]; subcommand=\"commit\", args=[\"-m\",\"mensagem\"]. Commits, push e operações que reescrevem histórico pedem confirmação."
    }
    fn parameters(&self) -> Value {
        json!({"type":"object","properties":{
            "subcommand":{"type":"string","description":"status, diff, log, show, add, commit, branch, checkout, switch, stash, ..."},
            "args":{"type":"array","items":{"type":"string"}}
        },"required":["subcommand"]})
    }
    fn assess(&self, _ctx: &ToolContext, args: &Value) -> RiskAssessment {
        let Ok((sub, cmd)) = build(args) else { return RiskAssessment::new(Risk::Moderate) };
        if READ.iter().any(|r| sub == *r || sub.starts_with(&format!("{r} "))) && !cmd.contains(" -D") && !cmd.contains(" -d") {
            return RiskAssessment::new(Risk::Safe);
        }
        let plain = format!(
            "git {sub} {}",
            args.get("args").and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(" ")).unwrap_or_default()
        );
        let mut a = codemind_core::permissions::assess_command(plain.trim());
        // The generic command rules may already explain the risk; avoid repeating it.
        let explained = !a.reasons.is_empty();
        match sub.split_whitespace().next().unwrap_or("") {
            "add" | "stash" | "switch" | "restore" => a.raise(Risk::Moderate, "altera a árvore de trabalho"),
            "commit" | "merge" | "cherry-pick" | "tag" | "checkout" | "rebase" | "reset" | "clean" => {
                if explained {
                    a.risk = a.risk.max(Risk::High);
                } else {
                    a.raise(Risk::High, "altera o histórico ou descarta mudanças")
                }
            }
            "push" | "fetch" | "pull" | "clone" => a.raise(Risk::High, "acessa repositório remoto"),
            _ => a.raise(Risk::High, "subcomando git não classificado"),
        }
        a
    }
    fn command_of(&self, args: &Value) -> Option<String> {
        build(args).ok().map(|x| x.1.replacen("git --no-pager", "git", 1))
    }
    fn summarize(&self, args: &Value) -> String {
        self.command_of(args).unwrap_or_else(|| "git".into())
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> anyhow::Result<ToolOutput> {
        let (_, cmd) = build(&args)?;
        let r = run_shell(ctx, &cmd, &ctx.root, 120).await?;
        let mut t = if r.output.trim().is_empty() { "(sem saída)".to_string() } else { r.output };
        if r.code != Some(0) {
            t.push_str(&format!("\n[código de saída: {:?}]", r.code));
            return Ok(ToolOutput::err(t));
        }
        Ok(ToolOutput::ok(t))
    }
}
