//! OpenAI-compatible `/chat/completions` provider.
//!
//! Used for the built-in llama.cpp server, Ollama (`/v1`), OpenAI, DeepSeek,
//! OpenRouter, Groq, LM Studio, vLLM and others.

use crate::sse::sse_stream;
use crate::{http_client, http_error, parse_arguments, EventStream, Provider};
use crate::types::*;
use async_trait::async_trait;
use futures::StreamExt;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub struct OpenAiProvider {
    name: String,
    base_url: String,
    api_key: Option<String>,
    client: reqwest::Client,
}

impl OpenAiProvider {
    pub fn new(name: &str, base_url: &str, api_key: Option<String>) -> Self {
        Self {
            name: name.to_string(),
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key,
            client: http_client(),
        }
    }

    fn req(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let mut r = self.client.request(method, format!("{}{}", self.base_url, path));
        if let Some(k) = &self.api_key {
            r = r.bearer_auth(k);
        }
        r
    }
}

pub fn to_wire_messages(msgs: &[Message]) -> Vec<Value> {
    msgs.iter()
        .map(|m| match m.role {
            Role::Tool => json!({
                "role": "tool",
                "tool_call_id": m.tool_call_id,
                "content": m.content,
            }),
            Role::Assistant if !m.tool_calls.is_empty() => json!({
                "role": "assistant",
                "content": if m.content.is_empty() { Value::Null } else { Value::String(m.content.clone()) },
                "tool_calls": m.tool_calls.iter().map(|c| json!({
                    "id": c.id,
                    "type": "function",
                    "function": {"name": c.name, "arguments": c.arguments.to_string()},
                })).collect::<Vec<_>>(),
            }),
            role => json!({"role": role, "content": m.content}),
        })
        .collect()
}

pub fn build_body(req: &ChatRequest) -> Value {
    let mut body = json!({
        "model": req.model,
        "messages": to_wire_messages(&req.messages),
        "stream": true,
    });
    if !req.tools.is_empty() {
        body["tools"] = req
            .tools
            .iter()
            .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.parameters}}))
            .collect();
    }
    if let Some(t) = req.temperature {
        body["temperature"] = json!(t);
    }
    if let Some(t) = req.top_p {
        body["top_p"] = json!(t);
    }
    if let Some(t) = req.max_tokens {
        body["max_tokens"] = json!(t);
    }
    body
}

#[derive(Default)]
struct PartialCall {
    id: String,
    name: String,
    args: String,
}

/// Convert one decoded chunk into events, accumulating tool calls.
fn handle_chunk(v: &Value, calls: &mut BTreeMap<u64, PartialCall>, out: &mut Vec<StreamEvent>) {
    if let Some(u) = v.get("usage").filter(|u| !u.is_null()) {
        out.push(StreamEvent::Usage(Usage {
            input_tokens: u["prompt_tokens"].as_u64().unwrap_or(0),
            output_tokens: u["completion_tokens"].as_u64().unwrap_or(0),
        }));
    }
    let Some(choice) = v["choices"].get(0) else { return };
    let delta = &choice["delta"];
    if let Some(t) = delta["reasoning_content"].as_str().or(delta["reasoning"].as_str()) {
        if !t.is_empty() {
            out.push(StreamEvent::ReasoningDelta(t.to_string()));
        }
    }
    if let Some(t) = delta["content"].as_str() {
        if !t.is_empty() {
            out.push(StreamEvent::TextDelta(t.to_string()));
        }
    }
    if let Some(tcs) = delta["tool_calls"].as_array() {
        for (i, tc) in tcs.iter().enumerate() {
            let idx = tc["index"].as_u64().unwrap_or(i as u64);
            let p = calls.entry(idx).or_default();
            if let Some(id) = tc["id"].as_str() {
                if !id.is_empty() {
                    p.id = id.to_string();
                }
            }
            if let Some(n) = tc["function"]["name"].as_str() {
                p.name.push_str(n);
            }
            match &tc["function"]["arguments"] {
                Value::String(a) => p.args.push_str(a),
                Value::Object(_) => p.args = tc["function"]["arguments"].to_string(),
                _ => {}
            }
        }
    }
    if let Some(reason) = choice["finish_reason"].as_str() {
        flush_calls(calls, out);
        out.push(StreamEvent::Done { stop_reason: Some(reason.to_string()) });
    }
}

fn flush_calls(calls: &mut BTreeMap<u64, PartialCall>, out: &mut Vec<StreamEvent>) {
    for (_, p) in std::mem::take(calls) {
        if p.name.is_empty() {
            continue;
        }
        out.push(StreamEvent::ToolCall(ToolCall {
            id: if p.id.is_empty() { new_call_id() } else { p.id },
            name: p.name,
            arguments: parse_arguments(&p.args),
        }));
    }
}

