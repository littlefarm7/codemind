//! Optional Ollama backend: detection, model listing, pull and delete.

use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const DEFAULT_URL: &str = "http://127.0.0.1:11434";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OllamaModel {
    pub name: String,
    pub size: u64,
}

pub struct Ollama {
    base: String,
}

impl Ollama {
    pub fn new(base: &str) -> Self {
        Self { base: base.trim_end_matches('/').trim_end_matches("/v1").to_string() }
    }

    pub async fn is_running(&self) -> bool {
        crate::http()
            .get(format!("{}/api/version", self.base))
            .timeout(std::time::Duration::from_secs(2))
            .send()
            .await
            .map(|r| r.status().is_success())
            .unwrap_or(false)
    }

    pub async fn list(&self) -> anyhow::Result<Vec<OllamaModel>> {
        let v: Value = crate::http().get(format!("{}/api/tags", self.base)).send().await?.json().await?;
        Ok(v["models"]
            .as_array()
            .map(|a| a.iter().map(|m| OllamaModel { name: m["name"].as_str().unwrap_or("").into(), size: m["size"].as_u64().unwrap_or(0) }).collect())
            .unwrap_or_default())
    }

    /// Pull a model, reporting (status, completed, total).
    pub async fn pull(&self, name: &str, on: impl Fn(String, u64, u64)) -> anyhow::Result<()> {
        let resp = crate::http().post(format!("{}/api/pull", self.base)).json(&json!({"model": name, "stream": true})).send().await?;
        if !resp.status().is_success() {
            anyhow::bail!("ollama pull falhou: HTTP {}", resp.status());
        }
        let mut s = resp.bytes_stream();
        let mut buf = String::new();
        while let Some(c) = s.next().await {
            buf.push_str(&String::from_utf8_lossy(&c?));
            while let Some(i) = buf.find('\n') {
                let line: String = buf.drain(..=i).collect();
                if let Ok(v) = serde_json::from_str::<Value>(line.trim()) {
                    if let Some(e) = v["error"].as_str() {
                        anyhow::bail!("ollama: {e}");
                    }
                    on(v["status"].as_str().unwrap_or("").into(), v["completed"].as_u64().unwrap_or(0), v["total"].as_u64().unwrap_or(0));
                }
            }
        }
        Ok(())
    }

    pub async fn delete(&self, name: &str) -> anyhow::Result<()> {
        let r = crate::http().delete(format!("{}/api/delete", self.base)).json(&json!({"model": name})).send().await?;
        if !r.status().is_success() {
            anyhow::bail!("ollama delete falhou: HTTP {}", r.status());
        }
        Ok(())
    }
}
