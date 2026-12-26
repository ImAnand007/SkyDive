//! Look, decide, check, act, check again. One action per look, so no action is ever queued behind
//! a screen the model has not seen.

use crate::{
    action::{Action, InputAction},
    broker::{self, Resolved, Rules, Verdict},
    observation::Observation,
    ports::*,
    stop::{StopReason, StopToken},
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Debug, Clone)]
pub struct Limits {
    pub max_steps: u32,
    pub max_tokens: u64,
    pub model_timeout: Duration,
    /// Rejected, failed or no-effect steps in a row before giving up.
    pub max_stuck: u32,
    /// How long to wait for the screen to settle after an action.
    pub settle: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_steps: 40,
            max_tokens: 400_000,
            model_timeout: Duration::from_secs(60),
            max_stuck: 6,
            settle: Duration::from_millis(2500),
        }
    }
}

/// The instructions, which the person can add to while the task runs. Each addition raises the
/// revision, and that invalidates anything planned from the old instructions.
#[derive(Debug, Default)]
pub struct Instructions(Mutex<(Vec<String>, u64)>);

impl Instructions {
    pub fn correct(&self, text: String) {
        let mut g = self.0.lock().unwrap();
        g.0.push(text);
        g.1 += 1;
    }
    fn snapshot(&self) -> (Vec<String>, u64) {
        self.0.lock().unwrap().clone()
    }
}

pub struct Agent {
    pub desktop: Arc<dyn Desktop>,
    pub model: Arc<dyn Model>,
    pub human: Arc<dyn Human>,
    pub events: Arc<dyn Events>,
    pub rules: Rules,
    pub limits: Limits,
}

enum Flow {
    Next { note: String, stuck: bool },
    End(Outcome),
}

impl Agent {
    /// `history` holds what earlier runs of the same task did, so a task can continue after a takeover.
    pub async fn run(&self, goal: &str, instructions: Arc<Instructions>, stop: StopToken, history: &mut Vec<String>) -> Outcome {
        self.events.emit(AgentEvent::Started { goal: goal.into() });
        self.desktop.set_takeover(Some(stop.clone()));
        let outcome = self.steps(goal, &instructions, &stop, history).await;
        self.desktop.set_takeover(None);
        self.events.emit(AgentEvent::Finished { outcome: outcome.clone() });
        outcome
    }

    async fn steps(&self, goal: &str, instructions: &Instructions, stop: &StopToken, history: &mut Vec<String>) -> Outcome {
        let mut usage = Usage::default();
        let mut stuck = 0;
        let ready = tokio::select! {
            biased;
            reason = stop.stopped() => return Outcome::Stopped { reason },
            r = self.model.prepare() => r,
        };
        if let Err(e) = ready {
            return Outcome::Failed { error: e.to_string() };
        }
        for step in 1..=self.limits.max_steps {
            if let Some(reason) = stop.reason() {
                return Outcome::Stopped { reason };
            }
            self.events.emit(AgentEvent::Looking);
            let obs = match self.blocking(|d| d.observe()).await {
                Ok(o) => Arc::new(o),
                Err(e) => return Outcome::Failed { error: format!("Could not read the screen: {e}") },
            };
            let (corrections, revision) = instructions.snapshot();
            self.events.emit(AgentEvent::Thinking);
            let request = ModelRequest { goal, corrections: &corrections, history, observation: &obs, revision };
            let reply = tokio::select! {
                biased;
                reason = stop.stopped() => return Outcome::Stopped { reason },
                r = tokio::time::timeout(self.limits.model_timeout, self.model.next(request)) => r,
            };
            let flow = match reply {
                Err(_) => Flow::Next { note: "The model took too long to answer".into(), stuck: true },
                Ok(Err(ModelError::Fatal(error))) => return Outcome::Failed { error },
                Ok(Err(ModelError::BadReply(e))) => Flow::Next { note: format!("Your last reply could not be used: {e}"), stuck: true },
                Ok(Ok(reply)) => {
                    usage.input_tokens += reply.usage.input_tokens;
                    usage.output_tokens += reply.usage.output_tokens;
                    self.events.emit(AgentEvent::Usage {
                        input_tokens: usage.input_tokens,
                        output_tokens: usage.output_tokens,
                        step,
                        max_steps: self.limits.max_steps,
                    });
                    self.handle(reply.proposal, &obs, instructions, stop).await
                }
            };
            match flow {
                Flow::End(outcome) => return outcome,
                Flow::Next { note, stuck: s } => {
                    history.push(note);
                    stuck = if s { stuck + 1 } else { 0 };
                }
            }
            if stuck >= self.limits.max_stuck {
                return Outcome::LimitReached { reason: format!("No progress in the last {stuck} steps") };
            }
            if usage.input_tokens + usage.output_tokens >= self.limits.max_tokens {
                return Outcome::LimitReached { reason: format!("Reached the limit of {} tokens", self.limits.max_tokens) };
            }
        }
        Outcome::LimitReached { reason: format!("Reached the limit of {} steps", self.limits.max_steps) }
    }