#[async_trait]
impl Provider for OpenAiProvider {
    fn name(&self) -> &str {
        &self.name
    }

    async fn stream(&self, req: ChatRequest) -> anyhow::Result<EventStream> {
        let body = build_body(&req);
        let resp = self
            .req(reqwest::Method::POST, "/chat/completions")
            .json(&body)
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("não foi possível conectar a {}: {e}", self.base_url))?;
        if !resp.status().is_success() {
            return Err(http_error(resp).await);
        }
        let events = sse_stream(resp);
        let s = futures::stream::unfold(
            (Box::pin(events), BTreeMap::<u64, PartialCall>::new(), false),
            |(mut events, mut calls, mut done)| async move {
                if done {
                    return None;
                }
                loop {
                    match events.next().await {
                        Some(Ok(ev)) => {
                            if ev.data.trim() == "[DONE]" {
                                let mut out = vec![];
                                flush_calls(&mut calls, &mut out);
                                done = true;
                                return Some((Ok(out), (events, calls, done)));
                            }
                            let v: Value = match serde_json::from_str(&ev.data) {
                                Ok(v) => v,
                                Err(_) => continue,
                            };
                            if let Some(err) = v.get("error") {
                                done = true;
                                return Some((Err(anyhow::anyhow!("erro do provedor: {err}")), (events, calls, done)));
                            }
                            let mut out = vec![];
                            handle_chunk(&v, &mut calls, &mut out);
                            if !out.is_empty() {
                                return Some((Ok(out), (events, calls, done)));
                            }
                        }
                        Some(Err(e)) => {
                            done = true;
                            return Some((Err(e), (events, calls, done)));
                        }
                        None => {
                            let mut out = vec![];
                            flush_calls(&mut calls, &mut out);
                            done = true;
                            return Some((Ok(out), (events, calls, done)));
                        }
                    }
                }
            },
        )
        .flat_map(|r: anyhow::Result<Vec<StreamEvent>>| {
            futures::stream::iter(match r {
                Ok(v) => v.into_iter().map(Ok).collect::<Vec<_>>(),
                Err(e) => vec![Err(e)],
            })
        });
        Ok(Box::pin(s))
    }

    async fn list_models(&self) -> anyhow::Result<Vec<String>> {
        let resp = self.req(reqwest::Method::GET, "/models").send().await?;
        if !resp.status().is_success() {
            return Err(http_error(resp).await);
        }
        let v: Value = resp.json().await?;
        Ok(v["data"]
            .as_array()
            .map(|a| a.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect())
            .unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::serve;

    #[tokio::test]
    async fn streams_text_and_tool_calls() {
        let body = [
            r#"data: {"choices":[{"delta":{"content":"Olá"}}]}"#,
            r#"data: {"choices":[{"delta":{"content":" mundo"}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"read_file","arguments":"{\"pa"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"th\":\"a.rs\"}"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":10,"completion_tokens":5}}"#,
            "data: [DONE]",
            "",
        ]
        .join("\n\n");
        let (url, h) = serve(body, "text/event-stream").await;
        let p = OpenAiProvider::new("t", &url, Some("k".into()));
        let r = p
            .complete(ChatRequest {
                model: "m".into(),
                messages: vec![Message::user("oi")],
                tools: vec![ToolSpec { name: "read_file".into(), description: "d".into(), parameters: json!({"type":"object"}) }],
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(r.text, "Olá mundo");
        assert_eq!(r.tool_calls.len(), 1);
        assert_eq!(r.tool_calls[0].id, "c1");
        assert_eq!(r.tool_calls[0].arguments["path"], "a.rs");
        assert_eq!(r.usage.input_tokens, 10);
        assert_eq!(r.stop_reason.as_deref(), Some("tool_calls"));
        let raw = h.await.unwrap();
        assert!(raw.contains("POST /chat/completions"));
        assert!(raw.to_lowercase().contains("authorization: bearer k"));
        assert!(raw.contains("\"tools\""));
    }

    #[test]
    fn wire_format_roundtrip() {
        let call = ToolCall { id: "x".into(), name: "f".into(), arguments: json!({"a":1}) };
        let msgs = vec![Message::assistant_with_tools("", vec![call.clone()]), Message::tool_result(&call, "ok", false)];
        let w = to_wire_messages(&msgs);
        assert_eq!(w[0]["tool_calls"][0]["function"]["arguments"], "{\"a\":1}");
        assert_eq!(w[1]["tool_call_id"], "x");
    }
}
