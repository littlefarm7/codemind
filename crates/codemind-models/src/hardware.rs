//! Hardware detection (CPU, RAM, GPU/VRAM) and live resource monitoring.

use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GpuBackend {
    Cuda,
    Rocm,
    Metal,
    Vulkan,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gpu {
    pub name: String,
    pub vendor: String,
    /// Dedicated memory in bytes (0 when unknown).
    pub vram_total: u64,
    pub backend: GpuBackend,
    /// Unified memory (Apple Silicon): GPU shares system RAM.
    pub unified: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HardwareInfo {
    pub os: String,
    pub arch: String,
    pub cpu_name: String,
    pub cores_physical: usize,
    pub cores_logical: usize,
    pub ram_total: u64,
    pub ram_available: u64,
    pub gpus: Vec<Gpu>,
    /// CPU supports AVX2 (relevant for llama.cpp CPU speed on x86).
    pub avx2: bool,
}

impl HardwareInfo {
    pub fn detect() -> Self {
        let mut sys = sysinfo::System::new();
        sys.refresh_memory();
        sys.refresh_cpu_all();
        let cpu_name = sys.cpus().first().map(|c| c.brand().trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "CPU".into());
        let logical = sys.cpus().len().max(1);
        let physical = sysinfo::System::physical_core_count().unwrap_or(logical).max(1);
        let mut gpus = detect_nvidia();
        if gpus.is_empty() {
            gpus.extend(detect_platform_gpus(&cpu_name, sys.total_memory()));
        }
        Self {
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            cpu_name,
            cores_physical: physical,
            cores_logical: logical,
            ram_total: sys.total_memory(),
            ram_available: sys.available_memory(),
            gpus,
            avx2: has_avx2(),
        }
    }

    /// Best GPU memory usable for offloading (0 if none).
    pub fn usable_vram(&self) -> u64 {
        self.gpus.iter().filter(|g| !g.unified).map(|g| g.vram_total).max().unwrap_or(0)
    }

    pub fn has_unified_memory(&self) -> bool {
        self.gpus.iter().any(|g| g.unified)
    }

    pub fn best_backend(&self) -> Option<GpuBackend> {
        self.gpus.first().map(|g| g.backend)
    }

    /// Recommended llama.cpp thread count: physical cores, leaving one free on big CPUs.
    pub fn recommended_threads(&self) -> u32 {
        let p = self.cores_physical as u32;
        if p > 4 {
            p - 1
        } else {
            p.max(1)
        }
    }
}

fn has_avx2() -> bool {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        std::is_x86_feature_detected!("avx2")
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        false
    }
}

fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Parse `nvidia-smi --query-gpu=name,memory.total --format=csv,noheader,nounits`.
pub fn parse_nvidia_smi(text: &str) -> Vec<Gpu> {
    text.lines()
        .filter_map(|l| {
            let mut p = l.split(',').map(|s| s.trim());
            let name = p.next()?.to_string();
            let mib: u64 = p.next()?.parse().ok()?;
            Some(Gpu { name, vendor: "NVIDIA".into(), vram_total: mib * 1024 * 1024, backend: GpuBackend::Cuda, unified: false })
        })
        .collect()
}

fn detect_nvidia() -> Vec<Gpu> {
    run("nvidia-smi", &["--query-gpu=name,memory.total", "--format=csv,noheader,nounits"]).map(|t| parse_nvidia_smi(&t)).unwrap_or_default()
}

#[allow(unused_variables)]
fn detect_platform_gpus(cpu_name: &str, ram_total: u64) -> Vec<Gpu> {
    let mut v = vec![];
    #[cfg(target_os = "macos")]
    {
        if cfg!(target_arch = "aarch64") || cpu_name.contains("Apple") {
            // Metal can use roughly 2/3–3/4 of unified memory.
            v.push(Gpu { name: cpu_name.to_string(), vendor: "Apple".into(), vram_total: ram_total * 2 / 3, backend: GpuBackend::Metal, unified: true });
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if !name.starts_with("card") || name.contains('-') {
                    continue;
                }
                let dev = e.path().join("device");
                let vendor_id = std::fs::read_to_string(dev.join("vendor")).unwrap_or_default();
                let vram: u64 = std::fs::read_to_string(dev.join("mem_info_vram_total")).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
                let (vendor, backend) = match vendor_id.trim() {
                    "0x1002" => ("AMD", GpuBackend::Rocm),
                    "0x8086" => ("Intel", GpuBackend::Vulkan),
                    "0x10de" => ("NVIDIA", GpuBackend::Vulkan),
                    _ => continue,
                };
                // Integrated GPUs report tiny or no VRAM: they are not useful for offloading.
                if vram < 1024 * 1024 * 1024 {
                    continue;
                }
                v.push(Gpu { name: format!("{vendor} GPU ({name})"), vendor: vendor.into(), vram_total: vram, backend, unified: false });
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(t) =
            run("powershell.exe", &["-NoProfile", "-Command", "Get-CimInstance Win32_VideoController | ForEach-Object { \"$($_.Name)|$($_.AdapterRAM)\" }"])
        {
            for l in t.lines() {
                if let Some((n, r)) = l.split_once('|') {
                    let ram: u64 = r.trim().parse().unwrap_or(0);
                    let lower = n.to_lowercase();
                    let vendor = if lower.contains("amd") || lower.contains("radeon") {
                        "AMD"
                    } else if lower.contains("intel") {
                        "Intel"
                    } else {
                        "Other"
                    };
                    if ram >= 1024 * 1024 * 1024 {
                        // AdapterRAM is capped at 4 GB by WMI; treat as lower bound.
                        v.push(Gpu { name: n.trim().into(), vendor: vendor.into(), vram_total: ram, backend: GpuBackend::Vulkan, unified: false });
                    }
                }
            }
        }
    }
    v
}

/// Live usage snapshot.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub cpu_percent: f32,
    pub ram_used: u64,
    pub ram_total: u64,
    pub gpu_percent: Option<f32>,
    pub vram_used: Option<u64>,
}

pub struct SystemMonitor {
    sys: sysinfo::System,
    nvidia: bool,
}

impl Default for SystemMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemMonitor {
    pub fn new() -> Self {
        let mut sys = sysinfo::System::new();
        sys.refresh_cpu_usage();
        let nvidia = run("nvidia-smi", &["-L"]).is_some();
        Self { sys, nvidia }
    }

    /// Call periodically (≥ 1s apart for meaningful CPU numbers).
    pub fn sample(&mut self) -> Usage {
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        let mut u =
            Usage { cpu_percent: self.sys.global_cpu_usage(), ram_used: self.sys.used_memory(), ram_total: self.sys.total_memory(), ..Default::default() };
        if self.nvidia {
            if let Some(t) = run("nvidia-smi", &["--query-gpu=utilization.gpu,memory.used", "--format=csv,noheader,nounits"]) {
                if let Some(l) = t.lines().next() {
                    let mut p = l.split(',').map(|s| s.trim());
                    u.gpu_percent = p.next().and_then(|x| x.parse().ok());
                    u.vram_used = p.next().and_then(|x| x.parse::<u64>().ok()).map(|m| m * 1024 * 1024);
                }
            }
        }
        u
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_nvidia() {
        let g = parse_nvidia_smi("NVIDIA GeForce RTX 3060, 12288\nTesla T4, 15360\n");
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].vram_total, 12288 * 1024 * 1024);
    }
    #[test]
    fn detect_runs() {
        let h = HardwareInfo::detect();
        assert!(h.ram_total > 0 && h.cores_logical > 0);
        assert!(h.recommended_threads() >= 1);
        let mut m = SystemMonitor::new();
        assert!(m.sample().ram_total > 0);
    }
}
