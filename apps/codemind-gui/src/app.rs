//! Main application state and layout.

use crate::chat::{self, ChatItem};
use crate::msg::Msg;
use crate::theme::{self, Palette, ACCENT};
use crate::views;
use crate::widgets;
use codemind_app::codemind_agent::{Agent, AgentEvent, CancellationToken};
use codemind_app::codemind_core::config::Theme;
use codemind_app::codemind_core::permissions::PermissionMode;
use codemind_app::codemind_models::download::{DownloadManager, Progress};
use codemind_app::codemind_models::hardware::{SystemMonitor, Usage};
use codemind_app::codemind_models::hf::{HfFile, HfModel};
use codemind_app::codemind_models::ollama::OllamaModel;
use codemind_app::codemind_tools::TaskList;
use codemind_app::App;
use eframe::egui::{self, RichText};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Chat,
    Projects,
    Terminal,
    Tasks,
    Models,
    Skills,
    Settings,
}

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub until: f64,
}

/// State of the agent for the open project.
pub enum AgentSlot {
    None,
    Loading,
    Idle(Box<Agent>),
    Running,
    Failed(String),
}

pub struct GuiApp {
    pub app: Arc<App>,
    pub rt: tokio::runtime::Handle,
    pub tx: std::sync::mpsc::Sender<Msg>,
    rx: std::sync::mpsc::Receiver<Msg>,
    pub ctx: egui::Context,
    pub tab: Tab,
    pub dark: bool,
    pub pal: Palette,
    pub project: Option<PathBuf>,
    pub agent: AgentSlot,
    pub items: Vec<ChatItem>,
    /// Scroll the chat to the end on the next frame (new message, permission prompt).
    pub scroll_to_end: bool,
    pub input: String,
    pub cancel: Option<CancellationToken>,
    pub tasks: TaskList,
    pub session_title: String,
    pub warnings: Vec<String>,
    pub toasts: Vec<Toast>,
    pub usage: Arc<Mutex<Usage>>,
    pub tokens: (u64, u64),
    pub downloads: DownloadManager,
    // per-view state
    pub projects: views::projects::State,
    pub terminal: views::terminal::State,
    pub models: ModelsState,
    pub skills: views::skills::State,
    pub settings_view: views::settings::State,
}

#[derive(Default)]
pub struct ModelsState {
    pub query: String,
    pub results: Vec<HfModel>,
    pub searching: bool,
    pub files: Option<(String, Vec<HfFile>)>,
    pub runtime_progress: Option<(String, Progress)>,
    pub runtime_installing: bool,
    pub ollama_running: Option<bool>,
    pub ollama_models: Vec<OllamaModel>,
    pub ollama_pull: String,
    pub ollama_status: String,
    pub error: Option<String>,
}

