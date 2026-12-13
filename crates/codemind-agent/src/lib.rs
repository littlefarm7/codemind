//! The CodeMind agent.
//!
//! [`Agent::run`] executes one user request: it streams the model's answer,
//! executes tool calls (asking permission when needed), feeds results back
//! and repeats until the model stops calling tools, the step limit is reached
//! or the user cancels. Along the way it keeps a plan (task list), saves the
//! session after every step, creates file checkpoints, runs hooks, compacts
//! the context and nudges the model to verify its changes.

pub mod compact;
pub mod events;
pub mod hooks;
pub mod prompt;
pub mod session;

pub use events::{AgentEvent, EventSender, PermissionReply, PermissionRequest};
pub use session::{Session, SessionStore, SessionSummary};
pub use tokio_util::sync::CancellationToken;

use codemind_core::permissions::{Decision, PermissionPolicy, Risk, RiskAssessment};
use codemind_llm::{ChatRequest, ChatResponse, Message, Provider, StreamEvent, ToolCall, ToolSpec};
use codemind_tools::{ToolContext, ToolOutput, ToolRegistry};
use futures::StreamExt;
use hooks::{HookOutcome, Hooks};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct AgentConfig {
    pub model: String,
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    pub max_tokens: Option<u32>,
    pub max_steps: u32,
    /// Use the provider's native tool calling. When false, a text protocol is used.
    pub native_tools: bool,
    /// Approximate context window in tokens; triggers compaction at 75%.
    pub context_tokens: usize,
    /// Extra system prompt sections (skills list, MCP notes, ...).
    pub extra_system: Vec<String>,
    /// Remind the model to verify when it changed files without running anything.
    pub verify_nudge: bool,
    pub allow_subagents: bool,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            model: String::new(),
            temperature: Some(0.2),
            top_p: None,
            max_tokens: Some(4096),
            max_steps: 40,
            native_tools: true,
            context_tokens: 32_000,
            extra_system: vec![],
            verify_nudge: true,
            allow_subagents: true,
        }
    }
}

const MUTATING: &[&str] = &["write_file", "edit_file", "delete_file"];
const VERIFYING: &[&str] = &["run_command"];
const MAX_DEPTH: u32 = 2;

pub struct Agent {
    provider: Arc<dyn Provider>,
    pub tools: ToolRegistry,
    pub ctx: ToolContext,
    pub cfg: AgentConfig,
    pub policy: PermissionPolicy,
    hooks: Arc<Hooks>,
    pub session: Session,
    store: Option<Arc<SessionStore>>,
    always: HashSet<String>,
    depth: u32,
}

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

impl Agent {
    pub fn new(provider: Arc<dyn Provider>, tools: ToolRegistry, ctx: ToolContext, cfg: AgentConfig, policy: PermissionPolicy) -> Self {
        let session = Session::new(&ctx.root);
        Self { provider, tools, ctx, cfg, policy, hooks: Arc::new(Hooks::new(vec![])), session, store: None, always: HashSet::new(), depth: 0 }
    }

    pub fn with_hooks(mut self, hooks: Hooks) -> Self {
        self.hooks = Arc::new(hooks);
        self
    }

    pub fn with_store(mut self, store: Arc<SessionStore>) -> Self {
        self.store = Some(store);
        self
    }

    /// Replace the conversation (resume a saved session).
    pub fn load_session(&mut self, mut s: Session) {
        s.repair();
        *self.ctx.tasks.lock().unwrap() = s.tasks.clone();
        self.session = s;
    }

    pub fn set_provider(&mut self, p: Arc<dyn Provider>, model: String, native_tools: bool) {
        self.provider = p;
        self.cfg.model = model;
        self.cfg.native_tools = native_tools;
    }

    fn save(&mut self) {
        self.session.tasks = self.ctx.tasks.lock().unwrap().clone();
        self.session.model = self.cfg.model.clone();
        if let Some(st) = &self.store {
            if let Err(e) = st.save(&self.session) {
                tracing::warn!("falha ao salvar sessão: {e}");
            }
        }
    }

