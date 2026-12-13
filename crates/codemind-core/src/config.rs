//! User settings stored as TOML in the config directory.
//!
//! Secrets (API keys) are **not** stored here: see [`crate::secrets`].

use crate::paths::AppPaths;
use crate::permissions::PermissionMode;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Kind of LLM backend. Most cloud providers speak the OpenAI wire format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    /// Built-in llama.cpp runtime (`llama-server`) managed by CodeMind.
    LlamaCpp,
    /// Local Ollama daemon (optional alternative).
    Ollama,
    /// Any server exposing `/v1/chat/completions` (OpenAI, DeepSeek, OpenRouter, Groq, LM Studio, vLLM...).
    OpenAiCompatible,
    /// Anthropic Messages API.
    Anthropic,
    /// Google Gemini API.
    Gemini,
}

impl ProviderKind {
    pub fn is_local(self) -> bool {
        matches!(self, ProviderKind::LlamaCpp | ProviderKind::Ollama)
    }
    pub fn label(self) -> &'static str {
        match self {
            ProviderKind::LlamaCpp => "llama.cpp (local)",
            ProviderKind::Ollama => "Ollama (local)",
            ProviderKind::OpenAiCompatible => "OpenAI-compatible",
            ProviderKind::Anthropic => "Anthropic",
            ProviderKind::Gemini => "Google Gemini",
        }
    }
}

/// One configured provider. `id` is a stable key also used for its secret.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProviderConfig {
    pub id: String,
    pub name: String,
    pub kind: ProviderKind,
    /// Base URL, e.g. `https://api.openai.com/v1`.
    #[serde(default)]
    pub base_url: String,
    /// Model to use with this provider (model id or local model file name).
    #[serde(default)]
    pub model: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Whether the model supports native tool calling. When false the agent
    /// uses a prompt-based tool protocol that works with any model.
    #[serde(default = "yes")]
    pub native_tools: bool,
}

fn yes() -> bool {
    true
}

impl ProviderConfig {
    /// Presets offered in the UI. None of them is required.
    pub fn presets() -> Vec<ProviderConfig> {
        let p = |id: &str, name: &str, kind, url: &str, model: &str| ProviderConfig {
            id: id.into(),
            name: name.into(),
            kind,
            base_url: url.into(),
            model: model.into(),
            enabled: true,
            native_tools: true,
        };
        vec![
            p("local", "Local (llama.cpp)", ProviderKind::LlamaCpp, "http://127.0.0.1:8088/v1", ""),
            p("ollama", "Ollama", ProviderKind::Ollama, "http://127.0.0.1:11434/v1", "qwen2.5-coder:7b"),
            p("openai", "OpenAI", ProviderKind::OpenAiCompatible, "https://api.openai.com/v1", "gpt-4.1-mini"),
            p("anthropic", "Anthropic", ProviderKind::Anthropic, "https://api.anthropic.com", "claude-sonnet-4-5"),
            p("gemini", "Google Gemini", ProviderKind::Gemini, "https://generativelanguage.googleapis.com", "gemini-2.5-flash"),
            p("deepseek", "DeepSeek", ProviderKind::OpenAiCompatible, "https://api.deepseek.com/v1", "deepseek-chat"),
            p("openrouter", "OpenRouter", ProviderKind::OpenAiCompatible, "https://openrouter.ai/api/v1", "qwen/qwen-2.5-coder-32b-instruct"),
        ]
    }
}

/// Parameters passed to the inference backend.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct InferenceParams {
    pub temperature: f32,
    pub top_p: f32,
    pub max_tokens: u32,
    /// Context window for local models (tokens). 0 = automatic from hardware.
    pub context_size: u32,
    /// Layers to offload to GPU for local models. -1 = automatic.
    pub gpu_layers: i32,
    /// CPU threads for local models. 0 = automatic.
    pub threads: u32,
}

