//! Local model registry: GGUF files in the models directory plus an index
//! with their origin and metadata.

use crate::gguf::{read_gguf, GgufInfo};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocalModel {
    /// File name (unique key).
    pub file: String,
    pub path: PathBuf,
    pub size: u64,
    #[serde(default)]
    pub source_repo: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub added: String,
    #[serde(default)]
    pub architecture: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub quant: Option<String>,
    #[serde(default)]
    pub context_length: Option<u64>,
    #[serde(default)]
    pub block_count: Option<u64>,
    #[serde(default)]
    pub kv_per_token: Option<u64>,
    #[serde(default)]
    pub has_chat_template: bool,
    /// Imported by reference (file outside the models dir, not copied).
    #[serde(default)]
    pub linked: bool,
}

impl LocalModel {
    pub fn from_file(path: &Path) -> anyhow::Result<Self> {
        let meta = std::fs::metadata(path)?;
        let info: Option<GgufInfo> = read_gguf(path).ok();
        let file = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        Ok(Self {
            quant: info.as_ref().and_then(|i| i.quantization().map(String::from)).or_else(|| crate::hf::quant_from_name(&file)),
            architecture: info.as_ref().map(|i| i.architecture.clone()).unwrap_or_default(),
            display_name: info.as_ref().and_then(|i| i.name.clone()),
            context_length: info.as_ref().and_then(|i| i.context_length),
            block_count: info.as_ref().and_then(|i| i.block_count),
            kv_per_token: info.as_ref().and_then(|i| i.kv_bytes_per_token()),
            has_chat_template: info.as_ref().map(|i| i.has_chat_template).unwrap_or(false),
            file,
            path: path.to_path_buf(),
            size: meta.len(),
            source_repo: None,
            sha256: None,
            added: chrono::Local::now().to_rfc3339(),
            linked: false,
        })
    }

    pub fn shape(&self) -> crate::recommend::ModelShape {
        crate::recommend::ModelShape { size: self.size, kv_per_token: self.kv_per_token, layers: self.block_count, train_context: self.context_length }
    }

    pub fn title(&self) -> String {
        self.display_name.clone().unwrap_or_else(|| self.file.trim_end_matches(".gguf").to_string())
    }
}

pub struct ModelRegistry {
    pub dir: PathBuf,
    pub models: Vec<LocalModel>,
}

impl ModelRegistry {
    fn index(dir: &Path) -> PathBuf {
        dir.join("index.json")
    }

    /// Load the index and reconcile it with the files on disk.
    pub fn open(dir: &Path) -> anyhow::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let mut models: Vec<LocalModel> = std::fs::read(Self::index(dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        models.retain(|m| m.path.exists());
        for e in std::fs::read_dir(dir)?.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("gguf")) && !models.iter().any(|m| m.path == p) {
                if let Ok(m) = LocalModel::from_file(&p) {
                    models.push(m);
                }
            }
        }
        models.sort_by(|a, b| a.file.cmp(&b.file));
        let r = Self { dir: dir.to_path_buf(), models };
        r.save()?;
        Ok(r)
    }

    pub fn save(&self) -> anyhow::Result<()> {
        std::fs::write(Self::index(&self.dir), serde_json::to_vec_pretty(&self.models)?)?;
        Ok(())
    }

    pub fn get(&self, file: &str) -> Option<&LocalModel> {
        self.models.iter().find(|m| m.file == file)
    }

    /// Register a freshly downloaded file.
    pub fn add_downloaded(&mut self, path: &Path, repo: Option<String>, sha256: Option<String>) -> anyhow::Result<LocalModel> {
        let mut m = LocalModel::from_file(path)?;
        m.source_repo = repo;
        m.sha256 = sha256;
        self.models.retain(|x| x.file != m.file);
        self.models.push(m.clone());
        self.save()?;
        Ok(m)
    }

    /// Import an existing GGUF: copy into the models dir, or link by reference.
    pub fn import(&mut self, src: &Path, copy: bool) -> anyhow::Result<LocalModel> {
        crate::gguf::read_gguf(src)?; // validate
        let name = src.file_name().ok_or_else(|| anyhow::anyhow!("caminho inválido"))?;
        let mut m = if copy {
            let dest = self.dir.join(name);
            if dest.exists() {
                anyhow::bail!("já existe um modelo com o nome {}", name.to_string_lossy());
            }
            std::fs::copy(src, &dest)?;
            LocalModel::from_file(&dest)?
        } else {
            let mut m = LocalModel::from_file(src)?;
            m.linked = true;
            m
        };
        m.added = chrono::Local::now().to_rfc3339();
        self.models.retain(|x| x.file != m.file);
        self.models.push(m.clone());
        self.save()?;
        Ok(m)
    }

    /// Remove a model. Linked files are only unregistered, never deleted.
    pub fn remove(&mut self, file: &str) -> anyhow::Result<()> {
        let m = self.get(file).cloned().ok_or_else(|| anyhow::anyhow!("modelo {file} não encontrado"))?;
        if !m.linked && m.path.starts_with(&self.dir) {
            std::fs::remove_file(&m.path)?;
        }
        self.models.retain(|x| x.file != file);
        self.save()
    }

    /// Re-read metadata of every model.
    pub fn refresh_metadata(&mut self) -> anyhow::Result<()> {
        for m in self.models.iter_mut() {
            if let Ok(n) = LocalModel::from_file(&m.path) {
                let (repo, sha, added, linked) = (m.source_repo.clone(), m.sha256.clone(), m.added.clone(), m.linked);
                *m = n;
                m.source_repo = repo;
                m.sha256 = sha;
                m.added = added;
                m.linked = linked;
            }
        }
        self.save()
    }

    pub fn total_size(&self) -> u64 {
        self.models.iter().filter(|m| !m.linked).map(|m| m.size).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gguf::write_test_gguf;

    #[test]
    fn scan_import_remove() {
        let d = tempfile::tempdir().unwrap();
        let models = d.path().join("models");
        std::fs::create_dir_all(&models).unwrap();
        write_test_gguf(&models.join("a-Q4_K_M.gguf"), "llama", 4096, 32, 4096, 32, 8).unwrap();
        let ext = d.path().join("ext.gguf");
        write_test_gguf(&ext, "qwen2", 32768, 28, 3584, 28, 4).unwrap();

        let mut r = ModelRegistry::open(&models).unwrap();
        assert_eq!(r.models.len(), 1);
        assert_eq!(r.models[0].architecture, "llama");
        assert_eq!(r.models[0].quant.as_deref(), Some("Q4_K_M"));

        r.import(&ext, false).unwrap();
        assert!(r.get("ext.gguf").unwrap().linked);
        r.remove("ext.gguf").unwrap();
        assert!(ext.exists(), "linked files must never be deleted");

        r.import(&ext, true).unwrap();
        assert!(models.join("ext.gguf").exists());
        r.remove("ext.gguf").unwrap();
        assert!(!models.join("ext.gguf").exists());

        let r2 = ModelRegistry::open(&models).unwrap();
        assert_eq!(r2.models.len(), 1);
        std::fs::write(d.path().join("x.gguf"), "bad").unwrap();
        assert!(ModelRegistry::open(&models).unwrap().models.len() == 1);
        let mut r3 = ModelRegistry::open(&models).unwrap();
        assert!(r3.import(&d.path().join("x.gguf"), true).is_err());
    }
}