impl GuiApp {
    pub fn new(cc: &eframe::CreationContext<'_>, rt: tokio::runtime::Handle) -> Self {
        let app = Arc::new(App::init().expect("não foi possível iniciar o CodeMind (diretórios de dados)"));
        let settings = app.settings();
        let dark = match settings.theme {
            Theme::Light => false,
            Theme::Dark => true,
            Theme::System => cc.egui_ctx.style().visuals.dark_mode,
        };
        crate::fonts::install(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx, dark);
        let (tx, rx) = std::sync::mpsc::channel();
        let usage = Arc::new(Mutex::new(Usage::default()));
        {
            let u = usage.clone();
            let ctx = cc.egui_ctx.clone();
            std::thread::spawn(move || {
                let mut mon = SystemMonitor::new();
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(1500));
                    *u.lock().unwrap() = mon.sample();
                    ctx.request_repaint();
                }
            });
        }
        let mut s = Self {
            app,
            rt,
            tx,
            rx,
            ctx: cc.egui_ctx.clone(),
            tab: Tab::Chat,
            dark,
            pal: theme::palette(dark),
            project: None,
            agent: AgentSlot::None,
            items: vec![],
            scroll_to_end: false,
            input: String::new(),
            cancel: None,
            tasks: TaskList::default(),
            session_title: String::new(),
            warnings: vec![],
            toasts: vec![],
            usage,
            tokens: (0, 0),
            downloads: DownloadManager::default(),
            projects: Default::default(),
            terminal: Default::default(),
            models: Default::default(),
            skills: Default::default(),
            settings_view: views::settings::State::new(&settings),
        };
        let from_args = std::env::args_os().nth(1).map(PathBuf::from).filter(|p| p.is_dir()).and_then(|p| p.canonicalize().ok());
        if let Some(p) = from_args.or_else(|| settings.recent_projects.first().filter(|p| p.is_dir()).cloned()) {
            s.open_project(p);
        }
        s
    }

    pub fn set_theme(&mut self, dark: bool) {
        self.dark = dark;
        self.pal = theme::palette(dark);
        theme::apply(&self.ctx, dark);
    }

    pub fn toast(&mut self, text: impl Into<String>, error: bool) {
        let now = self.ctx.input(|i| i.time);
        self.toasts.push(Toast { text: text.into(), error, until: now + if error { 8.0 } else { 4.0 } });
    }

    /// Spawn a future; its result is turned into a message.
    pub fn spawn<F>(&self, fut: F)
    where
        F: std::future::Future<Output = Msg> + Send + 'static,
    {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn(async move {
            let m = fut.await;
            let _ = tx.send(m);
            ctx.request_repaint();
        });
    }

    pub fn open_project(&mut self, root: PathBuf) {
        let root = root.canonicalize().unwrap_or(root);
        self.app.update_settings(|s| s.add_recent_project(root.clone()));
        let _ = self.app.save_settings();
        self.project = Some(root.clone());
        self.items.clear();
        self.tasks = TaskList::default();
        self.session_title.clear();
        self.projects.reset(&root);
        self.terminal.cwd = Some(root.clone());
        self.rebuild_agent();
        self.tab = Tab::Chat;
    }

    /// (Re)create the agent for the current project with the current settings.
    pub fn rebuild_agent(&mut self) {
        let Some(root) = self.project.clone() else { return };
        if matches!(self.agent, AgentSlot::Running) {
            self.toast("Aguarde a tarefa atual terminar para aplicar as mudanças.", true);
            return;
        }
        let previous = match std::mem::replace(&mut self.agent, AgentSlot::Loading) {
            AgentSlot::Idle(a) => Some(a.session.clone()),
            _ => None,
        };
        let app = self.app.clone();
        self.spawn(async move {
            match app.build_agent(&root).await {
                Ok((mut a, w)) => {
                    if let Some(s) = previous {
                        if !s.messages.is_empty() {
                            a.load_session(s);
                        }
                    }
                    Msg::AgentReady(Ok((Box::new(a), w)))
                }
                Err(e) => Msg::AgentReady(Err(format!("{e:#}"))),
            }
        });
    }

    pub fn send(&mut self, text: String) {
        let text = text.trim().to_string();
        if text.is_empty() {
            return;
        }
        self.scroll_to_end = true;
        let expanded = self.app.expand_command(&text).unwrap_or_else(|| text.clone());
        let AgentSlot::Idle(_) = &self.agent else {
            self.toast("O agente ainda não está pronto.", true);
            return;
        };
        let AgentSlot::Idle(mut agent) = std::mem::replace(&mut self.agent, AgentSlot::Running) else { unreachable!() };
        self.items.push(ChatItem::User(text));
        self.items.push(ChatItem::Assistant { text: String::new(), reasoning: String::new() });
        let cancel = CancellationToken::new();
        self.cancel = Some(cancel.clone());
        let (etx, mut erx) = tokio::sync::mpsc::unbounded_channel();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn(async move {
            let fwd_tx = tx.clone();
            let fwd_ctx = ctx.clone();
            let fwd = tokio::spawn(async move {
                while let Some(ev) = erx.recv().await {
                    let _ = fwd_tx.send(Msg::Agent(ev));
                    fwd_ctx.request_repaint();
                }
            });
            let _ = agent.run(&expanded, etx, cancel).await;
            let _ = fwd.await;
            let _ = tx.send(Msg::AgentDone(agent));
            ctx.request_repaint();
        });
    }

    pub fn new_conversation(&mut self) {
        if let AgentSlot::Idle(a) = &mut self.agent {
            if let Some(root) = &self.project {
                a.session = codemind_app::codemind_agent::Session::new(root);
                a.ctx.tasks.lock().unwrap().items.clear();
            }
        }
        self.items.clear();
        self.tasks = TaskList::default();
        self.session_title.clear();
    }

    pub fn resume_session(&mut self, id: &str) {
        match self.app.sessions.load(id) {
            Ok(s) => {
                if s.project_root != self.project.clone().unwrap_or_default() {
                    self.open_project(s.project_root.clone());
                }
                if let AgentSlot::Idle(a) = &mut self.agent {
                    self.items = chat::from_session(&s);
                    self.tasks = s.tasks.clone();
                    self.session_title = s.title.clone();
                    let interrupted = s.in_progress;
                    a.load_session(s);
                    if interrupted {
                        self.items.push(ChatItem::Status("Esta tarefa foi interrompida. Envie \"continue\" para retomá-la.".into()));
                    }
                    self.tab = Tab::Chat;
                } else {
                    self.toast("Aguarde o agente ficar pronto e tente novamente.", true);
                }
            }
            Err(e) => self.toast(format!("Não foi possível abrir a sessão: {e}"), true),
        }
    }

    pub fn undo_last(&mut self) {
        let list = self.app.checkpoints.list();
        let Some(cp) = list.last() else {
            self.toast("Nada para desfazer.", false);
            return;
        };
        match self.app.checkpoints.revert(&cp.id) {
            Ok(files) => {
                let names: Vec<String> = files.iter().map(|f| f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()).collect();
                self.items.push(ChatItem::Status(format!("Alterações desfeitas: {}", names.join(", "))));
                self.toast(format!("{} arquivo(s) restaurado(s)", files.len()), false);
                self.projects.dirty = true;
            }
            Err(e) => self.toast(e.to_string(), true),
        }
    }

    fn handle_agent_event(&mut self, ev: AgentEvent, sub: Option<String>) {
        match ev {
            AgentEvent::TextDelta(t) if sub.is_none() => {
                if !matches!(self.items.last(), Some(ChatItem::Assistant { .. })) {
                    self.items.push(ChatItem::Assistant { text: String::new(), reasoning: String::new() });
                }
                if let Some(ChatItem::Assistant { text, .. }) = self.items.last_mut() {
                    text.push_str(&t);
                }
            }
            AgentEvent::ReasoningDelta(t) if sub.is_none() => {
                if !matches!(self.items.last(), Some(ChatItem::Assistant { .. })) {
                    self.items.push(ChatItem::Assistant { text: String::new(), reasoning: String::new() });
                }
                if let Some(ChatItem::Assistant { reasoning, .. }) = self.items.last_mut() {
                    reasoning.push_str(&t);
                }
            }
            AgentEvent::ToolStarted { id, summary, .. } => {
                if let Some(ChatItem::Assistant { text, reasoning }) = self.items.last() {
                    if text.trim().is_empty() && reasoning.trim().is_empty() {
                        self.items.pop();
                    }
                }
                self.items.push(ChatItem::Tool { id, summary, sub, lines: vec![], done: false, error: false, output: String::new(), diff: None, open: false });
            }
            AgentEvent::ToolOutputLine { id, line } => {
                if let Some(ChatItem::Tool { lines, .. }) = ChatItem::tool_mut(&mut self.items, &id) {
                    lines.push(line);
                    if lines.len() > 2000 {
                        lines.drain(..500);
                    }
                }
            }
            AgentEvent::ToolFinished { id, output: out, is_error, diff: d, .. } => {
                if d.is_some() {
                    self.projects.dirty = true;
                }
                if let Some(ChatItem::Tool { done, error, output, diff, .. }) = ChatItem::tool_mut(&mut self.items, &id) {
                    *done = true;
                    *error = is_error;
                    *output = out;
                    *diff = d;
                }
                if sub.is_none() {
                    self.items.push(ChatItem::Assistant { text: String::new(), reasoning: String::new() });
                }
            }
            AgentEvent::Permission(req) => {
                self.scroll_to_end = true;
                self.items.push(ChatItem::Permission {
                    tool: req.tool.clone(),
                    summary: req.summary.clone(),
                    risk: req.assessment.risk,
                    reasons: req.assessment.reasons.clone(),
                    req: Some(req),
                    answer: None,
                });
                self.tab = Tab::Chat;
            }
            AgentEvent::TasksUpdated(t) if sub.is_none() => self.tasks = t,
            AgentEvent::Usage(u) if sub.is_none() => {
                self.tokens.0 = self.tokens.0.max(u.input_tokens);
                self.tokens.1 += u.output_tokens;
            }
            AgentEvent::Status(s) => self.items.push(ChatItem::Status(s)),
            AgentEvent::Error(e) => self.items.push(ChatItem::Error(e)),
            AgentEvent::Subagent { name, event } => self.handle_agent_event(*event, Some(name)),
            AgentEvent::Finished { steps, reason } if sub.is_none() => {
                if let Some(ChatItem::Assistant { text, reasoning }) = self.items.last() {
                    if text.trim().is_empty() && reasoning.trim().is_empty() {
                        self.items.pop();
                    }
                }
                self.items.push(ChatItem::Done(format!("{reason} · {steps} etapa(s)")));
            }
            _ => {}
        }
    }

    fn process_messages(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::AgentReady(Ok((a, w))) => {
                    if a.session.messages.is_empty() {
                        self.items.retain(|i| !matches!(i, ChatItem::Error(_)));
                    }
                    self.session_title = a.session.title.clone();
                    self.warnings = w;
                    self.agent = AgentSlot::Idle(a);
                }
                Msg::AgentReady(Err(e)) => self.agent = AgentSlot::Failed(e),
                Msg::Agent(ev) => self.handle_agent_event(ev, None),
                Msg::AgentDone(a) => {
                    self.session_title = a.session.title.clone();
                    self.agent = AgentSlot::Idle(a);
                    self.cancel = None;
                    self.projects.dirty = true;
                }
                Msg::Toast(t, e) => self.toast(t, e),
                Msg::TerminalLine(l) => self.terminal.push(l),
                Msg::TerminalDone(c) => {
                    self.terminal.running = false;
                    self.terminal.push(format!("[código de saída: {}]", c.map(|c| c.to_string()).unwrap_or_else(|| "?".into())));
                    self.projects.dirty = true;
                }
                Msg::HfResults(r) => {
                    self.models.searching = false;
                    match r {
                        Ok(v) => self.models.results = v,
                        Err(e) => self.models.error = Some(e),
                    }
                }
                Msg::HfFiles(repo, r) => match r {
                    Ok(f) => self.models.files = Some((repo, f)),
                    Err(e) => self.models.error = Some(e),
                },
                Msg::RuntimeProgress(n, p) => self.models.runtime_progress = Some((n, p)),
                Msg::RuntimeInstalled(r) => {
                    self.models.runtime_installing = false;
                    self.models.runtime_progress = None;
                    match r {
                        Ok(p) => {
                            self.toast(format!("Runtime instalado: {}", p.display()), false);
                            self.rebuild_agent();
                        }
                        Err(e) => self.toast(format!("Falha ao instalar o runtime: {e}"), true),
                    }
                }
                Msg::ProviderTest(id, r) => {
                    self.settings_view.test_result = Some((id, r));
                }
                Msg::UpdateCheck(r) => self.settings_view.update_check = Some(r),
                Msg::UpdateHistory(r) => self.settings_view.history = Some(r),
                Msg::UpdateApplied(r) => match r {
                    Ok(t) => self.toast(t, false),
                    Err(e) => self.toast(e, true),
                },
                Msg::Ollama(running, models) => {
                    self.models.ollama_running = Some(running);
                    self.models.ollama_models = models;
                }
                Msg::OllamaPull(s) => self.models.ollama_status = s,
                Msg::GitDiff(d) => self.projects.git_diff = Some(d),
                Msg::SkillsChanged => {
                    self.skills.dirty = true;
                    self.toast("Skills instaladas.", false);
                    self.rebuild_agent();
                }
            }
        }
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            widgets::logo(ui, 30.0);
            ui.label(RichText::new("CodeMind").size(18.0).strong());
        });
        ui.add_space(14.0);
        let item = |ui: &mut egui::Ui, icon: &str, text: &str, selected: bool| -> bool { widgets::nav_item(ui, &pal, icon, text, selected, 32.0).clicked() };
        if item(ui, "➕", "Novo Projeto", false) {
            if let Some(dir) = rfd::FileDialog::new().set_title("Escolha uma pasta para o novo projeto").pick_folder() {
                self.open_project(dir);
            }
        }
        if item(ui, "📂", "Abrir Projeto", false) {
            if let Some(dir) = rfd::FileDialog::new().set_title("Abrir projeto").pick_folder() {
                self.open_project(dir);
            }
        }
        if item(ui, "🖴", "Gerenciador de Modelos", self.tab == Tab::Models) {
            self.tab = Tab::Models;
        }
        if item(ui, "✨", "Skills", self.tab == Tab::Skills) {
            self.tab = Tab::Skills;
        }
        if item(ui, "⚙", "Configurações", self.tab == Tab::Settings) {
            self.tab = Tab::Settings;
        }
        ui.add_space(8.0);
        ui.separator();
        widgets::muted(ui, &pal, "Recentes");
        let recent = self.app.settings().recent_projects;
        for p in recent.iter().take(8) {
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.display().to_string());
            let sel = self.project.as_ref() == Some(p);
            if widgets::nav_item(ui, &pal, "🗀", &name, sel, 28.0).on_hover_text(p.display().to_string()).clicked() && !sel {
                self.open_project(p.clone());
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let (color, label) = match &self.agent {
                    AgentSlot::Idle(_) => (ACCENT, "Pronto"),
                    AgentSlot::Running => (theme::YELLOW, "Trabalhando"),
                    AgentSlot::Loading => (theme::YELLOW, "Carregando"),
                    AgentSlot::Failed(_) => (theme::RED, "Indisponível"),
                    AgentSlot::None => (pal.muted, "Sem projeto"),
                };
                ui.label(RichText::new("⏺").color(color));
                ui.label(label);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    widgets::muted(ui, &pal, format!("v{}", codemind_app::codemind_core::VERSION));
                });
            });
        });
    }

    fn right_panel(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        ui.add_space(8.0);
        let u = self.usage.lock().unwrap().clone();
        widgets::card(ui, &pal, |ui| {
            ui.label(RichText::new("Sistema").strong());
            ui.horizontal(|ui| {
                let cpu = u.cpu_percent / 100.0;
                widgets::gauge(ui, &pal, "CPU", &format!("{:.0}%", u.cpu_percent), cpu, widgets::gauge_color(cpu));
                let ram = if u.ram_total > 0 { u.ram_used as f32 / u.ram_total as f32 } else { 0.0 };
                widgets::gauge(ui, &pal, "RAM", &format!("{:.1} GB", u.ram_used as f64 / 1073741824.0), ram, widgets::gauge_color(ram));
                match u.gpu_percent {
                    Some(g) => widgets::gauge(ui, &pal, "GPU", &format!("{g:.0}%"), g / 100.0, widgets::gauge_color(g / 100.0)),
                    None => widgets::gauge(ui, &pal, "GPU", "—", 0.0, pal.muted),
                }
            });
        });
        ui.add_space(6.0);
        widgets::card(ui, &pal, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Modelo").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.link("Gerenciar ➡").clicked() {
                        self.tab = Tab::Models;
                    }
                });
            });
            let s = self.app.settings();
            if let Some(p) = s.active() {
                ui.label(RichText::new(if p.model.is_empty() { "(primeiro modelo local)" } else { &p.model }).strong());
                widgets::muted(ui, &pal, p.kind.label());
            }
            if let Some(p) = self.app.local_plan.lock().unwrap().as_ref() {
                widgets::muted(
                    ui,
                    &pal,
                    format!(
                        "contexto {} · GPU {} · {} threads",
                        p.context,
                        if p.gpu_layers < 0 { "total".into() } else { p.gpu_layers.to_string() },
                        p.threads
                    ),
                );
            }
            if self.tokens.0 > 0 {
                widgets::muted(ui, &pal, format!("tokens: {} entrada · {} saída", self.tokens.0, self.tokens.1));
            }
        });
        ui.add_space(6.0);
        widgets::card(ui, &pal, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Tarefas Ativas").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.link("Ver todas ➡").clicked() {
                        self.tab = Tab::Tasks;
                    }
                });
            });
            if self.tasks.items.is_empty() {
                widgets::muted(ui, &pal, if matches!(self.agent, AgentSlot::Running) { "Trabalhando…" } else { "Nenhum plano ativo." });
            } else {
                let current = self
                    .tasks
                    .items
                    .iter()
                    .find(|t| t.status == codemind_app::codemind_tools::TaskStatus::InProgress)
                    .map(|t| t.content.clone())
                    .unwrap_or_else(|| if self.tasks.progress() >= 1.0 { "Plano concluído".into() } else { "Plano".into() });
                let p = self.tasks.progress();
                ui.horizontal(|ui| {
                    ui.label(chat::short(&current, 34));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| widgets::muted(ui, &pal, format!("{:.0}%", p * 100.0)));
                });
                ui.add(egui::ProgressBar::new(p).fill(ACCENT).desired_height(6.0));
            }
            for (id, st) in self.downloads.snapshot() {
                if let codemind_app::codemind_models::download::JobState::Running(p) = st {
                    ui.horizontal(|ui| {
                        ui.label(chat::short(&format!("Baixando {}", id.rsplit('|').next().unwrap_or(&id)), 34));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            widgets::muted(ui, &pal, format!("{:.0}%", p.fraction() * 100.0))
                        });
                    });
                    ui.add(egui::ProgressBar::new(p.fraction()).fill(ACCENT).desired_height(6.0));
                }
            }
        });
        if !self.warnings.is_empty() {
            ui.add_space(6.0);
            widgets::card(ui, &pal, |ui| {
                ui.label(RichText::new("Avisos").strong().color(theme::YELLOW));
                for w in &self.warnings {
                    ui.label(RichText::new(w).size(12.0).color(pal.muted));
                }
            });
        }
    }

    fn top_tabs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            for (t, name) in [
                (Tab::Chat, "Chat"),
                (Tab::Projects, "Projetos"),
                (Tab::Terminal, "Terminal"),
                (Tab::Tasks, "Tarefas"),
                (Tab::Models, "Modelos"),
                (Tab::Skills, "Skills"),
            ] {
                let sel = self.tab == t;
                let r = ui.add(
                    egui::Button::new(RichText::new(name).size(14.0).color(if sel { self.pal.text } else { self.pal.muted }))
                        .frame(false)
                        .min_size(egui::vec2(70.0, 34.0)),
                );
                if sel {
                    let rect = r.rect;
                    ui.painter().line_segment(
                        [egui::pos2(rect.left() + 6.0, rect.bottom()), egui::pos2(rect.right() - 6.0, rect.bottom())],
                        egui::Stroke::new(2.5_f32, ACCENT),
                    );
                }
                if r.clicked() {
                    self.tab = t;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let icon = if self.dark { "☀" } else { "🌙" };
                if ui.button(icon).on_hover_text("Alternar tema claro/escuro").clicked() {
                    let d = !self.dark;
                    self.set_theme(d);
                    self.app.update_settings(|s| s.theme = if d { Theme::Dark } else { Theme::Light });
                    let _ = self.app.save_settings();
                }
                if let AgentSlot::Idle(a) = &mut self.agent {
                    let mut mode = a.policy.mode;
                    egui::ComboBox::from_id_salt("mode")
                        .selected_text(mode_label(mode))
                        .show_ui(ui, |ui| {
                            for m in [PermissionMode::ReadOnly, PermissionMode::Ask, PermissionMode::AutoEdit, PermissionMode::Trusted] {
                                ui.selectable_value(&mut mode, m, mode_label(m));
                            }
                        })
                        .response
                        .on_hover_text("Modo de permissão do agente");
                    a.policy.mode = mode;
                }
            });
        });
        ui.separator();
    }

    fn toasts(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        self.toasts.retain(|t| t.until > now);
        if self.toasts.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::new("toasts")).anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -16.0)).show(ctx, |ui| {
            for t in &self.toasts {
                egui::Frame::new()
                    .fill(if t.error { theme::RED.gamma_multiply(0.9) } else { self.pal.card })
                    .stroke(egui::Stroke::new(1.0_f32, if t.error { theme::RED } else { ACCENT }))
                    .corner_radius(8)
                    .inner_margin(10)
                    .show(ui, |ui| {
                        ui.set_max_width(380.0);
                        ui.label(RichText::new(&t.text).color(if t.error { egui::Color32::WHITE } else { self.pal.text }));
                    });
                ui.add_space(6.0);
            }
        });
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
    }
}

