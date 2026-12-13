use codemind_core::Risk;
use codemind_tools::*;
use serde_json::json;
use std::sync::Arc;

fn ctx(dir: &std::path::Path) -> ToolContext {
    ToolContext::new(dir, Arc::new(CheckpointStore::new(None)))
}

#[tokio::test]
async fn write_read_edit_delete_and_revert() {
    let d = tempfile::tempdir().unwrap();
    let c = ctx(d.path());
    let r = ToolRegistry::builtin();
    let w = r.get("write_file").unwrap();
    let out = w.run(&c, json!({"path":"src/a.txt","content":"linha 1\nlinha 2\n"})).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    assert!(out.diff.unwrap().contains("+linha 1"));

    let out = r.get("read_file").unwrap().run(&c, json!({"path":"src/a.txt"})).await.unwrap();
    assert!(out.content.contains("     2\tlinha 2"));

    let e = r.get("edit_file").unwrap();
    let out = e.run(&c, json!({"path":"src/a.txt","old_string":"linha","new_string":"x"})).await.unwrap();
    assert!(out.is_error && out.content.contains("2 vezes"));
    let out = e.run(&c, json!({"path":"src/a.txt","old_string":"linha 2","new_string":"segunda"})).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(std::fs::read_to_string(d.path().join("src/a.txt")).unwrap(), "linha 1\nsegunda\n");

    let del = r.get("delete_file").unwrap();
    assert_eq!(del.assess(&c, &json!({"path":"src/a.txt"})).risk, Risk::High);
    del.run(&c, json!({"path":"src/a.txt"})).await.unwrap();
    assert!(!d.path().join("src/a.txt").exists());

    // Reverting the checkpoint removes a file that did not exist before.
    c.checkpoints.revert("default").unwrap();
    assert!(!d.path().join("src/a.txt").exists());
}

#[tokio::test]
async fn risk_outside_project() {
    let d = tempfile::tempdir().unwrap();
    let c = ctx(d.path());
    let r = ToolRegistry::builtin();
    assert_eq!(r.get("read_file").unwrap().assess(&c, &json!({"path":"src/x"})).risk, Risk::Safe);
    assert_eq!(r.get("write_file").unwrap().assess(&c, &json!({"path":"../evil"})).risk, Risk::High);
    assert_eq!(r.get("write_file").unwrap().assess(&c, &json!({"path":".env"})).risk, Risk::High);
    assert_eq!(r.get("git").unwrap().assess(&c, &json!({"subcommand":"status"})).risk, Risk::Safe);
    assert_eq!(r.get("git").unwrap().assess(&c, &json!({"subcommand":"commit","args":["-m","x"]})).risk, Risk::High);
    assert_eq!(r.get("git").unwrap().assess(&c, &json!({"subcommand":"push","args":["--force"]})).risk, Risk::Critical);
}

#[tokio::test]
async fn search_tools() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("src/sub")).unwrap();
    std::fs::write(d.path().join("src/main.rs"), "fn main() {\n    hello();\n}\n").unwrap();
    std::fs::write(d.path().join("src/sub/lib.rs"), "pub fn hello() {}\n").unwrap();
    std::fs::write(d.path().join("README.md"), "Hello\n").unwrap();
    let c = ctx(d.path());
    let r = ToolRegistry::builtin();
    let g = r.get("glob").unwrap().run(&c, json!({"pattern":"**/*.rs"})).await.unwrap();
    assert!(g.content.contains("src/main.rs") && g.content.contains("src/sub/lib.rs"), "{}", g.content);
    let g = r.get("grep").unwrap().run(&c, json!({"pattern":"hello","glob":"*.rs"})).await.unwrap();
    assert!(g.content.contains("src/sub/lib.rs:1:pub fn hello() {}"), "{}", g.content);
    assert!(!g.content.contains("README"));
    let l = r.get("list_dir").unwrap().run(&c, json!({})).await.unwrap();
    assert!(l.content.contains("  src/") && l.content.contains("    main.rs"), "{}", l.content);
}

#[tokio::test]
async fn shell_and_timeout() {
    let d = tempfile::tempdir().unwrap();
    let mut c = ctx(d.path());
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    c.output = Some(tx);
    let sh = ToolRegistry::builtin().get("run_command").unwrap();
    let cmd = if cfg!(windows) { "echo ola; [Console]::Error.WriteLine('erro')" } else { "echo ola && echo erro 1>&2" };
    let out = sh.run(&c, json!({"command":cmd})).await.unwrap();
    assert!(!out.is_error);
    assert!(out.content.contains("ola") && out.content.contains("erro") && out.content.contains("código de saída: 0"));
    assert!(rx.recv().await.is_some());
    let out = sh.run(&c, json!({"command":"exit 3"})).await.unwrap();
    assert!(out.is_error && out.content.contains("3"));
    let sleep = if cfg!(windows) { "Start-Sleep -Seconds 5" } else { "sleep 5" };
    let out = sh.run(&c, json!({"command":sleep,"timeout_secs":1})).await.unwrap();
    assert!(out.is_error && out.content.contains("tempo limite"));
}

#[tokio::test]
async fn todo_list() {
    let d = tempfile::tempdir().unwrap();
    let c = ctx(d.path());
    let t = ToolRegistry::builtin().get("todo_write").unwrap();
    t.run(&c, json!({"todos":[{"content":"a","status":"completed"},{"content":"b","status":"in_progress"}]})).await.unwrap();
    let l = c.tasks.lock().unwrap();
    assert_eq!(l.items.len(), 2);
    assert_eq!(l.progress(), 0.5);
}
