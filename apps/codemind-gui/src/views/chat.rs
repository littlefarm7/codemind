use crate::app::{AgentSlot, GuiApp, Tab};
use crate::chat;
use crate::theme::{self, ACCENT};
use crate::widgets;
use eframe::egui::{self, RichText};

const SUGGESTIONS: [(&str, &str, &str); 4] = [
    ("🗀", "Analisar este projeto", "Analise a estrutura deste projeto e explique sua arquitetura, tecnologias usadas e como compilar e testar."),
    ("✨", "Criar um novo recurso", "Quero adicionar um novo recurso. Antes de alterar qualquer coisa, me pergunte o que é e proponha um plano."),
    ("⚠", "Corrigir erros", "Compile o projeto e execute os testes. Se houver erros, encontre a causa, corrija e verifique novamente."),
    ("ℹ", "Explicar este código", "Explique como o código principal deste projeto funciona, apontando os arquivos mais importantes."),
];

pub fn show(g: &mut GuiApp, ui: &mut egui::Ui) {
    let pal = g.pal;
    // header
    ui.horizontal(|ui| {
        if let Some(p) = &g.project {
            ui.label(RichText::new(p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()).strong().size(15.0));
            if !g.session_title.is_empty() {
                widgets::muted(ui, &pal, format!("· {}", chat::short(&g.session_title, 50)));
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let idle = matches!(g.agent, AgentSlot::Idle(_));
            if ui.add_enabled(idle, egui::Button::new("Nova conversa")).clicked() {
                g.new_conversation();
            }
            if ui.add_enabled(idle, egui::Button::new("⟲ Desfazer alterações")).on_hover_text("Restaura os arquivos alterados no último pedido").clicked()
            {
                g.undo_last();
            }
            if ui.add_enabled(idle, egui::Button::new("Histórico")).clicked() {
                g.tab = Tab::Tasks;
            }
        });
    });
    ui.add_space(4.0);

    if g.project.is_none() {
        welcome(g, ui, false);
        return;
    }
    match &g.agent {
        AgentSlot::Failed(e) => {
            let e = e.clone();
            widgets::card(ui, &pal, |ui| {
                ui.label(RichText::new("O agente não pôde ser iniciado").strong().color(theme::RED));
                ui.label(&e);
                ui.horizontal(|ui| {
                    if widgets::primary_button(ui, "Abrir Gerenciador de Modelos").clicked() {
                        g.tab = Tab::Models;
                    }
                    if ui.button("Configurar provedores").clicked() {
                        g.tab = Tab::Settings;
                    }
                    if ui.button("Tentar novamente").clicked() {
                        g.agent = AgentSlot::None;
                        g.rebuild_agent();
                    }
                });
            });
            ui.add_space(8.0);
        }
        AgentSlot::Loading => {
            ui.horizontal(|ui| {
                ui.spinner();
                widgets::muted(ui, &pal, "Preparando o modelo… (modelos locais podem levar alguns segundos para carregar)");
            });
        }
        _ => {}
    }

    let input_h = 110.0;
    let avail = ui.available_height() - input_h;
    egui::ScrollArea::vertical().id_salt("chat").max_height(avail.max(100.0)).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
        ui.set_max_width(ui.available_width().min(980.0));
        if g.items.is_empty() {
            welcome(g, ui, true);
        } else {
            chat::render(ui, &pal, &mut g.items);
        }
        ui.add_space(8.0);
        if std::mem::take(&mut g.scroll_to_end) {
            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
        }
    });
    input_bar(g, ui);
}

fn welcome(g: &mut GuiApp, ui: &mut egui::Ui, has_project: bool) {
    let pal = g.pal;
    ui.vertical_centered(|ui| {
        ui.add_space(50.0);
        widgets::logo(ui, 96.0);
        ui.add_space(10.0);
        ui.label(RichText::new("Olá! Eu sou o CodeMind 👋").size(26.0).strong());
        widgets::muted(ui, &pal, "Seu agente de programação. Como posso ajudar hoje?");
        ui.add_space(20.0);
        if !has_project {
            if widgets::primary_button(ui, "  Abrir um projeto  ").clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    g.open_project(dir);
                }
            }
            return;
        }
        let w = 250.0;
        egui::Grid::new("sugg").spacing([10.0, 10.0]).show(ui, |ui| {
            for (i, (icon, label, prompt)) in SUGGESTIONS.iter().enumerate() {
                let b = egui::Button::new(RichText::new(format!("{icon}   {label}")).size(14.0)).min_size(egui::vec2(w, 44.0)).fill(pal.card);
                if ui.add_enabled(matches!(g.agent, AgentSlot::Idle(_)), b).clicked() {
                    g.send(prompt.to_string());
                }
                if i % 2 == 1 {
                    ui.end_row();
                }
            }
        });
    });
}

fn input_bar(g: &mut GuiApp, ui: &mut egui::Ui) {
    let pal = g.pal;
    let running = matches!(g.agent, AgentSlot::Running);
    egui::Frame::new().fill(pal.card).stroke(egui::Stroke::new(1.0_f32, pal.border)).corner_radius(12).inner_margin(egui::Margin::symmetric(10, 8)).show(
        ui,
        |ui| {
            ui.set_max_width(ui.available_width().min(980.0));
            ui.horizontal(|ui| {
                if ui.button("📎").on_hover_text("Referenciar arquivos do projeto").clicked() {
                    if let Some(files) = rfd::FileDialog::new().set_directory(g.project.clone().unwrap_or_default()).pick_files() {
                        for f in files {
                            let rel = g
                                .project
                                .as_ref()
                                .and_then(|r| f.strip_prefix(r).ok())
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| f.display().to_string());
                            g.input.push_str(&format!(" @{rel}"));
                        }
                    }
                }
                let send_w = 44.0;
                let te = egui::TextEdit::multiline(&mut g.input)
                    .hint_text("Digite sua solicitação… (Enter envia, Shift+Enter quebra linha, /comando)")
                    .desired_rows(2)
                    .frame(false)
                    .desired_width(ui.available_width() - send_w - 8.0);
                let r = ui.add(te);
                let enter = r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                if running {
                    if ui
                        .add(egui::Button::new(RichText::new("■").size(16.0).color(egui::Color32::WHITE)).fill(theme::RED).min_size(egui::vec2(send_w, 36.0)))
                        .on_hover_text("Parar")
                        .clicked()
                    {
                        if let Some(c) = &g.cancel {
                            c.cancel();
                        }
                    }
                } else {
                    let can = matches!(g.agent, AgentSlot::Idle(_)) && !g.input.trim().is_empty();
                    let send = ui.add_enabled(
                        can,
                        egui::Button::new(RichText::new("▶").size(16.0).color(egui::Color32::from_rgb(6, 26, 20)))
                            .fill(ACCENT)
                            .min_size(egui::vec2(send_w, 36.0)),
                    );
                    if (send.clicked() || (enter && can)) && can {
                        let t = std::mem::take(&mut g.input);
                        g.send(t.trim_end_matches('\n').to_string());
                    } else if enter {
                        // drop the newline typed by Enter when we cannot send
                        while g.input.ends_with('\n') {
                            g.input.pop();
                        }
                    }
                }
            });
        },
    );
}
