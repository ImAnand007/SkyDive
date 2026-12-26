use crate::{
    action::{InputAction, Proposal},
    geometry::{Point, Rect},
    observation::{GrayFrame, LiveElement, Observation, WindowInfo},
    risk::Risk,
    stop::{StopReason, StopToken},
};
use async_trait::async_trait;
use serde::Serialize;

#[derive(Debug, Clone, thiserror::Error)]
#[error("{0}")]
pub struct DesktopError(pub String);

/// The computer. Calls block, so the agent runs them off the async threads.
pub trait Desktop: Send + Sync {
    fn observe(&self) -> Result<Observation, DesktopError>;
    fn foreground(&self) -> Option<WindowInfo>;
    fn element_at(&self, p: Point) -> Option<LiveElement>;
    fn focused_element(&self) -> Option<LiveElement>;
    /// The installed app a name refers to. `perform` must open exactly this one.
    fn find_app(&self, name: &str) -> Option<String>;
    fn capture_gray(&self, area: Rect) -> Result<GrayFrame, DesktopError>;
    fn focus_window(&self, w: &WindowInfo) -> Result<(), DesktopError>;
    /// Must check `stop` between individual inputs and release every held key and button on return.
    fn perform(&self, action: &InputAction, stop: &StopToken) -> Result<(), DesktopError>;
    /// Whether physical mouse and keyboard use stops the task.
    fn set_takeover(&self, _stop: Option<StopToken>) {}
    /// Called around checking and performing input, so the app's own panel does not block clicks.
    fn set_input_active(&self, _active: bool) {}
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

pub struct ModelRequest<'a> {
    pub goal: &'a str,
    pub corrections: &'a [String],
    pub history: &'a [String],
    pub observation: &'a Observation,
    pub revision: u64,
}

pub struct ModelReply {
    pub proposal: Proposal,
    pub usage: Usage,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum ModelError {
    /// The reply could not be used. Asking again may help.
    #[error("{0}")]
    BadReply(String),
    /// Asking again will not help.
    #[error("{0}")]
    Fatal(String),
}

#[async_trait]
pub trait Model: Send + Sync {
    /// Slow one-off work, done before the first look so that no screenshot goes stale meanwhile.
    async fn prepare(&self) -> Result<(), ModelError> {
        Ok(())
    }
    async fn next(&self, request: ModelRequest<'_>) -> Result<ModelReply, ModelError>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApprovalRequest {
    pub description: String,
    pub reason: String,
    pub risk: Risk,
    pub window: String,
}

#[async_trait]
pub trait Human: Send + Sync {
    async fn approve(&self, request: ApprovalRequest) -> bool;
    async fn answer(&self, question: String) -> Option<String>;
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    Started { goal: String },
    Looking,
    Thinking,
    Acting { description: String },
    ActionDone { description: String, result: String },
    Rejected { description: String, reason: String },
    Said { text: String },
    Usage { input_tokens: u64, output_tokens: u64, step: u32, max_steps: u32 },
    Finished { outcome: Outcome },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    Completed { summary: String },
    GaveUp { reason: String },
    Stopped { reason: StopReason },
    LimitReached { reason: String },
    Failed { error: String },
}

pub trait Events: Send + Sync {
    fn emit(&self, event: AgentEvent);
}
