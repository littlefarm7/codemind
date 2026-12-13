//! Integrated terminal: runs commands in the project directory and streams
//! their output. (Line-oriented; full-screen TUI programs are not supported.)

use crate::app::GuiApp;
use crate::msg::Msg;
use crate::theme;
use crate::widgets;
use eframe::egui::{self, RichText};
use std::path::PathBuf;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};

#[derive(Default)]
pub struct State {
    pub cwd: Option<PathBuf>,
    pub lines: Vec<String>,
    pub input: String,
    pub running: bool,
    pub history: Vec<String>,
    pub hist_pos: Option<usize>,
    pub kill: Option<tokio::sync::oneshot::Sender<()>>,
}

impl State {
    pub fn push(&mut self, l: String) {
        self.lines.push(l);
        if self.lines.len() > 5000 {
            self.lines.drain(..1000);
        }
    }
}

pub fn show(g: &mut GuiApp, ui: &mut egui::Ui) {
    let pal = g.pal;
    let Some(cwd) = g.terminal.cwd.clone() else {
        widgets::muted(ui, &pal, "Abra um projeto para usar o terminal.");
        return;
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("Terminal — {}", cwd.display())).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Limpar").clicked() {
                g.terminal.lines.clear();
            }
            if g.terminal.running && ui.button(RichText::new("Interromper").color(theme::RED)).clicked() {
                if let Some(k) = g.terminal.kill.take() {
                    let _ = k.send(());
                }
            }
        });
    });
    let h = ui.available_height() - 44.0;
    egui::Frame::new().fill(pal.code_bg).corner_radius(8).inner_margin(8).show(ui, |ui| {
        egui::ScrollArea::vertical().max_height(h).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let text = g.terminal.lines.join("\n");
            ui.add(egui::Label::new(RichText::new(text).monospace().size(12.5)).selectable(true));
        });
    });
    ui.horizontal(|ui| {
        ui.label(RichText::new("$").monospace().color(theme::ACCENT));
        let r = ui.add_enabled(
            !g.terminal.running,
            egui::TextEdit::singleline(&mut g.terminal.input)
                .font(egui::TextStyle::Monospace)
                .desired_width(ui.available_width() - 90.0)
                .hint_text("comando (executado no shell do sistema)"),
        );
        let hist = &g.terminal.history;
        if r.has_focus() && !hist.is_empty() {
            if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                let p = g.terminal.hist_pos.map(|p| p.saturating_sub(1)).unwrap_or(hist.len() - 1);
                g.terminal.hist_pos = Some(p);
                g.terminal.input = hist[p].clone();
            }
            if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                if let Some(p) = g.terminal.hist_pos {
                    if p + 1 < hist.len() {
                        g.terminal.hist_pos = Some(p + 1);
                        g.terminal.input = hist[p + 1].clone();
                    }
                }
            }
        }
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (ui.add_enabled(!g.terminal.running, egui::Button::new("Executar")).clicked() || enter) && !g.terminal.input.trim().is_empty() {
            let cmd = std::mem::take(&mut g.terminal.input);
            run(g, cmd, cwd.clone());
            r.request_focus();
        }
    });
}

fn run(g: &mut GuiApp, cmd: String, cwd: PathBuf) {
    // `cd` is handled by the terminal itself.
    if let Some(dir) = cmd.trim().strip_prefix("cd ") {
        let target = if std::path::Path::new(dir.trim()).is_absolute() { PathBuf::from(dir.trim()) } else { cwd.join(dir.trim()) };
        match target.canonicalize() {
            Ok(p) if p.is_dir() => g.terminal.cwd = Some(p),
            _ => g.terminal.push(format!("cd: diretório não encontrado: {dir}")),
        }
        return;
    }
    g.terminal.history.push(cmd.clone());
    g.terminal.hist_pos = None;
    g.terminal.push(format!("$ {cmd}"));
    g.terminal.running = true;
    let (ktx, krx) = tokio::sync::oneshot::channel();
    g.terminal.kill = Some(ktx);
    let tx = g.tx.clone();
    let ctx = g.ctx.clone();
    g.rt.spawn(async move {
        let (prog, args) = codemind_app::codemind_core::platform::shell_command(&cmd);
        let child = codemind_app::codemind_core::platform::command(prog)
            .args(args)
            .current_dir(&cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.send(Msg::TerminalLine(format!("erro: {e}")));
                let _ = tx.send(Msg::TerminalDone(None));
                ctx.request_repaint();
                return;
            }
        };
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        let (t1, t2, c1, c2) = (tx.clone(), tx.clone(), ctx.clone(), ctx.clone());
        let a = tokio::spawn(async move {
            let mut l = BufReader::new(out).lines();
            while let Ok(Some(x)) = l.next_line().await {
                let _ = t1.send(Msg::TerminalLine(x));
                c1.request_repaint();
            }
        });
        let b = tokio::spawn(async move {
            let mut l = BufReader::new(err).lines();
            while let Ok(Some(x)) = l.next_line().await {
                let _ = t2.send(Msg::TerminalLine(x));
                c2.request_repaint();
            }
        });
        let code = tokio::select! {
            s = child.wait() => s.ok().and_then(|s| s.code()),
            _ = krx => { let _ = child.kill().await; None }
        };
        let _ = a.await;
        let _ = b.await;
        let _ = tx.send(Msg::TerminalDone(code));
        ctx.request_repaint();
    });
}
