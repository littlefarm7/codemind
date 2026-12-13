//! Anthropic Messages API provider (streaming, tool use, thinking deltas).

use crate::sse::sse_stream;
use crate::types::*;
use crate::{http_client, http_error, parse_arguments, EventStream, Provider};
use async_trait::async_trait;
use futures::StreamExt;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub struct AnthropicProvider {
    base_url: String,
    api_key: Option<String>,
    client: reqwest::Client,
}

impl AnthropicProvider {
    pub fn new(base_url: &str, api_key: Option<String>) -> Self {
        let base = if base_url.is_empty() { "https://api.anthropic.com" } else { base_url };
        Self { base_url: base.trim_end_matches('/').to_string(), api_key, client: http_client() }
    }
    fn req(&self, m: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let mut r = self.client.request(m, format!("{}{}", self.base_url, path)).header("anthropic-version", "2023-06-01");
        if let Some(k) = &self.api_key {
            r = r.header("x-api-key", k);
        }
        r
    }
}

pub fn build_body(req: &ChatRequest) -> Value {
    let system: Vec<&str> = req.messages.iter().filter(|m| m.role == Role::System).map(|m| m.content.as_str()).collect();
    let mut msgs: Vec<Value> = vec![];
    for m in req.messages.iter().filter(|m| m.role != Role::System) {
        let (role, blocks) = match m.role {
            Role::User => ("user", vec![json!({"type":"text","text": m.content})]),
            Role::Tool => (
                "user",
                vec![json!({"type":"tool_result","tool_use_id": m.tool_call_id,"content": m.content,"is_error": m.is_error})],
            ),
            _ => {
                let mut b = vec![];
                if !m.content.is_empty() {
                    b.push(json!({"type":"text","text": m.content}));
                }
                for c in &m.tool_calls {
                    b.push(json!({"type":"tool_use","id": c.id,"name": c.name,"input": c.arguments}));
                }
                ("assistant", b)
            }
        };
        // Merge consecutive same-role messages (required by the API, e.g. several tool results).
        if let Some(last) = msgs.last_mut() {
            if last["role"] == role {
                last["content"].as_array_mut().unwrap().extend(blocks);
                continue;
            }
        }
        msgs.push(json!({"role": role, "content": blocks}));
    }
    let mut body = json!({
        "model": req.model,
        "max_tokens": req.max_tokens.unwrap_or(4096),
        "messages": msgs,
        "stream": true,
    });
    if !system.is_empty() {
        body["system"] = json!(system.join("\n\n"));
    }
    if !req.tools.is_empty() {
        body["tools"] = req.tools.iter().map(|t| json!({"name": t.name,"description": t.description,"input_schema": t.parameters})).collect();
    }
    if let Some(t) = req.temperature {
        body["temperature"] = json!(t);
    }
    body
}

#[derive(Default)]
struct Block {
    id: String,
    name: String,
    json: String,
}

fn handle(ev_name: &str, v: &Value, blocks: &mut BTreeMap<u64, Block>, usage: &mut Usage, out: &mut Vec<StreamEvent>) -> anyhow::Result<()> {
    match ev_name {
        "message_start" => {
            usage.input_tokens = v["message"]["usage"]["input_tokens"].as_u64().unwrap_or(0);
        }
        "content_block_start" => {
            let cb = &v["content_block"];
            if cb["type"] == "tool_use" {
                blocks.insert(
                    v["index"].as_u64().unwrap_or(0),
                    Block { id: cb["id"].as_str().unwrap_or("").into(), name: cb["name"].as_str().unwrap_or("").into(), json: String::new() },
                );
            }
        }
        "content_block_delta" => {
            let d = &v["delta"];
            match d["type"].as_str() {
                Some("text_delta") => out.push(StreamEvent::TextDelta(d["text"].as_str().unwrap_or("").into())),
                Some("thinking_delta") => out.push(StreamEvent::ReasoningDelta(d["thinking"].as_str().unwrap_or("").into())),
                Some("input_json_delta") => {
                    if let Some(b) = blocks.get_mut(&v["index"].as_u64().unwrap_or(0)) {
                        b.json.push_str(d["partial_json"].as_str().unwrap_or(""));
                    }
                }
                _ => {}
            }
        }
        "content_block_stop" => {
            if let Some(b) = blocks.remove(&v["index"].as_u64().unwrap_or(0)) {
                out.push(StreamEvent::ToolCall(ToolCall { id: b.id, name: b.name, arguments: parse_arguments(&b.json) }));
            }
        }
        "message_delta" => {
            usage.output_tokens = v["usage"]["output_tokens"].as_u64().unwrap_or(usage.output_tokens);
            out.push(StreamEvent::Usage(*usage));
            if let Some(r) = v["delta"]["stop_reason"].as_str() {
                out.push(StreamEvent::Done { stop_reason: Some(r.into()) });
            }
        }
        "error" => anyhow::bail!("erro da Anthropic: {}", v["error"]),
        _ => {}
    }
    Ok(())
}