    fn task_spec() -> ToolSpec {
        ToolSpec {
            name: "task".into(),
            description: "Delega uma subtarefa a um subagente com contexto próprio e retorna o resultado final. Tipos: `explore` (somente leitura; pode rodar várias em paralelo — ideal para investigar partes diferentes do código) e `general` (pode editar e executar comandos). Descreva a tarefa de forma completa, pois o subagente não vê esta conversa.".into(),
            parameters: json!({"type":"object","properties":{
                "description":{"type":"string","description":"Título curto"},
                "prompt":{"type":"string","description":"Instruções completas para o subagente"},
                "kind":{"type":"string","enum":["explore","general"]}
            },"required":["prompt"]}),
        }
    }

    fn tool_specs(&self) -> Vec<ToolSpec> {
        let mut v = self.tools.specs();
        if self.cfg.allow_subagents && self.depth < MAX_DEPTH {
            v.push(Self::task_spec());
        }
        v
    }

    fn system_prompt(&self, specs: &[ToolSpec]) -> String {
        let mut s = prompt::base_prompt().to_string();
        if self.depth == 0 {
            s.push_str(&prompt::project_context(&self.ctx.root));
        } else {
            s.push_str(&format!(
                "\n\nVocê é um subagente. Diretório do projeto: {}. Conclua a tarefa e responda com um relatório final completo e objetivo.",
                self.ctx.root.display()
            ));
        }
        for e in &self.cfg.extra_system {
            s.push_str("\n\n");
            s.push_str(e);
        }
        if !self.cfg.native_tools {
            s.push_str(&prompt::prompted_tools_section(specs));
        }
        s
    }

    fn build_request(&self) -> ChatRequest {
        let specs = self.tool_specs();
        let mut messages = vec![Message::system(self.system_prompt(&specs))];
        if self.cfg.native_tools {
            messages.extend(self.session.messages.iter().cloned());
        } else {
            messages.extend(prompt::to_prompted_messages(&self.session.messages));
        }
        ChatRequest {
            model: self.cfg.model.clone(),
            messages,
            tools: if self.cfg.native_tools { specs } else { vec![] },
            temperature: self.cfg.temperature,
            top_p: self.cfg.top_p,
            max_tokens: self.cfg.max_tokens,
        }
    }

    async fn maybe_compact(&mut self, tx: &EventSender) {
        let budget = self.cfg.context_tokens.max(4000);
        let used = compact::estimate_tokens(&self.session.messages) + 3000;
        if used < budget * 3 / 4 || self.session.messages.len() < 6 {
            return;
        }
        let cut = compact::cut_point(&self.session.messages, budget * 2 / 5);
        if cut == 0 {
            return;
        }
        let _ = tx.send(AgentEvent::Status("Compactando o contexto da conversa…".into()));
        let summary = compact::summarize(self.provider.as_ref(), &self.cfg.model, &self.session.messages[..cut]).await;
        let mut new = vec![Message::user(format!("[Resumo da conversa anterior, gerado automaticamente]\n{summary}"))];
        new.extend(self.session.messages.drain(cut..));
        self.session.messages = new;
        self.session.log("contexto compactado");
    }

    /// Stream one model call, forwarding deltas. Returns the collected response.
    async fn call_model(&self, tx: &EventSender, cancel: &CancellationToken) -> anyhow::Result<Option<ChatResponse>> {
        let req = self.build_request();
        let mut stream = tokio::select! {
            s = self.provider.stream(req) => s?,
            _ = cancel.cancelled() => return Ok(None),
        };
        let mut resp = ChatResponse::default();
        loop {
            let ev = tokio::select! {
                ev = stream.next() => ev,
                _ = cancel.cancelled() => return Ok(None),
            };
            let Some(ev) = ev else { break };
            let ev = ev?;
            match &ev {
                StreamEvent::TextDelta(t) => {
                    let _ = tx.send(AgentEvent::TextDelta(t.clone()));
                }
                StreamEvent::ReasoningDelta(t) => {
                    let _ = tx.send(AgentEvent::ReasoningDelta(t.clone()));
                }
                StreamEvent::Usage(u) => {
                    let _ = tx.send(AgentEvent::Usage(*u));
                }
                _ => {}
            }
            resp.apply(&ev);
        }
        if !self.cfg.native_tools {
            let (clean, calls) = prompt::parse_prompted_calls(&resp.text);
            resp.text = clean;
            resp.tool_calls.extend(calls);
        }
        Ok(Some(resp))
    }

