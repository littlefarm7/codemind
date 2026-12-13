//! Application services: load settings, build providers (starting the local
//! llama.cpp server when needed), assemble tools (built-in, skills, MCP) and
//! create agents. Used by both the CLI and the GUI.

use codemind_agent::hooks::Hooks;
use codemind_agent::{Agent, AgentConfig, SessionStore};
use codemind_core::permissions::PermissionPolicy;
use codemind_core::secrets::SecretStore;
use codemind_core::{AppPaths, ProviderConfig, ProviderKind, Settings};
use codemind_llm::{build_provider, Provider};
use codemind_models::recommend::{plan, Fit, Plan};
use codemind_models::runtime::{find_server, LlamaServer, ServerOptions};
use codemind_models::{HardwareInfo, ModelRegistry};
use codemind_skills::SkillManager;
use codemind_tools::{CheckpointStore, ToolContext, ToolRegistry};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub use codemind_agent;
pub use codemind_core;
pub use codemind_llm;
pub use codemind_mcp;
pub use codemind_models;
pub use codemind_skills;
pub use codemind_tools;

pub struct App {
    pub paths: AppPaths,
    pub settings: std::sync::RwLock<Settings>,
    pub secrets: SecretStore,
    pub hw: HardwareInfo,
    pub skills: Arc<Mutex<SkillManager>>,
    pub checkpoints: Arc<CheckpointStore>,
    pub sessions: Arc<SessionStore>,
    pub llama: tokio::sync::Mutex<Option<LlamaServer>>,
    /// Plan used for the running local model.
    pub local_plan: Mutex<Option<Plan>>,
}

/// Result of preparing the active provider.
pub struct ProviderReady {
    pub provider: Arc<dyn Provider>,
    pub config: ProviderConfig,
    pub model: String,
    pub context_tokens: usize,
    pub notes: Vec<String>,
}

impl App {
    pub fn init() -> anyhow::Result<Self> {
        Self::with_paths(AppPaths::resolve()?)
    }

    pub fn with_paths(paths: AppPaths) -> anyhow::Result<Self> {
        paths.ensure()?;
        let settings = Settings::load(&paths)?;
        let skills = SkillManager::open(&paths.skills_dir())?;
        Ok(Self {
            secrets: SecretStore::new(&paths),
            hw: HardwareInfo::detect(),
            skills: Arc::new(Mutex::new(skills)),
            checkpoints: Arc::new(CheckpointStore::new(Some(paths.checkpoints_dir()))),
            sessions: Arc::new(SessionStore::new(paths.sessions_dir())),
            settings: std::sync::RwLock::new(settings),
            paths,
            llama: tokio::sync::Mutex::new(None),
            local_plan: Mutex::new(None),
        })
    }

    /// Snapshot of the current settings.
    pub fn settings(&self) -> Settings {
        self.settings.read().unwrap().clone()
    }

