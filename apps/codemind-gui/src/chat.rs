//! Chat transcript model and rendering.

use crate::theme::{self, Palette, ACCENT};
use crate::widgets;
use codemind_app::codemind_agent::{PermissionReply, PermissionRequest, Session};
use codemind_app::codemind_core::Risk;
use codemind_app::codemind_llm::Role;
use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke, Ui};

pub enum ChatItem {
    User(String),
    Assistant { text: String, reasoning: String },
    Tool { id: String, summary: String, sub: Option<String>, lines: Vec<String>, done: bool, error: bool, output: String, diff: Option<String>, open: bool },
    Status(String),
    Error(String),
    Permission { req: Option<PermissionRequest>, tool: String, summary: String, risk: Risk, reasons: Vec<String>, answer: Option<String> },
    Done(String),
}

impl ChatItem {
    pub fn tool_mut<'a>(items: &'a mut [ChatItem], id: &str) -> Option<&'a mut ChatItem> {
        items.iter_mut().rev().find(|i| matches!(i, ChatItem::Tool { id: x, .. } if x == id))
    }
}

/// Rebuild a transcript from a saved session.
pub fn from_session(s: &Session) -> Vec<ChatItem> {
    let mut v = vec![];
    for m in &s.messages {
        match m.role {
            Role::User => {
                if m.content.starts_with("[Lembrete automático]") {
                    v.push(ChatItem::Status("Pedindo verificação das alterações…".into()));
                } else {
                    v.push(ChatItem::User(m.content.clone()));
                }
            }
            Role::Assistant => {
                if !m.content.trim().is_empty() {
                    v.push(ChatItem::Assistant { text: m.content.clone(), reasoning: String::new() });
                }
                for c in &m.tool_calls {
                    v.push(ChatItem::Tool {
                        id: c.id.clone(),
                        summary: format!("{} {}", c.name, short(&c.arguments.to_string(), 90)),
                        sub: None,
                        lines: vec![],
                        done: true,
                        error: false,
                        output: String::new(),
                        diff: None,
                        open: false,
                    });
                }
            }
            Role::Tool => {
                if let Some(id) = &m.tool_call_id {
                    if let Some(ChatItem::Tool { output, error, .. }) = ChatItem::tool_mut(&mut v, id) {
                        *output = m.content.clone();
                        *error = m.is_error;
                    }
                }
            }
            Role::System => {}
        }
    }
    v
}

pub fn short(s: &str, n: usize) -> String {
    let s = s.replace('\n', " ");
    if s.chars().count() > n {
        format!("{}…", s.chars().take(n).collect::<String>())
    } else {
        s
    }
}

fn bubble(ui: &mut Ui, fill: Color32, stroke: Color32, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new().fill(fill).stroke(Stroke::new(1.0_f32, stroke)).corner_radius(CornerRadius::same(10)).inner_margin(egui::Margin::symmetric(12, 8)).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        },
    );
}

/// Very small markdown renderer: headings, lists, code fences, inline code kept as text.
pub fn markdown(ui: &mut Ui, pal: &Palette, text: &str) {
    let mut in_code = false;
    let mut code = String::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            if in_code {
                widgets::code_block(ui, pal, &code);
                code.clear();
            }
            in_code = !in_code;
            continue;
        }
        if in_code {
            code.push_str(line);
            code.push('\n');
            continue;
        }
        let t = line.trim_end();
        if let Some(h) = t.strip_prefix("### ").or_else(|| t.strip_prefix("## ")).or_else(|| t.strip_prefix("# ")) {
            ui.label(RichText::new(h).strong().size(15.0).family(crate::fonts::bold_family()));
        } else if let Some(item) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("•").color(ACCENT));
                inline(ui, item);
            });
        } else if t.is_empty() {
            ui.add_space(4.0);
        } else {
            ui.horizontal_wrapped(|ui| inline(ui, t));
        }
    }
    if in_code && !code.is_empty() {
        widgets::code_block(ui, pal, &code);
    }
}

fn inline(ui: &mut Ui, t: &str) {
    ui.spacing_mut().item_spacing.x = 0.0;
    for (i, part) in t.split('`').enumerate() {
        if i % 2 == 1 {
            ui.label(RichText::new(part).monospace().background_color(ui.visuals().extreme_bg_color));
        } else {
            let mut bold = false;
            for (j, seg) in part.split("**").enumerate() {
                bold = j % 2 == 1;
                if !seg.is_empty() {
                    let r = RichText::new(seg);
                    ui.label(if bold { r.strong().family(crate::fonts::bold_family()) } else { r });
                }
            }
            let _ = bold;
        }
    }
}