    /// Run one user request to completion.
    pub fn run<'a>(&'a mut self, input: &'a str, tx: EventSender, cancel: CancellationToken) -> BoxFut<'a, anyhow::Result<String>> {
        Box::pin(async move {
            let cp = uuid::Uuid::new_v4().to_string();
            self.ctx.checkpoint_id = cp.clone();
            self.ctx.checkpoints.begin(&cp, &input.chars().take(80).collect::<String>());
            let _ = tx.send(AgentEvent::TurnStarted { checkpoint_id: cp });

            let payload = json!({"event":"user_prompt_submit","prompt": input,"cwd": self.ctx.root,"session_id": self.session.id});
            if let HookOutcome::Block(r) = self.hooks.run("user_prompt_submit", None, &payload, &self.ctx.root).await {
                let _ = tx.send(AgentEvent::Error(format!("Bloqueado por hook: {r}")));
                return Ok(String::new());
            }

            if self.session.messages.is_empty() {
                self.session.title = input.lines().next().unwrap_or("").chars().take(60).collect();
            }
            self.session.messages.push(Message::user(input));
            self.session.in_progress = true;
            self.session.log(format!("pedido: {}", input.chars().take(100).collect::<String>()));
            self.save();

            let mut modified = false;
            let mut verified = false;
            let mut nudged = false;
            let mut final_text = String::new();
            let mut steps = 0;
            let reason = loop {
                if cancel.is_cancelled() {
                    break "cancelado".to_string();
                }
                if steps >= self.cfg.max_steps {
                    break format!("limite de {} etapas atingido", self.cfg.max_steps);
                }
                steps += 1;
                self.maybe_compact(&tx).await;
                let resp = match self.call_model(&tx, &cancel).await {
                    Ok(Some(r)) => r,
                    Ok(None) => break "cancelado".to_string(),
                    Err(e) => {
                        let _ = tx.send(AgentEvent::Error(format!("{e:#}")));
                        self.session.in_progress = false;
                        self.save();
                        return Err(e);
                    }
                };
                let _ = tx.send(AgentEvent::AssistantMessage(resp.text.clone()));
                final_text = resp.text.clone();
                self.session.messages.push(Message::assistant_with_tools(resp.text.clone(), resp.tool_calls.clone()));
                self.save();

                if resp.tool_calls.is_empty() {
                    if self.cfg.verify_nudge && modified && !verified && !nudged {
                        nudged = true;
                        let _ = tx.send(AgentEvent::Status("Pedindo verificação das alterações…".into()));
                        self.session.messages.push(Message::user(
                            "[Lembrete automático] Você alterou arquivos, mas não executou nenhuma verificação. Se houver build, testes ou outra forma de validar, execute agora e corrija o que falhar. Se não for possível verificar, explique o motivo.",
                        ));
                        continue;
                    }
                    break "concluído".to_string();
                }

                let results = self.execute_calls(&resp.tool_calls, &tx, &cancel).await;
                for (call, out) in resp.tool_calls.iter().zip(results) {
                    if !out.is_error && MUTATING.contains(&call.name.as_str()) {
                        modified = true;
                        verified = false;
                    }
                    if VERIFYING.contains(&call.name.as_str()) {
                        verified = true;
                    }
                    self.session.messages.push(Message::tool_result(call, out.content, out.is_error));
                }
                let _ = tx.send(AgentEvent::TasksUpdated(self.ctx.tasks.lock().unwrap().clone()));
                self.save();
            };

            let stop_payload = json!({"event":"stop","cwd": self.ctx.root,"session_id": self.session.id,"reason": reason});
            let _ = self.hooks.run("stop", None, &stop_payload, &self.ctx.root).await;
            self.session.in_progress = false;
            self.session.log(format!("fim: {reason}"));
            self.save();
            let _ = tx.send(AgentEvent::Finished { steps, reason });
            Ok(final_text)
        })
    }