pub fn mode_label(m: PermissionMode) -> &'static str {
    match m {
        PermissionMode::ReadOnly => "Somente leitura",
        PermissionMode::Ask => "Perguntar",
        PermissionMode::AutoEdit => "Editar automaticamente",
        PermissionMode::Trusted => "Confiável",
    }
}

impl eframe::App for GuiApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_messages();
        if !self.downloads.snapshot().is_empty() {
            views::models::poll_downloads(self);
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }
        let pal = self.pal;
        egui::SidePanel::left("sidebar")
            .exact_width(220.0)
            .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(12, 6)))
            .show(ctx, |ui| self.sidebar(ui));
        if ctx.content_rect().width() > 1150.0 {
            egui::SidePanel::right("right").exact_width(300.0).frame(egui::Frame::new().fill(pal.bg).inner_margin(egui::Margin::symmetric(10, 6))).show(
                ctx,
                |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.right_panel(ui));
                },
            );
        }
        egui::TopBottomPanel::top("tabs").frame(egui::Frame::new().fill(pal.bg).inner_margin(egui::Margin::symmetric(8, 6))).show(ctx, |ui| self.top_tabs(ui));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(pal.bg).inner_margin(egui::Margin::symmetric(16, 8))).show(ctx, |ui| match self.tab {
            Tab::Chat => views::chat::show(self, ui),
            Tab::Projects => views::projects::show(self, ui),
            Tab::Terminal => views::terminal::show(self, ui),
            Tab::Tasks => views::tasks::show(self, ui),
            Tab::Models => views::models::show(self, ui),
            Tab::Skills => views::skills::show(self, ui),
            Tab::Settings => views::settings::show(self, ui),
        });
        self.toasts(ctx);
        if matches!(self.agent, AgentSlot::Running | AgentSlot::Loading) {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(c) = &self.cancel {
            c.cancel();
        }
        let app = self.app.clone();
        let _ = self.rt.block_on(async move { tokio::time::timeout(std::time::Duration::from_secs(3), app.stop_local_server()).await });
    }
}