    async fn handle(&self, p: crate::action::Proposal, obs: &Arc<Observation>, instructions: &Instructions, stop: &StopToken) -> Flow {
        let next = |note: String, stuck| Flow::Next { note, stuck };
        // Instructions that arrived while the model was thinking outrank everything it decided,
        // including "done".
        if instructions.snapshot().1 != p.revision {
            return next("The user changed the instructions, so your last decision was dropped".into(), false);
        }
        match &p.action {
            Action::Complete { summary } => return Flow::End(Outcome::Completed { summary: summary.clone() }),
            Action::GiveUp { reason } => return Flow::End(Outcome::GaveUp { reason: reason.clone() }),
            Action::Say { text } => {
                self.events.emit(AgentEvent::Said { text: text.clone() });
                return next(format!("You told the user: {text}"), false);
            }
            Action::Wait { ms } => {
                let ms = (*ms).clamp(100, 10_000);
                tokio::select! {
                    _ = stop.stopped() => {}
                    _ = tokio::time::sleep(Duration::from_millis(ms)) => {}
                }
                // Counts as stuck, so a model that only ever waits is stopped.
                return next(format!("Waited {ms} ms"), true);
            }
            Action::AskUser { question } => {
                let answer = match self.with_human(stop, self.human.answer(question.clone())).await {
                    Ok(a) => a,
                    Err(reason) => return Flow::End(Outcome::Stopped { reason }),
                };
                self.refocus(obs).await;
                return next(
                    match answer {
                        Some(a) => format!("You asked: {question} The user answered: {a}"),
                        None => format!("You asked: {question} The user did not answer"),
                    },
                    false,
                );
            }
            _ => {}
        }

        let resolved = match broker::resolve(&p, obs) {
            Ok(Some(r)) => r,
            Ok(None) => return next("That action does nothing".into(), true),
            Err(reason) => {
                self.events.emit(AgentEvent::Rejected { description: "Unusable action".into(), reason: reason.clone() });
                return next(format!("Not done: {reason}"), true);
            }
        };
        let description = resolved.describe();
        let reject = |reason: String| {
            self.events.emit(AgentEvent::Rejected { description: description.clone(), reason: reason.clone() });
            next(format!("Not done: {description}. {reason}"), true)
        };

        match self.check(&resolved, obs, instructions).await {
            Verdict::Reject(reason) => return reject(reason),
            Verdict::Allow => {}
            Verdict::Ask(request) => {
                match self.with_human(stop, self.human.approve(request.clone())).await {
                    Err(reason) => return Flow::End(Outcome::Stopped { reason }),
                    Ok(false) => return reject("The user said no. Do not try this again another way".into()),
                    Ok(true) => {}
                }
                self.refocus(obs).await;
                // The approval covers exactly what was shown. Anything different is a new decision.
                match self.check(&resolved, obs, instructions).await {
                    Verdict::Reject(reason) => return reject(reason),
                    Verdict::Ask(again) if again != request => return reject("It changed while waiting for approval".into()),
                    _ => {}
                }
            }
        }

        if let Some(reason) = stop.reason() {
            return Flow::End(Outcome::Stopped { reason });
        }
        self.events.emit(AgentEvent::Acting { description: description.clone() });
        let (input, token) = (resolved.input.clone(), stop.clone());
        let done = self
            .blocking(move |d| {
                d.set_input_active(true);
                let r = d.perform(&input, &token);
                d.set_input_active(false);
                r
            })
            .await;
        if let Some(reason) = stop.reason() {
            return Flow::End(Outcome::Stopped { reason });
        }
        if let Err(e) = done {
            return reject(e.to_string());
        }
        let (result, changed) = self.verify(&resolved.input, obs, stop).await;
        self.events.emit(AgentEvent::ActionDone { description: description.clone(), result: result.clone() });
        next(format!("{description}. Expected: {}. Seen: {result}", p.expected_result), !changed)
    }

