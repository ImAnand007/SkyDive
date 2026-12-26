use serde::Serialize;
use std::sync::Arc;
use tokio::sync::watch;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    /// The Stop button or the emergency shortcut.
    User,
    /// The person used the mouse or keyboard.
    Takeover,
    Shutdown,
}

/// A one-way latch shared by the UI, the input hooks and the executor. It never waits on the model
/// or the network. Each task gets a new one, so a stopped task cannot be revived by accident.
#[derive(Debug, Clone)]
pub struct StopToken(Arc<watch::Sender<Option<StopReason>>>);

impl Default for StopToken {
    fn default() -> Self {
        Self(Arc::new(watch::channel(None).0))
    }
}

impl StopToken {
    /// The first reason wins. Returns whether this call was the one that stopped it.
    pub fn stop(&self, reason: StopReason) -> bool {
        self.0.send_if_modified(|current| {
            let first = current.is_none();
            if first {
                *current = Some(reason);
            }
            first
        })
    }
    pub fn reason(&self) -> Option<StopReason> {
        *self.0.borrow()
    }
    pub fn is_stopped(&self) -> bool {
        self.reason().is_some()
    }
    pub async fn stopped(&self) -> StopReason {
        let mut rx = self.0.subscribe();
        // The sender lives in `self`, so the channel cannot close while we wait.
        rx.wait_for(|r| r.is_some()).await.ok().and_then(|r| *r).unwrap_or(StopReason::Shutdown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn first_reason_wins_and_late_waiters_see_it() {
        let t = StopToken::default();
        assert!(t.stop(StopReason::Takeover));
        assert!(!t.clone().stop(StopReason::User));
        assert_eq!(t.stopped().await, StopReason::Takeover);
    }
}
