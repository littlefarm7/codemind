//! Model manager: runtime, hardware, installed models, catalog, Hugging Face
//! search, import, inference parameters and Ollama.

use crate::app::GuiApp;
use crate::msg::Msg;
use crate::theme::{self, ACCENT};
use crate::widgets;
use codemind_app::codemind_core::ProviderKind;
use codemind_app::codemind_models::download::JobState;
use codemind_app::codemind_models::recommend::{self, Fit, ModelShape};
use codemind_app::codemind_models::{catalog, hf, human_size, ollama::Ollama, runtime};
use eframe::egui::{self, RichText};

fn fit_badge(ui: &mut egui::Ui, f: Fit) {
    match f {
        Fit::Good => widgets::badge(ui, "adequado", ACCENT),
        Fit::Tight => widgets::badge(ui, "no limite", theme::YELLOW),
        Fit::TooLarge => widgets::badge(ui, "grande demais", theme::RED),
    }
}

/// Register finished downloads in the registry.
pub fn poll_downloads(g: &mut GuiApp) {
    for (id, st) in g.downloads.snapshot() {
        match st {
            JobState::Done => {
                let (repo, file) = id.split_once('|').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or_default();
                let name = file.rsplit('/').next().unwrap_or(&file).to_string();
                let dest = g.app.models_dir().join(&name);
                let sha = g.models.files.as_ref().and_then(|(_, f)| f.iter().find(|x| x.path == file).and_then(|x| x.sha256.clone()));
                match g.app.registry().and_then(|mut r| r.add_downloaded(&dest, Some(repo), sha)) {
                    Ok(m) => g.toast(format!("Modelo baixado e verificado: {}", m.file), false),
                    Err(e) => g.toast(format!("Download concluído, mas o registro falhou: {e}"), true),
                }
                g.downloads.clear_finished();
            }
            JobState::Failed(e) => {
                g.toast(format!("Download falhou: {e}"), true);
                g.downloads.clear_finished();
            }
            JobState::Cancelled => {
                g.toast("Download pausado. Clique em baixar novamente para retomar.", false);
                g.downloads.clear_finished();
            }
            JobState::Running(_) => {}
        }
    }
}

fn start_download(g: &mut GuiApp, repo: &str, file: &str) {
    let id = format!("{repo}|{file}");
    if g.downloads.is_running(&id) {
        return;
    }
    let dest = g.app.models_dir().join(file.rsplit('/').next().unwrap_or(file));
    let repo_s = repo.to_string();
    let file_s = file.to_string();
    let dm = g.downloads.clone();
    let rt = g.rt.clone();
    let tx = g.tx.clone();
    // Look up size and SHA-256 first, then start the job.
    g.rt.spawn(async move {
        let sha = match hf::gguf_files(&repo_s).await {
            Ok(files) => files.into_iter().find(|f| f.path == file_s).and_then(|f| f.sha256),
            Err(e) => {
                let _ = tx.send(Msg::Toast(format!("Não foi possível consultar {repo_s}: {e}"), true));
                return;
            }
        };
        dm.start(&rt, id, hf::file_url(&repo_s, &file_s), dest, sha);
    });
}

