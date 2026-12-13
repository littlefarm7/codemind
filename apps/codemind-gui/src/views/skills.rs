//! Skills manager.

use crate::app::GuiApp;
use crate::msg::Msg;
use crate::theme::{self, ACCENT};
use crate::widgets;
use codemind_app::codemind_skills::{scan, SecurityLevel, SecurityReport, SkillManager, SkillManifest, SkillSource};
use eframe::egui::{self, RichText};
use std::path::PathBuf;

#[derive(Default)]
pub struct State {
    pub selected: Option<String>,
    pub git_url: String,
    pub pending: Option<Pending>,
    pub dirty: bool,
    pub filter: String,
}

/// A source inspected but not yet installed (waiting for the user's review).
pub struct Pending {
    pub source: PendingSource,
    pub found: Vec<(SkillManifest, SecurityReport)>,
}

pub enum PendingSource {
    Dir(PathBuf),
    Zip(PathBuf),
}

fn level_badge(ui: &mut egui::Ui, l: SecurityLevel) {
    match l {
        SecurityLevel::Low => widgets::badge(ui, "somente instruções", ACCENT),
        SecurityLevel::Medium => widgets::badge(ui, "contém scripts", theme::YELLOW),
        SecurityLevel::High => widgets::badge(ui, "risco: revisar", theme::RED),
    }
}

fn inspect_zip(p: &PathBuf) -> anyhow::Result<Vec<(SkillManifest, SecurityReport)>> {
    let tmp = tempdir()?;
    let f = std::fs::File::open(p)?;
    let mut z = codemind_zip::ZipArchive::new(f)?;
    z.extract(&tmp)?;
    let r = SkillManager::inspect_dir(&tmp)?.into_iter().map(|(m, r, _)| (m, r)).collect();
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(r)
}

