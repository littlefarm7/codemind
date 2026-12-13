//! `codemind` — command-line interface.

use anstream::{eprintln, println};
mod repl;
mod ui;

use clap::{Parser, Subcommand};
use codemind_app::codemind_core::permissions::PermissionMode;
use codemind_app::codemind_core::secrets::mask;
use codemind_app::codemind_models::{catalog, hf, human_size, recommend, runtime};
use codemind_app::App;
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "codemind", version, about = "CodeMind — agente de programação open source com IA local")]
struct Cli {
    /// Diretório do projeto (padrão: diretório atual)
    #[arg(short = 'C', long, global = true)]
    project: Option<PathBuf>,
    /// Modo de permissão: read-only, ask, auto-edit, trusted
    #[arg(long, global = true)]
    mode: Option<String>,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Conversa interativa com o agente (padrão)
    Chat {
        /// Retomar uma sessão pelo id
        #[arg(long)]
        resume: Option<String>,
    },
    /// Executa um único pedido e sai
    Run { prompt: Vec<String> },
    /// Gerenciar modelos locais
    Models {
        #[command(subcommand)]
        cmd: ModelsCmd,
    },
    /// Runtime llama.cpp
    Runtime {
        #[command(subcommand)]
        cmd: RuntimeCmd,
    },
    /// Mostra o hardware detectado
    Hw,
    /// Provedores de IA
    Providers {
        #[command(subcommand)]
        cmd: ProvidersCmd,
    },
    /// Skills
    Skills {
        #[command(subcommand)]
        cmd: SkillsCmd,
    },
    /// Sessões salvas
    Sessions {
        #[command(subcommand)]
        cmd: SessionsCmd,
    },
    /// Atualizações
    Update {
        #[command(subcommand)]
        cmd: UpdateCmd,
    },
    /// Mostra caminhos de configuração e dados
    Paths,
}

#[derive(Subcommand)]
enum ModelsCmd {
    /// Modelos instalados
    List,
    /// Catálogo com avaliação para este computador
    Catalog,
    /// Pesquisa no Hugging Face
    Search { query: Vec<String> },
    /// Arquivos GGUF de um repositório
    Files { repo: String },
    /// Baixa um modelo do catálogo (id) ou `repo arquivo.gguf`
    Download { id: String, file: Option<String> },
    /// Importa um arquivo GGUF
    Import {
        path: PathBuf,
        /// Apenas referenciar o arquivo (não copiar)
        #[arg(long)]
        link: bool,
    },
    /// Remove um modelo
    Rm { file: String },
    /// Define o modelo local ativo
    Use { file: String },
    /// Atualiza os metadados lidos dos arquivos
    Refresh,
    /// Define o diretório de modelos
    Dir { path: Option<PathBuf> },
}

#[derive(Subcommand)]
enum RuntimeCmd {
    /// Baixa o llama-server oficial para esta plataforma
    Install,
    /// Situação do runtime
    Status,
}

#[derive(Subcommand)]
enum ProvidersCmd {
    List,
    /// Define o provedor ativo
    Use {
        id: String,
    },
    /// Salva a chave de API (lida do terminal, cifrada em disco)
    SetKey {
        id: String,
    },
    /// Define o modelo de um provedor
    SetModel {
        id: String,
        model: String,
    },
    /// Define a URL base de um provedor
    SetUrl {
        id: String,
        url: String,
    },
    /// Adiciona um provedor compatível com OpenAI
    Add {
        id: String,
        name: String,
        url: String,
        model: String,
    },
    /// Lista modelos do provedor (testa a conexão)
    Test {
        id: Option<String>,
    },
}

#[derive(Subcommand)]
enum SkillsCmd {
    List,
    /// Instala de um diretório, arquivo .zip ou URL git
    Install {
        source: String,
        #[arg(long)]
        accept_risk: bool,
    },
    /// Mostra instruções e relatório de segurança
    Show {
        name: String,
    },
    Enable {
        name: String,
    },
    Disable {
        name: String,
    },
    Update {
        name: String,
        #[arg(long)]
        accept_risk: bool,
    },
    Rm {
        name: String,
    },
}

#[derive(Subcommand)]
enum SessionsCmd {
    List,
    Rm { id: String },
}