    /// Change settings in memory (call `save_settings` to persist).
    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.settings.write().unwrap());
    }

    pub fn save_settings(&self) -> anyhow::Result<()> {
        self.settings.read().unwrap().save(&self.paths)
    }

    pub fn models_dir(&self) -> PathBuf {
        self.settings.read().unwrap().models_dir(&self.paths)
    }

    pub fn registry(&self) -> anyhow::Result<ModelRegistry> {
        ModelRegistry::open(&self.models_dir())
    }

    pub fn llama_server_path(&self) -> Option<PathBuf> {
        find_server(&self.paths.runtimes_dir())
    }

    /// Plan for a local model on this machine, honouring user overrides.
    pub fn plan_for(&self, m: &codemind_models::LocalModel) -> Plan {
        let inf = self.settings().inference;
        let mut p = plan(&self.hw, m.shape(), inf.context_size);
        if inf.gpu_layers >= 0 {
            p.gpu_layers = inf.gpu_layers;
        }
        if inf.threads > 0 {
            p.threads = inf.threads;
        }
        p
    }

    /// Start (or reuse) the local llama.cpp server for `model_file`.
    pub async fn ensure_local_server(&self, model_file: &str) -> anyhow::Result<(String, Plan)> {
        let reg = self.registry()?;
        let m = reg
            .get(model_file)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("modelo local \"{model_file}\" não encontrado. Baixe ou importe um modelo no Gerenciador de Modelos."))?;
        let p = self.plan_for(&m);
        if p.fit == Fit::TooLarge {
            anyhow::bail!("O modelo {} não cabe na memória deste computador. {}", m.title(), p.notes.join(" "));
        }
        let mut guard = self.llama.lock().await;
        if let Some(s) = guard.as_mut() {
            if s.model == m.path && s.is_running() {
                return Ok((s.base_url(), p));
            }
        }
        if let Some(old) = guard.take() {
            old.stop().await;
        }
        let bin = self
            .llama_server_path()
            .ok_or_else(|| anyhow::anyhow!("o runtime llama.cpp não está instalado. Instale-o em Modelos → Runtime (ou `codemind runtime install`)."))?;
        let opts = ServerOptions { model: m.path.clone(), context: p.context, gpu_layers: p.gpu_layers, threads: p.threads, port: None, extra_args: vec![] };
        let mut s = LlamaServer::start(&bin, &opts).await?;
        // Large models can take a while to load from disk.
        s.wait_ready(std::time::Duration::from_secs(600)).await?;
        let url = s.base_url();
        *guard = Some(s);
        *self.local_plan.lock().unwrap() = Some(p.clone());
        Ok((url, p))
    }

    pub async fn stop_local_server(&self) {
        if let Some(s) = self.llama.lock().await.take() {
            s.stop().await;
        }
    }

    /// Build the active provider. Starts the local server for llama.cpp.
    pub async fn prepare_provider(&self) -> anyhow::Result<ProviderReady> {
        let cfg = self.settings().active().cloned().ok_or_else(|| anyhow::anyhow!("nenhum provedor ativo configurado"))?;
        self.prepare(&cfg).await
    }

    pub async fn prepare(&self, cfg: &ProviderConfig) -> anyhow::Result<ProviderReady> {
        let mut cfg = cfg.clone();
        let mut notes = vec![];
        let context_tokens;
        match cfg.kind {
            ProviderKind::LlamaCpp => {
                let model = if cfg.model.is_empty() {
                    self.registry()?
                        .models
                        .first()
                        .map(|m| m.file.clone())
                        .ok_or_else(|| anyhow::anyhow!("nenhum modelo local instalado. Baixe um modelo no Gerenciador de Modelos."))?
                } else {
                    cfg.model.clone()
                };
                let (url, p) = self.ensure_local_server(&model).await?;
                cfg.base_url = url;
                cfg.model = model;
                if let Ok(reg) = self.registry() {
                    if let Some(m) = reg.get(&cfg.model) {
                        if !m.has_chat_template {
                            cfg.native_tools = false;
                        }
                    }
                }
                context_tokens = p.context as usize;
                notes.extend(p.notes);
            }
            ProviderKind::Ollama => context_tokens = 8192,
            ProviderKind::Gemini => context_tokens = 200_000,
            _ => context_tokens = 100_000,
        }
        let key = if cfg.kind.is_local() { None } else { self.secrets.api_key(&cfg.id) };
        if !cfg.kind.is_local() && key.is_none() && cfg.kind != ProviderKind::OpenAiCompatible {
            anyhow::bail!("configure a chave de API de {} nas Configurações", cfg.name);
        }
        if cfg.model.is_empty() {
            anyhow::bail!("defina o modelo do provedor {}", cfg.name);
        }
        let provider: Arc<dyn Provider> = Arc::from(build_provider(&cfg, key));
        Ok(ProviderReady { provider, model: cfg.model.clone(), config: cfg, context_tokens, notes })
    }

    /// Built-in tools + skill tool + MCP tools (settings and project `.mcp.json`).
    pub async fn tools_for(&self, root: &Path) -> (ToolRegistry, Vec<String>) {
        let mut reg = ToolRegistry::builtin();
        let mut warnings = vec![];
        reg.add(Arc::new(codemind_skills::tool::SkillTool { manager: self.skills.clone() }));
        let mut servers = self.settings().mcp_servers.clone();
        servers.extend(codemind_mcp::project_servers(root));
        if !servers.is_empty() {
            let (tools, errs) = codemind_mcp::connect_all(&servers, root).await;
            for t in tools {
                reg.add(t);
            }
            for (n, e) in errs {
                warnings.push(format!("MCP {n}: {e}"));
            }
        }
        (reg, warnings)
    }

    /// Create a ready-to-run agent for `root`.
    pub async fn build_agent(&self, root: &Path) -> anyhow::Result<(Agent, Vec<String>)> {
        let ready = self.prepare_provider().await?;
        let (tools, mut warnings) = self.tools_for(root).await;
        warnings.extend(ready.notes.clone());
        let mut extra = vec![];
        {
            let mut sm = self.skills.lock().unwrap();
            let fresh = SkillManager::open(&self.paths.skills_dir())?.with_project(root);
            *sm = fresh;
            if let Some(s) = sm.prompt_section() {
                extra.push(s);
            }
        }
        let settings = self.settings();
        let inf = &settings.inference;
        let cfg = AgentConfig {
            model: ready.model.clone(),
            temperature: Some(inf.temperature),
            top_p: Some(inf.top_p),
            max_tokens: Some(inf.max_tokens),
            max_steps: settings.max_steps,
            native_tools: ready.config.native_tools,
            context_tokens: ready.context_tokens,
            extra_system: extra,
            verify_nudge: true,
            allow_subagents: true,
        };
        let policy = PermissionPolicy::new(settings.permission_mode, &settings.allow_commands, &settings.deny_commands);
        let ctx = ToolContext::new(root, self.checkpoints.clone());
        let mut agent = Agent::new(ready.provider, tools, ctx, cfg, policy).with_hooks(Hooks::new(settings.hooks.clone())).with_store(self.sessions.clone());
        agent.session.provider_id = ready.config.id.clone();
        Ok((agent, warnings))
    }

    /// Expand a `/command args` using user-defined commands. Returns None when unknown.
    pub fn expand_command(&self, input: &str) -> Option<String> {
        let rest = input.strip_prefix('/')?;
        let (name, args) = rest.split_once(' ').unwrap_or((rest, ""));
        let settings = self.settings();
        let c = settings.commands.iter().find(|c| c.name == name)?;
        Some(if c.prompt.contains("$ARGUMENTS") { c.prompt.replace("$ARGUMENTS", args.trim()) } else { format!("{}\n{}", c.prompt, args.trim()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn builds_agent_for_cloud_provider_with_key() {
        let d = tempfile::tempdir().unwrap();
        let app = App::with_paths(AppPaths::rooted(d.path())).unwrap();
        app.update_settings(|s| s.active_provider = "openai".into());
        app.secrets.set_api_key("openai", "sk-test").unwrap();
        let (agent, _) = app.build_agent(d.path()).await.unwrap();
        assert_eq!(agent.cfg.model, "gpt-4.1-mini");
        assert!(agent.tools.get("skill").is_some());
        assert_eq!(agent.cfg.context_tokens, 100_000);
    }

    #[tokio::test]
    async fn local_without_models_gives_clear_error() {
        let d = tempfile::tempdir().unwrap();
        let app = App::with_paths(AppPaths::rooted(d.path())).unwrap();
        let err = app.prepare_provider().await.err().unwrap().to_string();
        assert!(err.contains("nenhum modelo local"), "{err}");
    }

    #[test]
    fn custom_commands() {
        let d = tempfile::tempdir().unwrap();
        let app = App::with_paths(AppPaths::rooted(d.path())).unwrap();
        app.settings.write().unwrap().commands.push(codemind_core::config::CustomCommand {
            name: "review".into(),
            description: "".into(),
            prompt: "Revise $ARGUMENTS".into(),
        });
        assert_eq!(app.expand_command("/review src/main.rs").unwrap(), "Revise src/main.rs");
        assert!(app.expand_command("/nope").is_none());
    }
}
