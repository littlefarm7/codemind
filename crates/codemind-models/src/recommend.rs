//! Choose context size, GPU offload and threads for a model on this machine,
//! and say honestly when it will not run well.

use crate::catalog::{catalog, CatalogEntry};
use crate::hardware::HardwareInfo;
use serde::{Deserialize, Serialize};

const MB: u64 = 1024 * 1024;
const OVERHEAD: u64 = 600 * MB;
const OS_RESERVE: u64 = 1024 * MB;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fit {
    /// Runs comfortably.
    Good,
    /// Runs, but slowly or with a small context.
    Tight,
    /// Does not fit in memory.
    TooLarge,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub fit: Fit,
    pub context: u32,
    /// -1 = all layers on GPU (llama.cpp accepts a large number), 0 = CPU only.
    pub gpu_layers: i32,
    pub threads: u32,
    pub est_memory: u64,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct ModelShape {
    pub size: u64,
    pub kv_per_token: Option<u64>,
    pub layers: Option<u64>,
    pub train_context: Option<u64>,
}

fn kv_guess(size: u64) -> u64 {
    (size / 60_000).clamp(32 * 1024, 256 * 1024)
}

pub fn plan(hw: &HardwareInfo, m: ModelShape, requested_ctx: u32) -> Plan {
    let kv = m.kv_per_token.unwrap_or_else(|| kv_guess(m.size));
    let layers = m.layers.unwrap_or(32).max(1);
    let gpu_budget = if hw.has_unified_memory() {
        hw.gpus.iter().map(|g| g.vram_total).max().unwrap_or(0)
    } else {
        hw.usable_vram().saturating_sub(500 * MB)
    };
    // Apple unified memory is shared: CPU budget is the same pool.
    let ram_budget = if hw.has_unified_memory() { 0 } else { hw.ram_available.max(hw.ram_total / 2).saturating_sub(OS_RESERVE) };
    let total_budget = gpu_budget + ram_budget;
    let max_ctx = m.train_context.unwrap_or(32768).min(131072) as u32;
    let need = |ctx: u32| m.size + kv * ctx as u64 + OVERHEAD;
    let mut notes = vec![];

    let candidates: Vec<u32> = if requested_ctx > 0 {
        vec![requested_ctx.min(max_ctx)]
    } else {
        [32768, 16384, 8192, 4096, 2048].into_iter().filter(|c| *c <= max_ctx).collect()
    };
    let ctx = candidates.iter().copied().find(|c| need(*c) <= total_budget);
    let Some(ctx) = ctx else {
        notes.push(format!(
            "O modelo precisa de cerca de {} e há aproximadamente {} disponíveis. Escolha um modelo menor ou uma quantização mais baixa.",
            crate::human_size(need(2048)),
            crate::human_size(total_budget)
        ));
        return Plan { fit: Fit::TooLarge, context: 2048, gpu_layers: 0, threads: hw.recommended_threads(), est_memory: need(2048), notes };
    };

    let gpu_layers = if gpu_budget == 0 {
        0
    } else if need(ctx) <= gpu_budget {
        -1
    } else {
        let free_for_weights = gpu_budget.saturating_sub(kv * ctx as u64 + OVERHEAD);
        ((free_for_weights as f64 / m.size as f64) * layers as f64).floor().max(0.0) as i32
    };

    let mut fit = Fit::Good;
    if gpu_budget == 0 {
        notes.push("Sem GPU compatível: execução só na CPU.".into());
        // Rough speed heuristic: big models on CPU are slow for agent loops.
        if m.size > 6 * 1024 * MB {
            fit = Fit::Tight;
            notes.push("Modelo grande para CPU: as respostas serão lentas. Um modelo de 3B a 7B tende a ser mais prático.".into());
        }
        if !hw.avx2 && cfg!(target_arch = "x86_64") {
            notes.push("CPU sem AVX2: desempenho reduzido.".into());
        }
    } else if gpu_layers >= 0 && (gpu_layers as u64) < layers {
        notes.push(format!("Descarregamento parcial na GPU ({gpu_layers} de {layers} camadas): velocidade intermediária."));
        if (gpu_layers as u64) < layers / 2 {
            fit = Fit::Tight;
        }
    }
    if ctx < 8192 {
        fit = Fit::Tight;
        notes.push(format!("Contexto de {ctx} tokens é pequeno para tarefas de agente; conversas serão compactadas com frequência."));
    }
    if need(ctx) as f64 > total_budget as f64 * 0.9 {
        fit = Fit::Tight;
        notes.push("Pouca folga de memória: feche outros programas pesados.".into());
    }
    Plan { fit, context: ctx, gpu_layers, threads: hw.recommended_threads(), est_memory: need(ctx), notes }
}

/// Catalog entries that fit this machine well, largest first.
pub fn suggestions(hw: &HardwareInfo) -> Vec<(CatalogEntry, Plan)> {
    let mut v: Vec<(CatalogEntry, Plan)> = catalog()
        .into_iter()
        .map(|e| {
            let p = plan(hw, ModelShape { size: e.approx_size, kv_per_token: None, layers: None, train_context: Some(e.context as u64) }, 0);
            (e, p)
        })
        .collect();
    v.sort_by(|a, b| b.0.approx_size.cmp(&a.0.approx_size));
    v.into_iter().filter(|(_, p)| p.fit == Fit::Good).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::{Gpu, GpuBackend};

    fn hw(ram_gb: u64, vram_gb: u64) -> HardwareInfo {
        HardwareInfo {
            os: "linux".into(),
            arch: "x86_64".into(),
            cpu_name: "x".into(),
            cores_physical: 8,
            cores_logical: 16,
            ram_total: ram_gb * 1024 * MB,
            ram_available: ram_gb * 1024 * MB * 3 / 4,
            gpus: if vram_gb > 0 {
                vec![Gpu { name: "g".into(), vendor: "NVIDIA".into(), vram_total: vram_gb * 1024 * MB, backend: GpuBackend::Cuda, unified: false }]
            } else {
                vec![]
            },
            avx2: true,
        }
    }

    fn shape(gb: f64) -> ModelShape {
        ModelShape { size: (gb * 1024.0) as u64 * MB, kv_per_token: Some(57 * 1024), layers: Some(28), train_context: Some(32768) }
    }

    #[test]
    fn small_machine_rejects_big_model() {
        let p = plan(&hw(8, 0), shape(18.5), 0);
        assert_eq!(p.fit, Fit::TooLarge);
        assert!(!p.notes.is_empty());
    }

    #[test]
    fn gpu_full_offload() {
        let p = plan(&hw(32, 12), shape(4.4), 0);
        assert_eq!(p.fit, Fit::Good);
        assert_eq!(p.gpu_layers, -1);
        assert!(p.context >= 16384);
    }

    #[test]
    fn partial_offload() {
        let p = plan(&hw(32, 6), shape(8.4), 0);
        assert!(p.gpu_layers > 0 && p.gpu_layers < 28, "{p:?}");
    }

    #[test]
    fn cpu_only_and_suggestions() {
        let p = plan(&hw(16, 0), shape(4.4), 0);
        assert_eq!(p.gpu_layers, 0);
        assert_ne!(p.fit, Fit::TooLarge);
        let s = suggestions(&hw(8, 0));
        assert!(!s.is_empty());
        assert!(s.iter().all(|(e, _)| e.approx_size < 6 * 1024 * MB));
    }
}
