//! The one task that may run at a time, and the questions it is waiting on.

use crate::settings::{self, Shortcuts};
use async_trait::async_trait;
use serde::Serialize;
use skydive_claude::Claude;
use skydive_core::{
    agent::{Agent, Instructions, Limits},
    broker::Rules,
    mock::PracticeModel,
    ports::*,
    stop::{StopReason, StopToken},
};
use skydive_local::Local;
use skydive_windows::WinDesktop;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;

enum Waiting {
    Approval(oneshot::Sender<bool>),
    Answer(oneshot::Sender<String>),
}

/// Only the newest prompt can be answered, and only by its own id.
#[derive(Default)]
struct Prompts {
    next: AtomicU64,
    open: Mutex<Option<(u64, Waiting)>>,
}

impl Prompts {
    fn open(&self, w: Waiting) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        *self.open.lock().unwrap() = Some((id, w));
        id
    }
    fn take(&self, id: u64) -> Option<Waiting> {
        self.open.lock().unwrap().take_if(|(open, _)| *open == id).map(|(_, w)| w)
    }
}

#[derive(Clone)]
struct Ui {
    app: AppHandle,
    prompts: Arc<Prompts>,
}

#[derive(Serialize, Clone)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Prompt {
    Approval {
        id: u64,
        #[serde(flatten)]
        request: ApprovalRequest,
    },
    Question {
        id: u64,
        question: String,
    },
}

impl Ui {
    fn prompt(&self, p: Prompt) {
        let _ = self.app.emit("agent", p);
        // Make sure it can be seen, without taking the keyboard from the person.
        if let Some(w) = crate::panel(&self.app) {
            let _ = w.show();
        }
    }
}

impl Events for Ui {
    fn emit(&self, event: AgentEvent) {
        let _ = self.app.emit("agent", event);
    }
}

#[async_trait]
impl Human for Ui {
    async fn approve(&self, request: ApprovalRequest) -> bool {
        let (tx, rx) = oneshot::channel();
        let id = self.prompts.open(Waiting::Approval(tx));
        self.prompt(Prompt::Approval { id, request });
        rx.await.unwrap_or(false)
    }
    async fn answer(&self, question: String) -> Option<String> {
        let (tx, rx) = oneshot::channel();
        let id = self.prompts.open(Waiting::Answer(tx));
        self.prompt(Prompt::Question { id, question });
        rx.await.ok()
    }
}

struct Task {
    goal: String,
    instructions: Arc<Instructions>,
    history: Vec<String>,
}

enum Slot {
    Empty,
    Running { stop: StopToken, instructions: Arc<Instructions> },
    Ended(Task),
}

pub struct Session {
    desktop: Arc<WinDesktop>,
    prompts: Arc<Prompts>,
    slot: Arc<Mutex<Slot>>,
    pub shortcuts: Shortcuts,
}

impl Session {
    pub fn new(desktop: Arc<WinDesktop>, shortcuts: Shortcuts) -> Self {
        Self { desktop, prompts: Arc::default(), slot: Arc::new(Mutex::new(Slot::Empty)), shortcuts }
    }

    pub fn start(&self, app: &AppHandle, goal: String) -> Result<(), String> {
        let goal = goal.trim().to_string();
        if goal.is_empty() {
            return Err("Say what to do first".into());
        }
        self.launch(app, |_| Ok(Task { goal, instructions: Arc::default(), history: vec![] }))
    }

    /// Continues the last task with what it already did, optionally with a new instruction.
    pub fn resume(&self, app: &AppHandle, note: String) -> Result<(), String> {
        self.launch(app, |slot| match std::mem::replace(slot, Slot::Empty) {
            Slot::Ended(mut t) => {
                t.history.push("The user paused the task and may have changed things. Look again before going on".into());
                if !note.trim().is_empty() {
                    t.instructions.correct(note.trim().into());
                }
                Ok(t)
            }
            _ => Err("There is nothing to continue".into()),
        })
    }

    fn launch(&self, app: &AppHandle, task: impl FnOnce(&mut Slot) -> Result<Task, String>) -> Result<(), String> {
        // Without the hooks the person could not take over, so nothing may run.
        if !self.desktop.takeover_ready() {
            return Err("Tiller cannot watch for your mouse and keyboard, so it will not control the computer. Restart it and try again.".into());
        }
        let s = settings::load(app);
        let model: Arc<dyn Model> = if s.practice {
            Arc::new(PracticeModel)
        } else if s.model == settings::LOCAL {
            Arc::new(Local::new().map_err(|e| e.to_string())?)
        } else {
            Arc::new(Claude::new(settings::key().as_deref(), &s.model, s.effort.into()).map_err(|e| e.to_string())?)
        };

        let mut slot = self.slot.lock().unwrap();
        if matches!(*slot, Slot::Running { .. }) {
            return Err("A task is already running".into());
        }
        self.desktop.set_small_images(s.model == settings::LOCAL);
        let mut task = task(&mut slot)?;
        let stop = StopToken::default();
        *slot = Slot::Running { stop: stop.clone(), instructions: task.instructions.clone() };
        drop(slot);

        let ui = Arc::new(Ui { app: app.clone(), prompts: self.prompts.clone() });
        let agent = Agent {
            desktop: self.desktop.clone(),
            model,
            human: ui.clone(),
            events: ui.clone(),
            rules: Rules { autonomy: s.autonomy, ..Default::default() },
            limits: Limits::default(),
        };
        let slot = self.slot.clone();
        let desktop = self.desktop.clone();
        tauri::async_runtime::spawn(async move {
            // In its own task, so a crash is reported and does not leave the app stuck as "running".
            let run = tokio::spawn(async move {
                let instructions = task.instructions.clone();
                agent.run(&task.goal, instructions, stop, &mut task.history).await;
                task
            });
            let ended = run.await;
            // Whatever happened, the panel must be clickable and the watch off.
            desktop.set_takeover(None);
            desktop.set_input_active(false);
            match ended {
                Ok(task) => *slot.lock().unwrap() = Slot::Ended(task),
                Err(e) => {
                    *slot.lock().unwrap() = Slot::Empty;
                    ui.emit(AgentEvent::Finished { outcome: Outcome::Failed { error: format!("Tiller hit a bug and stopped the task: {e}") } });
                }
            }
        });
        Ok(())
    }

    pub fn correct(&self, text: String) -> Result<(), String> {
        match &*self.slot.lock().unwrap() {
            Slot::Running { instructions, .. } => {
                instructions.correct(text);
                Ok(())
            }
            _ => Err("The task has already ended".into()),
        }
    }

    pub fn stop(&self, reason: StopReason) {
        if let Slot::Running { stop, .. } = &*self.slot.lock().unwrap() {
            stop.stop(reason);
        }
    }

    pub fn approve(&self, id: u64, yes: bool) {
        if let Some(Waiting::Approval(tx)) = self.prompts.take(id) {
            let _ = tx.send(yes);
        }
    }

    pub fn answer(&self, id: u64, text: String) {
        if let Some(Waiting::Answer(tx)) = self.prompts.take(id) {
            let _ = tx.send(text);
        }
    }
}