#[derive(Subcommand)]
enum UpdateCmd {
    /// Verifica se há nova versão
    Check,
    /// Histórico de versões
    History,
    /// Baixa, verifica e instala a nova versão
    Install,
    /// (Mantenedores) gera um par de chaves de assinatura
    Keygen,
    /// (Mantenedores) assina um arquivo com a chave em CODEMIND_SIGNING_KEY
    Sign { file: PathBuf },
}

fn parse_mode(s: &str) -> anyhow::Result<PermissionMode> {
    Ok(match s {
        "read-only" | "readonly" | "plan" => PermissionMode::ReadOnly,
        "ask" => PermissionMode::Ask,
        "auto-edit" | "autoedit" => PermissionMode::AutoEdit,
        "trusted" => PermissionMode::Trusted,
        _ => anyhow::bail!("modo inválido: {s} (use read-only, ask, auto-edit ou trusted)"),
    })
}

fn main() {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_env("CODEMIND_LOG")).with_writer(std::io::stderr).init();
    let cli = Cli::parse();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("runtime");
    if let Err(e) = rt.block_on(run(cli)) {
        eprintln!("{}erro:{} {e:#}", ui::RED, ui::RESET);
        std::process::exit(1);
    }
}

async fn run(cli: Cli) -> anyhow::Result<()> {
    let mut app = App::init()?;
    if let Some(m) = &cli.mode {
        app.update_settings(|s| s.permission_mode = parse_mode(m).unwrap_or(s.permission_mode));
        parse_mode(m)?;
    }
    let root = match &cli.project {
        Some(p) => p.canonicalize()?,
        None => std::env::current_dir()?,
    };
    match cli.cmd.unwrap_or(Cmd::Chat { resume: None }) {
        Cmd::Chat { resume } => repl::chat(app, root, resume).await,
        Cmd::Run { prompt } => repl::run_once(app, root, &prompt.join(" ")).await,
        Cmd::Hw => {
            let h = &app.hw;
            println!("Sistema: {} ({})", h.os, h.arch);
            println!("CPU: {} — {} núcleos físicos / {} lógicos{}", h.cpu_name, h.cores_physical, h.cores_logical, if h.avx2 { ", AVX2" } else { "" });
            println!("RAM: {} total, {} disponível", human_size(h.ram_total), human_size(h.ram_available));
            if h.gpus.is_empty() {
                println!("GPU: nenhuma GPU dedicada detectada (inferência na CPU)");
            }
            for g in &h.gpus {
                println!("GPU: {} — {} {:?}{}", g.name, human_size(g.vram_total), g.backend, if g.unified { " (memória unificada)" } else { "" });
            }
            Ok(())
        }
        Cmd::Paths => {
            println!("Configurações: {}", app.paths.settings_file().display());
            println!("Dados: {}", app.paths.data_dir.display());
            println!("Modelos: {}", app.models_dir().display());
            println!("Skills: {}", app.paths.skills_dir().display());
            println!("Sessões: {}", app.paths.sessions_dir().display());
            Ok(())
        }
        Cmd::Models { cmd } => models(&mut app, cmd).await,
        Cmd::Runtime { cmd } => match cmd {
            RuntimeCmd::Status => {
                match app.llama_server_path() {
                    Some(p) => println!("llama-server: {}", p.display()),
                    None => println!("llama-server não instalado. Use `codemind runtime install`."),
                }
                Ok(())
            }
            RuntimeCmd::Install => {
                println!("Baixando llama.cpp para {} {}…", app.hw.os, app.hw.arch);
                let p = runtime::install(&app.paths.runtimes_dir(), &app.hw, "https://api.github.com", |n, p| ui::progress(&n, &p), Default::default()).await?;
                println!("\nInstalado: {}", p.display());
                Ok(())
            }
        },
        Cmd::Providers { cmd } => providers(&mut app, cmd).await,
        Cmd::Skills { cmd } => skills(&mut app, cmd),
        Cmd::Sessions { cmd } => {
            match cmd {
                SessionsCmd::List => {
                    for s in app.sessions.list() {
                        println!(
                            "{}  {}  {}{}  ({})",
                            s.id,
                            s.updated.get(..16).unwrap_or(""),
                            s.title,
                            if s.in_progress { " [interrompida]" } else { "" },
                            s.project_root.display()
                        );
                    }
                }
                SessionsCmd::Rm { id } => app.sessions.delete(&id)?,
            }
            Ok(())
        }
        Cmd::Update { cmd } => update(&app, cmd).await,
    }
}

