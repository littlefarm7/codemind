//! Settings: appearance, providers and keys, permissions, MCP, hooks,
//! commands, updates and privacy.

use crate::app::GuiApp;
use crate::msg::Msg;
use crate::theme::{self, ACCENT};
use crate::widgets;
use codemind_app::codemind_core::config::{CustomCommand, HookConfig, McpServerConfig, Settings, Theme};
use codemind_app::codemind_core::permissions::PermissionMode;
use codemind_app::codemind_core::secrets::mask;
use codemind_app::codemind_core::{ProviderConfig, ProviderKind};
use codemind_updater::{Manifest, ReleaseInfo, Updater};
use eframe::egui::{self, RichText};
use std::collections::BTreeMap;

pub struct State {
    pub key_inputs: BTreeMap<String, String>,
    pub test_result: Option<(String, Result<String, String>)>,
    pub allow_text: String,
    pub deny_text: String,
    pub mcp_text: String,
    pub hooks_text: String,
    pub commands_text: String,
    pub json_error: Option<String>,
    pub update_check: Option<Result<Option<(Manifest, bool)>, String>>,
    pub history: Option<Result<Vec<ReleaseInfo>, String>>,
}

impl State {
    pub fn new(s: &Settings) -> Self {
        Self {
            key_inputs: BTreeMap::new(),
            test_result: None,
            allow_text: s.allow_commands.join("\n"),
            deny_text: s.deny_commands.join("\n"),
            mcp_text: serde_json::to_string_pretty(&s.mcp_servers).unwrap_or_default(),
            hooks_text: serde_json::to_string_pretty(&s.hooks).unwrap_or_default(),
            commands_text: serde_json::to_string_pretty(&s.commands).unwrap_or_default(),
            json_error: None,
            update_check: None,
            history: None,
        }
    }
}

