//! Model Context Protocol (MCP) client.
//!
//! Supports the stdio transport (newline-delimited JSON-RPC to a child
//! process) and the streamable HTTP transport. Every tool of a connected
//! server is exposed to the agent as `mcp__<server>__<tool>` and goes through
//! the normal permission system.

use async_trait::async_trait;
use codemind_core::config::McpServerConfig;
use codemind_core::permissions::{Risk, RiskAssessment};
use codemind_tools::{Tool, ToolContext, ToolOutput};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{oneshot, Mutex};

pub const PROTOCOL_VERSION: &str = "2025-06-18";

#[derive(Debug, Clone)]
pub struct McpToolDef {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[allow(clippy::large_enum_variant)] // one value per connection
enum Transport {
    Stdio {
        stdin: Mutex<tokio::process::ChildStdin>,
        pending: Arc<std::sync::Mutex<HashMap<u64, oneshot::Sender<Value>>>>,
        _child: Mutex<tokio::process::Child>,
    },
    Http {
        url: String,
        client: reqwest::Client,
        session: std::sync::Mutex<Option<String>>,
    },
}

pub struct McpClient {
    pub name: String,
    transport: Transport,
    next_id: AtomicU64,
    pub server_info: std::sync::Mutex<Value>,
}

impl McpClient {
    pub async fn connect(name: &str, cfg: &McpServerConfig, cwd: &Path) -> anyhow::Result<Arc<Self>> {
        let transport = if let Some(url) = &cfg.url {
            Transport::Http { url: url.clone(), client: reqwest::Client::new(), session: std::sync::Mutex::new(None) }
        } else {
            let mut cmd = codemind_core::platform::command(&cfg.command);
            cmd.args(&cfg.args).envs(&cfg.env).current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
            let mut child = cmd.spawn().map_err(|e| anyhow::anyhow!("não foi possível iniciar o servidor MCP {name} ({}): {e}", cfg.command))?;
            let stdin = child.stdin.take().unwrap();
            let stdout = child.stdout.take().unwrap();
            let pending: Arc<std::sync::Mutex<HashMap<u64, oneshot::Sender<Value>>>> = Default::default();
            let p2 = pending.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    let Ok(v) = serde_json::from_str::<Value>(&l) else { continue };
                    if let Some(id) = v.get("id").and_then(|i| i.as_u64()) {
                        if v.get("method").is_none() {
                            if let Some(tx) = p2.lock().unwrap().remove(&id) {
                                let _ = tx.send(v);
                            }
                        }
                    }
                }
                // Server exited: fail pending requests.
                p2.lock().unwrap().clear();
            });
            Transport::Stdio { stdin: Mutex::new(stdin), pending, _child: Mutex::new(child) }
        };
        let c = Arc::new(Self { name: name.to_string(), transport, next_id: AtomicU64::new(1), server_info: Default::default() });
        let init = c
            .request(
                "initialize",
                json!({"protocolVersion": PROTOCOL_VERSION, "capabilities": {}, "clientInfo": {"name": "CodeMind", "version": codemind_core::VERSION}}),
            )
            .await?;
        *c.server_info.lock().unwrap() = init.get("serverInfo").cloned().unwrap_or(Value::Null);
        c.notify("notifications/initialized", json!({})).await?;
        Ok(c)
    }

    async fn send_raw(&self, msg: Value, id: Option<u64>) -> anyhow::Result<Option<Value>> {
        match &self.transport {
            Transport::Stdio { stdin, pending, .. } => {
                let rx = id.map(|id| {
                    let (tx, rx) = oneshot::channel();
                    pending.lock().unwrap().insert(id, tx);
                    rx
                });
                let mut s = stdin.lock().await;
                s.write_all(format!("{msg}\n").as_bytes()).await?;
                s.flush().await?;
                drop(s);
                match rx {
                    None => Ok(None),
                    Some(rx) => {
                        let v = tokio::time::timeout(std::time::Duration::from_secs(120), rx)
                            .await
                            .map_err(|_| anyhow::anyhow!("servidor MCP {} não respondeu", self.name))?
                            .map_err(|_| anyhow::anyhow!("servidor MCP {} encerrou", self.name))?;
                        Ok(Some(v))
                    }
                }
            }
            Transport::Http { url, client, session } => {
                let mut req =
                    client.post(url).header("Accept", "application/json, text/event-stream").header("MCP-Protocol-Version", PROTOCOL_VERSION).json(&msg);
                if let Some(s) = session.lock().unwrap().clone() {
                    req = req.header("Mcp-Session-Id", s);
                }
                let resp = req.send().await?;
                if let Some(s) = resp.headers().get("mcp-session-id").and_then(|h| h.to_str().ok()) {
                    *session.lock().unwrap() = Some(s.to_string());
                }
                if !resp.status().is_success() {
                    anyhow::bail!("MCP HTTP {}: {}", resp.status(), resp.text().await.unwrap_or_default());
                }
                if id.is_none() {
                    return Ok(None);
                }
                let ct = resp.headers().get("content-type").and_then(|h| h.to_str().ok()).unwrap_or("").to_string();
                let body = resp.text().await?;
                if ct.contains("text/event-stream") {
                    let mut dec = codemind_llm::sse::SseDecoder::default();
                    let mut evs = dec.feed(&body);
                    evs.extend(dec.finish());
                    for e in evs {
                        if let Ok(v) = serde_json::from_str::<Value>(&e.data) {
                            if v.get("id").and_then(|i| i.as_u64()) == id {
                                return Ok(Some(v));
                            }
                        }
                    }
                    anyhow::bail!("resposta MCP sem resultado");
                }
                Ok(Some(serde_json::from_str(&body)?))
            }
        }
    }

    pub async fn request(&self, method: &str, params: Value) -> anyhow::Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let v = self.send_raw(json!({"jsonrpc":"2.0","id": id,"method": method,"params": params}), Some(id)).await?.unwrap();
        if let Some(e) = v.get("error") {
            anyhow::bail!("erro MCP ({}): {}", self.name, e.get("message").and_then(|m| m.as_str()).unwrap_or(&e.to_string()));
        }
        Ok(v.get("result").cloned().unwrap_or(Value::Null))
    }

    pub async fn notify(&self, method: &str, params: Value) -> anyhow::Result<()> {
        self.send_raw(json!({"jsonrpc":"2.0","method": method,"params": params}), None).await?;
        Ok(())
    }

    pub async fn list_tools(&self) -> anyhow::Result<Vec<McpToolDef>> {
        let mut out = vec![];
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let r = self.request("tools/list", params).await?;
            for t in r["tools"].as_array().cloned().unwrap_or_default() {
                out.push(McpToolDef {
                    name: t["name"].as_str().unwrap_or("").into(),
                    description: t["description"].as_str().unwrap_or("").into(),
                    input_schema: t.get("inputSchema").cloned().unwrap_or(json!({"type":"object"})),
                });
            }
            cursor = r["nextCursor"].as_str().map(String::from);
            if cursor.is_none() {
                break;
            }
        }
        Ok(out)
    }

    pub async fn call_tool(&self, name: &str, args: Value) -> anyhow::Result<(String, bool)> {
        let r = self.request("tools/call", json!({"name": name, "arguments": args})).await?;
        let mut text = String::new();
        for c in r["content"].as_array().cloned().unwrap_or_default() {
            match c["type"].as_str() {
                Some("text") => text.push_str(c["text"].as_str().unwrap_or("")),
                Some(t) => text.push_str(&format!("[conteúdo {t} omitido]")),
                None => {}
            }
            text.push('\n');
        }
        if let Some(sc) = r.get("structuredContent") {
            if text.trim().is_empty() {
                text = sc.to_string();
            }
        }
        Ok((text.trim_end().to_string(), r["isError"].as_bool().unwrap_or(false)))
    }
}

