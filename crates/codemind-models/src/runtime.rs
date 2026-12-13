//! Built-in llama.cpp runtime.
//!
//! CodeMind runs the official `llama-server` binary from llama.cpp as a child
//! process and talks to its OpenAI-compatible API. The binary is found in this
//! order: `CODEMIND_LLAMA_SERVER`, next to the CodeMind executable (bundled
//! builds), the runtimes directory (downloaded on demand), and `PATH`.
//! Nothing has to be installed by the user, and Ollama is not required.

use crate::hardware::{GpuBackend, HardwareInfo};
use codemind_core::platform::{exe_name, make_executable, which};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, BufReader};

pub const REPO: &str = "ggml-org/llama.cpp";

pub fn find_server(runtimes_dir: &Path) -> Option<PathBuf> {
    let exe = exe_name("llama-server");
    if let Ok(p) = std::env::var("CODEMIND_LLAMA_SERVER") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(me) = std::env::current_exe() {
        if let Some(dir) = me.parent() {
            for cand in [dir.join(&exe), dir.join("llama").join(&exe), dir.join("../lib/codemind/llama").join(&exe)] {
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    let installed = runtimes_dir.join("llama.cpp");
    if let Some(p) = find_file(&installed, &exe, 4) {
        return Some(p);
    }
    which("llama-server")
}

fn find_file(dir: &Path, name: &str, depth: usize) -> Option<PathBuf> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut dirs = vec![];
    for e in rd.flatten() {
        let p = e.path();
        if p.is_file() && p.file_name().is_some_and(|n| n == name) {
            return Some(p);
        }
        if p.is_dir() {
            dirs.push(p);
        }
    }
    if depth == 0 {
        return None;
    }
    dirs.into_iter().find_map(|d| find_file(&d, name, depth - 1))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleaseAsset {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Release {
    pub tag: String,
    pub assets: Vec<ReleaseAsset>,
}

pub fn parse_release(v: &Value) -> Release {
    Release {
        tag: v["tag_name"].as_str().unwrap_or("").to_string(),
        assets: v["assets"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|x| ReleaseAsset {
                        name: x["name"].as_str().unwrap_or("").into(),
                        url: x["browser_download_url"].as_str().unwrap_or("").into(),
                        size: x["size"].as_u64().unwrap_or(0),
                        sha256: x["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).map(String::from),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

pub async fn latest_release(api_base: &str) -> anyhow::Result<Release> {
    let resp = crate::http().get(format!("{api_base}/repos/{REPO}/releases/latest")).header("Accept", "application/vnd.github+json").send().await?;
    if !resp.status().is_success() {
        anyhow::bail!("não foi possível consultar a versão do llama.cpp: HTTP {}", resp.status());
    }
    Ok(parse_release(&resp.json().await?))
}

/// Pick the asset(s) for this OS/arch/GPU. Windows GPU backends are plugins
/// installed on top of the CPU package, so up to two assets are returned.
pub fn select_assets(rel: &Release, os: &str, arch: &str, gpu: Option<GpuBackend>) -> Vec<ReleaseAsset> {
    let arch_tag = match arch {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    let find = |suffix: &str| rel.assets.iter().find(|a| a.name.ends_with(suffix) && !a.name.starts_with("cudart")).cloned();
    match os {
        "linux" => {
            let gpu_pkg = if gpu.is_some() { find(&format!("bin-ubuntu-vulkan-{arch_tag}.tar.gz")) } else { None };
            gpu_pkg.or_else(|| find(&format!("bin-ubuntu-{arch_tag}.tar.gz"))).into_iter().collect()
        }
        "macos" => find(&format!("bin-macos-{arch_tag}.tar.gz")).into_iter().collect(),
        "windows" => {
            let mut v: Vec<ReleaseAsset> = find(&format!("bin-win-cpu-{arch_tag}.zip")).into_iter().collect();
            if gpu.is_some() {
                v.extend(find(&format!("bin-win-vulkan-{arch_tag}.zip")));
            }
            v
        }
        _ => vec![],
    }
}

/// Extract a `.zip` or `.tar.gz` archive into `dest`.
pub fn extract(archive: &Path, dest: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dest)?;
    let name = archive.to_string_lossy().to_lowercase();
    if name.ends_with(".zip") {
        let f = std::fs::File::open(archive)?;
        let mut z = zip::ZipArchive::new(f)?;
        for i in 0..z.len() {
            let mut entry = z.by_index(i)?;
            let Some(rel) = entry.enclosed_name() else { continue };
            let out = dest.join(rel);
            if entry.is_dir() {
                std::fs::create_dir_all(&out)?;
            } else {
                if let Some(p) = out.parent() {
                    std::fs::create_dir_all(p)?;
                }
                let mut o = std::fs::File::create(&out)?;
                std::io::copy(&mut entry, &mut o)?;
            }
        }
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        let f = std::fs::File::open(archive)?;
        let mut t = tar::Archive::new(flate2::read::GzDecoder::new(f));
        // `unpack` rejects paths escaping `dest`.
        t.unpack(dest)?;
    } else {
        anyhow::bail!("formato de arquivo não suportado: {}", archive.display());
    }
    Ok(())
}

/// Download and install `llama-server` for this machine. Returns its path.
pub async fn install(
    runtimes_dir: &Path,
    hw: &HardwareInfo,
    api_base: &str,
    on_progress: impl Fn(String, crate::download::Progress) + Send + Sync,
    cancel: tokio_util::sync::CancellationToken,
) -> anyhow::Result<PathBuf> {
    let rel = latest_release(api_base).await?;
    let assets = select_assets(&rel, &hw.os, &hw.arch, hw.best_backend());
    if assets.is_empty() {
        anyhow::bail!("não há binário oficial do llama.cpp para {} {}; instale `llama-server` manualmente e defina CODEMIND_LLAMA_SERVER", hw.os, hw.arch);
    }
    let base = runtimes_dir.join("llama.cpp");
    let target = base.join(&rel.tag);
    let dl = runtimes_dir.join("downloads");
    for a in &assets {
        let file = dl.join(&a.name);
        let name = a.name.clone();
        crate::download::download(&a.url, &file, a.sha256.as_deref(), |p| on_progress(name.clone(), p), cancel.clone()).await?;
        let (f2, t2) = (file.clone(), target.clone());
        tokio::task::spawn_blocking(move || extract(&f2, &t2)).await??;
        let _ = std::fs::remove_file(&file);
    }
    let exe = find_file(&target, &exe_name("llama-server"), 4).ok_or_else(|| anyhow::anyhow!("llama-server não encontrado no pacote {}", rel.tag))?;
    make_executable(&exe)?;
    std::fs::write(base.join("current"), &rel.tag)?;
    Ok(exe)
}

#[derive(Debug, Clone)]
pub struct ServerOptions {
    pub model: PathBuf,
    pub context: u32,
    /// -1 = all layers.
    pub gpu_layers: i32,
    pub threads: u32,
    pub port: Option<u16>,
    pub extra_args: Vec<String>,
}

pub struct LlamaServer {
    child: tokio::process::Child,
    pub port: u16,
    pub model: PathBuf,
    pub log: Arc<Mutex<VecDeque<String>>>,
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map(|a| a.port()).unwrap_or(8088)
}

pub fn server_args(o: &ServerOptions, port: u16) -> Vec<String> {
    let mut a = vec![
        "-m".into(),
        o.model.display().to_string(),
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        port.to_string(),
        "-c".into(),
        o.context.to_string(),
        "-ngl".into(),
        if o.gpu_layers < 0 { "999".into() } else { o.gpu_layers.to_string() },
        "--parallel".into(),
        "1".into(),
        "--jinja".into(),
    ];
    if o.threads > 0 {
        a.push("-t".into());
        a.push(o.threads.to_string());
    }
    a.extend(o.extra_args.iter().cloned());
    a
}

impl LlamaServer {
    pub async fn start(bin: &Path, o: &ServerOptions) -> anyhow::Result<Self> {
        if !o.model.is_file() {
            anyhow::bail!("modelo não encontrado: {}", o.model.display());
        }
        let port = o.port.unwrap_or_else(free_port);
        let dir = bin.parent().unwrap_or(Path::new("."));
        let mut cmd = codemind_core::platform::command(bin);
        cmd.args(server_args(o, port)).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        // Shared libraries ship next to the binary.
        let var = if cfg!(target_os = "macos") {
            "DYLD_LIBRARY_PATH"
        } else if cfg!(windows) {
            "PATH"
        } else {
            "LD_LIBRARY_PATH"
        };
        let sep = if cfg!(windows) { ";" } else { ":" };
        let prev = std::env::var(var).unwrap_or_default();
        cmd.env(var, if prev.is_empty() { dir.display().to_string() } else { format!("{}{sep}{prev}", dir.display()) });
        let mut child = cmd.spawn().map_err(|e| anyhow::anyhow!("não foi possível iniciar {}: {e}", bin.display()))?;
        let log = Arc::new(Mutex::new(VecDeque::new()));
        for stream in [child.stdout.take().map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>), child.stderr.take().map(|s| Box::new(s) as _)]
            .into_iter()
            .flatten()
        {
            let log = log.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stream).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    let mut g = log.lock().unwrap();
                    g.push_back(l);
                    if g.len() > 400 {
                        g.pop_front();
                    }
                }
            });
        }
        Ok(Self { child, port, model: o.model.clone(), log })
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port)
    }

    /// Wait until `/health` answers 200 (model loaded).
    pub async fn wait_ready(&mut self, timeout: std::time::Duration) -> anyhow::Result<()> {
        let client = crate::http();
        let url = format!("http://127.0.0.1:{}/health", self.port);
        let t0 = std::time::Instant::now();
        while t0.elapsed() < timeout {
            if let Some(st) = self.child.try_wait()? {
                let tail: Vec<String> = self.log.lock().unwrap().iter().rev().take(15).rev().cloned().collect();
                anyhow::bail!("llama-server encerrou ({st}). Últimas linhas:\n{}", tail.join("\n"));
            }
            if let Ok(r) = client.get(&url).send().await {
                if r.status().is_success() {
                    return Ok(());
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        }
        anyhow::bail!("llama-server não ficou pronto em {}s", timeout.as_secs())
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub async fn stop(mut self) {
        let _ = self.child.kill().await;
    }

    pub fn log_tail(&self, n: usize) -> Vec<String> {
        let g = self.log.lock().unwrap();
        g.iter().rev().take(n).rev().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel() -> Release {
        let names = [
            "llama-b7000-bin-ubuntu-x64.tar.gz",
            "llama-b7000-bin-ubuntu-vulkan-x64.tar.gz",
            "llama-b7000-bin-ubuntu-arm64.tar.gz",
            "llama-b7000-bin-macos-arm64.tar.gz",
            "llama-b7000-bin-win-cpu-x64.zip",
            "llama-b7000-bin-win-vulkan-x64.zip",
            "cudart-llama-bin-win-cuda-12.4-x64.zip",
        ];
        parse_release(&serde_json::json!({
            "tag_name": "b7000",
            "assets": names.iter().map(|n| serde_json::json!({"name": n, "browser_download_url": format!("https://x/{n}"), "size": 1, "digest": "sha256:ab"})).collect::<Vec<_>>()
        }))
    }

    #[test]
    fn selects_assets() {
        let r = rel();
        assert_eq!(r.assets[0].sha256.as_deref(), Some("ab"));
        let n = |v: Vec<ReleaseAsset>| v.into_iter().map(|a| a.name).collect::<Vec<_>>();
        assert_eq!(n(select_assets(&r, "linux", "x86_64", None)), vec!["llama-b7000-bin-ubuntu-x64.tar.gz"]);
        assert_eq!(n(select_assets(&r, "linux", "x86_64", Some(GpuBackend::Cuda))), vec!["llama-b7000-bin-ubuntu-vulkan-x64.tar.gz"]);
        assert_eq!(n(select_assets(&r, "macos", "aarch64", Some(GpuBackend::Metal))), vec!["llama-b7000-bin-macos-arm64.tar.gz"]);
        assert_eq!(select_assets(&r, "windows", "x86_64", Some(GpuBackend::Vulkan)).len(), 2);
        assert!(select_assets(&r, "macos", "x86_64", None).is_empty());
    }

    #[test]
    fn extracts_tar_gz_and_finds_binary() {
        let d = tempfile::tempdir().unwrap();
        let arc = d.path().join("pkg.tar.gz");
        {
            let f = std::fs::File::create(&arc).unwrap();
            let gz = flate2::write::GzEncoder::new(f, flate2::Compression::fast());
            let mut b = tar::Builder::new(gz);
            let data = b"#!/bin/sh\necho hi\n";
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o755);
            h.set_cksum();
            b.append_data(&mut h, format!("llama-b7000/{}", exe_name("llama-server")), &data[..]).unwrap();
            b.into_inner().unwrap().finish().unwrap();
        }
        let rt = d.path().join("runtimes");
        extract(&arc, &rt.join("llama.cpp/b7000")).unwrap();
        let found = find_file(&rt.join("llama.cpp"), &exe_name("llama-server"), 4).unwrap();
        assert!(found.ends_with(exe_name("llama-server")));
    }

    #[test]
    fn args() {
        let o = ServerOptions { model: "m.gguf".into(), context: 8192, gpu_layers: -1, threads: 4, port: None, extra_args: vec![] };
        let a = server_args(&o, 9000);
        assert!(a.windows(2).any(|w| w == ["-ngl", "999"]));
        assert!(a.windows(2).any(|w| w == ["-c", "8192"]));
        assert!(a.contains(&"--jinja".to_string()));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn start_fake_server() {
        // A fake "llama-server" (python http server answering /health) proves the
        // process management works end to end.
        if which("python3").is_none() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let bin = d.path().join("llama-server");
        std::fs::write(
            &bin,
            "#!/bin/sh\nPORT=$(echo \"$@\" | sed -E 's/.*--port ([0-9]+).*/\\1/')\necho starting on $PORT\nexec python3 -c \"import http.server as h\nclass H(h.BaseHTTPRequestHandler):\n  def do_GET(s):\n    s.send_response(200); s.end_headers(); s.wfile.write(b'{}')\nh.HTTPServer(('127.0.0.1', $PORT), H).serve_forever()\"\n",
        )
        .unwrap();
        make_executable(&bin).unwrap();
        let model = d.path().join("m.gguf");
        std::fs::write(&model, b"GGUF").unwrap();
        let o = ServerOptions { model, context: 2048, gpu_layers: 0, threads: 1, port: None, extra_args: vec![] };
        let mut s = LlamaServer::start(&bin, &o).await.unwrap();
        s.wait_ready(std::time::Duration::from_secs(10)).await.unwrap();
        assert!(s.is_running());
        assert!(s.log_tail(5).iter().any(|l| l.contains("starting")));
        s.stop().await;
    }
}
