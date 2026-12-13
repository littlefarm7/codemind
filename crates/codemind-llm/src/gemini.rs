//! Google Gemini (`generativelanguage.googleapis.com`) provider.

use crate::sse::sse_stream;
use crate::types::*;
use crate::{http_client, http_error, EventStream, Provider};
use async_trait::async_trait;
use futures::StreamExt;
use serde_json::{json, Value};

pub struct GeminiProvider {
    base_url: String,
    api_key: Option<String>,
    client: reqwest::Client,
}

impl GeminiProvider {
    pub fn new(base_url: &str, api_key: Option<String>) -> Self {
        let base = if base_url.is_empty() { "https://generativelanguage.googleapis.com" } else { base_url };
        Self { base_url: base.trim_end_matches('/').to_string(), api_key, client: http_client() }
    }
}

/// Gemini accepts only a subset of JSON Schema: drop unsupported keys.
pub fn clean_schema(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .filter(|(k, _)| !matches!(k.as_str(), "$schema" | "additionalProperties" | "default" | "examples" | "$id"))
                .map(|(k, v)| (k.clone(), clean_schema(v)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(clean_schema).collect()),
        o => o.clone(),
    }
}

pub fn build_body(req: &ChatRequest) -> Value {
    let system: Vec<&str> = req.messages.iter().filter(|m| m.role == Role::System).map(|m| m.content.as_str()).collect();
    let mut contents: Vec<Value> = vec![];
    for m in req.messages.iter().filter(|m| m.role != Role::System) {
        let (role, parts) = match m.role {
            Role::User => ("user", vec![json!({"text": m.content})]),
            Role::Tool => (
                "user",
                vec![json!({"functionResponse": {"name": m.name.clone().unwrap_or_default(), "response": {"content": m.content, "is_error": m.is_error}}})],
            ),
            _ => {
                let mut p = vec![];
                if !m.content.is_empty() {
                    p.push(json!({"text": m.content}));
                }
                for c in &m.tool_calls {
                    p.push(json!({"functionCall": {"name": c.name, "args": c.arguments}}));
                }
                ("model", p)
            }
        };
        if let Some(last) = contents.last_mut() {
            if last["role"] == role {
                last["parts"].as_array_mut().unwrap().extend(parts);
                continue;
            }
        }
        contents.push(json!({"role": role, "parts": parts}));
    }
    let mut body = json!({"contents": contents, "generationConfig": {}});
    if !system.is_empty() {
        body["systemInstruction"] = json!({"parts": [{"text": system.join("\n\n")}]});
    }
    if !req.tools.is_empty() {
        body["tools"] = json!([{"functionDeclarations": req.tools.iter().map(|t| json!({
            "name": t.name, "description": t.description, "parameters": clean_schema(&t.parameters)
        })).collect::<Vec<_>>()}]);
    }
    if let Some(t) = req.temperature {
        body["generationConfig"]["temperature"] = json!(t);
    }
    if let Some(t) = req.top_p {
        body["generationConfig"]["topP"] = json!(t);
    }
    if let Some(t) = req.max_tokens {
        body["generationConfig"]["maxOutputTokens"] = json!(t);
    }
    body
}

fn handle(v: &Value, out: &mut Vec<StreamEvent>) {
    if let Some(u) = v.get("usageMetadata") {
        out.push(StreamEvent::Usage(Usage {
            input_tokens: u["promptTokenCount"].as_u64().unwrap_or(0),
            output_tokens: u["candidatesTokenCount"].as_u64().unwrap_or(0),
        }));
    }
    let Some(c) = v["candidates"].get(0) else { return };
    if let Some(parts) = c["content"]["parts"].as_array() {
        for p in parts {
            if let Some(t) = p["text"].as_str() {
                if p["thought"].as_bool() == Some(true) {
                    out.push(StreamEvent::ReasoningDelta(t.into()));
                } else {
                    out.push(StreamEvent::TextDelta(t.into()));
                }
            }
            if let Some(fc) = p.get("functionCall") {
                out.push(StreamEvent::ToolCall(ToolCall {
                    id: new_call_id(),
                    name: fc["name"].as_str().unwrap_or("").into(),
                    arguments: fc.get("args").cloned().unwrap_or(json!({})),
                }));
            }
        }
    }
    if let Some(r) = c["finishReason"].as_str() {
        out.push(StreamEvent::Done { stop_reason: Some(r.into()) });
    }
}

#[async_trait]
impl Provider for GeminiProvider {
    fn name(&self) -> &str {
        "Google Gemini"
    }

    async fn stream(&self, req: ChatRequest) -> anyhow::Result<EventStream> {
        let key = self.api_key.clone().ok_or_else(|| anyhow::anyhow!("chave de API do Gemini não configurada"))?;
        let url = format!("{}/v1beta/models/{}:streamGenerateContent?alt=sse", self.base_url, req.model);
        let resp = self.client.post(url).header("x-goog-api-key", key).json(&build_body(&req)).send().await?;
        if !resp.status().is_success() {
            return Err(http_error(resp).await);
        }
        let s = sse_stream(resp).flat_map(|r| {
            let items: Vec<anyhow::Result<StreamEvent>> = match r {
                Ok(ev) => {
                    let mut out = vec![];
                    if let Ok(v) = serde_json::from_str::<Value>(&ev.data) {
                        handle(&v, &mut out);
                    }
                    out.into_iter().map(Ok).collect()
                }
                Err(e) => vec![Err(e)],
            };
            futures::stream::iter(items)
        });
        Ok(Box::pin(s))
    }

    async fn list_models(&self) -> anyhow::Result<Vec<String>> {
        let key = self.api_key.clone().unwrap_or_default();
        let resp = self.client.get(format!("{}/v1beta/models", self.base_url)).header("x-goog-api-key", key).send().await?;
        if !resp.status().is_success() {
            return Err(http_error(resp).await);
        }
        let v: Value = resp.json().await?;
        Ok(v["models"]
            .as_array()
            .map(|a| a.iter().filter_map(|m| m["name"].as_str().map(|s| s.trim_start_matches("models/").to_string())).collect())
            .unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::serve;

    #[tokio::test]
    async fn streams_function_call() {
        let body = [
            r#"data: {"candidates":[{"content":{"parts":[{"text":"ok"}],"role":"model"}}]}"#,
            r#"data: {"candidates":[{"content":{"parts":[{"functionCall":{"name":"grep","args":{"pattern":"fn"}}}],"role":"model"},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":3,"candidatesTokenCount":4}}"#,
            "",
        ]
        .join("\n\n");
        let (url, h) = serve(body, "text/event-stream").await;
        let p = GeminiProvider::new(&url, Some("g".into()));
        let r = p
            .complete(ChatRequest {
                model: "gemini-x".into(),
                messages: vec![Message::user("hi")],
                tools: vec![ToolSpec { name: "grep".into(), description: "".into(), parameters: json!({"type":"object","additionalProperties":false}) }],
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(r.text, "ok");
        assert_eq!(r.tool_calls[0].arguments["pattern"], "fn");
        let raw = h.await.unwrap();
        assert!(raw.contains("/v1beta/models/gemini-x:streamGenerateContent?alt=sse"));
        assert!(!raw.contains("additionalProperties"));
    }
}
