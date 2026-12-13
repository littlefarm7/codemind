//! Local model management.

pub mod catalog;
pub mod download;
pub mod gguf;
pub mod hardware;
pub mod hf;
pub mod ollama;
pub mod recommend;
pub mod registry;
pub mod runtime;

pub use hardware::{HardwareInfo, SystemMonitor};
pub use registry::{LocalModel, ModelRegistry};

pub(crate) fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(codemind_core::user_agent())
        .connect_timeout(std::time::Duration::from_secs(20))
        .build()
        .expect("http client")
}

/// Human-readable byte size.
pub fn human_size(b: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{b} B")
    } else {
        format!("{v:.1} {}", U[i])
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sizes() {
        assert_eq!(super::human_size(512), "512 B");
        assert_eq!(super::human_size(1536), "1.5 KB");
        assert_eq!(super::human_size(4_700_000_000), "4.4 GB");
    }
}