fn tempdir() -> std::io::Result<PathBuf> {
    let d = std::env::temp_dir().join(format!("codemind-skill-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d)?;
    Ok(d)
}

use codemind_app::codemind_skills::zip as codemind_zip;

pub fn show(g: &mut GuiApp, ui: &mut egui::Ui) {
    let pal = g.pal;
    if let Some(root) = g.project.clone() {
        if g.skills.dirty {
            g.skills.dirty = false;
        }
        let mut m = g.app.skills.lock().unwrap();
        if let Ok(fresh) = SkillManager::open(&g.app.paths.skills_dir()) {
            *m = fresh.with_project(&root);
        }
    }
    ui.horizontal(|ui| {
        widgets::section_title(ui, "Skills");
        widgets::muted(ui, &pal, "Instruções reutilizáveis que ampliam o agente (formato SKILL.md).");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Importar .zip…").clicked() {
                if let Some(f) = rfd::FileDialog::new().add_filter("Zip", &["zip"]).pick_file() {
                    match inspect_zip(&f) {
                        Ok(found) => g.skills.pending = Some(Pending { source: PendingSource::Zip(f), found }),
                        Err(e) => g.toast(format!("Não foi possível ler: {e}"), true),
                    }
                }
            }
            if ui.button("Importar pasta…").clicked() {
                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                    match SkillManager::inspect_dir(&d) {
                        Ok(found) => {
                            g.skills.pending = Some(Pending { source: PendingSource::Dir(d), found: found.into_iter().map(|(m, r, _)| (m, r)).collect() })
                        }
                        Err(e) => g.toast(e.to_string(), true),
                    }
                }
            }
        });
    });
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut g.skills.git_url).hint_text("https://github.com/usuario/repositorio-de-skills").desired_width(380.0));
        if ui.button("Instalar do Git").clicked() && !g.skills.git_url.trim().is_empty() {
            let url = g.skills.git_url.trim().to_string();
            let skills = g.app.skills.clone();
            g.spawn(async move {
                let r = tokio::task::spawn_blocking(move || skills.lock().unwrap().install_git(&url, false)).await;
                match r {
                    Ok(Ok(_)) => Msg::SkillsChanged,
                    Ok(Err(e)) => Msg::Toast(format!("{e}\n(Para revisar e aceitar riscos, clone a pasta e use \"Importar pasta…\".)"), true),
                    Err(e) => Msg::Toast(e.to_string(), true),
                }
            });
        }
        ui.add(egui::TextEdit::singleline(&mut g.skills.filter).hint_text("Filtrar…").desired_width(160.0));
    });
    ui.separator();

    // Review dialog
    if let Some(p) = &g.skills.pending {
        let mut close = false;
        let mut install: Option<bool> = None;
        egui::Window::new("Revisar skill antes de instalar")
            .collapsible(false)
            .resizable(true)
            .default_width(560.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ui.ctx(), |ui| {
                egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                    for (m, r) in &p.found {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&m.name).strong());
                            level_badge(ui, r.level);
                        });
                        ui.label(&m.description);
                        if let Some(l) = &m.license {
                            widgets::muted(ui, &pal, format!("Licença: {l}"));
                        }
                        if !m.allowed_tools.is_empty() {
                            widgets::muted(ui, &pal, format!("Ferramentas indicadas: {}", m.allowed_tools.join(", ")));
                        }
                        if r.level != SecurityLevel::Low {
                            widgets::code_block(ui, &pal, &r.summary());
                        }
                        ui.separator();
                    }
                    widgets::muted(ui, &pal, "Skills nunca são executadas na instalação. Scripts só rodam pelo agente, sujeitos às permissões.");
                });
                let high = p.found.iter().any(|(_, r)| r.level == SecurityLevel::High);
                ui.horizontal(|ui| {
                    if high {
                        if ui.button(RichText::new("Entendo os riscos, instalar").color(theme::RED)).clicked() {
                            install = Some(true);
                        }
                    } else if widgets::primary_button(ui, "Instalar").clicked() {
                        install = Some(false);
                    }
                    if ui.button("Cancelar").clicked() {
                        close = true;
                    }
                });
            });
        if let Some(accept) = install {
            let res = {
                let mut m = g.app.skills.lock().unwrap();
                match &p.source {
                    PendingSource::Dir(d) => m.install_dir(d, SkillSource::Directory(d.clone()), accept),
                    PendingSource::Zip(z) => m.install_zip(z, accept),
                }
            };
            match res {
                Ok(n) => g.toast(format!("Instaladas: {}", n.join(", ")), false),
                Err(e) => g.toast(e.to_string(), true),
            }
            close = true;
            g.rebuild_agent();
        }
        if close {
            g.skills.pending = None;
        }
    }

    let list = g.app.skills.lock().unwrap().list();
    if list.is_empty() {
        widgets::muted(ui, &pal, "Nenhuma skill instalada. Importe uma pasta com SKILL.md, um .zip ou um repositório git. Skills em .codemind/skills ou .claude/skills do projeto aparecem aqui automaticamente.");
        return;
    }
    let h = ui.available_height();
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(360.0);
            egui::ScrollArea::vertical().id_salt("skills").max_height(h).show(ui, |ui| {
                let mut cat = String::new();
                let mut toggles = vec![];
                for s in &list {
                    let f = g.skills.filter.to_lowercase();
                    if !f.is_empty() && !s.manifest.name.to_lowercase().contains(&f) && !s.manifest.description.to_lowercase().contains(&f) {
                        continue;
                    }
                    if s.category != cat {
                        cat = s.category.clone();
                        ui.add_space(6.0);
                        ui.label(RichText::new(&cat).color(pal.muted).size(12.0));
                    }
                    ui.horizontal(|ui| {
                        let mut en = s.enabled;
                        if ui.checkbox(&mut en, "").on_hover_text("Ativar/desativar").changed() {
                            toggles.push((s.manifest.name.clone(), en));
                        }
                        let sel = g.skills.selected.as_deref() == Some(&s.manifest.name);
                        if ui.add(egui::Button::selectable(sel, RichText::new(&s.manifest.name).strong()).frame(false)).clicked() {
                            g.skills.selected = Some(s.manifest.name.clone());
                        }
                        if matches!(s.source, SkillSource::Project(_)) {
                            widgets::badge(ui, "projeto", pal.muted);
                        }
                    });
                }
                for (n, en) in toggles {
                    let r = g.app.skills.lock().unwrap().set_enabled(&n, en);
                    if let Err(e) = r {
                        g.toast(e.to_string(), true);
                    }
                    g.rebuild_agent();
                }
            });
        });
        ui.separator();
        ui.vertical(|ui| {
            let Some(name) = g.skills.selected.clone() else {
                widgets::muted(ui, &pal, "Selecione uma skill para ver instruções, permissões e origem.");
                return;
            };
            let Some(s) = list.iter().find(|s| s.manifest.name == name) else { return };
            egui::ScrollArea::vertical().id_salt("skill_detail").max_height(h).show(ui, |ui| {
                let report = scan(&s.dir);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&s.manifest.name).size(17.0).strong());
                    level_badge(ui, report.level);
                    if let Some(v) = &s.manifest.version {
                        widgets::muted(ui, &pal, format!("v{v}"));
                    }
                });
                ui.label(&s.manifest.description);
                widgets::muted(ui, &pal, format!("Origem: {:?}", s.source));
                if let Some(l) = &s.manifest.license {
                    widgets::muted(ui, &pal, format!("Licença: {l}"));
                }
                if !s.manifest.allowed_tools.is_empty() {
                    widgets::muted(ui, &pal, format!("Permissões indicadas: {}", s.manifest.allowed_tools.join(", ")));
                }
                if !matches!(s.source, SkillSource::Project(_)) {
                    ui.horizontal(|ui| {
                        let mut cat = s.category.clone();
                        ui.label("Categoria:");
                        if ui.add(egui::TextEdit::singleline(&mut cat).desired_width(160.0)).lost_focus() && cat != s.category {
                            let _ = g.app.skills.lock().unwrap().set_category(&name, Some(cat));
                        }
                        if ui.button("Atualizar").clicked() {
                            let r = g.app.skills.lock().unwrap().update(&name, false);
                            match r {
                                Ok(_) => g.toast("Skill atualizada.", false),
                                Err(e) => g.toast(e.to_string(), true),
                            }
                        }
                        if ui.button(RichText::new("Remover").color(theme::RED)).clicked() {
                            let r = g.app.skills.lock().unwrap().remove(&name);
                            match r {
                                Ok(()) => {
                                    g.skills.selected = None;
                                    g.toast("Skill removida.", false);
                                    g.rebuild_agent();
                                }
                                Err(e) => g.toast(e.to_string(), true),
                            }
                        }
                    });
                }
                if report.level != SecurityLevel::Low {
                    egui::CollapsingHeader::new("Relatório de segurança").show(ui, |ui| widgets::code_block(ui, &pal, &report.summary()));
                }
                ui.separator();
                crate::chat::markdown(ui, &pal, &s.manifest.body);
            });
        });
    });
}
