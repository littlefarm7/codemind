//! Credential storage.
//!
//! Lookup order for a provider key:
//! 1. Environment variable `CODEMIND_<ID>_API_KEY` (or the provider's usual
//!    variable such as `OPENAI_API_KEY`).
//! 2. Encrypted local store: `secrets.enc` (ChaCha20-Poly1305) whose random key
//!    lives in `secrets.key`, both readable only by the current user.
//!
//! Keys are never written to `settings.toml`, logs or sessions. The encrypted
//! store protects against accidental disclosure (backups, screen sharing,
//! copying the config folder without the key). Using the OS keychain is
//! planned as an optional backend (see TASKS.md).

use crate::paths::AppPaths;
use crate::platform::make_private;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use rand::RngCore;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub struct SecretStore {
    file: PathBuf,
    key_file: PathBuf,
}

impl SecretStore {
    pub fn new(paths: &AppPaths) -> Self {
        Self { file: paths.secrets_file(), key_file: paths.secrets_key_file() }
    }

    fn key(&self) -> anyhow::Result<[u8; 32]> {
        if let Ok(b) = std::fs::read(&self.key_file) {
            if b.len() == 32 {
                let mut k = [0u8; 32];
                k.copy_from_slice(&b);
                return Ok(k);
            }
        }
        if let Some(p) = self.key_file.parent() {
            std::fs::create_dir_all(p)?;
        }
        let mut k = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut k);
        std::fs::write(&self.key_file, k)?;
        make_private(&self.key_file)?;
        Ok(k)
    }

    fn load_all(&self) -> anyhow::Result<BTreeMap<String, String>> {
        let Ok(data) = std::fs::read(&self.file) else { return Ok(BTreeMap::new()) };
        if data.len() < 12 {
            anyhow::bail!("secret store is corrupted");
        }
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&self.key()?));
        let (nonce, ct) = data.split_at(12);
        let plain = cipher
            .decrypt(Nonce::from_slice(nonce), ct)
            .map_err(|_| anyhow::anyhow!("could not decrypt secret store (key changed?)"))?;
        Ok(serde_json::from_slice(&plain)?)
    }

    fn save_all(&self, map: &BTreeMap<String, String>) -> anyhow::Result<()> {
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&self.key()?));
        let mut nonce = [0u8; 12];
        rand::thread_rng().fill_bytes(&mut nonce);
        let ct = cipher
            .encrypt(Nonce::from_slice(&nonce), serde_json::to_vec(map)?.as_ref())
            .map_err(|_| anyhow::anyhow!("encryption failed"))?;
        let mut out = nonce.to_vec();
        out.extend(ct);
        let tmp = self.file.with_extension("tmp");
        std::fs::write(&tmp, out)?;
        make_private(&tmp)?;
        std::fs::rename(tmp, &self.file)?;
        Ok(())
    }

    pub fn set(&self, name: &str, value: &str) -> anyhow::Result<()> {
        let mut m = self.load_all()?;
        m.insert(name.to_string(), value.to_string());
        self.save_all(&m)
    }

    pub fn delete(&self, name: &str) -> anyhow::Result<()> {
        let mut m = self.load_all()?;
        m.remove(name);
        self.save_all(&m)
    }

    /// Stored value only (no environment lookup).
    pub fn get_stored(&self, name: &str) -> anyhow::Result<Option<String>> {
        Ok(self.load_all()?.get(name).cloned())
    }

    /// Environment first, then the encrypted store.
    pub fn api_key(&self, provider_id: &str) -> Option<String> {
        for var in env_vars_for(provider_id) {
            if let Ok(v) = std::env::var(&var) {
                if !v.is_empty() {
                    return Some(v);
                }
            }
        }
        self.get_stored(&format!("provider.{provider_id}")).ok().flatten()
    }

    pub fn set_api_key(&self, provider_id: &str, key: &str) -> anyhow::Result<()> {
        self.set(&format!("provider.{provider_id}"), key)
    }

    pub fn has_api_key(&self, provider_id: &str) -> bool {
        self.api_key(provider_id).is_some()
    }
}

fn env_vars_for(id: &str) -> Vec<String> {
    let mut v = vec![format!("CODEMIND_{}_API_KEY", id.to_uppercase().replace('-', "_"))];
    let common = match id {
        "openai" => Some("OPENAI_API_KEY"),
        "anthropic" => Some("ANTHROPIC_API_KEY"),
        "gemini" => Some("GEMINI_API_KEY"),
        "deepseek" => Some("DEEPSEEK_API_KEY"),
        "openrouter" => Some("OPENROUTER_API_KEY"),
        _ => None,
    };
    v.extend(common.map(String::from));
    v
}

/// Mask a key for display: `sk-a…9xyz`.
pub fn mask(key: &str) -> String {
    let n = key.chars().count();
    if n <= 8 {
        return "•".repeat(n);
    }
    let start: String = key.chars().take(4).collect();
    let end: String = key.chars().skip(n - 4).collect();
    format!("{start}…{end}")
}

/// Base64 helper re-exported for other crates.
pub fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_roundtrip_and_encrypted() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted(dir.path());
        let s = SecretStore::new(&paths);
        s.set_api_key("myprov", "sk-very-secret-123").unwrap();
        assert_eq!(s.api_key("myprov").as_deref(), Some("sk-very-secret-123"));
        let raw = std::fs::read(paths.secrets_file()).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("very-secret"));
        s.delete("provider.myprov").unwrap();
        assert!(s.api_key("myprov").is_none());
    }

    #[test]
    fn masking() {
        assert_eq!(mask("sk-abcdefghij"), "sk-a…ghij");
        assert_eq!(mask("abc"), "•••");
    }
}
