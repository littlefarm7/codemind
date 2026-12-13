//! Tasks: current plan, activity log, checkpoints and conversation history.

use crate::app::{AgentSlot, GuiApp};
use crate::chat::short;
use crate::theme::{self, ACCENT};
use crate::widgets;
use codemind_app::codemind_tools::TaskStatus;
use eframe::egui::{self, RichText};

pub fn show(g: &mut GuiApp, ui: &mut egui::Ui) {
    let pal = g.pal;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            widgets::card(ui, &pal, |ui| {
                widgets::section_title(ui, "Plano atual");
                if g.tasks.items.is_empty() {
                    widgets::muted(ui, &pal, "O agente cria um plano em tarefas com várias etapas.");
                } else {
                    let p = g.tasks.progress();
                    widgets::muted(ui, &pal, format!("{:.0}% concluído", p * 100.0));
                    ui.add(egui::ProgressBar::new(p).fill(ACCENT).desired_height(6.0));
                    for t in &g.tasks.items {
                        let (icon, color) = match t.status {
                            TaskStatus::Completed => ("✔", ACCENT),
                            TaskStatus::InProgress => ("⏵", theme::YELLOW),
                            TaskStatus::Pending => ("○", pal.muted),
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(icon).color(color));
                            let txt = RichText::new(&t.content);
                            ui.label(if t.status == TaskStatus::Completed { txt.strikethrough().color(pal.muted) } else { txt });
                        });
                    }
                }
                if matches!(g.agent, AgentSlot::Running) {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Executando…");
                        if ui.button("Parar").clicked() {
                            if let Some(c) = &g.cancel {
                                c.cancel();
                            }
                        }
                    });
                }
            });
            ui.add_space(8.0);
            widgets::card(ui, &pal, |ui| {
                widgets::section_title(ui, "Atividade");
                let activity: Vec<String> = match &g.agent {
                    AgentSlot::Idle(a) => a.session.activity.iter().rev().take(60).cloned().collect(),
                    _ => vec![],
                };
                if activity.is_empty() {
                    let tools: Vec<String> = g
                        .items
                        .iter()
                        .rev()
                        .filter_map(|i| match i {
                            crate::chat::ChatItem::Tool { summary, done, error, .. } => Some(format!(
                                "{} {}",
                                if !*done {
                                    "…"
                                } else if *error {
                                    "✖"
                                } else {
                                    "✔"
                                },
                                short(summary, 70)
                            )),
                            _ => None,
                        })
                        .take(60)
                        .collect();
                    if tools.is_empty() {
                        widgets::muted(ui, &pal, "Sem atividade ainda.");
                    }
                    for t in tools {
                        ui.label(RichText::new(t).monospace().size(12.0));
                    }
                } else {
                    for a in activity {
                        ui.label(RichText::new(short(&a, 90)).monospace().size(12.0));
                    }
                }
            });

            let ui = &mut cols[1];
            widgets::card(ui, &pal, |ui| {
                widgets::section_title(ui, "Checkpoints (desfazer)");
                let list = g.app.checkpoints.list();
                if list.is_empty() {
                    widgets::muted(ui, &pal, "Antes de alterar arquivos o agente salva o conteúdo original aqui.");
                }
                let mut revert = None;
                for c in list.iter().rev().take(20) {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(short(if c.label.is_empty() { "pedido" } else { &c.label }, 50));
                            widgets::muted(ui, &pal, format!("{} arquivo(s) · {}", c.files.len(), c.created.get(11..19).unwrap_or("")));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Restaurar").clicked() {
                                revert = Some(c.id.clone());
                            }
                        });
                    });
                }
                if let Some(id) = revert {
                    match g.app.checkpoints.revert(&id) {
                        Ok(f) => g.toast(format!("{} arquivo(s) restaurado(s)", f.len()), false),
                        Err(e) => g.toast(e.to_string(), true),
                    }
                    g.projects.dirty = true;
                }
            });
            ui.add_space(8.0);
            widgets::card(ui, &pal, |ui| {
                widgets::section_title(ui, "Histórico de conversas");
                let mut open = None;
                let mut delete = None;
                for s in g.app.sessions.list().into_iter().take(40) {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(short(&s.title, 45));
                                if s.in_progress {
                                    widgets::badge(ui, "interrompida", theme::YELLOW);
                                }
                            });
                            widgets::muted(
                                ui,
                                &pal,
                                format!(
                                    "{} · {}",
                                    s.project_root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                                    s.updated.get(..16).unwrap_or("").replace('T', " ")
                                ),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("🗑").on_hover_text("Excluir").clicked() {
                                delete = Some(s.id.clone());
                            }
                            if ui.small_button(if s.in_progress { "Retomar" } else { "Abrir" }).clicked() {
                                open = Some(s.id.clone());
                            }
                        });
                    });
                    ui.separator();
                }
                if let Some(id) = open {
                    g.resume_session(&id);
                }
                if let Some(id) = delete {
                    let _ = g.app.sessions.delete(&id);
                }
            });
        });
    });
}