    /// Decide permission for one call. Err = message to return to the model.
    async fn authorize(
        &mut self,
        call: &ToolCall,
        assessment: &RiskAssessment,
        command: Option<String>,
        summary: &str,
        tx: &EventSender,
        cancel: &CancellationToken,
    ) -> Result<(), String> {
        let key = format!("{}:{}", call.name, command.clone().unwrap_or_default());
        match self.policy.decide(assessment, command.as_deref()) {
            Decision::Allow => Ok(()),
            Decision::Deny => Err(format!(
                "Negado pela política de permissões (modo {:?}). Motivo: {}",
                self.policy.mode,
                if assessment.reasons.is_empty() { "operação não permitida".into() } else { assessment.reasons.join("; ") }
            )),
            Decision::Ask if self.always.contains(&key) => Ok(()),
            Decision::Ask => {
                let (rtx, rrx) = tokio::sync::oneshot::channel();
                let req = PermissionRequest { tool: call.name.clone(), summary: summary.to_string(), assessment: assessment.clone(), reply: rtx };
                if tx.send(AgentEvent::Permission(req)).is_err() {
                    return Err("sem interface para pedir permissão".into());
                }
                let reply = tokio::select! {
                    r = rrx => r.unwrap_or(PermissionReply::Deny(None)),
                    _ = cancel.cancelled() => PermissionReply::Deny(Some("cancelado".into())),
                };
                match reply {
                    PermissionReply::Allow => Ok(()),
                    PermissionReply::AllowAlways => {
                        self.always.insert(key);
                        Ok(())
                    }
                    PermissionReply::Deny(r) => Err(format!(
                        "O usuário negou esta operação.{} Não tente contorná-la; ajuste o plano ou pergunte ao usuário.",
                        r.map(|r| format!(" Motivo: {r}.")).unwrap_or_default()
                    )),
                }
            }
        }
    }

    async fn execute_calls(&mut self, calls: &[ToolCall], tx: &EventSender, cancel: &CancellationToken) -> Vec<ToolOutput> {
        // 1. Resolve hooks and permissions sequentially (may ask the user).
        let mut prepared: Vec<Result<(), ToolOutput>> = vec![];
        for call in calls {
            let summary = self.summarize(call);
            let _ = tx.send(AgentEvent::ToolStarted { id: call.id.clone(), name: call.name.clone(), summary: summary.clone() });
            let pre = json!({"event":"pre_tool_use","tool_name": call.name,"tool_input": call.arguments,"cwd": self.ctx.root,"session_id": self.session.id});
            match self.hooks.run("pre_tool_use", Some(&call.name), &pre, &self.ctx.root).await {
                HookOutcome::Block(r) => {
                    prepared.push(Err(ToolOutput::err(format!("Bloqueado por hook: {r}"))));
                    continue;
                }
                HookOutcome::Warn(w) => {
                    let _ = tx.send(AgentEvent::Status(w));
                }
                HookOutcome::Continue => {}
            }
            let (assessment, command) = if call.name == "task" {
                let general = call.arguments.get("kind").and_then(|k| k.as_str()) == Some("general");
                (RiskAssessment::new(if general { Risk::Moderate } else { Risk::Safe }), None)
            } else if let Some(t) = self.tools.get(&call.name) {
                (t.assess(&self.ctx, &call.arguments), t.command_of(&call.arguments))
            } else {
                prepared.push(Err(ToolOutput::err(format!("Ferramenta desconhecida: {}. Disponíveis: {}", call.name, self.tools.names().join(", ")))));
                continue;
            };
            prepared.push(self.authorize(call, &assessment, command, &summary, tx, cancel).await.map_err(ToolOutput::err));
        }

        // 2. Execute. Read-only batches run concurrently.
        let all_read_only = calls.iter().zip(&prepared).filter(|(_, p)| p.is_ok()).all(|(c, _)| self.is_read_only(c));
        let mut outputs: Vec<ToolOutput> = Vec::with_capacity(calls.len());
        if all_read_only {
            let futs = calls.iter().zip(prepared).map(|(c, p)| {
                let this = &*self;
                async move {
                    match p {
                        Err(o) => o,
                        Ok(()) => this.execute_one(c, tx, cancel).await,
                    }
                }
            });
            outputs = futures::future::join_all(futs).await;
        } else {
            for (c, p) in calls.iter().zip(prepared) {
                let o = match p {
                    Err(o) => o,
                    Ok(()) => self.execute_one(c, tx, cancel).await,
                };
                outputs.push(o);
            }
        }

        // 3. Post hooks and notifications.
        for (c, o) in calls.iter().zip(outputs.iter_mut()) {
            let post = json!({"event":"post_tool_use","tool_name": c.name,"tool_input": c.arguments,"tool_output": o.content,"is_error": o.is_error,"cwd": self.ctx.root});
            if let HookOutcome::Block(r) = self.hooks.run("post_tool_use", Some(&c.name), &post, &self.ctx.root).await {
                o.content.push_str(&format!("\n[hook pós-execução]: {r}"));
            }
            self.session.log(format!("{} {}", if o.is_error { "[erro]" } else { "[ok]" }, self.summarize(c)));
            let _ = tx.send(AgentEvent::ToolFinished {
                id: c.id.clone(),
                name: c.name.clone(),
                output: o.content.clone(),
                is_error: o.is_error,
                diff: o.diff.clone(),
            });
        }
        outputs
    }

