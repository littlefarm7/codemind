use async_trait::async_trait;
use codemind_agent::*;
use codemind_core::permissions::{PermissionMode, PermissionPolicy};
use codemind_llm::*;
use codemind_tools::{CheckpointStore, ToolContext, ToolRegistry};
use serde_json::json;
use std::sync::{Arc, Mutex};

/// Provider that replays scripted responses and records requests.
struct Scripted {
    replies: Mutex<Vec<Vec<StreamEvent>>>,
    seen: Mutex<Vec<ChatRequest>>,
}

impl Scripted {
    fn new(r: Vec<Vec<StreamEvent>>) -> Arc<Self> {
        Arc::new(Self { replies: Mutex::new(r.into_iter().rev().collect()), seen: Mutex::new(vec![]) })
    }
}

#[async_trait]
impl Provider for Scripted {
    fn name(&self) -> &str {
        "scripted"
    }
    async fn stream(&self, req: ChatRequest) -> anyhow::Result<EventStream> {
        self.seen.lock().unwrap().push(req);
        let evs = self.replies.lock().unwrap().pop().unwrap_or_else(|| vec![StreamEvent::TextDelta("fim".into())]);
        Ok(Box::pin(futures::stream::iter(evs.into_iter().map(Ok))))
    }
    async fn list_models(&self) -> anyhow::Result<Vec<String>> {
        Ok(vec![])
    }
}

fn call(name: &str, args: serde_json::Value) -> StreamEvent {
    StreamEvent::ToolCall(ToolCall { id: new_call_id(), name: name.into(), arguments: args })
}

fn agent(p: Arc<Scripted>, root: &std::path::Path, mode: PermissionMode, native: bool) -> Agent {
    let ctx = ToolContext::new(root, Arc::new(CheckpointStore::new(None)));
    let cfg = AgentConfig { model: "m".into(), native_tools: native, ..Default::default() };
    Agent::new(p, ToolRegistry::builtin(), ctx, cfg, PermissionPolicy::new(mode, &[], &[]))
}

/// Collect events, answering permission requests with `reply`.
fn spawn_ui(mut rx: tokio::sync::mpsc::UnboundedReceiver<AgentEvent>, reply: PermissionReply) -> tokio::task::JoinHandle<Vec<String>> {
    tokio::spawn(async move {
        let mut log = vec![];
        while let Some(ev) = rx.recv().await {
            match ev {
                AgentEvent::Permission(p) => {
                    log.push(format!("ask:{}", p.tool));
                    let _ = p.reply.send(reply.clone());
                }
                AgentEvent::ToolFinished { name, is_error, .. } => log.push(format!("done:{name}:{is_error}")),
                AgentEvent::Subagent { name, event } => {
                    if let AgentEvent::Finished { .. } = *event {
                        log.push(format!("sub:{name}"));
                    }
                }
                AgentEvent::Finished { reason, .. } => log.push(format!("finished:{reason}")),
                AgentEvent::Status(s) => log.push(format!("status:{s}")),
                _ => {}
            }
        }
        log
    })
}

#[tokio::test]
async fn edit_then_verify_loop() {
    let d = tempfile::tempdir().unwrap();
    let p = Scripted::new(vec![
        vec![StreamEvent::TextDelta("Criando.".into()), call("write_file", json!({"path":"a.txt","content":"oi\n"}))],
        vec![StreamEvent::TextDelta("Pronto.".into())],
        // after nudge
        vec![call("run_command", json!({"command":"cat a.txt"}))],
        vec![StreamEvent::TextDelta("Verificado: arquivo contém oi.".into())],
    ]);
    let mut a = agent(p.clone(), d.path(), PermissionMode::Ask, true);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let ui = spawn_ui(rx, PermissionReply::Allow);
    let out = a.run("crie a.txt", tx, CancellationToken::new()).await.unwrap();
    let log = ui.await.unwrap();
    assert_eq!(out, "Verificado: arquivo contém oi.");
    assert_eq!(std::fs::read_to_string(d.path().join("a.txt")).unwrap(), "oi\n");
    assert!(log.contains(&"ask:write_file".to_string()), "{log:?}");
    assert!(log.iter().any(|l| l.starts_with("status:Pedindo verificação")), "{log:?}");
    assert!(log.contains(&"done:run_command:false".to_string()), "{log:?}");
    assert_eq!(log.last().unwrap(), "finished:concluído");
    // System prompt includes the project context and tools are sent natively.
    let seen = p.seen.lock().unwrap();
    assert!(seen[0].messages[0].content.contains("Diretório raiz"));
    assert!(seen[0].tools.iter().any(|t| t.name == "edit_file"));
    assert!(seen[0].tools.iter().any(|t| t.name == "task"));
    assert!(!a.session.in_progress);
}

