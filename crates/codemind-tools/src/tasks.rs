//! Task list shared between the agent and the UI (the agent's plan).

/// Summary shown for plan updates (UIs may fold these).
pub const PLAN_SUMMARY: &str = "Atualizar plano";

use crate::{Tool, ToolContext, ToolOutput};
use async_trait::async_trait;
use codemind_core::permissions::{Risk, RiskAssessment};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Pending,
    InProgress,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskItem {
    pub content: String,
    pub status: TaskStatus,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TaskList {
    pub items: Vec<TaskItem>,
}

impl TaskList {
    pub fn progress(&self) -> f32 {
        if self.items.is_empty() {
            return 0.0;
        }
        self.items.iter().filter(|t| t.status == TaskStatus::Completed).count() as f32 / self.items.len() as f32
    }
    pub fn render(&self) -> String {
        self.items
            .iter()
            .map(|t| {
                let m = match t.status {
                    TaskStatus::Pending => "[ ]",
                    TaskStatus::InProgress => "[~]",
                    TaskStatus::Completed => "[x]",
                };
                format!("{m} {}", t.content)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub struct TodoWrite;

#[async_trait]
impl Tool for TodoWrite {
    fn name(&self) -> &str {
        "todo_write"
    }
    fn description(&self) -> &str {
        "Define a lista de tarefas (plano) da solicitação atual. Envie sempre a lista completa. Use em tarefas com 3+ etapas; mantenha exatamente uma tarefa in_progress e marque completed só depois de verificar."
    }
    fn parameters(&self) -> Value {
        json!({"type":"object","properties":{"todos":{"type":"array","items":{"type":"object","properties":{
            "content":{"type":"string"},
            "status":{"type":"string","enum":["pending","in_progress","completed"]}
        },"required":["content","status"]}}},"required":["todos"]})
    }
    fn read_only(&self) -> bool {
        true
    }
    fn assess(&self, _: &ToolContext, _: &Value) -> RiskAssessment {
        RiskAssessment::new(Risk::Safe)
    }
    fn summarize(&self, _: &Value) -> String {
        PLAN_SUMMARY.into()
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> anyhow::Result<ToolOutput> {
        let items: Vec<TaskItem> = match serde_json::from_value(args.get("todos").cloned().unwrap_or(json!([]))) {
            Ok(i) => i,
            Err(e) => return Ok(ToolOutput::err(format!("lista inválida: {e}"))),
        };
        let mut t = ctx.tasks.lock().unwrap();
        t.items = items;
        Ok(ToolOutput::ok(format!("Plano atualizado:\n{}", t.render())))
    }
}
