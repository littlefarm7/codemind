//! Messages from background tasks to the UI thread.

use codemind_app::codemind_agent::{Agent, AgentEvent};
use codemind_app::codemind_models::download::Progress;
use codemind_app::codemind_models::hf::{HfFile, HfModel};
use codemind_app::codemind_models::ollama::OllamaModel;
use codemind_updater::{Manifest, ReleaseInfo};
use std::path::PathBuf;

pub enum Msg {
    AgentReady(Result<(Box<Agent>, Vec<String>), String>),
    Agent(AgentEvent),
    AgentDone(Box<Agent>),
    Toast(String, bool),
    TerminalLine(String),
    TerminalDone(Option<i32>),
    HfResults(Result<Vec<HfModel>, String>),
    HfFiles(String, Result<Vec<HfFile>, String>),
    RuntimeProgress(String, Progress),
    RuntimeInstalled(Result<PathBuf, String>),
    ProviderTest(String, Result<String, String>),
    UpdateCheck(Result<Option<(Manifest, bool)>, String>),
    UpdateHistory(Result<Vec<ReleaseInfo>, String>),
    UpdateApplied(Result<String, String>),
    Ollama(bool, Vec<OllamaModel>),
    OllamaPull(String),
    GitDiff(String),
    SkillsChanged,
}
