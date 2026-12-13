//! Interactive chat and single-shot runs.

use crate::ui::*;
use anstream::{eprintln, print, println};
use codemind_app::codemind_agent::{Agent, AgentEvent, CancellationToken, PermissionReply};
use codemind_app::codemind_core::permissions::PermissionMode;
use codemind_app::codemind_core::Risk;
use codemind_app::App;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

const HELP: &str = "Comandos:
  /help              esta ajuda
  /plan              alterna o modo somente leitura (planejamento)
  /mode <modo>       read-only | ask | auto-edit | trusted
  /tasks             mostra o plano atual
  /undo              desfaz as alterações de arquivos do último pedido
  /new               nova conversa
  /sessions          lista conversas salvas
  /resume <id>       retoma uma conversa
  /skills            lista skills habilitadas
  /exit              sair
Ctrl+C durante uma execução cancela a tarefa.";

fn ask_permission(tool: &str, summary: &str, risk: Risk, reasons: &[String], auto_yes: bool) -> PermissionReply {
    let color = match risk {
        Risk::Critical => RED,
        Risk::High => YELLOW,
        _ => CYAN,
    };
    println!("\n{color}{BOLD}Permissão necessária{RESET} ({tool}, risco {}): {summary}", risk.label());
    for r in reasons {
        println!("  {DIM}• {r}{RESET}");
    }
    if auto_yes {
        println!("  {DIM}(sem terminal interativo: negado){RESET}");
        return PermissionReply::Deny(Some("execução não interativa".into()));
    }
    print!("  Permitir? [s]im / [n]ão / [a] sempre nesta sessão: ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() {
        return PermissionReply::Deny(None);
    }
    match line.trim().to_lowercase().as_str() {
        "s" | "sim" | "y" | "yes" => PermissionReply::Allow,
        "a" | "sempre" | "always" => PermissionReply::AllowAlways,
        other if other.len() > 3 => PermissionReply::Deny(Some(other.to_string())),
        _ => PermissionReply::Deny(None),
    }
}

/// Print one event. Returns a permission request to answer, if any.
fn render(ev: AgentEvent, in_text: &mut bool, sub: Option<&str>, non_interactive: bool) {
    let pre = sub.map(|s| format!("{DIM}  ↳ [{s}]{RESET} ")).unwrap_or_default();
    match ev {
        AgentEvent::TextDelta(t) => {
            if !*in_text {
                println!();
                *in_text = true;
            }
            print!("{t}");
            let _ = std::io::stdout().flush();
        }
        AgentEvent::ToolStarted { summary, .. } => {
            *in_text = false;
            println!("\n{pre}{MINT}⏺{RESET} {summary}");
        }
        AgentEvent::ToolOutputLine { line, .. } => {
            if sub.is_none() {
                println!("    {DIM}{line}{RESET}");
            }
        }
        AgentEvent::ToolFinished { is_error, output, diff: d, .. } => {
            if is_error {
                let first: String = output.lines().take(6).collect::<Vec<_>>().join("\n    ");
                println!("{pre}  {RED}✗{RESET} {DIM}{first}{RESET}");
            } else if let Some(d) = d {
                if sub.is_none() {
                    diff(&d);
                }
            } else {
                let first = output.lines().next().unwrap_or("");
                let first: String = first.chars().take(100).collect();
                println!("{pre}  {GREEN}✓{RESET} {DIM}{first}{RESET}");
            }
        }
        AgentEvent::TasksUpdated(t) => {
            if !t.items.is_empty() && sub.is_none() {
                println!("{DIM}{}{RESET}", t.render().lines().map(|l| format!("  {l}")).collect::<Vec<_>>().join("\n"));
            }
        }
        AgentEvent::Status(s) => println!("\n{pre}{YELLOW}{s}{RESET}"),
        AgentEvent::Error(e) => println!("\n{pre}{RED}Erro: {e}{RESET}"),
        AgentEvent::Permission(p) => {
            let r = ask_permission(&p.tool, &p.summary, p.assessment.risk, &p.assessment.reasons, non_interactive);
            let _ = p.reply.send(r);
        }
        AgentEvent::Subagent { name, event } => render(*event, in_text, Some(&name), non_interactive),
        AgentEvent::Finished { steps, reason } => {
            if sub.is_some() {
                println!("{pre}{DIM}concluído{RESET}");
            } else {
                println!("\n{DIM}── {reason} ({steps} etapas){RESET}");
            }
        }
        _ => {}
    }
}

/// Run one request: stream events, handle Ctrl+C. Returns the agent back.
async fn execute(agent: Agent, input: String, non_interactive: bool) -> Agent {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    let mut agent = agent;
    let task = tokio::spawn(async move {
        let r = agent.run(&input, tx, c2).await;
        (agent, r)
    });
    let mut in_text = false;
    loop {
        tokio::select! {
            ev = rx.recv() => match ev {
                Some(AgentEvent::Permission(p)) => {
                    // Read the answer without blocking the runtime.
                    let r = tokio::task::spawn_blocking(move || {
                        let ans = ask_permission(&p.tool, &p.summary, p.assessment.risk, &p.assessment.reasons, non_interactive);
                        let _ = p.reply.send(ans);
                    });
                    let _ = r.await;
                }
                Some(ev) => render(ev, &mut in_text, None, non_interactive),
                None => break,
            },
            _ = tokio::signal::ctrl_c() => {
                println!("\n{YELLOW}Cancelando…{RESET}");
                cancel.cancel();
            }
        }
    }
    let (agent, _) = task.await.expect("agent task");
    println!();
    agent
}

