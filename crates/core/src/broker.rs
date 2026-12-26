//! The gate between a model's proposal and the mouse and keyboard. The model cannot authorise its
//! own actions: this code re-reads the desktop and decides.

use crate::{
    action::{Action, InputAction, Key, Proposal, Target},
    geometry::{Point, Rect},
    observation::{LiveElement, Observation, UiElement, WindowInfo},
    ports::{ApprovalRequest, Desktop},
    risk::{self, Risk, Scene},
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Autonomy {
    /// Ask before every mouse or keyboard action.
    AskAlways,
    /// Ask only when the local rules rate the action high or critical. There is no "never ask".
    #[default]
    AskRisky,
}

#[derive(Debug, Clone)]
pub struct Rules {
    pub autonomy: Autonomy,
    pub max_age: Duration,
    /// Mean brightness difference around a target above which the screen counts as changed.
    pub max_patch_difference: f32,
}

impl Default for Rules {
    fn default() -> Self {
        Self { autonomy: Autonomy::default(), max_age: Duration::from_secs(60), max_patch_difference: 18.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Ask(ApprovalRequest),
    /// Do nothing, tell the model why, and look at the screen again.
    Reject(String),
}

/// A proposal with its targets worked out, not yet approved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub input: InputAction,
    targets: Vec<(Option<UiElement>, String)>,
    sensitive: bool,
    frame_id: u64,
    revision: u64,
}

impl Resolved {
    pub fn describe(&self) -> String {
        let name = |i: usize| match &self.targets[i] {
            (Some(e), _) if !e.name.is_empty() => format!("\"{}\"", e.name),
            (_, label) => format!("\"{label}\""),
        };
        match &self.input {
            InputAction::Click { kind, .. } => {
                let verb = match kind {
                    crate::action::ClickKind::Left => "Click",
                    crate::action::ClickKind::Double => "Double-click",
                    crate::action::ClickKind::Right => "Right-click",
                };
                format!("{verb} {}", name(0))
            }
            InputAction::Drag { .. } => format!("Drag {} to {}", name(0), name(1)),
            InputAction::Scroll { direction, .. } => format!("Scroll {} in {}", format!("{direction:?}").to_lowercase(), name(0)),
            InputAction::TypeText { text } => format!("Type \"{text}\""),
            InputAction::PressKeys { keys } => {
                let names: Vec<_> = keys
                    .iter()
                    .map(|k| match k {
                        Key::Char(c) => c.to_uppercase().to_string(),
                        Key::F(n) => format!("F{n}"),
                        k => format!("{k:?}"),
                    })
                    .collect();
                format!("Press {}", names.join("+"))
            }
            InputAction::OpenApp { name } => format!("Open {name}"),
        }
    }
}

const MAX_TEXT: usize = 4000;

/// Turns a proposal into input, or explains why it cannot be. `None` means it needs no input at all.
pub fn resolve(p: &Proposal, obs: &Observation) -> Result<Option<Resolved>, String> {
    let mut targets = vec![];
    let mut locate = |t: &Target| -> Result<Point, String> {
        let (at, element) = match (t.element_id, t.x, t.y) {
            (Some(id), _, _) => {
                let e = obs.elements.iter().find(|e| e.id == id).ok_or(format!("There is no element {id} on this screen"))?;
                (e.rect.center(), Some(e.clone()))
            }
            (None, Some(x), Some(y)) => {
                (obs.transform.to_screen(x, y).ok_or(format!("({x}, {y}) is outside the screenshot"))?, None)
            }
            _ => return Err("The target needs an element_id, or both x and y".into()),
        };
        targets.push((element, t.label.clone()));
        Ok(at)
    };
    let input = match &p.action {
        Action::Click { target, kind } => InputAction::Click { at: locate(target)?, kind: *kind },
        Action::Drag { from, to } => InputAction::Drag { from: locate(from)?, to: locate(to)? },
        Action::Scroll { target, direction, notches } => {
            InputAction::Scroll { at: locate(target)?, direction: *direction, notches: (*notches).clamp(1, 20) }
        }
        Action::TypeText { text } if text.is_empty() => return Err("There is no text to type".into()),
        Action::TypeText { text } if text.chars().count() > MAX_TEXT => {
            return Err(format!("Type at most {MAX_TEXT} characters at a time"));
        }
        Action::TypeText { text } => InputAction::TypeText { text: text.clone() },
        Action::PressKeys { keys } => {
            let keys = keys.iter().map(|k| Key::parse(k).ok_or(format!("Unknown key \"{k}\""))).collect::<Result<Vec<_>, _>>()?;
            if keys.is_empty() || keys.len() > 4 {
                return Err("Press between one and four keys together".into());
            }
            InputAction::PressKeys { keys }
        }
        Action::OpenApp { name } if name.trim().is_empty() || name.contains(['\\', '/', ':', '"', '%']) => {
            return Err("Give the app's Start menu name, not a path or command".into());
        }
        Action::OpenApp { name } => InputAction::OpenApp { name: name.trim().into() },
        _ => return Ok(None),
    };
    Ok(Some(Resolved { input, targets, sensitive: p.sensitive, frame_id: p.frame_id, revision: p.revision }))
}

const PATCH: i32 = 48;

/// Checks a resolved action against the desktop as it is now. Run it again after an approval,
/// because the screen may have changed while the person was deciding.
pub fn check(r: &Resolved, obs: &Observation, revision: u64, rules: &Rules, desktop: &dyn Desktop) -> Verdict {
    if r.revision != revision {
        return Verdict::Reject("The instructions changed after this was planned".into());
    }
    if r.frame_id != obs.frame_id {
        return Verdict::Reject("This was planned from an older screenshot".into());
    }
    if Instant::now().duration_since(obs.captured_at) > rules.max_age {
        return Verdict::Reject("The screenshot is too old".into());
    }

    let foreground = desktop.foreground();
    if r.input.uses_keyboard() && foreground.as_ref().map(|w| w.handle) != Some(obs.window.handle) {
        let now = foreground.map(|w| w.title).unwrap_or_default();
        return Verdict::Reject(format!("The active window changed to \"{now}\", so keys would go to the wrong place"));
    }

    let mut hits = vec![];
    for (at, (expected, _)) in r.input.points().into_iter().zip(&r.targets) {
        let Some(hit) = desktop.element_at(at) else {
            return Verdict::Reject("Could not tell what is under the target".into());
        };
        if let Some(e) = expected
            && let Err(why) = same_target(e, &hit, &obs.window)
        {
            return Verdict::Reject(why);
        }
        let around = Rect::new(at.x - PATCH / 2, at.y - PATCH / 2, PATCH, PATCH);
        let Some(area) = around.intersect(&obs.transform.display) else {
            return Verdict::Reject("The target is off the screen".into());
        };
        match desktop.capture_gray(area).ok().and_then(|now| obs.gray.difference(&now)) {
            Some(d) if d <= rules.max_patch_difference => {}
            Some(_) => return Verdict::Reject("The screen changed around the target".into()),
            None => return Verdict::Reject("Could not check the target on screen".into()),
        }
        hits.push(hit);
    }

    // Judge the app that would really open, not the name the model used for it.
    let app = match &r.input {
        InputAction::OpenApp { name } => match desktop.find_app(name) {
            Some(app) => Some(app),
            None => return Verdict::Reject(format!("There is no installed app called \"{name}\"")),
        },
        _ => None,
    };

    let focused = if r.input.uses_keyboard() { desktop.focused_element() } else { None };
    let assessment = risk::assess(
        &r.input,
        &Scene {
            hits: hits.iter().collect(),
            focused: focused.as_ref(),
            foreground: foreground.as_ref(),
            labels: r.targets.iter().map(|(_, l)| l.as_str()).chain(app.as_deref()).collect(),
            model_says_sensitive: r.sensitive,
        },
    );
    if assessment.risk == Risk::Prohibited {
        return Verdict::Reject(format!("Not allowed: {}", assessment.reason));
    }
    if assessment.risk >= Risk::High || rules.autonomy == Autonomy::AskAlways {
        let window = hits.first().map(|h| h.window.title.clone()).or(foreground.map(|w| w.title)).unwrap_or_default();
        return Verdict::Ask(ApprovalRequest {
            description: app.map_or_else(|| r.describe(), |a| format!("Open {a}")),
            reason: assessment.reason,
            risk: assessment.risk,
            window,
        });
    }
    Verdict::Allow
}

fn same_target(expected: &UiElement, hit: &LiveElement, window: &WindowInfo) -> Result<(), String> {
    if hit.window.handle != window.handle {
        return Err(format!("\"{}\" is covered by another window, \"{}\"", expected.name, hit.window.title));
    }
    let same_name = hit.name == expected.name;
    // Hit testing often returns the text or icon inside a button.
    let inside = expected.rect.contains(hit.rect.center());
    // Or an unnamed container, when the element itself does not take part in hit testing.
    let unnamed_parent = hit.name.is_empty() && hit.rect.contains(expected.rect.center());
    if same_name || inside || unnamed_parent || expected.name.is_empty() {
        Ok(())
    } else {
        Err(format!("Expected \"{}\" but found \"{}\"", expected.name, hit.name))
    }
}
