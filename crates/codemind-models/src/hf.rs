//! Hugging Face Hub: model search and GGUF file listing.
//!
//! The endpoint can be changed with `HF_ENDPOINT` (mirrors).

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub fn endpoint() -> String {
    std::env::var("HF_ENDPOINT").unwrap_or_else(|_| "https://huggingface.co".into()).trim_end_matches('/').to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HfModel {
    pub id: String,
    pub downloads: u64,
    pub likes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HfFile {
    pub path: String,
    pub size: u64,
    pub sha256: Option<String>,
}

pub async fn search_at(base: &str, query: &str, limit: u32) -> anyhow::Result<Vec<HfModel>> {
    let url = format!("{base}/api/models");
    let resp = crate::http()
        .get(url)
        .query(&[("search", query), ("filter", "gguf"), ("sort", "downloads"), ("direction", "-1"), ("limit", &limit.to_string())])
        .send()
        .await?;
    if !resp.status().is_success() {
        anyhow::bail!("busca no Hugging Face falhou: HTTP {}", resp.status());
    }
    let v: Vec<Value> = resp.json().await?;
    Ok(v.iter()
        .filter_map(|m| {
            Some(HfModel {
                id: m["id"].as_str().or(m["modelId"].as_str())?.to_string(),
                downloads: m["downloads"].as_u64().unwrap_or(0),
                likes: m["likes"].as_u64().unwrap_or(0),
            })
        })
        .collect())
}

pub async fn search(query: &str, limit: u32) -> anyhow::Result<Vec<HfModel>> {
    search_at(&endpoint(), query, limit).await
}

pub async fn gguf_files_at(base: &str, repo: &str) -> anyhow::Result<Vec<HfFile>> {
    let url = format!("{base}/api/models/{repo}/tree/main?recursive=true");
    let resp = crate::http().get(url).send().await?;
    if !resp.status().is_success() {
        anyhow::bail!("não foi possível listar arquivos de {repo}: HTTP {}", resp.status());
    }
    let v: Vec<Value> = resp.json().await?;
    let mut files: Vec<HfFile> = v
        .iter()
        .filter(|f| f["type"] == "file")
        .filter_map(|f| {
            let path = f["path"].as_str()?.to_string();
            if !path.to_lowercase().ends_with(".gguf") {
                return None;
            }
            Some(HfFile {
                size: f["lfs"]["size"].as_u64().or(f["size"].as_u64()).unwrap_or(0),
                sha256: f["lfs"]["oid"].as_str().map(String::from),
                path,
            })
        })
        .collect();
    files.sort_by_key(|f| f.size);
    Ok(files)
}

pub async fn gguf_files(repo: &str) -> anyhow::Result<Vec<HfFile>> {
    gguf_files_at(&endpoint(), repo).await
}

pub fn file_url(repo: &str, file: &str) -> String {
    format!("{}/{repo}/resolve/main/{file}", endpoint())
}

/// Guess the quantization label from a file name, e.g. `Q4_K_M`.
pub fn quant_from_name(name: &str) -> Option<String> {
    let up = name.to_uppercase();
    let re = ["IQ1_S", "IQ2_XXS", "IQ2_XS", "IQ2_M", "IQ3_XXS", "IQ3_S", "IQ3_M", "IQ4_XS", "IQ4_NL", "Q2_K", "Q3_K_S", "Q3_K_M", "Q3_K_L", "Q4_0", "Q4_1", "Q4_K_S", "Q4_K_M", "Q5_0", "Q5_1", "Q5_K_S", "Q5_K_M", "Q6_K", "Q8_0", "BF16", "F16", "F32"];
    re.iter().filter(|q| up.contains(*q)).max_by_key(|q| q.len()).map(|q| q.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quant_names() {
        assert_eq!(quant_from_name("Qwen2.5-Coder-7B-Instruct-Q4_K_M.gguf").as_deref(), Some("Q4_K_M"));
        assert_eq!(quant_from_name("model-iq4_xs.gguf").as_deref(), Some("IQ4_XS"));
        assert_eq!(quant_from_name("model.gguf"), None);
    }
}