/// Agent tool backed by an MCP server tool.
pub struct McpTool {
    pub client: Arc<McpClient>,
    pub def: McpToolDef,
    full_name: String,
    description: String,
}

impl McpTool {
    pub fn new(client: Arc<McpClient>, def: McpToolDef) -> Self {
        let clean = |s: &str| s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect::<String>();
        let full_name = format!("mcp__{}__{}", clean(&client.name), clean(&def.name));
        let description = format!("[MCP: {}] {}", client.name, def.description);
        Self { client, def, full_name, description }
    }
}

#[async_trait]
impl Tool for McpTool {
    fn name(&self) -> &str {
        &self.full_name
    }
    fn description(&self) -> &str {
        &self.description
    }
    fn parameters(&self) -> Value {
        self.def.input_schema.clone()
    }
    fn assess(&self, _: &ToolContext, _: &Value) -> RiskAssessment {
        RiskAssessment::with(Risk::Moderate, format!("ferramenta externa (servidor MCP {})", self.client.name))
    }
    fn command_of(&self, _: &Value) -> Option<String> {
        Some(format!("mcp {}", self.full_name))
    }
    async fn run(&self, _: &ToolContext, args: Value) -> anyhow::Result<ToolOutput> {
        Ok(match self.client.call_tool(&self.def.name, args).await {
            Ok((t, false)) => ToolOutput::ok(t),
            Ok((t, true)) => ToolOutput::err(t),
            Err(e) => ToolOutput::err(e.to_string()),
        })
    }
}

