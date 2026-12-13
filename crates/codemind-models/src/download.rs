//! Resumable HTTP downloads with progress, cancellation and SHA-256 checks.

use futures::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Progress {
    pub downloaded: u64,
    pub total: Option<u64>,
    pub bytes_per_sec: f64,
}

impl Progress {
    pub fn fraction(&self) -> f32 {
        match self.total {
            Some(t) if t > 0 => (self.downloaded as f64 / t as f64) as f32,
            _ => 0.0,
        }
    }
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// Download `url` to `dest`, resuming from `dest.part` when possible.
pub async fn download(
    url: &str,
    dest: &Path,
    expected_sha256: Option<&str>,
    on_progress: impl Fn(Progress) + Send,
    cancel: CancellationToken,
) -> anyhow::Result<()> {
    if let Some(p) = dest.parent() {
        tokio::fs::create_dir_all(p).await?;
    }
    let part = PathBuf::from(format!("{}.part", dest.display()));
    let existing = tokio::fs::metadata(&part).await.map(|m| m.len()).unwrap_or(0);
    let client = crate::http();
    let mut req = client.get(url);
    if existing > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={existing}-"));
    }
    let resp = req.send().await.map_err(|e| anyhow::anyhow!("falha ao conectar: {e}"))?;
    let status = resp.status();
    if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
        // Already complete.
    } else if !status.is_success() {
        anyhow::bail!("download falhou: HTTP {status}");
    }
    let resumed = status == reqwest::StatusCode::PARTIAL_CONTENT;
    let start = if resumed { existing } else { 0 };
    let total = resp.content_length().map(|l| l + start);
    if status != reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
        let mut file = if resumed {
            tokio::fs::OpenOptions::new().append(true).open(&part).await?
        } else {
            tokio::fs::File::create(&part).await?
        };
        let mut done = start;
        let mut stream = resp.bytes_stream();
        let t0 = std::time::Instant::now();
        let mut last = std::time::Instant::now();
        loop {
            let chunk = tokio::select! {
                c = stream.next() => c,
                _ = cancel.cancelled() => {
                    file.flush().await?;
                    anyhow::bail!("download cancelado (será retomado na próxima vez)");
                }
            };
            let Some(chunk) = chunk else { break };
            let chunk = chunk.map_err(|e| anyhow::anyhow!("conexão interrompida: {e} (o download pode ser retomado)"))?;
            file.write_all(&chunk).await?;
            done += chunk.len() as u64;
            if last.elapsed().as_millis() > 200 {
                last = std::time::Instant::now();
                let secs = t0.elapsed().as_secs_f64().max(0.001);
                on_progress(Progress { downloaded: done, total, bytes_per_sec: (done - start) as f64 / secs });
            }
        }
        file.flush().await?;
        on_progress(Progress { downloaded: done, total, bytes_per_sec: 0.0 });
        if let Some(t) = total {
            if done < t {
                anyhow::bail!("download incompleto ({done} de {t} bytes); tente novamente para retomar");
            }
        }
    }
    if let Some(exp) = expected_sha256 {
        let p2 = part.clone();
        let got = tokio::task::spawn_blocking(move || sha256_file(&p2)).await??;
        if !got.eq_ignore_ascii_case(exp) {
            let _ = tokio::fs::remove_file(&part).await;
            anyhow::bail!("verificação SHA-256 falhou (esperado {exp}, obtido {got}); arquivo descartado");
        }
    }
    tokio::fs::rename(&part, dest).await?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum JobState {
    Running(Progress),
    Done,
    Failed(String),
    Cancelled,
}

/// Background download jobs, observable from the UI.
#[derive(Clone, Default)]
pub struct DownloadManager {
    jobs: Arc<Mutex<BTreeMap<String, (JobState, CancellationToken)>>>,
}

impl DownloadManager {
    pub fn start(&self, rt: &tokio::runtime::Handle, id: String, url: String, dest: PathBuf, sha: Option<String>) {
        let cancel = CancellationToken::new();
        self.jobs.lock().unwrap().insert(id.clone(), (JobState::Running(Progress::default()), cancel.clone()));
        let jobs = self.jobs.clone();
        rt.spawn(async move {
            let j2 = jobs.clone();
            let id2 = id.clone();
            let res = download(
                &url,
                &dest,
                sha.as_deref(),
                move |p| {
                    if let Some(e) = j2.lock().unwrap().get_mut(&id2) {
                        e.0 = JobState::Running(p);
                    }
                },
                cancel.clone(),
            )
            .await;
            let st = match res {
                Ok(()) => JobState::Done,
                Err(_) if cancel.is_cancelled() => JobState::Cancelled,
                Err(e) => JobState::Failed(e.to_string()),
            };
            if let Some(e) = jobs.lock().unwrap().get_mut(&id) {
                e.0 = st;
            }
        });
    }

    pub fn cancel(&self, id: &str) {
        if let Some((_, c)) = self.jobs.lock().unwrap().get(id) {
            c.cancel();
        }
    }

    pub fn clear_finished(&self) {
        self.jobs.lock().unwrap().retain(|_, (s, _)| matches!(s, JobState::Running(_)));
    }

    pub fn snapshot(&self) -> Vec<(String, JobState)> {
        self.jobs.lock().unwrap().iter().map(|(k, (s, _))| (k.clone(), s.clone())).collect()
    }

    pub fn is_running(&self, id: &str) -> bool {
        matches!(self.jobs.lock().unwrap().get(id), Some((JobState::Running(_), _)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Server that honours `Range: bytes=N-`.
    async fn serve(data: Vec<u8>, times: usize) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let a = l.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..times {
                let (mut s, _) = l.accept().await.unwrap();
                let mut buf = vec![0u8; 4096];
                let n = s.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                let start = req.lines().find_map(|l| l.strip_prefix("range: bytes=")).and_then(|r| r.trim_end_matches('-').parse::<usize>().ok());
                let (code, body) = match start {
                    Some(st) => ("206 Partial Content", data[st..].to_vec()),
                    None => ("200 OK", data.clone()),
                };
                let head = format!("HTTP/1.1 {code}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                s.write_all(head.as_bytes()).await.unwrap();
                s.write_all(&body).await.unwrap();
            }
        });
        format!("http://{a}/file")
    }

    #[tokio::test]
    async fn download_resume_and_verify() {
        let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let sha = hex::encode(Sha256::digest(&data));
        let d = tempfile::tempdir().unwrap();
        let dest = d.path().join("m.gguf");
        // simulate an interrupted download
        std::fs::write(format!("{}.part", dest.display()), &data[..50_000]).unwrap();
        let url = serve(data.clone(), 2).await;
        download(&url, &dest, Some(&sha), |_| {}, CancellationToken::new()).await.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);

        let dest2 = d.path().join("bad.gguf");
        let err = download(&url, &dest2, Some("00"), |_| {}, CancellationToken::new()).await.unwrap_err();
        assert!(err.to_string().contains("SHA-256"));
        assert!(!dest2.exists());
    }
}
