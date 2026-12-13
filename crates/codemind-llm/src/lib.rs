//! Provider-agnostic chat interface with streaming and tool calling.

pub mod anthropic;
pub mod gemini;
pub mod openai;
pub mod sse;
pub mod types;

pub use types::*;

use async_trait::async_trait;
use codemind_core::{ProviderConfig, ProviderKind};
use futures::stream::BoxStream;
use futures::StreamExt;

pub type EventStream = BoxStream<'static, anyhow::Result<StreamEvent>>;

#[async_trait]
pub trait Provider: Send + Sync {
    /// Human-readable provider name.
    fn name(&self) -> &str;
    /// Start a streaming chat completion.
    async fn stream(&self, req: ChatRequest) -> anyhow::Result<EventStream>;
    /// Models available from this provider (best effort).
    async fn list_models(&self) -> anyhow::Result<Vec<String>>;

    /// Convenience: run and collect the whole response.
    async fn complete(&self, req: ChatRequest) -> anyhow::Result<ChatResponse> {
        let mut s = self.stream(req).await?;
        let mut r = ChatResponse::default();
        while let Some(ev) = s.next().await {
            r.apply(&ev?);
        }
        Ok(r)
    }
}

pub(crate) fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(codemind_core::user_agent())
        .connect_timeout(std::time::Duration::from_secs(15))
        .build()
        .expect("http client")
}

/// Build a provider from configuration and an optional API key.
pub fn build_provider(cfg: &ProviderConfig, api_key: Option<String>) -> Box<dyn Provider> {
    match cfg.kind {
        ProviderKind::LlamaCpp | ProviderKind::Ollama | ProviderKind::OpenAiCompatible => {
            Box::new(openai::OpenAiProvider::new(&cfg.name, &cfg.base_url, api_key))
        }
        ProviderKind::Anthropic => Box::new(anthropic::AnthropicProvider::new(&cfg.base_url, api_key)),
        ProviderKind::Gemini => Box::new(gemini::GeminiProvider::new(&cfg.base_url, api_key)),
    }
}

/// Turn an HTTP error response into a readable error.
pub(crate) async fn http_error(resp: reqwest::Response) -> anyhow::Error {
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    let snippet: String = body.chars().take(500).collect();
    let hint = match status.as_u16() {
        401 | 403 => " (verifique a chave de API)",
        404 => " (verifique a URL base e o nome do modelo)",
        429 => " (limite de requisições atingido)",
        _ => "",
    };
    anyhow::anyhow!("HTTP {status}{hint}: {snippet}")
}

#[cfg(test)]
pub(crate) mod testserver {
    //! Tiny HTTP server that replies with a canned body, for provider tests.
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Returns base URL and a handle yielding the raw request received.
    pub async fn serve(body: String, content_type: &str) -> (String, tokio::task::JoinHandle<String>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let ct = content_type.to_string();
        let h = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                let n = sock.read(&mut buf).await.unwrap();
                req.extend_from_slice(&buf[..n]);
                let s = String::from_utf8_lossy(&req);
                if let Some(i) = s.find("\r\n\r\n") {
                    let len = s[..i]
                        .lines()
                        .find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                        .unwrap_or(0);
                    if req.len() >= i + 4 + len {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            let resp = format!("HTTP/1.1 200 OK\r\ncontent-type: {ct}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            sock.write_all(resp.as_bytes()).await.unwrap();
            String::from_utf8_lossy(&req).to_string()
        });
        (format!("http://{addr}"), h)
    }
}