/// Read `mcpServers` from a project's `.mcp.json`.
pub fn project_servers(root: &Path) -> BTreeMap<String, McpServerConfig> {
    let Ok(b) = std::fs::read(root.join(".mcp.json")) else { return BTreeMap::new() };
    let Ok(v) = serde_json::from_slice::<Value>(&b) else { return BTreeMap::new() };
    v.get("mcpServers").and_then(|m| serde_json::from_value(m.clone()).ok()).unwrap_or_default()
}

/// Connect to every enabled server; returns tools and per-server errors.
pub async fn connect_all(servers: &BTreeMap<String, McpServerConfig>, cwd: &Path) -> (Vec<Arc<dyn Tool>>, Vec<(String, String)>) {
    let mut tools: Vec<Arc<dyn Tool>> = vec![];
    let mut errors = vec![];
    for (name, cfg) in servers.iter().filter(|(_, c)| c.enabled) {
        match McpClient::connect(name, cfg, cwd).await {
            Ok(c) => match c.list_tools().await {
                Ok(defs) => tools.extend(defs.into_iter().map(|d| Arc::new(McpTool::new(c.clone(), d)) as Arc<dyn Tool>)),
                Err(e) => errors.push((name.clone(), e.to_string())),
            },
            Err(e) => errors.push((name.clone(), e.to_string())),
        }
    }
    (tools, errors)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    const SERVER: &str = r#"
import json, sys
for line in sys.stdin:
    m = json.loads(line)
    if "id" not in m: continue
    meth = m["method"]
    if meth == "initialize":
        r = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake", "version": "1"}}
    elif meth == "tools/list":
        r = {"tools": [{"name": "echo", "description": "Echo text", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}}]}
    elif meth == "tools/call":
        r = {"content": [{"type": "text", "text": "eco: " + m["params"]["arguments"]["text"]}], "isError": False}
    else:
        print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32601, "message": "no"}})); sys.stdout.flush(); continue
    print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r})); sys.stdout.flush()
"#;

    #[tokio::test]
    async fn stdio_roundtrip() {
        if codemind_core::platform::which("python3").is_none() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("srv.py"), SERVER).unwrap();
        std::fs::write(d.path().join(".mcp.json"), r#"{"mcpServers":{"fake":{"command":"python3","args":["srv.py"]}}}"#).unwrap();
        let servers = project_servers(d.path());
        let (tools, errs) = connect_all(&servers, d.path()).await;
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name(), "mcp__fake__echo");
        let ctx = ToolContext::new(d.path(), Arc::new(codemind_tools::CheckpointStore::new(None)));
        let out = tools[0].run(&ctx, json!({"text":"olá"})).await.unwrap();
        assert_eq!(out.content, "eco: olá");
        assert!(!out.is_error);
    }
}