#[tokio::test]
async fn denied_permission_is_reported_to_model() {
    let d = tempfile::tempdir().unwrap();
    let p = Scripted::new(vec![vec![call("delete_file", json!({"path":"x"}))], vec![StreamEvent::TextDelta("Ok, não excluí.".into())]]);
    std::fs::write(d.path().join("x"), "keep").unwrap();
    let mut a = agent(p.clone(), d.path(), PermissionMode::Ask, true);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let ui = spawn_ui(rx, PermissionReply::Deny(Some("não".into())));
    a.run("exclua x", tx, CancellationToken::new()).await.unwrap();
    ui.await.unwrap();
    assert!(d.path().join("x").exists());
    let tool_msg = a.session.messages.iter().find(|m| m.role == Role::Tool).unwrap();
    assert!(tool_msg.is_error && tool_msg.content.contains("negou"));
}

#[tokio::test]
async fn read_only_mode_denies_without_asking() {
    let d = tempfile::tempdir().unwrap();
    let p = Scripted::new(vec![vec![call("write_file", json!({"path":"a","content":"x"}))], vec![StreamEvent::TextDelta("ok".into())]]);
    let mut a = agent(p, d.path(), PermissionMode::ReadOnly, true);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let ui = spawn_ui(rx, PermissionReply::Allow);
    a.run("x", tx, CancellationToken::new()).await.unwrap();
    let log = ui.await.unwrap();
    assert!(!log.iter().any(|l| l.starts_with("ask:")));
    assert!(!d.path().join("a").exists());
}

#[tokio::test]
async fn prompted_tool_protocol() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("hello.txt"), "conteúdo secreto 42").unwrap();
    let p = Scripted::new(vec![
        vec![StreamEvent::TextDelta("Lendo <tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"hello.txt\"}}</tool_call>".into())],
        vec![StreamEvent::TextDelta("O arquivo diz 42.".into())],
    ]);
    let mut a = agent(p.clone(), d.path(), PermissionMode::Ask, false);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let ui = spawn_ui(rx, PermissionReply::Allow);
    let out = a.run("leia", tx, CancellationToken::new()).await.unwrap();
    ui.await.unwrap();
    assert_eq!(out, "O arquivo diz 42.");
    let seen = p.seen.lock().unwrap();
    assert!(seen[0].tools.is_empty());
    assert!(seen[0].messages[0].content.contains("<tool_call>"));
    let last = seen[1].messages.last().unwrap();
    assert_eq!(last.role, Role::User);
    assert!(last.content.contains("<tool_result") && last.content.contains("conteúdo secreto 42"));
}

#[tokio::test]
async fn parallel_explore_subagents() {
    let d = tempfile::tempdir().unwrap();
    let p = Scripted::new(vec![
        vec![
            call("task", json!({"description":"A","prompt":"investigue A","kind":"explore"})),
            call("task", json!({"description":"B","prompt":"investigue B","kind":"explore"})),
        ],
        vec![StreamEvent::TextDelta("relatório".into())],
        vec![StreamEvent::TextDelta("relatório".into())],
        vec![StreamEvent::TextDelta("Resumo final".into())],
    ]);
    let mut a = agent(p.clone(), d.path(), PermissionMode::Ask, true);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let ui = spawn_ui(rx, PermissionReply::Allow);
    let out = a.run("investigue", tx, CancellationToken::new()).await.unwrap();
    let log = ui.await.unwrap();
    assert_eq!(out, "Resumo final");
    assert!(log.contains(&"sub:A".to_string()) && log.contains(&"sub:B".to_string()), "{log:?}");
    // Subagents get read-only tools only.
    let seen = p.seen.lock().unwrap();
    assert!(!seen[1].tools.iter().any(|t| t.name == "write_file"));
}

#[tokio::test]
async fn sessions_are_saved_and_resumable() {
    let d = tempfile::tempdir().unwrap();
    let store = Arc::new(SessionStore::new(d.path().join("sessions")));
    let p = Scripted::new(vec![vec![StreamEvent::TextDelta("olá".into())]]);
    let mut a = agent(p, d.path(), PermissionMode::Ask, true).with_store(store.clone());
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let ui = spawn_ui(rx, PermissionReply::Allow);
    a.run("primeira pergunta", tx, CancellationToken::new()).await.unwrap();
    ui.await.unwrap();
    let list = store.list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].title, "primeira pergunta");
    let s = store.load(&list[0].id).unwrap();
    assert_eq!(s.messages.len(), 2);
}

#[tokio::test]
async fn cancellation_stops_run() {
    let d = tempfile::tempdir().unwrap();
    let p = Scripted::new(vec![vec![call("run_command", json!({"command":"sleep 30"}))]]);
    let mut a = agent(p, d.path(), PermissionMode::Trusted, true);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let ui = spawn_ui(rx, PermissionReply::Allow);
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        c2.cancel();
    });
    let t = std::time::Instant::now();
    a.run("x", tx, cancel).await.unwrap();
    let log = ui.await.unwrap();
    assert!(t.elapsed().as_secs() < 5);
    assert_eq!(log.last().unwrap(), "finished:cancelado");
}