async fn models(app: &mut App, cmd: ModelsCmd) -> anyhow::Result<()> {
    match cmd {
        ModelsCmd::List => {
            let reg = app.registry()?;
            if reg.models.is_empty() {
                println!("Nenhum modelo instalado. Veja `codemind models catalog`.");
            }
            let active = app.settings().provider("local").map(|p| p.model.clone()).unwrap_or_default();
            for m in &reg.models {
                let p = app.plan_for(m);
                println!(
                    "{} {}  {}  {}  ctx {}  {:?}{}",
                    if m.file == active { "*" } else { " " },
                    m.file,
                    human_size(m.size),
                    m.quant.clone().unwrap_or_default(),
                    p.context,
                    p.fit,
                    if m.linked { "  (referência)" } else { "" }
                );
            }
            println!("Total em disco: {} em {}", human_size(reg.total_size()), reg.dir.display());
        }
        ModelsCmd::Catalog => {
            for e in catalog::catalog() {
                let p = recommend::plan(
                    &app.hw,
                    recommend::ModelShape { size: e.approx_size, kv_per_token: None, layers: None, train_context: Some(e.context as u64) },
                    0,
                );
                let tag = match p.fit {
                    recommend::Fit::Good => format!("{}adequado{}", ui::GREEN, ui::RESET),
                    recommend::Fit::Tight => format!("{}no limite{}", ui::YELLOW, ui::RESET),
                    recommend::Fit::TooLarge => format!("{}grande demais{}", ui::RED, ui::RESET),
                };
                println!("{:<24} {:<38} ~{:<8} {}", e.id, e.name, human_size(e.approx_size), tag);
                for n in &p.notes {
                    println!("{:24} {}{}{}", "", ui::DIM, n, ui::RESET);
                }
            }
        }
        ModelsCmd::Search { query } => {
            for m in hf::search(&query.join(" "), 25).await? {
                println!("{:<60} ↓{:<9} ♥{}", m.id, m.downloads, m.likes);
            }
        }
        ModelsCmd::Files { repo } => {
            for f in hf::gguf_files(&repo).await? {
                println!("{:<70} {}", f.path, human_size(f.size));
            }
        }
        ModelsCmd::Download { id, file } => {
            let (repo, file) = match (catalog::find(&id), file) {
                (Some(e), None) => (e.repo.to_string(), e.file.to_string()),
                (_, Some(f)) => (id.clone(), f),
                (None, None) => anyhow::bail!("\"{id}\" não está no catálogo; use `codemind models download <repo> <arquivo.gguf>`"),
            };
            let files = hf::gguf_files(&repo).await?;
            let info = files.iter().find(|f| f.path == file).ok_or_else(|| anyhow::anyhow!("arquivo {file} não encontrado em {repo}"))?;
            let reg = app.registry()?;
            let p = recommend::plan(&app.hw, recommend::ModelShape { size: info.size, kv_per_token: None, layers: None, train_context: None }, 0);
            if p.fit == recommend::Fit::TooLarge {
                println!("{}Aviso:{} {}", ui::YELLOW, ui::RESET, p.notes.join(" "));
            }
            let dest = reg.dir.join(file.rsplit('/').next().unwrap_or(&file));
            println!("Baixando {file} ({}) de {repo}…", human_size(info.size));
            codemind_app::codemind_models::download::download(
                &hf::file_url(&repo, &file),
                &dest,
                info.sha256.as_deref(),
                |p| ui::progress(&file, &p),
                Default::default(),
            )
            .await?;
            let mut reg = app.registry()?;
            let m = reg.add_downloaded(&dest, Some(repo), info.sha256.clone())?;
            println!("\nPronto: {} (SHA-256 verificado: {})", m.file, if info.sha256.is_some() { "sim" } else { "não disponível" });
        }
        ModelsCmd::Import { path, link } => {
            let m = app.registry()?.import(&path, !link)?;
            println!("Importado: {} ({}, {})", m.file, human_size(m.size), m.architecture);
        }
        ModelsCmd::Rm { file } => {
            app.registry()?.remove(&file)?;
            println!("Removido: {file}");
        }
        ModelsCmd::Use { file } => {
            app.registry()?.get(&file).ok_or_else(|| anyhow::anyhow!("modelo {file} não encontrado"))?;
            app.update_settings(|s| {
                if let Some(p) = s.providers.iter_mut().find(|p| p.id == "local") {
                    p.model = file.clone();
                }
                s.active_provider = "local".into();
            });
            app.save_settings()?;
            println!("Modelo local ativo: {file}");
        }
        ModelsCmd::Refresh => {
            app.registry()?.refresh_metadata()?;
            println!("Metadados atualizados.");
        }
        ModelsCmd::Dir { path } => {
            if let Some(p) = path {
                std::fs::create_dir_all(&p)?;
                let c = p.canonicalize()?;
                app.update_settings(|s| s.models_dir = Some(c));
                app.save_settings()?;
            }
            println!("{}", app.models_dir().display());
        }
    }
    Ok(())
}