    async fn check(&self, r: &Resolved, obs: &Arc<Observation>, instructions: &Instructions) -> Verdict {
        let (r, obs, rules, revision) = (r.clone(), obs.clone(), self.rules.clone(), instructions.snapshot().1);
        self.blocking(move |d| {
            d.set_input_active(true);
            let v = broker::check(&r, &obs, revision, &rules, d);
            d.set_input_active(false);
            v
        })
        .await
    }

    /// Reports only what was measured. Whether it was the right effect is for the next look.
    async fn verify(&self, input: &InputAction, before: &Arc<Observation>, stop: &StopToken) -> (String, bool) {
        let deadline = tokio::time::Instant::now() + self.limits.settle;
        let area = before.transform.display;
        let mut last = None;
        let mut seen = 0;
        loop {
            tokio::select! {
                _ = stop.stopped() => break,
                _ = tokio::time::sleep(Duration::from_millis(120)) => {}
            }
            let (now, window) = self.blocking(move |d| (d.capture_gray(area).ok(), d.foreground())).await;
            let switched = window.as_ref().is_some_and(|w| w.handle != before.window.handle);
            if let Some(now) = now {
                seen = now.changed_tiles(&before.gray);
                let settled = last.as_ref().is_some_and(|l| now.changed_tiles(l) == 0);
                last = Some(now);
                // Opening an app is only visible once its window arrives.
                let waiting = matches!(input, InputAction::OpenApp { .. }) && !switched;
                if settled && (seen > 0 || switched) && !waiting {
                    return match window.filter(|_| switched) {
                        Some(w) => (format!("the active window is now \"{}\"", w.title), true),
                        None => ("the screen changed".into(), true),
                    };
                }
            }
            if tokio::time::Instant::now() >= deadline {
                break;
            }
        }
        if seen > 0 { ("the screen changed and is still moving".into(), true) } else { ("nothing visible changed".into(), false) }
    }

    /// While the person is answering, their mouse and keyboard must not count as a takeover.
    async fn with_human<T>(&self, stop: &StopToken, f: impl Future<Output = T>) -> Result<T, StopReason> {
        self.desktop.set_takeover(None);
        let r = tokio::select! {
            biased;
            reason = stop.stopped() => Err(reason),
            v = f => Ok(v),
        };
        self.desktop.set_takeover(Some(stop.clone()));
        r
    }

    async fn refocus(&self, obs: &Arc<Observation>) {
        let w = obs.window.clone();
        // A failure shows up in the check that follows.
        let _ = self.blocking(move |d| d.focus_window(&w)).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
    }

    async fn blocking<T: Send + 'static>(&self, f: impl FnOnce(&dyn Desktop) -> T + Send + 'static) -> T {
        let d = self.desktop.clone();
        tokio::task::spawn_blocking(move || f(&*d)).await.expect("a desktop call panicked")
    }
}
