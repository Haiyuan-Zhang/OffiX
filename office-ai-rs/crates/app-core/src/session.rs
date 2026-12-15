//! Conversation persistence. One JSON document per session, atomically
//! rewritten, so a crash never leaves a truncated conversation file.

use crate::paths::Paths;
use anyhow::{anyhow, Result};
use chrono::{DateTime, Utc};
use model_router::ChatMessage;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionMeta {
    pub id: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub title: String,
    pub cwd: String,
    pub task_work_dir: String,
    pub host_kind: String,
    pub document_name: Option<String>,
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub closed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    #[serde(flatten)]
    pub meta: SessionMeta,
    pub messages: Vec<ChatMessage>,
    #[serde(default)]
    pub activated_skills: Vec<String>,
    #[serde(default)]
    pub todos: Vec<TodoItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TodoItem {
    pub id: String,
    pub text: String,
    pub status: String,
}

impl Session {
    pub fn new(cwd: &str, task_work_dir: &str, host_kind: &str) -> Self {
        let now = Utc::now();
        Self {
            meta: SessionMeta {
                id: uuid::Uuid::new_v4().to_string(),
                created_at: now,
                updated_at: now,
                title: "新会话".into(),
                cwd: cwd.to_string(),
                task_work_dir: task_work_dir.to_string(),
                host_kind: host_kind.to_string(),
                document_name: None,
                provider_id: None,
                model: None,
                closed: false,
            },
            messages: Vec::new(),
            activated_skills: Vec::new(),
            todos: Vec::new(),
        }
    }

    pub fn touch(&mut self) {
        self.meta.updated_at = Utc::now();
    }
}

pub struct SessionStore {
    paths: Paths,
    cache: RwLock<BTreeMap<String, Session>>,
}

impl SessionStore {
    pub fn new(paths: Paths) -> Self {
        Self {
            paths,
            cache: RwLock::new(BTreeMap::new()),
        }
    }

    fn path_for(&self, id: &str) -> PathBuf {
        self.paths.sessions_dir().join(format!("{id}.json"))
    }

    pub fn create(&self, cwd: &str, task_work_dir: &str, host_kind: &str) -> Result<Session> {
        std::fs::create_dir_all(self.paths.sessions_dir())?;
        let session = Session::new(cwd, task_work_dir, host_kind);
        self.save(&session)?;
        self.cache.write().insert(session.meta.id.clone(), session.clone());
        Ok(session)
    }

    pub fn get(&self, id: &str) -> Result<Session> {
        if let Some(s) = self.cache.read().get(id) {
            return Ok(s.clone());
        }
        let path = self.path_for(id);
        if !path.exists() {
            return Err(anyhow!("session {id} not found"));
        }
        let text = std::fs::read_to_string(&path)?;
        let session: Session = serde_json::from_str(&text)?;
        self.cache.write().insert(id.to_string(), session.clone());
        Ok(session)
    }

    pub fn save(&self, session: &Session) -> Result<()> {
        let path = self.path_for(&session.meta.id);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(session)?)?;
        std::fs::rename(&tmp, &path)?;
        self.cache.write().insert(session.meta.id.clone(), session.clone());
        Ok(())
    }

    pub fn update<F>(&self, id: &str, f: F) -> Result<Session>
    where
        F: FnOnce(&mut Session),
    {
        let mut session = self.get(id)?;
        f(&mut session);
        session.touch();
        self.save(&session)?;
        Ok(session)
    }

    /// Append a message and persist.
    pub fn append_message(&self, id: &str, message: ChatMessage) -> Result<Session> {
        self.update(id, |s| {
            if s.meta.title == "新会话" && message.role == model_router::Role::User {
                let title: String = message.content.chars().take(24).collect();
                if !title.trim().is_empty() {
                    s.meta.title = title;
                }
            }
            s.messages.push(message);
        })
    }

    pub fn close(&self, id: &str) -> Result<()> {
        self.update(id, |s| s.meta.closed = true)?;
        Ok(())
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        let path = self.path_for(id);
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        self.cache.write().remove(id);
        Ok(())
    }

    pub fn list(&self) -> Vec<SessionMeta> {
        let mut out = Vec::new();
        // Include sessions on disk that are not cached (e.g. after a restart).
        if let Ok(entries) = std::fs::read_dir(self.paths.sessions_dir()) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                if let Ok(text) = std::fs::read_to_string(&path) {
                    if let Ok(session) = serde_json::from_str::<Session>(&text) {
                        out.push(session.meta);
                    }
                }
            }
        }
        out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        out
    }

    pub fn count(&self) -> usize {
        self.list().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_append_and_reload() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::from_agent_dir(dir.path().into(), dir.path().join("agent"));
        paths.ensure().unwrap();
        let store = SessionStore::new(paths.clone());
        let session = store.create("/tmp", "/tmp", "wps-writer").unwrap();
        store
            .append_message(&session.meta.id, ChatMessage::user("帮我总结这段文字"))
            .unwrap();
        let reloaded = SessionStore::new(paths).get(&session.meta.id).unwrap();
        assert_eq!(reloaded.messages.len(), 1);
        assert_eq!(reloaded.meta.title, "帮我总结这段文字");
        assert_eq!(store.list().len(), 1);
    }
}