#[async_trait]
impl Provider for AnthropicProvider {
    fn name(&self) -> &str {
        "Anthropic"
    }

    async fn stream(&self, req: ChatRequest) -> anyhow::Result<EventStream> {
        if self.api_key.is_none() {
            anyhow::bail!("chave de API da Anthropic não configurada");
        }
        let resp = self.req(reqwest::Method::POST, "/v1/messages").json(&build_body(&req)).send().await?;
        if !resp.status().is_success() {
            return Err(http_error(resp).await);
        }
        let mut blocks = BTreeMap::new();
        let mut usage = Usage::default();
        let s = sse_stream(resp).flat_map(move |r| {
            let mut out = vec![];
            let res = r.and_then(|ev| {
                let v: Value = serde_json::from_str(&ev.data).unwrap_or(Value::Null);
                let name = ev.event.clone().or_else(|| v["type"].as_str().map(String::from)).unwrap_or_default();
                handle(&name, &v, &mut blocks, &mut usage, &mut out)
            });
            let items: Vec<anyhow::Result<StreamEvent>> = match res {
                Ok(()) => out.into_iter().map(Ok).collect(),
                Err(e) => vec![Err(e)],
            };
            futures::stream::iter(items)
        });
        Ok(Box::pin(s))
    }

    async fn list_models(&self) -> anyhow::Result<Vec<String>> {
        let resp = self.req(reqwest::Method::GET, "/v1/models").send().await?;
        if !resp.status().is_success() {
            return Err(http_error(resp).await);
        }
        let v: Value = resp.json().await?;
        Ok(v["data"].as_array().map(|a| a.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect()).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::serve;

    #[tokio::test]
    async fn streams_tool_use() {
        let body = [
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":7}}}",
            "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Vou ler\"}}",
            "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}",
            "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"tu1\",\"name\":\"read_file\",\"input\":{}}}",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"path\\\":\\\"x\\\"}\"}}",
            "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":1}",
            "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":12}}",
            "event: message_stop\ndata: {\"type\":\"message_stop\"}",
            "",
        ]
        .join("\n\n");
        let (url, h) = serve(body, "text/event-stream").await;
        let p = AnthropicProvider::new(&url, Some("key".into()));
        let call = ToolCall { id: "a".into(), name: "f".into(), arguments: json!({}) };
        let r = p
            .complete(ChatRequest {
                model: "claude".into(),
                messages: vec![
                    Message::system("sys"),
                    Message::user("oi"),
                    Message::assistant_with_tools("", vec![call.clone()]),
                    Message::tool_result(&call, "r1", false),
                ],
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(r.text, "Vou ler");
        assert_eq!(r.tool_calls[0].name, "read_file");
        assert_eq!(r.tool_calls[0].arguments["path"], "x");
        assert_eq!(r.usage, Usage { input_tokens: 7, output_tokens: 12 });
        let raw = h.await.unwrap();
        assert!(raw.contains("x-api-key: key"));
        assert!(raw.contains("\"system\":\"sys\""));
        assert!(raw.contains("tool_result"));
    }
}