pub fn show(g: &mut GuiApp, ui: &mut egui::Ui) {
    let pal = g.pal;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.set_max_width(ui.available_width().min(1000.0));
        // Runtime + hardware
        ui.columns(2, |c| {
            widgets::card(&mut c[0], &pal, |ui| {
                widgets::section_title(ui, "Runtime llama.cpp");
                match g.app.llama_server_path() {
                    Some(p) => {
                        ui.horizontal(|ui| {
                            widgets::badge(ui, "instalado", ACCENT);
                            ui.label(RichText::new(p.display().to_string()).size(11.5).color(pal.muted));
                        });
                    }
                    None => {
                        widgets::muted(ui, &pal, "Necessário para executar modelos locais. Baixa o llama-server oficial (sem instalar nada no sistema).");
                    }
                }
                if g.models.runtime_installing {
                    if let Some((n, p)) = &g.models.runtime_progress {
                        ui.label(RichText::new(n).size(11.5));
                        ui.add(egui::ProgressBar::new(p.fraction()).fill(ACCENT).show_percentage());
                    } else {
                        ui.spinner();
                    }
                } else if ui.button(if g.app.llama_server_path().is_some() { "Atualizar runtime" } else { "Instalar runtime" }).clicked() {
                    g.models.runtime_installing = true;
                    let app = g.app.clone();
                    let tx = g.tx.clone();
                    let ctx = g.ctx.clone();
                    g.spawn(async move {
                        let r = runtime::install(&app.paths.runtimes_dir(), &app.hw, "https://api.github.com", move |n, p| {
                            let _ = tx.send(Msg::RuntimeProgress(n, p));
                            ctx.request_repaint();
                        }, Default::default())
                        .await;
                        Msg::RuntimeInstalled(r.map_err(|e| e.to_string()))
                    });
                }
            });
            widgets::card(&mut c[1], &pal, |ui| {
                widgets::section_title(ui, "Hardware");
                let h = &g.app.hw;
                ui.label(format!("{} · {} núcleos{}", h.cpu_name, h.cores_physical, if h.avx2 { " · AVX2" } else { "" }));
                ui.label(format!("RAM: {} (livre {})", human_size(h.ram_total), human_size(h.ram_available)));
                if h.gpus.is_empty() {
                    widgets::muted(ui, &pal, "GPU: não detectada — inferência na CPU.");
                }
                for gp in &h.gpus {
                    ui.label(format!("GPU: {} · {} · {:?}", gp.name, human_size(gp.vram_total), gp.backend));
                }
            });
        });
        ui.add_space(8.0);

        // Installed
        widgets::card(ui, &pal, |ui| {
            ui.horizontal(|ui| {
                widgets::section_title(ui, "Modelos instalados");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Importar GGUF…").clicked() {
                        if let Some(f) = rfd::FileDialog::new().add_filter("GGUF", &["gguf"]).pick_file() {
                            let copy = rfd::MessageDialog::new()
                                .set_title("Importar modelo")
                                .set_description("Copiar o arquivo para a pasta de modelos do CodeMind?\n\nSim: copia (ocupa espaço).\nNão: apenas referencia o arquivo no local atual.")
                                .set_buttons(rfd::MessageButtons::YesNo)
                                .show() == rfd::MessageDialogResult::Yes;
                            match g.app.registry().and_then(|mut r| r.import(&f, copy)) {
                                Ok(m) => g.toast(format!("Importado: {}", m.file), false),
                                Err(e) => g.toast(format!("Falha ao importar: {e}"), true),
                            }
                        }
                    }
                    if ui.button("Atualizar metadados").clicked() {
                        if let Err(e) = g.app.registry().and_then(|mut r| r.refresh_metadata()) {
                            g.toast(e.to_string(), true);
                        }
                    }
                    if ui.button("Pasta…").on_hover_text(g.app.models_dir().display().to_string()).clicked() {
                        if let Some(d) = rfd::FileDialog::new().pick_folder() {
                            g.app.update_settings(|s| s.models_dir = Some(d));
                            let _ = g.app.save_settings();
                        }
                    }
                });
            });
            let reg = g.app.registry();
            let settings = g.app.settings();
            let local = settings.provider("local").cloned();
            match reg {
                Err(e) => {
                    ui.label(RichText::new(e.to_string()).color(theme::RED));
                }
                Ok(reg) if reg.models.is_empty() => {
                    widgets::muted(ui, &pal, "Nenhum modelo instalado. Escolha um no catálogo abaixo ou importe um arquivo GGUF.");
                }
                Ok(reg) => {
                    let mut action: Option<(String, bool)> = None;
                    egui::Grid::new("installed").striped(true).spacing([14.0, 6.0]).show(ui, |ui| {
                        for h in ["Modelo", "Tamanho", "Quant.", "Contexto", "Avaliação", ""] {
                            ui.label(RichText::new(h).color(pal.muted));
                        }
                        ui.end_row();
                        for m in &reg.models {
                            let active = settings.active_provider == "local" && local.as_ref().map(|l| l.model == m.file).unwrap_or(false);
                            ui.horizontal(|ui| {
                                if active {
                                    ui.label(RichText::new("⏺").color(ACCENT));
                                }
                                ui.label(RichText::new(m.title()).strong()).on_hover_text(format!("{}\n{}{}", m.file, m.path.display(), m.source_repo.as_ref().map(|r| format!("\nOrigem: {r}")).unwrap_or_default()));
                            });
                            ui.label(human_size(m.size));
                            ui.label(m.quant.clone().unwrap_or_default());
                            let p = g.app.plan_for(m);
                            ui.label(format!("{} / {}", p.context, m.context_length.map(|c| c.to_string()).unwrap_or("?".into())));
                            ui.horizontal(|ui| {
                                fit_badge(ui, p.fit);
                                if !p.notes.is_empty() {
                                    ui.label("ℹ").on_hover_text(p.notes.join("\n"));
                                }
                            });
                            ui.horizontal(|ui| {
                                if !active && ui.add_enabled(p.fit != Fit::TooLarge, egui::Button::new("Usar")).clicked() {
                                    action = Some((m.file.clone(), true));
                                }
                                if ui.button("Remover").clicked() {
                                    action = Some((m.file.clone(), false));
                                }
                            });
                            ui.end_row();
                        }
                    });
                    if let Some((file, use_it)) = action {
                        if use_it {
                            g.app.update_settings(|s| {
                                if let Some(p) = s.providers.iter_mut().find(|p| p.id == "local") {
                                    p.model = file.clone();
                                }
                                s.active_provider = "local".into();
                            });
                            let _ = g.app.save_settings();
                            g.rebuild_agent();
                        } else if rfd::MessageDialog::new().set_title("Remover modelo").set_description(format!("Remover {file}? Arquivos importados por referência não são apagados.")).set_buttons(rfd::MessageButtons::YesNo).show() == rfd::MessageDialogResult::Yes {
                            match g.app.registry().and_then(|mut r| r.remove(&file)) {
                                Ok(()) => g.toast(format!("Removido: {file}"), false),
                                Err(e) => g.toast(e.to_string(), true),
                            }
                        }
                    }
                }
            }
            for (id, st) in g.downloads.snapshot() {
                if let JobState::Running(p) = st {
                    ui.horizontal(|ui| {
                        ui.label(format!("Baixando {}", id.split('|').nth(1).unwrap_or(&id)));
                        ui.add(egui::ProgressBar::new(p.fraction()).fill(ACCENT).desired_width(260.0).text(format!(
                            "{} / {} · {}/s",
                            human_size(p.downloaded),
                            p.total.map(human_size).unwrap_or("?".into()),
                            human_size(p.bytes_per_sec as u64)
                        )));
                        if ui.button("Pausar").clicked() {
                            g.downloads.cancel(&id);
                        }
                    });
                }
            }
        });
        ui.add_space(8.0);

        // Catalog
        widgets::card(ui, &pal, |ui| {
            widgets::section_title(ui, "Catálogo recomendado");
            widgets::muted(ui, &pal, "Avaliação baseada na memória e GPU deste computador. Os modelos são baixados sob demanda do Hugging Face.");
            let installed: Vec<String> = g.app.registry().map(|r| r.models.iter().map(|m| m.file.clone()).collect()).unwrap_or_default();
            egui::Grid::new("catalog").striped(true).spacing([14.0, 6.0]).show(ui, |ui| {
                for e in catalog::catalog() {
                    let p = recommend::plan(&g.app.hw, ModelShape { size: e.approx_size, kv_per_token: None, layers: None, train_context: Some(e.context as u64) }, 0);
                    ui.vertical(|ui| {
                        ui.set_width(300.0);
                        ui.label(RichText::new(e.name).strong());
                        ui.add(egui::Label::new(RichText::new(e.description).size(12.0).color(pal.muted)).wrap());
                    });
                    ui.label(format!("~{}", human_size(e.approx_size)));
                    ui.label(e.license);
                    ui.horizontal(|ui| {
                        fit_badge(ui, p.fit);
                        if !p.notes.is_empty() {
                            ui.label("ℹ").on_hover_text(p.notes.join("\n"));
                        }
                    });
                    if installed.iter().any(|f| f == e.file) {
                        widgets::muted(ui, &pal, "instalado");
                    } else if g.downloads.is_running(&format!("{}|{}", e.repo, e.file)) {
                        ui.spinner();
                    } else if ui.button("Baixar").clicked() {
                        if p.fit == Fit::TooLarge
                            && rfd::MessageDialog::new().set_title("Modelo grande demais").set_description(format!("{}\n\nBaixar mesmo assim?", p.notes.join(" "))).set_buttons(rfd::MessageButtons::YesNo).show() != rfd::MessageDialogResult::Yes
                        {
                        } else {
                            start_download(g, e.repo, e.file);
                        }
                    }
                    ui.end_row();
                }
            });
        });
        ui.add_space(8.0);

        // Hugging Face search
        widgets::card(ui, &pal, |ui| {
            widgets::section_title(ui, "Pesquisar no Hugging Face");
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut g.models.query).hint_text("ex.: qwen coder gguf").desired_width(320.0));
                let go = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.button("Pesquisar").clicked() || go) && !g.models.query.trim().is_empty() {
                    g.models.searching = true;
                    g.models.error = None;
                    let q = g.models.query.clone();
                    g.spawn(async move { Msg::HfResults(hf::search(&q, 30).await.map_err(|e| e.to_string())) });
                }
                if g.models.searching {
                    ui.spinner();
                }
            });
            if let Some(e) = &g.models.error {
                ui.label(RichText::new(e).color(theme::RED));
            }
            let mut list_repo = None;
            for m in &g.models.results {
                ui.horizontal(|ui| {
                    if ui.link(&m.id).clicked() {
                        list_repo = Some(m.id.clone());
                    }
                    widgets::muted(ui, &pal, format!("⬇ {} · ♥ {}", m.downloads, m.likes));
                });
            }
            if let Some(repo) = list_repo {
                let r2 = repo.clone();
                g.models.files = Some((repo, vec![]));
                g.spawn(async move { Msg::HfFiles(r2.clone(), hf::gguf_files(&r2).await.map_err(|e| e.to_string())) });
            }
            if let Some((repo, files)) = g.models.files.clone() {
                ui.separator();
                ui.label(RichText::new(format!("Arquivos GGUF de {repo}")).strong());
                if files.is_empty() {
                    ui.spinner();
                }
                for f in files {
                    let p = recommend::plan(&g.app.hw, ModelShape { size: f.size, kv_per_token: None, layers: None, train_context: None }, 0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&f.path).monospace().size(12.0));
                        widgets::muted(ui, &pal, human_size(f.size));
                        fit_badge(ui, p.fit);
                        if ui.small_button("Baixar").clicked() {
                            start_download(g, &repo, &f.path);
                        }
                    });
                }
            }
        });
        ui.add_space(8.0);

        // Inference params
        widgets::card(ui, &pal, |ui| {
            widgets::section_title(ui, "Parâmetros de inferência");
            let mut s = g.app.settings();
            let before = s.inference.clone();
            egui::Grid::new("inf").spacing([12.0, 6.0]).show(ui, |ui| {
                ui.label("Temperatura");
                ui.add(egui::Slider::new(&mut s.inference.temperature, 0.0..=1.5));
                ui.end_row();
                ui.label("Top-p");
                ui.add(egui::Slider::new(&mut s.inference.top_p, 0.1..=1.0));
                ui.end_row();
                ui.label("Máx. tokens por resposta");
                ui.add(egui::DragValue::new(&mut s.inference.max_tokens).range(256..=32768));
                ui.end_row();
                ui.label("Contexto (0 = automático)");
                ui.add(egui::DragValue::new(&mut s.inference.context_size).range(0..=131072).speed(256));
                ui.end_row();
                ui.label("Camadas na GPU (-1 = automático)");
                ui.add(egui::DragValue::new(&mut s.inference.gpu_layers).range(-1..=999));
                ui.end_row();
                ui.label("Threads (0 = automático)");
                ui.add(egui::DragValue::new(&mut s.inference.threads).range(0..=256));
                ui.end_row();
            });
            if s.inference != before {
                g.app.update_settings(|x| x.inference = s.inference.clone());
                let _ = g.app.save_settings();
            }
            if ui.button("Aplicar (reinicia o modelo local)").clicked() {
                let app = g.app.clone();
                g.rt.block_on(async move { app.stop_local_server().await });
                g.rebuild_agent();
            }
        });
        ui.add_space(8.0);

        // Ollama
        widgets::card(ui, &pal, |ui| {
            widgets::section_title(ui, "Ollama (opcional)");
            widgets::muted(ui, &pal, "Se você já usa o Ollama, o CodeMind pode usá-lo como backend alternativo. Não é necessário para modelos locais.");
            ui.horizontal(|ui| {
                if ui.button("Verificar").clicked() {
                    let url = g.app.settings().provider("ollama").map(|p| p.base_url.clone()).unwrap_or_else(|| "http://127.0.0.1:11434".into());
                    g.spawn(async move {
                        let o = Ollama::new(&url);
                        let running = o.is_running().await;
                        let models = if running { o.list().await.unwrap_or_default() } else { vec![] };
                        Msg::Ollama(running, models)
                    });
                }
                match g.models.ollama_running {
                    Some(true) => widgets::badge(ui, "em execução", ACCENT),
                    Some(false) => widgets::badge(ui, "não encontrado", pal.muted),
                    None => {}
                }
            });
            let mut use_model = None;
            for m in &g.models.ollama_models {
                ui.horizontal(|ui| {
                    ui.label(&m.name);
                    widgets::muted(ui, &pal, human_size(m.size));
                    if ui.small_button("Usar").clicked() {
                        use_model = Some(m.name.clone());
                    }
                });
            }
            if let Some(name) = use_model {
                g.app.update_settings(|s| {
                    if let Some(p) = s.providers.iter_mut().find(|p| p.kind == ProviderKind::Ollama) {
                        p.model = name.clone();
                        s.active_provider = p.id.clone();
                    }
                });
                let _ = g.app.save_settings();
                g.rebuild_agent();
            }
            if g.models.ollama_running == Some(true) {
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut g.models.ollama_pull).hint_text("modelo, ex.: qwen2.5-coder:7b").desired_width(220.0));
                    if ui.button("Baixar com Ollama").clicked() && !g.models.ollama_pull.trim().is_empty() {
                        let name = g.models.ollama_pull.trim().to_string();
                        let url = g.app.settings().provider("ollama").map(|p| p.base_url.clone()).unwrap_or_else(|| "http://127.0.0.1:11434".into());
                        let tx = g.tx.clone();
                        let ctx = g.ctx.clone();
                        g.spawn(async move {
                            let o = Ollama::new(&url);
                            let r = o.pull(&name, |s, c, t| {
                                let _ = tx.send(Msg::OllamaPull(if t > 0 { format!("{s} {:.0}%", c as f64 / t as f64 * 100.0) } else { s }));
                                ctx.request_repaint();
                            }).await;
                            match r {
                                Ok(()) => Msg::Ollama(true, o.list().await.unwrap_or_default()),
                                Err(e) => Msg::Toast(e.to_string(), true),
                            }
                        });
                    }
                });
                if !g.models.ollama_status.is_empty() {
                    widgets::muted(ui, &pal, g.models.ollama_status.clone());
                }
            }
        });
    });
}
