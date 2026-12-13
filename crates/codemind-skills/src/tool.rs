//! The `skill` tool: lets the agent load a skill's instructions on demand.

use crate::SkillManager;
use async_trait::async_trait;
use codemind_core::permissions::{Risk, RiskAssessment};
use codemind_tools::{Tool, ToolContext, ToolOutput};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub struct SkillTool {
    pub manager: Arc<Mutex<SkillManager>>,
}

#[async_trait]
impl Tool for SkillTool {
    fn name(&self) -> &str {
        "skill"
    }
    fn description(&self) -> &str {
        "Carrega as instruções completas de uma skill habilitada (veja a lista de skills disponíveis) e a lista de seus arquivos de apoio."
    }
    fn parameters(&self) -> Value {
        json!({"type":"object","properties":{"name":{"type":"string"}},"required":["name"]})
    }
    fn read_only(&self) -> bool {
        true
    }
    fn assess(&self, _: &ToolContext, _: &Value) -> RiskAssessment {
        RiskAssessment::new(Risk::Safe)
    }
    fn summarize(&self, a: &Value) -> String {
        format!("Usar skill {}", a.get("name").and_then(|n| n.as_str()).unwrap_or("?"))
    }
    async fn run(&self, _ctx: &ToolContext, args: Value) -> anyhow::Result<ToolOutput> {
        let name = args.get("name").and_then(|n| n.as_str()).unwrap_or("");
        let skill = self.manager.lock().unwrap().get(name);
        let Some(s) = skill.filter(|s| s.enabled) else {
            return Ok(ToolOutput::err(format!("skill \"{name}\" não encontrada ou desabilitada")));
        };
        let mut files: Vec<PathBuf> = vec![];
        let mut stack = vec![s.dir.clone()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.file_name().is_some_and(|n| n != "SKILL.md") {
                    files.push(p);
                }
            }
        }
        files.sort();
        let mut out = format!("# Skill: {}\nDiretório: {}\n\n{}\n", s.manifest.name, s.dir.display(), s.manifest.body);
        if !files.is_empty() {
            out.push_str("\n## Arquivos de apoio (leia com read_file quando necessário)\n");
            for f in files.iter().take(100) {
                out.push_str(&format!("- {}\n", f.display()));
            }
        }
        if !s.manifest.allowed_tools.is_empty() {
            out.push_str(&format!("\nFerramentas indicadas pela skill: {}\n", s.manifest.allowed_tools.join(", ")));
        }
        Ok(ToolOutput::ok(out))
    }
}