pub fn show(g: &mut GuiApp, ui: &mut egui::Ui) {
    let pal = g.pal;
    let mut s = g.app.settings();
    let before = s.clone();
    let mut rebuild = false;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.set_max_width(ui.available_width().min(980.0));
        widgets::card(ui, &pal, |ui| {
            widgets::section_title(ui, "Aparência");
            ui.horizontal(|ui| {
                ui.label("Tema:");
                for (t, l) in [(Theme::Dark, "Escuro"), (Theme::Light, "Claro"), (Theme::System, "Sistema")] {
                    if ui.selectable_label(s.theme == t, l).clicked() {
                        s.theme = t;
                    }
                }
            });
        });
        ui.add_space(8.0);

        widgets::card(ui, &pal, |ui| {
            widgets::section_title(ui, "Provedores de IA");
            widgets::muted(ui, &pal, "Modelos locais funcionam sem conta nem internet. Provedores externos são opcionais e usam a sua própria chave, guardada cifrada neste computador.");
            let mut remove = None;
            for (i, p) in s.providers.iter_mut().enumerate() {
                let active = before.active_provider == p.id;
                egui::CollapsingHeader::new(RichText::new(format!("{}{}  ·  {}", if active { "⏺ " } else { "" }, p.name, p.kind.label())).strong())
                    .id_salt(format!("prov{i}"))
                    .default_open(active)
                    .show(ui, |ui| {
                        egui::Grid::new(format!("pg{i}")).spacing([10.0, 6.0]).show(ui, |ui| {
                            ui.label("Nome");
                            ui.text_edit_singleline(&mut p.name);
                            ui.end_row();
                            ui.label("Tipo");
                            egui::ComboBox::from_id_salt(format!("kind{i}")).selected_text(p.kind.label()).show_ui(ui, |ui| {
                                for k in [ProviderKind::LlamaCpp, ProviderKind::Ollama, ProviderKind::OpenAiCompatible, ProviderKind::Anthropic, ProviderKind::Gemini] {
                                    ui.selectable_value(&mut p.kind, k, k.label());
                                }
                            });
                            ui.end_row();
                            if p.kind != ProviderKind::LlamaCpp {
                                ui.label("URL base");
                                ui.add(egui::TextEdit::singleline(&mut p.base_url).desired_width(380.0));
                                ui.end_row();
                            }
                            ui.label("Modelo");
                            ui.add(egui::TextEdit::singleline(&mut p.model).desired_width(380.0).hint_text(if p.kind == ProviderKind::LlamaCpp { "arquivo .gguf (escolha em Modelos)" } else { "id do modelo" }));
                            ui.end_row();
                            ui.label("Ferramentas nativas");
                            ui.checkbox(&mut p.native_tools, "usar tool calling do provedor (desmarque para modelos que não suportam)");
                            ui.end_row();
                            if !p.kind.is_local() {
                                ui.label("Chave de API");
                                ui.horizontal(|ui| {
                                    let cur = g.app.secrets.api_key(&p.id);
                                    let input = g.settings_view.key_inputs.entry(p.id.clone()).or_default();
                                    ui.add(egui::TextEdit::singleline(input).password(true).desired_width(260.0).hint_text(cur.as_deref().map(mask).unwrap_or_else(|| "não configurada".into())));
                                    if ui.button("Salvar chave").clicked() && !input.trim().is_empty() {
                                        match g.app.secrets.set_api_key(&p.id, input.trim()) {
                                            Ok(()) => {
                                                input.clear();
                                                g.toasts.push(crate::app::Toast { text: "Chave salva (cifrada).".into(), error: false, until: ui.input(|i| i.time) + 3.0 });
                                            }
                                            Err(e) => g.toasts.push(crate::app::Toast { text: e.to_string(), error: true, until: ui.input(|i| i.time) + 6.0 }),
                                        }
                                    }
                                    if cur.is_some() && ui.button("Apagar").clicked() {
                                        let _ = g.app.secrets.delete(&format!("provider.{}", p.id));
                                    }
                                });
                                ui.end_row();
                            }
                        });
                        ui.horizontal(|ui| {
                            if !active && widgets::primary_button(ui, "Usar este provedor").clicked() {
                                s.active_provider = p.id.clone();
                                rebuild = true;
                            }
                            if ui.button("Testar conexão").clicked() {
                                let app = g.app.clone();
                                let cfg = p.clone();
                                let id = p.id.clone();
                                let tx = g.tx.clone();
                                let ctx = g.ctx.clone();
                                g.rt.spawn(async move {
                                    let r = async {
                                        let ready = app.prepare(&cfg).await?;
                                        let models = ready.provider.list_models().await?;
                                        anyhow::Ok(format!("Conectado. {} modelos disponíveis.", models.len()))
                                    }
                                    .await
                                    .map_err(|e| format!("{e:#}"));
                                    let _ = tx.send(Msg::ProviderTest(id, r));
                                    ctx.request_repaint();
                                });
                            }
                            if !["local", "ollama", "openai", "anthropic", "gemini", "deepseek", "openrouter"].contains(&p.id.as_str()) && ui.button("Remover").clicked() {
                                remove = Some(i);
                            }
                        });
                        if let Some((id, r)) = &g.settings_view.test_result {
                            if id == &p.id {
                                match r {
                                    Ok(t) => ui.label(RichText::new(t).color(ACCENT)),
                                    Err(e) => ui.label(RichText::new(e).color(theme::RED)),
                                };
                            }
                        }
                    });
            }
            if let Some(i) = remove {
                s.providers.remove(i);
            }
            if ui.button("+ Adicionar provedor compatível com OpenAI").clicked() {
                let n = s.providers.len();
                s.providers.push(ProviderConfig {
                    id: format!("custom{n}"),
                    name: "Meu provedor".into(),
                    kind: ProviderKind::OpenAiCompatible,
                    base_url: "https://".into(),
                    model: String::new(),
                    enabled: true,
                    native_tools: true,
                });
            }
        });
        ui.add_space(8.0);

        widgets::card(ui, &pal, |ui| {
            widgets::section_title(ui, "Permissões e segurança");
            ui.horizontal(|ui| {
                ui.label("Modo padrão:");
                for m in [PermissionMode::ReadOnly, PermissionMode::Ask, PermissionMode::AutoEdit, PermissionMode::Trusted] {
                    ui.selectable_value(&mut s.permission_mode, m, crate::app::mode_label(m));
                }
            });
            widgets::muted(ui, &pal, "Somente leitura: nada é alterado. Perguntar: confirma qualquer alteração. Editar automaticamente: edita arquivos do projeto sem perguntar, confirma comandos de risco. Confiável: só confirma operações críticas.");
            ui.horizontal(|ui| {
                ui.label("Máximo de etapas por pedido:");
                ui.add(egui::DragValue::new(&mut s.max_steps).range(1..=500));
            });
            ui.columns(2, |c| {
                c[0].label("Comandos sempre permitidos (regex, um por linha)");
                c[0].add(egui::TextEdit::multiline(&mut g.settings_view.allow_text).code_editor().desired_rows(6));
                c[1].label("Comandos sempre negados (regex, um por linha)");
                c[1].add(egui::TextEdit::multiline(&mut g.settings_view.deny_text).code_editor().desired_rows(6));
            });
            s.allow_commands = g.settings_view.allow_text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
            s.deny_commands = g.settings_view.deny_text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        });
        ui.add_space(8.0);

        widgets::card(ui, &pal, |ui| {
            widgets::section_title(ui, "Extensões");
            ui.label(RichText::new("Servidores MCP").strong());
            widgets::muted(ui, &pal, "Mesmo formato de \"mcpServers\" do .mcp.json: {\"nome\": {\"command\": \"npx\", \"args\": [...], \"env\": {}}} ou {\"url\": \"https://…\"}. O .mcp.json do projeto também é lido.");
            ui.add(egui::TextEdit::multiline(&mut g.settings_view.mcp_text).code_editor().desired_rows(5).desired_width(f32::INFINITY));
            ui.label(RichText::new("Hooks").strong());
            widgets::muted(ui, &pal, "Lista de {\"event\": \"pre_tool_use|post_tool_use|user_prompt_submit|stop\", \"matcher\": \"regex da ferramenta\", \"command\": \"...\"}. O comando recebe JSON na entrada; código de saída 2 bloqueia.");
            ui.add(egui::TextEdit::multiline(&mut g.settings_view.hooks_text).code_editor().desired_rows(4).desired_width(f32::INFINITY));
            ui.label(RichText::new("Comandos personalizados").strong());
            widgets::muted(ui, &pal, "Lista de {\"name\": \"revisar\", \"description\": \"...\", \"prompt\": \"Revise $ARGUMENTS\"}. Use no chat como /revisar arquivo.rs");
            ui.add(egui::TextEdit::multiline(&mut g.settings_view.commands_text).code_editor().desired_rows(4).desired_width(f32::INFINITY));
            if ui.button("Aplicar extensões").clicked() {
                let mcp: Result<BTreeMap<String, McpServerConfig>, _> = serde_json::from_str(if g.settings_view.mcp_text.trim().is_empty() { "{}" } else { &g.settings_view.mcp_text });
                let hooks: Result<Vec<HookConfig>, _> = serde_json::from_str(if g.settings_view.hooks_text.trim().is_empty() { "[]" } else { &g.settings_view.hooks_text });
                let cmds: Result<Vec<CustomCommand>, _> = serde_json::from_str(if g.settings_view.commands_text.trim().is_empty() { "[]" } else { &g.settings_view.commands_text });
                match (mcp, hooks, cmds) {
                    (Ok(m), Ok(h), Ok(c)) => {
                        s.mcp_servers = m;
                        s.hooks = h;
                        s.commands = c;
                        g.settings_view.json_error = None;
                        rebuild = true;
                    }
                    (Err(e), _, _) => g.settings_view.json_error = Some(format!("MCP: {e}")),
                    (_, Err(e), _) => g.settings_view.json_error = Some(format!("Hooks: {e}")),
                    (_, _, Err(e)) => g.settings_view.json_error = Some(format!("Comandos: {e}")),
                }
            }
            if let Some(e) = &g.settings_view.json_error {
                ui.label(RichText::new(e).color(theme::RED));
            }
        });
        ui.add_space(8.0);

        widgets::card(ui, &pal, |ui| {
            widgets::section_title(ui, "Atualizações");
            ui.checkbox(&mut s.check_updates, "Verificar atualizações ao iniciar");
            ui.horizontal(|ui| {
                widgets::muted(ui, &pal, format!("Versão atual: {}", codemind_app::codemind_core::VERSION));
                if ui.button("Verificar agora").clicked() {
                    g.spawn(async { Msg::UpdateCheck(Updater::default().check().await.map_err(|e| e.to_string())) });
                }
                if ui.button("Histórico de versões").clicked() {
                    g.spawn(async { Msg::UpdateHistory(Updater::default().history().await.map_err(|e| e.to_string())) });
                }
            });
            let mut install = None;
            match &g.settings_view.update_check {
                Some(Ok(None)) => {
                    ui.label(RichText::new("Você está na versão mais recente.").color(ACCENT));
                }
                Some(Ok(Some((m, verified)))) => {
                    ui.label(RichText::new(format!("Nova versão disponível: {}", m.version)).strong());
                    if !m.notes.is_empty() {
                        crate::chat::markdown(ui, &pal, &m.notes);
                    }
                    if *verified {
                        if widgets::primary_button(ui, "Baixar e instalar").clicked() {
                            install = Some((m.clone(), *verified));
                        }
                    } else {
                        widgets::muted(ui, &pal, "Esta compilação não tem chave de verificação; baixe a nova versão pelo site do projeto.");
                    }
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(format!("Não foi possível verificar: {e}")).color(theme::RED));
                }
                None => {}
            }
            if let Some((m, v)) = install {
                let dir = g.app.paths.updates_dir();
                g.spawn(async move {
                    let u = Updater::default();
                    let r = async {
                        let (file, asset) = u.download(&m, v, &dir, |_| {}).await?;
                        codemind_updater::apply(&file, &asset)
                    }
                    .await;
                    Msg::UpdateApplied(r.map_err(|e| e.to_string()))
                });
            }
            if let Some(h) = &g.settings_view.history {
                match h {
                    Ok(list) => {
                        for r in list.iter().take(15) {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&r.version).strong());
                                widgets::muted(ui, &pal, r.date.get(..10).unwrap_or(""));
                                ui.hyperlink_to(&r.name, &r.url);
                            });
                        }
                    }
                    Err(e) => {
                        ui.label(RichText::new(e).color(theme::RED));
                    }
                }
            }
        });
        ui.add_space(8.0);

        widgets::card(ui, &pal, |ui| {
            widgets::section_title(ui, "Privacidade e dados");
            ui.label("O CodeMind não coleta telemetria. Conexões externas acontecem apenas para: o provedor de IA escolhido, o Hugging Face (busca e download de modelos), o GitHub (runtime e atualizações) e servidores MCP que você configurar.");
            ui.horizontal(|ui| {
                widgets::muted(ui, &pal, format!("Dados: {}", g.app.paths.data_dir.display()));
            });
            widgets::muted(ui, &pal, format!("Configurações: {}", g.app.paths.settings_file().display()));
        });
    });

    if s != before {
        let theme_changed = s.theme != before.theme;
        let provider_changed = s.active_provider != before.active_provider || s.providers != before.providers;
        let mode_changed = s.permission_mode != before.permission_mode || s.allow_commands != before.allow_commands || s.deny_commands != before.deny_commands;
        g.app.update_settings(|x| *x = s.clone());
        if let Err(e) = g.app.save_settings() {
            g.toast(format!("Falha ao salvar configurações: {e}"), true);
        }
        if theme_changed {
            let dark = match s.theme {
                Theme::Dark => true,
                Theme::Light => false,
                Theme::System => ui.ctx().system_theme().map(|t| t == egui::Theme::Dark).unwrap_or(true),
            };
            g.set_theme(dark);
        }
        if mode_changed {
            if let crate::app::AgentSlot::Idle(a) = &mut g.agent {
                a.policy = codemind_app::codemind_core::PermissionPolicy::new(s.permission_mode, &s.allow_commands, &s.deny_commands);
            }
        }
        if provider_changed && s.active_provider != before.active_provider {
            rebuild = true;
        }
    }
    if rebuild {
        g.rebuild_agent();
    }
}
