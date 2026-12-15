//! Turn / task state machine and cancellation registry.
//!
//! States mirror the design spec:
//! `queued -> reading-context -> model-running -> awaiting-confirmation -> applying -> completed`
//! with `cancelled`, `failed`, `needs-user-input`, `stale-context` as terminal or
//! side states.

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::watch;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TaskState {
    Queued,
    ReadingContext,
    ModelRunning,
    AwaitingConfirmation,
    Applying,
    Completed,
    Cancelled,
    Failed,
    NeedsUserInput,
    StaleContext,
}

impl TaskState {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            TaskState::Completed | TaskState::Cancelled | TaskState::Failed
        )
    }

    /// Allowed forward transitions of the task machine.
    pub fn can_transition_to(self, next: TaskState) -> bool {
        use TaskState::*;
        match self {
            Queued => matches!(next, ReadingContext | ModelRunning | Cancelled | Failed),
            ReadingContext => matches!(next, ModelRunning | Cancelled | Failed | StaleContext),
            ModelRunning => matches!(
                next,
                AwaitingConfirmation | NeedsUserInput | Cancelled | Failed
            ),
            AwaitingConfirmation => matches!(next, Applying | Cancelled | Failed | NeedsUserInput),
            Applying => matches!(next, Completed | Cancelled | Failed),
            NeedsUserInput => matches!(next, ModelRunning | Cancelled | Failed),
            StaleContext => matches!(next, ReadingContext | Cancelled | Failed),
            Completed | Cancelled | Failed => false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskSnapshot {
    pub id: String,
    pub session_id: String,
    pub state: TaskState,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
    pub detail: Option<String>,
}

struct Task {
    snapshot: TaskSnapshot,
    cancel_tx: watch::Sender<bool>,
}

/// Registry of in-flight turns, keyed by task id.
#[derive(Clone, Default)]
pub struct TaskEngine {
    inner: Arc<RwLock<HashMap<String, Task>>>,
}

impl TaskEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn create(&self, session_id: &str) -> (String, watch::Receiver<bool>) {
        let id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = watch::channel(false);
        let now = chrono::Utc::now();
        let task = Task {
            snapshot: TaskSnapshot {
                id: id.clone(),
                session_id: session_id.to_string(),
                state: TaskState::Queued,
                created_at: now,
                updated_at: now,
                detail: None,
            },
            cancel_tx: tx,
        };
        self.inner.write().insert(id.clone(), task);
        (id, rx)
    }

    pub fn set_state(&self, id: &str, state: TaskState, detail: Option<String>) -> bool {
        let mut guard = self.inner.write();
        let Some(task) = guard.get_mut(id) else {
            return false;
        };
        task.snapshot.state = state;
        task.snapshot.updated_at = chrono::Utc::now();
        task.snapshot.detail = detail;
        true
    }

    pub fn get(&self, id: &str) -> Option<TaskSnapshot> {
        self.inner.read().get(id).map(|t| t.snapshot.clone())
    }

    pub fn cancel(&self, id: &str) -> bool {
        let guard = self.inner.read();
        if let Some(task) = guard.get(id) {
            let _ = task.cancel_tx.send(true);
            true
        } else {
            false
        }
    }

    /// Cancel every task belonging to a session (used by `session/cancel` and
    /// `session/close`).
    pub fn cancel_session(&self, session_id: &str) -> usize {
        let guard = self.inner.read();
        let mut n = 0;
        for task in guard.values() {
            if task.snapshot.session_id == session_id && !task.snapshot.state.is_terminal() {
                let _ = task.cancel_tx.send(true);
                n += 1;
            }
        }
        n
    }

    pub fn finish(&self, id: &str) {
        self.inner.write().remove(id);
    }

    pub fn active_count(&self) -> usize {
        self.inner
            .read()
            .values()
            .filter(|t| !t.snapshot.state.is_terminal())
            .count()
    }

    pub fn list(&self) -> Vec<TaskSnapshot> {
        self.inner.read().values().map(|t| t.snapshot.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transitions_follow_the_state_machine() {
        assert!(TaskState::Queued.can_transition_to(TaskState::ModelRunning));
        assert!(TaskState::ModelRunning.can_transition_to(TaskState::AwaitingConfirmation));
        assert!(TaskState::Applying.can_transition_to(TaskState::Completed));
        assert!(!TaskState::Completed.can_transition_to(TaskState::ModelRunning));
    }

    #[tokio::test]
    async fn cancel_propagates_to_receiver() {
        let engine = TaskEngine::new();
        let (id, mut rx) = engine.create("s1");
        assert!(engine.cancel(&id));
        rx.changed().await.unwrap();
        assert!(*rx.borrow());
        engine.finish(&id);
        assert!(engine.get(&id).is_none());
    }
}