fn banner(app: &App, root: &std::path::Path, warnings: &[String]) {
    let settings = app.settings();
    let p = settings.active().map(|p| format!("{} · {}", p.name, if p.model.is_empty() { "(modelo padrão)" } else { &p.model })).unwrap_or_default();
    println!("{MINT}{BOLD}CodeMind{RESET} {DIM}v{}{RESET} — {p}", codemind_app::codemind_core::VERSION);
    println!("{DIM}Projeto: {} · modo de permissão: {:?} · /help para ajuda{RESET}", root.display(), settings.permission_mode);
    for w in warnings {
        println!("{YELLOW}• {w}{RESET}");
    }
}

pub async fn run_once(app: App, root: PathBuf, prompt: &str) -> anyhow::Result<()> {
    let app = Arc::new(app);
    let (agent, warnings) = app.build_agent(&root).await?;
    for w in &warnings {
        eprintln!("{YELLOW}• {w}{RESET}");
    }
    let interactive = std::io::IsTerminal::is_terminal(&std::io::stdin());
    let _ = execute(agent, prompt.to_string(), !interactive).await;
    app.stop_local_server().await;
    Ok(())
}

pub async fn chat(app: App, root: PathBuf, resume: Option<String>) -> anyhow::Result<()> {
    app.update_settings(|s| s.add_recent_project(root.clone()));
    let _ = app.save_settings();
    let app = Arc::new(app);
    println!("{DIM}Preparando o modelo…{RESET}");
    let (mut agent, warnings) = app.build_agent(&root).await?;
    if let Some(id) = resume {
        agent.load_session(app.sessions.load(&id)?);
        println!("{DIM}Sessão retomada: {}{RESET}", agent.session.title);
    }
    banner(&app, &root, &warnings);
    let mut rl = rustyline::DefaultEditor::new()?;
    let hist = app.paths.data_dir.join("history.txt");
    let _ = rl.load_history(&hist);
    let mut last_checkpoint: Option<String> = None;
    loop {
        let line = match rl.readline(&format!("\n{MINT}›{RESET} ")) {
            Ok(l) => l,
            Err(rustyline::error::ReadlineError::Interrupted) => continue,
            Err(_) => break,
        };
        let input = line.trim().to_string();
        if input.is_empty() {
            continue;
        }
        let _ = rl.add_history_entry(&input);
        if let Some(cmd) = input.strip_prefix('/') {
            let (name, arg) = cmd.split_once(' ').map(|(a, b)| (a, b.trim())).unwrap_or((cmd, ""));
            match name {
                "help" => println!("{HELP}"),
                "exit" | "quit" => break,
                "plan" => {
                    agent.policy.mode = if agent.policy.mode == PermissionMode::ReadOnly { app.settings().permission_mode } else { PermissionMode::ReadOnly };
                    println!("Modo: {:?}", agent.policy.mode);
                }
                "mode" => match crate::parse_mode(arg) {
                    Ok(m) => {
                        agent.policy.mode = m;
                        println!("Modo: {m:?}");
                    }
                    Err(e) => println!("{RED}{e}{RESET}"),
                },
                "tasks" => println!("{}", agent.ctx.tasks.lock().unwrap().render()),
                "undo" => {
                    let cp = app.checkpoints.list().last().map(|c| c.id.clone()).or(last_checkpoint.clone());
                    match cp {
                        Some(id) => match app.checkpoints.revert(&id) {
                            Ok(files) => println!(
                                "Restaurados {} arquivo(s): {}",
                                files.len(),
                                files.iter().map(|f| agent.ctx.display(f)).collect::<Vec<_>>().join(", ")
                            ),
                            Err(e) => println!("{RED}{e}{RESET}"),
                        },
                        None => println!("Nada para desfazer."),
                    }
                }
                "new" | "clear" => {
                    agent.session = codemind_app::codemind_agent::Session::new(&root);
                    agent.ctx.tasks.lock().unwrap().items.clear();
                    println!("Nova conversa.");
                }
                "sessions" => {
                    for s in app.sessions.list().into_iter().filter(|s| s.project_root == root).take(20) {
                        println!("{}  {}{}", s.id, s.title, if s.in_progress { " [interrompida]" } else { "" });
                    }
                }
                "resume" => match app.sessions.load(arg) {
                    Ok(s) => {
                        let interrupted = s.in_progress;
                        agent.load_session(s);
                        println!(
                            "Retomada: {}{}",
                            agent.session.title,
                            if interrupted { " — estava interrompida; digite \"continue\" para prosseguir" } else { "" }
                        );
                    }
                    Err(e) => println!("{RED}{e}{RESET}"),
                },
                "skills" => {
                    for s in app.skills.lock().unwrap().enabled() {
                        println!("{} — {}", s.manifest.name, s.manifest.description);
                    }
                }
                _ => match app.expand_command(&input) {
                    Some(p) => {
                        agent = execute(agent, p, false).await;
                    }
                    None => println!("Comando desconhecido. /help para ajuda."),
                },
            }
            continue;
        }
        agent = execute(agent, input, false).await;
        last_checkpoint = Some(agent.ctx.checkpoint_id.clone());
    }
    let _ = rl.save_history(&hist);
    app.stop_local_server().await;
    Ok(())
}