/// Render the transcript. Returns permission answers given this frame.
pub fn render(ui: &mut Ui, pal: &Palette, items: &mut [ChatItem]) {
    for item in items.iter_mut() {
        match item {
            ChatItem::User(t) => {
                ui.add_space(6.0);
                bubble(ui, pal.card, pal.border, |ui| {
                    ui.label(RichText::new("Você").color(pal.muted).size(11.5));
                    ui.label(t.as_str());
                });
            }
            ChatItem::Assistant { text, reasoning } => {
                if text.trim().is_empty() && reasoning.trim().is_empty() {
                    continue;
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    widgets::logo(ui, 18.0);
                    ui.label(RichText::new("CodeMind").color(pal.muted).size(11.5));
                });
                if !reasoning.trim().is_empty() {
                    egui::CollapsingHeader::new(RichText::new("Raciocínio").color(pal.muted).size(12.0)).id_salt(reasoning.as_ptr()).show(ui, |ui| {
                        ui.label(RichText::new(reasoning.as_str()).color(pal.muted).italics());
                    });
                }
                markdown(ui, pal, text);
            }
            // Plan updates are shown in the side panel and the Tasks tab.
            ChatItem::Tool { summary, done: true, error: false, sub: None, .. } if summary == codemind_app::codemind_tools::tasks::PLAN_SUMMARY => {}
            ChatItem::Tool { summary, sub, lines, done, error, output, diff, open, .. } => {
                let (icon, color) = if !*done {
                    ("⏵", theme::YELLOW)
                } else if *error {
                    ("✖", theme::RED)
                } else {
                    ("✔", ACCENT)
                };
                egui::Frame::new()
                    .fill(pal.panel)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let r = ui.horizontal(|ui| {
                            if !*done {
                                ui.add(egui::Spinner::new().size(12.0).color(theme::YELLOW));
                            } else {
                                ui.label(RichText::new(icon).color(color).strong());
                            }
                            if let Some(s) = sub {
                                widgets::badge(ui, s, Color32::from_rgb(0x8f, 0x7c, 0xf0));
                            }
                            ui.label(RichText::new(short(summary, 110)).monospace().size(12.5));
                        });
                        if r.response.interact(egui::Sense::click()).clicked() {
                            *open = !*open;
                        }
                        if !*done && !lines.is_empty() {
                            let tail: Vec<&String> = lines.iter().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
                            for l in tail {
                                ui.label(RichText::new(short(l, 160)).monospace().size(11.5).color(pal.muted));
                            }
                        }
                        if let Some(d) = diff {
                            widgets::diff_view(ui, pal, d, if *open { 400 } else { 18 });
                        } else if *open || (*error && *done) {
                            let shown: String = output.lines().take(if *open { 300 } else { 6 }).collect::<Vec<_>>().join("\n");
                            if !shown.is_empty() {
                                widgets::code_block(ui, pal, &shown);
                            }
                        }
                    });
            }
            ChatItem::Status(s) => {
                ui.label(RichText::new(format!("• {s}")).color(theme::YELLOW).size(12.5));
            }
            ChatItem::Error(e) => {
                bubble(ui, theme::RED.gamma_multiply(0.12), theme::RED, |ui| {
                    ui.label(RichText::new(e.as_str()).color(theme::RED));
                });
            }
            ChatItem::Done(r) => {
                ui.label(RichText::new(format!("— {r}")).color(pal.muted).size(11.5));
            }
            ChatItem::Permission { req, tool, summary, risk, reasons, answer } => {
                let color = match risk {
                    Risk::Critical => theme::RED,
                    Risk::High => theme::ORANGE,
                    _ => theme::YELLOW,
                };
                bubble(ui, color.gamma_multiply(0.10), color, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Permissão necessária").strong().color(color));
                        widgets::badge(ui, &format!("{tool} · risco {}", risk.label()), color);
                    });
                    ui.label(RichText::new(summary.as_str()).monospace());
                    for r in reasons.iter() {
                        ui.label(RichText::new(format!("• {r}")).color(pal.muted).size(12.0));
                    }
                    if let Some(a) = answer {
                        ui.label(RichText::new(a.as_str()).color(pal.muted).italics());
                    } else {
                        ui.horizontal(|ui| {
                            let mut reply = None;
                            if widgets::primary_button(ui, "Permitir").clicked() {
                                reply = Some((PermissionReply::Allow, "Permitido"));
                            }
                            if ui.button("Sempre nesta sessão").clicked() {
                                reply = Some((PermissionReply::AllowAlways, "Permitido para esta sessão"));
                            }
                            if ui.button(RichText::new("Negar").color(theme::RED)).clicked() {
                                reply = Some((PermissionReply::Deny(None), "Negado"));
                            }
                            if let Some((r, label)) = reply {
                                if let Some(q) = req.take() {
                                    let _ = q.reply.send(r);
                                }
                                *answer = Some(label.to_string());
                            }
                        });
                    }
                });
            }
        }
    }
}
