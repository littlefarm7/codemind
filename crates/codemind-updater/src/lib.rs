//! Update system.
//!
//! Each release publishes `latest.json` (a manifest) and `latest.json.sig`
//! (Ed25519 signature of the manifest bytes). The manifest lists one asset per
//! platform with its SHA-256. An update is installed only when:
//! 1. the manifest signature verifies against the public key compiled into
//!    the app (`CODEMIND_UPDATE_PUBKEY` at build time), and
//! 2. the downloaded file matches the SHA-256 in the signed manifest.
//!
//! Builds without a public key can check and show updates but never install.
//! Flatpak installs are updated by Flatpak itself.

use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Public key (base64) embedded at build time.
pub fn embedded_public_key() -> Option<&'static str> {
    option_env!("CODEMIND_UPDATE_PUBKEY").filter(|k| !k.is_empty())
}

pub const DEFAULT_REPO: &str = "littlefarm7/codemind";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlatformAsset {
    pub url: String,
    pub sha256: String,
    /// `appimage`, `tar.gz`, `msi`, `exe`, `dmg`, `pkg`.
    pub kind: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub notes: String,
    /// Keyed by platform tag, e.g. `linux-x86_64`, `windows-x86_64`, `macos-aarch64`.
    pub platforms: BTreeMap<String, PlatformAsset>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleaseInfo {
    pub version: String,
    pub name: String,
    pub date: String,
    pub notes: String,
    pub url: String,
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    let p = |s: &str| semver::Version::parse(s.trim_start_matches('v')).ok();
    match (p(candidate), p(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

// ----- signing -----

pub fn generate_keypair() -> (String, String) {
    let sk = SigningKey::generate(&mut rand::rngs::OsRng);
    let b = base64::engine::general_purpose::STANDARD;
    (b.encode(sk.to_bytes()), b.encode(sk.verifying_key().to_bytes()))
}

pub fn sign(secret_b64: &str, data: &[u8]) -> anyhow::Result<String> {
    let b = base64::engine::general_purpose::STANDARD;
    let bytes: [u8; 32] = b.decode(secret_b64.trim())?.try_into().map_err(|_| anyhow::anyhow!("chave privada inválida"))?;
    Ok(b.encode(SigningKey::from_bytes(&bytes).sign(data).to_bytes()))
}

pub fn verify(public_b64: &str, data: &[u8], sig_b64: &str) -> anyhow::Result<()> {
    let b = base64::engine::general_purpose::STANDARD;
    let pk: [u8; 32] = b.decode(public_b64.trim())?.try_into().map_err(|_| anyhow::anyhow!("chave pública inválida"))?;
    let sig: [u8; 64] = b.decode(sig_b64.trim())?.try_into().map_err(|_| anyhow::anyhow!("assinatura inválida"))?;
    VerifyingKey::from_bytes(&pk)?
        .verify(data, &Signature::from_bytes(&sig))
        .map_err(|_| anyhow::anyhow!("assinatura da atualização NÃO confere; atualização recusada"))
}

// ----- checking -----

pub struct Updater {
    pub repo: String,
    pub api_base: String,
    pub download_base: String,
    pub public_key: Option<String>,
}

impl Default for Updater {
    fn default() -> Self {
        Self {
            repo: DEFAULT_REPO.into(),
            api_base: "https://api.github.com".into(),
            download_base: "https://github.com".into(),
            public_key: embedded_public_key().map(String::from),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum InstallMethod {
    /// Replace the running AppImage file.
    AppImage(PathBuf),
    /// Replace the running binary (portable tar.gz install).
    Binary(PathBuf),
    /// Run an OS installer (MSI/EXE/DMG/PKG) that the user completes.
    Installer,
    /// Managed by Flatpak / a package manager: just tell the user.
    External(String),
}

pub fn install_method() -> InstallMethod {
    if codemind_core::platform::is_flatpak() {
        return InstallMethod::External("Atualize pelo Flatpak: `flatpak update io.github.littlefarm7.CodeMind` ou pela loja de aplicativos.".into());
    }
    if let Ok(a) = std::env::var("APPIMAGE") {
        return InstallMethod::AppImage(a.into());
    }
    if cfg!(any(windows, target_os = "macos")) {
        return InstallMethod::Installer;
    }
    match std::env::current_exe() {
        Ok(p) if p.starts_with("/usr") => InstallMethod::External("Instalado pelo sistema: atualize com o gerenciador de pacotes.".into()),
        Ok(p) => InstallMethod::Binary(p),
        Err(_) => InstallMethod::External("Local do executável desconhecido.".into()),
    }
}

impl Updater {
    async fn get(&self, url: &str) -> anyhow::Result<reqwest::Response> {
        let r = reqwest::Client::builder().user_agent(codemind_core::user_agent()).build()?.get(url).send().await?;
        if !r.status().is_success() {
            anyhow::bail!("HTTP {} em {url}", r.status());
        }
        Ok(r)
    }

    /// Release history (newest first).
    pub async fn history(&self) -> anyhow::Result<Vec<ReleaseInfo>> {
        let v: serde_json::Value = self.get(&format!("{}/repos/{}/releases?per_page=30", self.api_base, self.repo)).await?.json().await?;
        Ok(v.as_array()
            .map(|a| {
                a.iter()
                    .filter(|r| !r["draft"].as_bool().unwrap_or(false))
                    .map(|r| ReleaseInfo {
                        version: r["tag_name"].as_str().unwrap_or("").trim_start_matches('v').into(),
                        name: r["name"].as_str().unwrap_or("").into(),
                        date: r["published_at"].as_str().unwrap_or("").into(),
                        notes: r["body"].as_str().unwrap_or("").into(),
                        url: r["html_url"].as_str().unwrap_or("").into(),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Fetch and verify the signed manifest of the latest release.
    pub async fn latest_manifest(&self) -> anyhow::Result<(Manifest, bool)> {
        let base = format!("{}/{}/releases/latest/download", self.download_base, self.repo);
        let bytes = self.get(&format!("{base}/latest.json")).await?.bytes().await?;
        let verified = match &self.public_key {
            Some(pk) => {
                let sig = self.get(&format!("{base}/latest.json.sig")).await?.text().await?;
                verify(pk, &bytes, &sig)?;
                true
            }
            None => false,
        };
        Ok((serde_json::from_slice(&bytes)?, verified))
    }

    /// `Some(manifest)` when a newer version exists.
    pub async fn check(&self) -> anyhow::Result<Option<(Manifest, bool)>> {
        let (m, verified) = self.latest_manifest().await?;
        Ok(if is_newer(&m.version, codemind_core::VERSION) { Some((m, verified)) } else { None })
    }

    /// Download the asset for this platform and verify its SHA-256.
    pub async fn download(
        &self,
        m: &Manifest,
        verified: bool,
        dir: &Path,
        on: impl Fn(codemind_models::download::Progress) + Send,
    ) -> anyhow::Result<(PathBuf, PlatformAsset)> {
        if !verified {
            anyhow::bail!("esta versão do CodeMind não tem chave de verificação de atualizações; baixe a nova versão manualmente pelo site do projeto");
        }
        let tag = codemind_core::platform::platform_tag();
        let a = m.platforms.get(&tag).cloned().ok_or_else(|| anyhow::anyhow!("sem pacote de atualização para {tag}"))?;
        let name = a.url.rsplit('/').next().unwrap_or("update.bin").to_string();
        let dest = dir.join(&name);
        codemind_models::download::download(&a.url, &dest, Some(&a.sha256), on, Default::default()).await?;
        Ok((dest, a))
    }
}

/// Apply a downloaded and verified update.
pub fn apply(file: &Path, asset: &PlatformAsset) -> anyhow::Result<String> {
    match install_method() {
        InstallMethod::External(msg) => Ok(msg),
        InstallMethod::AppImage(target) => {
            replace_file(file, &target)?;
            Ok("Atualização instalada. Reinicie o CodeMind.".into())
        }
        InstallMethod::Binary(target) => {
            if asset.kind == "tar.gz" {
                let tmp = file.with_extension("extract");
                let f = std::fs::File::open(file)?;
                tar::Archive::new(flate2::read::GzDecoder::new(f)).unpack(&tmp)?;
                let name = target.file_name().unwrap();
                let new = find(&tmp, name).ok_or_else(|| anyhow::anyhow!("executável não encontrado no pacote"))?;
                replace_file(&new, &target)?;
            } else {
                replace_file(file, &target)?;
            }
            Ok("Atualização instalada. Reinicie o CodeMind.".into())
        }
        InstallMethod::Installer => {
            open_installer(file)?;
            Ok("O instalador foi aberto. Siga as instruções e reinicie o CodeMind.".into())
        }
    }
}

fn find(dir: &Path, name: &std::ffi::OsStr) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = find(&p, name) {
                return Some(f);
            }
        } else if p.file_name() == Some(name) {
            return Some(p);
        }
    }
    None
}

/// Atomically replace `target` with `new` (keeps a `.old` backup).
pub fn replace_file(new: &Path, target: &Path) -> anyhow::Result<()> {
    let staged = target.with_extension("new");
    std::fs::copy(new, &staged)?;
    codemind_core::platform::make_executable(&staged)?;
    let backup = target.with_extension("old");
    let _ = std::fs::remove_file(&backup);
    if target.exists() {
        std::fs::rename(target, &backup)?;
    }
    if let Err(e) = std::fs::rename(&staged, target) {
        let _ = std::fs::rename(&backup, target);
        return Err(e.into());
    }
    Ok(())
}

fn open_installer(file: &Path) -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        if ext == "msi" {
            std::process::Command::new("msiexec").arg("/i").arg(file).spawn()?;
        } else {
            std::process::Command::new(file).spawn()?;
        }
    }
    #[cfg(target_os = "macos")]
    std::process::Command::new("open").arg(file).spawn()?;
    #[cfg(all(unix, not(target_os = "macos")))]
    std::process::Command::new("xdg-open").arg(file).spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(is_newer("v1.0.0", "0.9.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("garbage", "0.1.0"));
    }

    #[test]
    fn signatures() {
        let (sk, pk) = generate_keypair();
        let data = br#"{"version":"9.9.9","platforms":{}}"#;
        let sig = sign(&sk, data).unwrap();
        verify(&pk, data, &sig).unwrap();
        assert!(verify(&pk, b"tampered", &sig).is_err());
        let (_, other) = generate_keypair();
        assert!(verify(&other, data, &sig).is_err());
    }

    #[test]
    fn replace_keeps_backup() {
        let d = tempfile::tempdir().unwrap();
        let t = d.path().join("app");
        let n = d.path().join("app-new");
        std::fs::write(&t, "v1").unwrap();
        std::fs::write(&n, "v2").unwrap();
        replace_file(&n, &t).unwrap();
        assert_eq!(std::fs::read_to_string(&t).unwrap(), "v2");
        assert_eq!(std::fs::read_to_string(d.path().join("app.old")).unwrap(), "v1");
    }

    #[tokio::test]
    async fn rejects_unsigned_install() {
        let u = Updater { public_key: None, ..Default::default() };
        let m = Manifest { version: "9.0.0".into(), date: "".into(), notes: "".into(), platforms: Default::default() };
        let d = tempfile::tempdir().unwrap();
        assert!(u.download(&m, false, d.path(), |_| {}).await.is_err());
    }
}
