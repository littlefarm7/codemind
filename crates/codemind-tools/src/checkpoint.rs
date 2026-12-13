//! File checkpoints: the original content of every file touched by the agent
//! is saved before the first change in a checkpoint group, so the user can
//! revert a whole request.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileSnapshot {
    pub path: PathBuf,
    /// `None` when the file did not exist.
    pub content: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Checkpoint {
    pub id: String,
    pub label: String,
    pub created: String,
    pub files: Vec<FileSnapshot>,
}

#[derive(Default)]
pub struct CheckpointStore {
    dir: Option<PathBuf>,
    inner: Mutex<BTreeMap<String, Checkpoint>>,
    order: Mutex<Vec<String>>,
}

impl CheckpointStore {
    /// In-memory store (optionally persisted to `dir`).
    pub fn new(dir: Option<PathBuf>) -> Self {
        let s = Self { dir, ..Default::default() };
        if let Some(d) = &s.dir {
            let _ = std::fs::create_dir_all(d);
        }
        s
    }

    pub fn begin(&self, id: &str, label: &str) {
        let mut m = self.inner.lock().unwrap();
        if !m.contains_key(id) {
            m.insert(
                id.to_string(),
                Checkpoint { id: id.into(), label: label.into(), created: chrono::Local::now().to_rfc3339(), files: vec![] },
            );
            self.order.lock().unwrap().push(id.to_string());
        }
    }

    /// Save the current state of `path` in checkpoint `id` (only the first time).
    pub fn record(&self, id: &str, path: &Path) {
        self.begin(id, "");
        let mut m = self.inner.lock().unwrap();
        let cp = m.get_mut(id).unwrap();
        if cp.files.iter().any(|f| f.path == path) {
            return;
        }
        cp.files.push(FileSnapshot { path: path.to_path_buf(), content: std::fs::read(path).ok() });
        let cp = cp.clone();
        drop(m);
        self.persist(&cp);
    }

    fn persist(&self, cp: &Checkpoint) {
        if let Some(d) = &self.dir {
            if let Ok(j) = serde_json::to_vec(cp) {
                let _ = std::fs::write(d.join(format!("{}.json", cp.id)), j);
            }
        }
    }

    pub fn list(&self) -> Vec<Checkpoint> {
        let m = self.inner.lock().unwrap();
        self.order.lock().unwrap().iter().filter_map(|id| m.get(id).cloned()).filter(|c| !c.files.is_empty()).collect()
    }

    /// Restore every file of checkpoint `id`. Returns restored paths.
    pub fn revert(&self, id: &str) -> anyhow::Result<Vec<PathBuf>> {
        let cp = self
            .inner
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .or_else(|| self.dir.as_ref().and_then(|d| std::fs::read(d.join(format!("{id}.json"))).ok()).and_then(|b| serde_json::from_slice(&b).ok()))
            .ok_or_else(|| anyhow::anyhow!("checkpoint {id} não encontrado"))?;
        let mut done = vec![];
        for f in &cp.files {
            match &f.content {
                Some(c) => {
                    if let Some(p) = f.path.parent() {
                        std::fs::create_dir_all(p)?;
                    }
                    std::fs::write(&f.path, c)?;
                }
                None => {
                    if f.path.exists() {
                        std::fs::remove_file(&f.path)?;
                    }
                }
            }
            done.push(f.path.clone());
        }
        Ok(done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn revert_restores_and_deletes() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a.txt");
        let b = d.path().join("b.txt");
        std::fs::write(&a, "original").unwrap();
        let s = CheckpointStore::new(Some(d.path().join("cp")));
        s.record("c1", &a);
        s.record("c1", &b);
        std::fs::write(&a, "changed").unwrap();
        std::fs::write(&b, "new").unwrap();
        s.record("c1", &a); // second record must not overwrite the snapshot
        s.revert("c1").unwrap();
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "original");
        assert!(!b.exists());
        // persisted copy can be reverted by a fresh store
        std::fs::write(&a, "again").unwrap();
        let s2 = CheckpointStore::new(Some(d.path().join("cp")));
        s2.revert("c1").unwrap();
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "original");
    }
}