async fn providers(app: &mut App, cmd: ProvidersCmd) -> anyhow::Result<()> {
    match cmd {
        ProvidersCmd::List => {
            let settings = app.settings();
            for p in &settings.providers {
                let key = if p.kind.is_local() { "-".to_string() } else { app.secrets.api_key(&p.id).map(|k| mask(&k)).unwrap_or_else(|| "sem chave".into()) };
                println!(
                    "{} {:<12} {:<22} {:<40} {:<30} {}",
                    if p.id == settings.active_provider { "*" } else { " " },
                    p.id,
                    p.kind.label(),
                    p.base_url,
                    p.model,
                    key
                );
            }
        }
        ProvidersCmd::Use { id } => {
            app.settings().provider(&id).ok_or_else(|| anyhow::anyhow!("provedor {id} não existe"))?;
            app.update_settings(|s| s.active_provider = id.clone());
            app.save_settings()?;
            println!("Provedor ativo: {id}");
        }
        ProvidersCmd::SetKey { id } => {
            app.settings().provider(&id).ok_or_else(|| anyhow::anyhow!("provedor {id} não existe"))?;
            let key = rpassword_prompt(&format!("Chave de API para {id}: "))?;
            app.secrets.set_api_key(&id, key.trim())?;
            println!("Chave salva (cifrada) para {id}: {}", mask(key.trim()));
        }
        ProvidersCmd::SetModel { id, model } => {
            let mut s = app.settings.write().unwrap();
            let p = s.providers.iter_mut().find(|p| p.id == id).ok_or_else(|| anyhow::anyhow!("provedor {id} não existe"))?;
            p.model = model;
            drop(s);
            app.save_settings()?;
        }
        ProvidersCmd::SetUrl { id, url } => {
            let mut s = app.settings.write().unwrap();
            let p = s.providers.iter_mut().find(|p| p.id == id).ok_or_else(|| anyhow::anyhow!("provedor {id} não existe"))?;
            p.base_url = url;
            drop(s);
            app.save_settings()?;
        }
        ProvidersCmd::Add { id, name, url, model } => {
            if app.settings().provider(&id).is_some() {
                anyhow::bail!("já existe o provedor {id}");
            }
            app.settings.write().unwrap().providers.push(codemind_app::codemind_core::ProviderConfig {
                id,
                name,
                kind: codemind_app::codemind_core::ProviderKind::OpenAiCompatible,
                base_url: url,
                model,
                enabled: true,
                native_tools: true,
            });
            app.save_settings()?;
        }
        ProvidersCmd::Test { id } => {
            let id = id.unwrap_or_else(|| app.settings().active_provider.clone());
            let cfg = app.settings().provider(&id).cloned().ok_or_else(|| anyhow::anyhow!("provedor {id} não existe"))?;
            let ready = app.prepare(&cfg).await?;
            let models = ready.provider.list_models().await?;
            println!("Conexão OK com {} ({} modelos). Modelo configurado: {}", cfg.name, models.len(), ready.model);
            for m in models.iter().take(30) {
                println!("  {m}");
            }
            app.stop_local_server().await;
        }
    }
    Ok(())
}