    fn is_read_only(&self, c: &ToolCall) -> bool {
        if c.name == "task" {
            return c.arguments.get("kind").and_then(|k| k.as_str()) != Some("general");
        }
        self.tools.get(&c.name).map(|t| t.read_only()).unwrap_or(true)
    }

    fn summarize(&self, c: &ToolCall) -> String {
        if c.name == "task" {
            return format!("Subagente: {}", c.arguments.get("description").and_then(|d| d.as_str()).unwrap_or("tarefa"));
        }
        self.tools.get(&c.name).map(|t| t.summarize(&c.arguments)).unwrap_or_else(|| c.name.clone())
    }

    async fn execute_one(&self, call: &ToolCall, tx: &EventSender, cancel: &CancellationToken) -> ToolOutput {
        if call.name == "task" {
            return self.run_subagent(&call.arguments, tx, cancel).await;
        }
        let Some(tool) = self.tools.get(&call.name) else { return ToolOutput::err("ferramenta desconhecida") };
        let (otx, mut orx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let mut ctx = self.ctx.clone();
        ctx.output = Some(otx);
        let id = call.id.clone();
        let fwd_tx = tx.clone();
        let fwd = tokio::spawn(async move {
            while let Some(line) = orx.recv().await {
                let _ = fwd_tx.send(AgentEvent::ToolOutputLine { id: id.clone(), line });
            }
        });
        let res = tokio::select! {
            r = tool.run(&ctx, call.arguments.clone()) => r,
            _ = cancel.cancelled() => Ok(ToolOutput::err("[cancelado pelo usuário]")),
        };
        drop(ctx);
        let _ = fwd.await;
        res.unwrap_or_else(|e| ToolOutput::err(format!("erro: {e:#}")))
    }

    async fn run_subagent(&self, args: &Value, tx: &EventSender, cancel: &CancellationToken) -> ToolOutput {
        let prompt = args.get("prompt").and_then(|p| p.as_str()).unwrap_or("").to_string();
        if prompt.is_empty() {
            return ToolOutput::err("parâmetro `prompt` obrigatório");
        }
        let general = args.get("kind").and_then(|k| k.as_str()) == Some("general");
        let name = args.get("description").and_then(|d| d.as_str()).unwrap_or(if general { "general" } else { "explore" }).to_string();
        let mut ctx = self.ctx.clone();
        ctx.tasks = Arc::new(std::sync::Mutex::new(Default::default()));
        let tools = if general { self.tools.clone() } else { self.tools.read_only() };
        let mut cfg = self.cfg.clone();
        cfg.max_steps = cfg.max_steps.min(25);
        let mut sub = Agent {
            provider: self.provider.clone(),
            tools,
            ctx,
            cfg,
            policy: self.policy.clone(),
            hooks: self.hooks.clone(),
            session: Session::new(&self.ctx.root),
            store: None,
            always: self.always.clone(),
            depth: self.depth + 1,
        };
        let (stx, mut srx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
        let parent = tx.clone();
        let n = name.clone();
        let fwd = tokio::spawn(async move {
            while let Some(ev) = srx.recv().await {
                // Text deltas of subagents are noisy; forward everything else.
                if matches!(ev, AgentEvent::TextDelta(_) | AgentEvent::ReasoningDelta(_)) {
                    continue;
                }
                let _ = parent.send(AgentEvent::Subagent { name: n.clone(), event: Box::new(ev) });
            }
        });
        let res = sub.run(&prompt, stx, cancel.child_token()).await;
        drop(sub);
        let _ = fwd.await;
        match res {
            Ok(t) if !t.trim().is_empty() => ToolOutput::ok(format!("Relatório do subagente \"{name}\":\n{t}")),
            Ok(_) => ToolOutput::err(format!("O subagente \"{name}\" terminou sem relatório.")),
            Err(e) => ToolOutput::err(format!("O subagente \"{name}\" falhou: {e:#}")),
        }
    }
}
