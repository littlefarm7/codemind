//! Tools the agent can call. Each tool describes itself (JSON Schema), assesses
//! the risk of a concrete call, and executes it inside a [`ToolContext`].

pub mod checkpoint;
pub mod diff;
pub mod fs_tools;
pub mod git;
pub mod search;
pub mod shell;
pub mod tasks;

use async_trait::async_trait;
use codemind_core::permissions::{is_inside, is_sensitive_file, normalize, Risk, RiskAssessment};
use codemind_llm::ToolSpec;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub use checkpoint::CheckpointStore;
pub use tasks::{TaskItem, TaskList, TaskStatus};

/// Maximum characters returned to the model by one tool call.
pub const MAX_OUTPUT: usize = 30_000;

/// Live output line from a running tool (e.g. a shell command).
pub type OutputSink = tokio::sync::mpsc::UnboundedSender<String>;

#[derive(Clone)]
pub struct ToolContext {
    pub root: PathBuf,
    pub checkpoints: Arc<CheckpointStore>,
    pub tasks: Arc<Mutex<TaskList>>,
    pub output: Option<OutputSink>,
    /// Current checkpoint group (one per user request).
    pub checkpoint_id: String,
}

impl ToolContext {
    pub fn new(root: impl Into<PathBuf>, checkpoints: Arc<CheckpointStore>) -> Self {
        Self { root: normalize(&root.into()), checkpoints, tasks: Arc::new(Mutex::new(TaskList::default())), output: None, checkpoint_id: "default".into() }
    }

    /// Resolve a user/model-supplied path against the project root.
    pub fn resolve(&self, p: &str) -> PathBuf {
        let p = expand_home(p);
        if p.is_absolute() {
            normalize(&p)
        } else {
            normalize(&self.root.join(p))
        }
    }

    pub fn inside(&self, p: &Path) -> bool {
        is_inside(&self.root, p)
    }

    /// Path relative to the root for display.
    pub fn display(&self, p: &Path) -> String {
        codemind_core::platform::rel_slash(p, &self.root)
    }

    /// Risk of reading (`write == false`) or writing a path.
    pub fn path_risk(&self, p: &Path, write: bool) -> RiskAssessment {
        let mut a = RiskAssessment::new(if write { Risk::Moderate } else { Risk::Safe });
        if !self.inside(p) {
            a.raise(if write { Risk::High } else { Risk::Moderate }, format!("fora do projeto: {}", p.display()));
        }
        if is_sensitive_file(p) {
            a.raise(if write { Risk::High } else { Risk::Moderate }, "arquivo sensível");
        }
        a
    }

    pub fn emit(&self, line: impl Into<String>) {
        if let Some(o) = &self.output {
            let _ = o.send(line.into());
        }
    }
}

fn expand_home(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/") {
        if let Some(h) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            return PathBuf::from(h).join(rest);
        }
    }
    PathBuf::from(p)
}

#[derive(Debug, Clone, Default)]
pub struct ToolOutput {
    pub content: String,
    pub is_error: bool,
    /// Unified diff for file modifications (shown in the UI).
    pub diff: Option<String>,
}

impl ToolOutput {
    pub fn ok(c: impl Into<String>) -> Self {
        Self { content: truncate(c.into()), ..Default::default() }
    }
    pub fn err(c: impl Into<String>) -> Self {
        Self { content: truncate(c.into()), is_error: true, diff: None }
    }
    pub fn with_diff(mut self, d: String) -> Self {
        self.diff = Some(d);
        self
    }
}