fn rpassword_prompt(prompt: &str) -> anyhow::Result<String> {
    // Hidden input when the terminal allows it; falls back to a normal line.
    let mut rl = rustyline::DefaultEditor::new()?;
    Ok(rl.readline(prompt)?)
}

fn skills(app: &mut App, cmd: SkillsCmd) -> anyhow::Result<()> {
    use codemind_app::codemind_skills::{SkillManager, SkillSource};
    let mut m = app.skills.lock().unwrap();
    match cmd {
        SkillsCmd::List => {
            let list = m.list();
            if list.is_empty() {
                println!("Nenhuma skill instalada.");
            }
            for s in list {
                println!("[{}] {:<12} {:<24} {}", if s.enabled { "x" } else { " " }, s.category, s.manifest.name, s.manifest.description);
            }
        }
        SkillsCmd::Install { source, accept_risk } => {
            let p = PathBuf::from(&source);
            let names = if source.starts_with("https://") || source.starts_with("git@") {
                m.install_git(&source, accept_risk)?
            } else if p.extension().is_some_and(|e| e == "zip") {
                m.install_zip(&p, accept_risk)?
            } else {
                for (man, rep, _) in SkillManager::inspect_dir(&p)? {
                    println!("{} — {}\n{}", man.name, man.description, rep.summary());
                }
                m.install_dir(&p, SkillSource::Directory(p.canonicalize()?), accept_risk)?
            };
            println!("Instaladas: {}", names.join(", "));
        }
        SkillsCmd::Show { name } => {
            let s = m.get(&name).ok_or_else(|| anyhow::anyhow!("skill {name} não encontrada"))?;
            println!("{} ({})\n{}\nOrigem: {:?}\n", s.manifest.name, s.category, s.manifest.description, s.source);
            println!("{}", codemind_app::codemind_skills::scan(&s.dir).summary());
            println!("{}", s.manifest.body);
        }
        SkillsCmd::Enable { name } => m.set_enabled(&name, true)?,
        SkillsCmd::Disable { name } => m.set_enabled(&name, false)?,
        SkillsCmd::Update { name, accept_risk } => println!("Atualizadas: {}", m.update(&name, accept_risk)?.join(", ")),
        SkillsCmd::Rm { name } => m.remove(&name)?,
    }
    Ok(())
}

async fn update(app: &App, cmd: UpdateCmd) -> anyhow::Result<()> {
    use codemind_updater::*;
    let u = Updater::default();
    match cmd {
        UpdateCmd::Check => match u.check().await? {
            Some((m, verified)) => println!(
                "Nova versão: {} (atual {}). Assinatura verificada: {}\n{}",
                m.version,
                codemind_app::codemind_core::VERSION,
                if verified { "sim" } else { "não (build sem chave)" },
                m.notes
            ),
            None => println!("Você está na versão mais recente ({}).", codemind_app::codemind_core::VERSION),
        },
        UpdateCmd::History => {
            for r in u.history().await? {
                println!("{:<10} {:<12} {}", r.version, r.date.get(..10).unwrap_or(""), r.name);
            }
        }
        UpdateCmd::Install => {
            let Some((m, verified)) = u.check().await? else {
                println!("Nenhuma atualização disponível.");
                return Ok(());
            };
            let dir = app.paths.updates_dir();
            let (file, asset) = u.download(&m, verified, &dir, |p| ui::progress("atualização", &p)).await?;
            println!("\n{}", apply(&file, &asset)?);
        }
        UpdateCmd::Keygen => {
            let (sk, pk) = generate_keypair();
            println!(
                "Chave pública (CODEMIND_UPDATE_PUBKEY no build):\n{pk}\n\nChave privada (guarde em segredo, ex.: secret do CI CODEMIND_SIGNING_KEY):\n{sk}"
            );
        }
        UpdateCmd::Sign { file } => {
            let sk = std::env::var("CODEMIND_SIGNING_KEY").map_err(|_| anyhow::anyhow!("defina CODEMIND_SIGNING_KEY"))?;
            let sig = sign(&sk, &std::fs::read(&file)?)?;
            let out = PathBuf::from(format!("{}.sig", file.display()));
            std::fs::write(&out, &sig)?;
            println!("Assinatura gravada em {}", out.display());
        }
    }
    Ok(())
}
