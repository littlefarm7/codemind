//! Events emitted by the agent while it works, consumed by the UI/CLI.

use codemind_core::RiskAssessment;
use codemind_llm::Usage;
use codemind_tools::TaskList;
use tokio::sync::oneshot;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionReply {
    Allow,
    /// Allow this exact tool+command for the rest of the session.
    AllowAlways,
    Deny(Option<String>),
}

#[derive(Debug)]
pub struct PermissionRequest {
    pub tool: String,
    pub summary: String,
    pub assessment: RiskAssessment,
    pub reply: oneshot::Sender<PermissionReply>,
}

#[derive(Debug)]
pub enum AgentEvent {
    TurnStarted {
        checkpoint_id: String,
    },
    TextDelta(String),
    ReasoningDelta(String),
    /// A complete assistant message for this step.
    AssistantMessage(String),
    ToolStarted {
        id: String,
        name: String,
        summary: String,
    },
    ToolOutputLine {
        id: String,
        line: String,
    },
    ToolFinished {
        id: String,
        name: String,
        output: String,
        is_error: bool,
        diff: Option<String>,
    },
    Permission(PermissionRequest),
    TasksUpdated(TaskList),
    Usage(Usage),
    Status(String),
    /// Event from a subagent (boxed to keep the enum small).
    Subagent {
        name: String,
        event: Box<AgentEvent>,
    },
    Error(String),
    Finished {
        steps: u32,
        reason: String,
    },
}

pub type EventSender = tokio::sync::mpsc::UnboundedSender<AgentEvent>;
