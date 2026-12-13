//! Curated catalog of GGUF models suited to coding agents.
//!
//! Sizes are approximate (used for planning before download). The exact size
//! and SHA-256 are read from the Hugging Face API at download time.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub repo: &'static str,
    pub file: &'static str,
    pub params: &'static str,
    pub quant: &'static str,
    /// Approximate file size in bytes.
    pub approx_size: u64,
    pub context: u32,
    pub description: &'static str,
    pub license: &'static str,
    /// Supports native tool calling through llama.cpp `--jinja`.
    pub tools: bool,
}

const GB: f64 = 1024.0 * 1024.0 * 1024.0;
const fn gb(x: f64) -> u64 {
    (x * GB) as u64
}

pub fn catalog() -> Vec<CatalogEntry> {
    vec![
        CatalogEntry {
            id: "qwen2.5-coder-1.5b",
            name: "Qwen2.5-Coder 1.5B Instruct",
            repo: "bartowski/Qwen2.5-Coder-1.5B-Instruct-GGUF",
            file: "Qwen2.5-Coder-1.5B-Instruct-Q4_K_M.gguf",
            params: "1.5B",
            quant: "Q4_K_M",
            approx_size: gb(1.0),
            context: 32768,
            description: "Muito leve. Para computadores modestos; bom para explicar e completar código, limitado em tarefas longas.",
            license: "Apache-2.0",
            tools: true,
        },
        CatalogEntry {
            id: "qwen2.5-coder-3b",
            name: "Qwen2.5-Coder 3B Instruct",
            repo: "bartowski/Qwen2.5-Coder-3B-Instruct-GGUF",
            file: "Qwen2.5-Coder-3B-Instruct-Q4_K_M.gguf",
            params: "3B",
            quant: "Q4_K_M",
            approx_size: gb(1.9),
            context: 32768,
            description: "Leve, roda bem só com CPU e 8 GB de RAM.",
            license: "Qwen Research",
            tools: true,
        },
        CatalogEntry {
            id: "qwen2.5-coder-7b",
            name: "Qwen2.5-Coder 7B Instruct",
            repo: "bartowski/Qwen2.5-Coder-7B-Instruct-GGUF",
            file: "Qwen2.5-Coder-7B-Instruct-Q4_K_M.gguf",
            params: "7B",
            quant: "Q4_K_M",
            approx_size: gb(4.4),
            context: 32768,
            description: "Equilíbrio entre qualidade e velocidade. Recomendado com 16 GB de RAM ou GPU de 6 GB+.",
            license: "Apache-2.0",
            tools: true,
        },
        CatalogEntry {
            id: "qwen2.5-coder-14b",
            name: "Qwen2.5-Coder 14B Instruct",
            repo: "bartowski/Qwen2.5-Coder-14B-Instruct-GGUF",
            file: "Qwen2.5-Coder-14B-Instruct-Q4_K_M.gguf",
            params: "14B",
            quant: "Q4_K_M",
            approx_size: gb(8.4),
            context: 32768,
            description: "Boa qualidade para tarefas de agente. Ideal com GPU de 12 GB+ ou 32 GB de RAM.",
            license: "Apache-2.0",
            tools: true,
        },
        CatalogEntry {
            id: "qwen2.5-coder-32b",
            name: "Qwen2.5-Coder 32B Instruct",
            repo: "bartowski/Qwen2.5-Coder-32B-Instruct-GGUF",
            file: "Qwen2.5-Coder-32B-Instruct-Q4_K_M.gguf",
            params: "32B",
            quant: "Q4_K_M",
            approx_size: gb(18.5),
            context: 32768,
            description: "Alta qualidade. Requer GPU de 24 GB ou muita RAM (lento em CPU).",
            license: "Apache-2.0",
            tools: true,
        },
        CatalogEntry {
            id: "qwen3-4b",
            name: "Qwen3 4B",
            repo: "Qwen/Qwen3-4B-GGUF",
            file: "Qwen3-4B-Q4_K_M.gguf",
            params: "4B",
            quant: "Q4_K_M",
            approx_size: gb(2.3),
            context: 32768,
            description: "Modelo geral compacto com raciocínio e boa chamada de ferramentas.",
            license: "Apache-2.0",
            tools: true,
        },
        CatalogEntry {
            id: "qwen3-8b",
            name: "Qwen3 8B",
            repo: "Qwen/Qwen3-8B-GGUF",
            file: "Qwen3-8B-Q4_K_M.gguf",
            params: "8B",
            quant: "Q4_K_M",
            approx_size: gb(4.7),
            context: 32768,
            description: "Modelo geral com raciocínio; bom agente com GPU de 8 GB ou 16 GB de RAM.",
            license: "Apache-2.0",
            tools: true,
        },
        CatalogEntry {
            id: "llama-3.2-3b",
            name: "Llama 3.2 3B Instruct",
            repo: "bartowski/Llama-3.2-3B-Instruct-GGUF",
            file: "Llama-3.2-3B-Instruct-Q4_K_M.gguf",
            params: "3B",
            quant: "Q4_K_M",
            approx_size: gb(1.9),
            context: 131072,
            description: "Modelo geral leve da Meta.",
            license: "Llama 3.2 Community",
            tools: true,
        },
        CatalogEntry {
            id: "deepseek-coder-v2-lite",
            name: "DeepSeek-Coder-V2 Lite Instruct (16B MoE)",
            repo: "bartowski/DeepSeek-Coder-V2-Lite-Instruct-GGUF",
            file: "DeepSeek-Coder-V2-Lite-Instruct-Q4_K_M.gguf",
            params: "16B (2.4B ativos)",
            quant: "Q4_K_M",
            approx_size: gb(9.7),
            context: 32768,
            description: "MoE: rápido para o tamanho; precisa de bastante memória.",
            license: "DeepSeek License",
            tools: false,
        },
    ]
}

pub fn find(id: &str) -> Option<CatalogEntry> {
    catalog().into_iter().find(|e| e.id == id || e.file == id)
}