pub fn truncate(mut s: String) -> String {
    if s.len() > MAX_OUTPUT {
        let mut cut = MAX_OUTPUT;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        let total = s.len();
        s.truncate(cut);
        s.push_str(&format!("\n… [saída truncada: {total} bytes no total]"));
    }
    s
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn parameters(&self) -> Value;
    /// True when the tool never modifies anything (safe for parallel subagents).
    fn read_only(&self) -> bool {
        false
    }
    fn assess(&self, ctx: &ToolContext, args: &Value) -> RiskAssessment;
    /// Shell command represented by this call (used by allow/deny lists and hooks).
    fn command_of(&self, _args: &Value) -> Option<String> {
        None
    }
    /// Short human description of a call, for the UI.
    fn summarize(&self, args: &Value) -> String {
        let s = args.to_string();
        format!("{} {}", self.name(), if s.len() > 120 { format!("{}…", &s[..s.char_indices().nth(120).map(|x| x.0).unwrap_or(s.len())]) } else { s })
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> anyhow::Result<ToolOutput>;

    fn spec(&self) -> ToolSpec {
        ToolSpec { name: self.name().into(), description: self.description().into(), parameters: self.parameters() }
    }
}

#[derive(Clone, Default)]
pub struct ToolRegistry {
    tools: Vec<Arc<dyn Tool>>,
}

impl ToolRegistry {
    /// All built-in tools.
    pub fn builtin() -> Self {
        let mut r = Self::default();
        r.add(Arc::new(fs_tools::ReadFile));
        r.add(Arc::new(fs_tools::WriteFile));
        r.add(Arc::new(fs_tools::EditFile));
        r.add(Arc::new(fs_tools::DeleteFile));
        r.add(Arc::new(fs_tools::ListDir));
        r.add(Arc::new(search::Glob));
        r.add(Arc::new(search::Grep));
        r.add(Arc::new(shell::RunCommand));
        r.add(Arc::new(git::Git));
        r.add(Arc::new(tasks::TodoWrite));
        r
    }

    /// Only tools that never modify anything.
    pub fn read_only(&self) -> Self {
        Self { tools: self.tools.iter().filter(|t| t.read_only()).cloned().collect() }
    }

    pub fn add(&mut self, t: Arc<dyn Tool>) {
        self.tools.retain(|x| x.name() != t.name());
        self.tools.push(t);
    }

    pub fn remove(&mut self, name: &str) {
        self.tools.retain(|t| t.name() != name);
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.iter().find(|t| t.name() == name).cloned()
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        self.tools.iter().map(|t| t.spec()).collect()
    }

    pub fn names(&self) -> Vec<String> {
        self.tools.iter().map(|t| t.name().to_string()).collect()
    }

    pub fn filter(&self, allowed: &[String]) -> Self {
        Self { tools: self.tools.iter().filter(|t| allowed.iter().any(|a| a == t.name())).cloned().collect() }
    }
}

/// Helpers to read typed arguments.
pub(crate) fn arg_str<'a>(args: &'a Value, key: &str) -> anyhow::Result<&'a str> {
    args.get(key).and_then(|v| v.as_str()).ok_or_else(|| anyhow::anyhow!("parâmetro obrigatório ausente: `{key}`"))
}
pub(crate) fn arg_opt_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(|v| v.as_str())
}
pub(crate) fn arg_u64(args: &Value, key: &str) -> Option<u64> {
    args.get(key).and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
}
pub(crate) fn arg_bool(args: &Value, key: &str) -> bool {
    args.get(key).map(|v| v.as_bool().unwrap_or_else(|| v.as_str() == Some("true"))).unwrap_or(false)
}

/// Folders that are almost never project sources (caches, dependencies,
/// virtual environments). Skipped by searches and the file tree even when the
/// project has no `.gitignore`.
pub const NOISE_DIRS: &[&str] = &["__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache", ".tox", ".venv", "venv", "node_modules", ".git", ".DS_Store"];

/// Directory walker used for project files: respects `.gitignore`, skips
/// hidden files and [`NOISE_DIRS`].
pub fn project_walker(root: &std::path::Path) -> ignore::WalkBuilder {
    let mut b = ignore::WalkBuilder::new(root);
    b.hidden(true).git_ignore(true).filter_entry(|e| !e.file_name().to_str().is_some_and(|n| NOISE_DIRS.contains(&n)));
    b
}