impl Default for InferenceParams {
    fn default() -> Self {
        Self {
            temperature: 0.2,
            top_p: 0.95,
            max_tokens: 4096,
            context_size: 0,
            gpu_layers: -1,
            threads: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

/// A user-configured hook: a shell command run on an agent event.
/// Compatible in spirit with Claude Code hooks: JSON on stdin, exit code 2 blocks.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HookConfig {
    /// `pre_tool_use`, `post_tool_use`, `user_prompt_submit`, `session_start`, `stop`.
    pub event: String,
    /// Optional regex on the tool name (for tool events).
    #[serde(default)]
    pub matcher: Option<String>,
    pub command: String,
    #[serde(default = "default_hook_timeout")]
    pub timeout_secs: u64,
}

fn default_hook_timeout() -> u64 {
    30
}

/// An MCP server entry (same shape as `.mcp.json` `mcpServers`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct McpServerConfig {
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// For HTTP transport.
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
}

/// A user-defined slash command: `/name` expands to `prompt`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CustomCommand {
    pub name: String,
    pub description: String,
    /// Prompt template; `$ARGUMENTS` is replaced by the text after the command.
    pub prompt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    pub language: String,
    pub active_provider: String,
    pub providers: Vec<ProviderConfig>,
    pub inference: InferenceParams,
    pub permission_mode: PermissionMode,
    /// Commands (regex) always allowed without asking.
    pub allow_commands: Vec<String>,
    /// Commands (regex) always denied.
    pub deny_commands: Vec<String>,
    /// Directory for GGUF models. `None` = default data dir.
    pub models_dir: Option<PathBuf>,
    pub recent_projects: Vec<PathBuf>,
    pub hooks: Vec<HookConfig>,
    pub mcp_servers: BTreeMap<String, McpServerConfig>,
    pub commands: Vec<CustomCommand>,
    /// Maximum agent steps (model calls) per user request.
    pub max_steps: u32,
    /// Check for updates at startup (no data other than the version request is sent).
    pub check_updates: bool,
    /// Telemetry is never collected. Kept as an explicit, documented `false`.
    pub telemetry: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            language: "pt-BR".into(),
            active_provider: "local".into(),
            providers: ProviderConfig::presets(),
            inference: InferenceParams::default(),
            permission_mode: PermissionMode::Ask,
            allow_commands: vec![
                r"^(ls|pwd|cat|head|tail|wc|echo|which|whoami|date)\b".into(),
                r"^git (status|diff|log|show|branch)\b".into(),
                r"^cargo (check|build|test|fmt|clippy)\b".into(),
                r"^(npm|pnpm|yarn) (test|run (build|test|lint))\b".into(),
                r"^(pytest|python -m pytest|go test|go build)\b".into(),
            ],
            deny_commands: vec![],
            models_dir: None,
            recent_projects: vec![],
            hooks: vec![],
            mcp_servers: BTreeMap::new(),
            commands: vec![],
            max_steps: 40,
            check_updates: true,
            telemetry: false,
        }
    }
}

impl Settings {
    pub fn load(paths: &AppPaths) -> anyhow::Result<Self> {
        let file = paths.settings_file();
        if !file.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(&file)?;
        let mut s: Settings = toml::from_str(&text)
            .map_err(|e| anyhow::anyhow!("invalid settings file {}: {e}", file.display()))?;
        s.telemetry = false;
        Ok(s)
    }

    pub fn save(&self, paths: &AppPaths) -> anyhow::Result<()> {
        std::fs::create_dir_all(&paths.config_dir)?;
        let text = toml::to_string_pretty(self)?;
        let file = paths.settings_file();
        let tmp = file.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, file)?;
        Ok(())
    }

    pub fn models_dir(&self, paths: &AppPaths) -> PathBuf {
        self.models_dir.clone().unwrap_or_else(|| paths.default_models_dir())
    }

    pub fn provider(&self, id: &str) -> Option<&ProviderConfig> {
        self.providers.iter().find(|p| p.id == id)
    }

    pub fn active(&self) -> Option<&ProviderConfig> {
        self.provider(&self.active_provider)
    }

    pub fn add_recent_project(&mut self, p: PathBuf) {
        self.recent_projects.retain(|x| x != &p);
        self.recent_projects.insert(0, p);
        self.recent_projects.truncate(10);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted(dir.path());
        let mut s = Settings::default();
        s.active_provider = "openai".into();
        s.telemetry = true; // must never persist as true
        s.save(&paths).unwrap();
        let l = Settings::load(&paths).unwrap();
        assert_eq!(l.active_provider, "openai");
        assert!(!l.telemetry);
        assert_eq!(l.providers.len(), ProviderConfig::presets().len());
    }

    #[test]
    fn partial_file_uses_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted(dir.path());
        std::fs::create_dir_all(&paths.config_dir).unwrap();
        std::fs::write(paths.settings_file(), "theme = \"light\"\n").unwrap();
        let s = Settings::load(&paths).unwrap();
        assert_eq!(s.theme, Theme::Light);
        assert_eq!(s.max_steps, 40);
    }
}
