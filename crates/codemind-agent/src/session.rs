//! Persistent conversations ("sessions"), saved after every step so an
//! interrupted task can be resumed.

use codemind_llm::{Message, Role};
use codemind_tools::TaskList;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub project_root: PathBuf,
    pub created: String,
    pub updated: String,
    pub provider_id: String,
    pub model: String,
    pub messages: Vec<Message>,
    #[serde(default)]
    pub tasks: TaskList,
    /// True while a request is running; left true if the app was interrupted.
    #[serde(default)]
    pub in_progress: bool,
    /// Activity log (human readable).
    #[serde(default)]
    pub activity: Vec<String>,
}

impl Session {
    pub fn new(root: &Path) -> Self {
        let now = chrono::Local::now().to_rfc3339();
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            title: "Nova conversa".into(),
            project_root: root.to_path_buf(),
            created: now.clone(),
            updated: now,
            ..Default::default()
        }
    }

    /// Make the message list valid after an interruption: every assistant tool
    /// call must have a result.
    pub fn repair(&mut self) -> bool {
        let mut changed = false;
        let mut i = 0;
        while i < self.messages.len() {
            if self.messages[i].role == Role::Assistant && !self.messages[i].tool_calls.is_empty() {
                let calls = self.messages[i].tool_calls.clone();
                let mut j = i + 1;
                for c in calls {
                    let answered = self.messages[i + 1..].iter().take_while(|m| m.role == Role::Tool).any(|m| m.tool_call_id.as_deref() == Some(&c.id));
                    if !answered {
                        self.messages.insert(j, Message::tool_result(&c, "[interrompido antes de terminar]", true));
                        changed = true;
                    }
                    j += 1;
                }
            }
            i += 1;
        }
        changed
    }

    pub fn log(&mut self, s: impl Into<String>) {
        self.activity.push(format!("{} {}", chrono::Local::now().format("%H:%M:%S"), s.into()));
        if self.activity.len() > 500 {
            self.activity.drain(..100);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: String,
    pub title: String,
    pub project_root: PathBuf,
    pub updated: String,
    pub in_progress: bool,
}

pub struct SessionStore {
    dir: PathBuf,
}

impl SessionStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        let _ = std::fs::create_dir_all(&dir);
        Self { dir }
    }

    fn file(&self, id: &str) -> PathBuf {
        let safe: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        self.dir.join(format!("{safe}.json"))
    }

    pub fn save(&self, s: &Session) -> anyhow::Result<()> {
        let mut s = s.clone();
        s.updated = chrono::Local::now().to_rfc3339();
        let tmp = self.file(&s.id).with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(&s)?)?;
        std::fs::rename(tmp, self.file(&s.id))?;
        Ok(())
    }

    pub fn load(&self, id: &str) -> anyhow::Result<Session> {
        let mut s: Session = serde_json::from_slice(&std::fs::read(self.file(id))?)?;
        s.repair();
        Ok(s)
    }

    pub fn delete(&self, id: &str) -> anyhow::Result<()> {
        std::fs::remove_file(self.file(id))?;
        Ok(())
    }

    /// Most recent first.
    pub fn list(&self) -> Vec<SessionSummary> {
        let mut v: Vec<SessionSummary> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| std::fs::read(e.path()).ok())
            .filter_map(|b| serde_json::from_slice::<Session>(&b).ok())
            .map(|s| SessionSummary { id: s.id, title: s.title, project_root: s.project_root, updated: s.updated, in_progress: s.in_progress })
            .collect();
        v.sort_by(|a, b| b.updated.cmp(&a.updated));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codemind_llm::ToolCall;

    #[test]
    fn repair_and_store() {
        let d = tempfile::tempdir().unwrap();
        let st = SessionStore::new(d.path());
        let mut s = Session::new(d.path());
        let c = ToolCall { id: "a".into(), name: "f".into(), arguments: serde_json::json!({}) };
        s.messages = vec![Message::user("x"), Message::assistant_with_tools("", vec![c])];
        s.in_progress = true;
        st.save(&s).unwrap();
        let l = st.load(&s.id).unwrap();
        assert_eq!(l.messages.len(), 3);
        assert_eq!(l.messages[2].role, Role::Tool);
        assert_eq!(st.list().len(), 1);
        assert!(st.list()[0].in_progress);
    }
}
