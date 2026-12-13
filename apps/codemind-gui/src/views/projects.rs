//! Project explorer: file tree, code viewer, git changes (diff).

use crate::app::GuiApp;
use crate::msg::Msg;
use crate::widgets;
use eframe::egui::{self, RichText};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct State {
    pub root: Option<PathBuf>,
    pub selected: Option<PathBuf>,
    pub content: Option<Result<String, String>>,
    pub expanded: std::collections::HashSet<PathBuf>,
    pub git_diff: Option<String>,
    pub show_diff: bool,
    pub dirty: bool,
    pub filter: String,
}

impl State {
    pub fn reset(&mut self, root: &Path) {
        *self = Self { root: Some(root.to_path_buf()), ..Default::default() };
        self.expanded.insert(root.to_path_buf());
    }
}

fn load(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > 2_000_000 {
        return Err(format!("Arquivo grande demais para visualizar ({} bytes)", meta.len()));
    }
    let b = std::fs::read(path).map_err(|e| e.to_string())?;
    if b.iter().take(8000).any(|x| *x == 0) {
        return Err("Arquivo binário".into());
    }
    Ok(String::from_utf8_lossy(&b).into_owned())
}

fn children(dir: &Path) -> Vec<(PathBuf, bool)> {
    let mut v: Vec<(PathBuf, bool)> = ignore::WalkBuilder::new(dir)
        .max_depth(Some(1))
        .hidden(true)
        .build()
        .flatten()
        .filter(|e| e.depth() == 1)
        .map(|e| (e.path().to_path_buf(), e.file_type().map(|t| t.is_dir()).unwrap_or(false)))
        .collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v
}

fn tree(ui: &mut egui::Ui, st: &mut State, dir: &Path, depth: usize) {
    for (p, is_dir) in children(dir) {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if !st.filter.is_empty() && !is_dir && !name.to_lowercase().contains(&st.filter.to_lowercase()) {
            continue;
        }
        ui.horizontal(|ui| {
            ui.add_space(depth as f32 * 14.0);
            if is_dir {
                let open = st.expanded.contains(&p);
                if ui.add(egui::Button::new(format!("{} {name}", if open { "⏷" } else { "⏵" })).frame(false)).clicked() {
                    if open {
                        st.expanded.remove(&p);
                    } else {
                        st.expanded.insert(p.clone());
                    }
                }
            } else {
                let sel = st.selected.as_ref() == Some(&p);
                if ui.add(egui::Button::selectable(sel, format!("  {name}")).frame(false)).clicked() {
                    st.content = Some(load(&p));
                    st.selected = Some(p.clone());
                    st.show_diff = false;
                }
            }
        });
        if is_dir && st.expanded.contains(&p) && depth < 12 {
            tree(ui, st, &p, depth + 1);
        }
    }
}

pub fn show(g: &mut GuiApp, ui: &mut egui::Ui) {
    let pal = g.pal;
    let Some(root) = g.projects.root.clone() else {
        widgets::muted(ui, &pal, "Abra um projeto para explorar seus arquivos.");
        return;
    };
    if g.projects.dirty {
        g.projects.dirty = false;
        if let Some(sel) = g.projects.selected.clone() {
            g.projects.content = Some(load(&sel));
        }
        if g.projects.show_diff {
            request_diff(g, &root);
        }
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(root.display().to_string()).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Alterações (git diff)").clicked() {
                g.projects.show_diff = true;
                request_diff(g, &root);
            }
            if ui.button("Atualizar").clicked() {
                g.projects.dirty = true;
            }
        });
    });
    ui.separator();
    let h = ui.available_height();
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(260.0);
            ui.add(egui::TextEdit::singleline(&mut g.projects.filter).hint_text("Filtrar arquivos…"));
            egui::ScrollArea::vertical().id_salt("tree").max_height(h - 40.0).auto_shrink([false, false]).show(ui, |ui| {
                tree(ui, &mut g.projects, &root, 0);
            });
        });
        ui.separator();
        ui.vertical(|ui| {
            egui::ScrollArea::both().id_salt("code").max_height(h - 10.0).auto_shrink([false, false]).show(ui, |ui| {
                if g.projects.show_diff {
                    match &g.projects.git_diff {
                        None => {
                            ui.spinner();
                        }
                        Some(d) if d.trim().is_empty() => {
                            widgets::muted(ui, &pal, "Nenhuma alteração pendente (ou o projeto não é um repositório git).");
                        }
                        Some(d) => widgets::diff_view(ui, &pal, d, 5000),
                    }
                } else if let (Some(sel), Some(c)) = (&g.projects.selected, &g.projects.content) {
                    ui.label(RichText::new(sel.strip_prefix(&root).unwrap_or(sel).display().to_string()).monospace().strong());
                    match c {
                        Ok(t) => widgets::code_view(ui, &pal, t),
                        Err(e) => {
                            widgets::muted(ui, &pal, e);
                        }
                    }
                } else {
                    widgets::muted(ui, &pal, "Selecione um arquivo.");
                }
            });
        });
    });
}

fn request_diff(g: &mut GuiApp, root: &Path) {
    g.projects.git_diff = None;
    let root = root.to_path_buf();
    g.spawn(async move {
        let out = codemind_app::codemind_core::platform::command("git").args(["--no-pager", "diff", "HEAD"]).current_dir(&root).output().await;
        let mut text = match out {
            Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).to_string(),
            Ok(o) => {
                // repository without commits: diff against the empty tree
                let e = String::from_utf8_lossy(&o.stderr).to_string();
                if e.contains("HEAD") {
                    codemind_app::codemind_core::platform::command("git")
                        .args(["--no-pager", "diff"])
                        .current_dir(&root)
                        .output()
                        .await
                        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                        .unwrap_or_default()
                } else {
                    String::new()
                }
            }
            Err(_) => String::new(),
        };
        if let Ok(o) =
            codemind_app::codemind_core::platform::command("git").args(["ls-files", "--others", "--exclude-standard"]).current_dir(&root).output().await
        {
            let untracked = String::from_utf8_lossy(&o.stdout).to_string();
            if !untracked.trim().is_empty() {
                text.push_str("\n# Arquivos novos (não rastreados):\n");
                for f in untracked.lines() {
                    text.push_str(&format!("+++ {f}\n"));
                }
            }
        }
        Msg::GitDiff(text)
    });
}
