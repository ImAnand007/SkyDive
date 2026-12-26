//! Asks a small vision model on this computer, run by Ollama, for the next action. Small models are
//! poor at free-form tool calls, so the reply is held to a flat JSON schema that only allows actions
//! and control ids that exist right now.

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};
use skydive_core::{
    action::{Action, ClickKind, Proposal, ScrollDirection, Target},
    ports::*,
    prompt::{SAFETY, clip, describe},
};
use std::time::Duration;

/// About 3.4 GB, which fits a graphics card with 6 GB.
pub const MODEL: &str = "qwen3.5:4b";
/// Always this computer. Screenshots must not leave it in this mode.
const SERVER: &str = "http://127.0.0.1:11434";
const CONTEXT: u32 = 8192;
const KEEP_LOADED: &str = "10m";
/// This model family points at a 1000 by 1000 grid whatever the size of the picture.
const GRID: i32 = 1000;
/// White, and the size of a real screenshot.
const BLANK: &[u8] = include_bytes!("blank.jpg");

const CHOOSING: &str = "\
You operate a Windows computer for the user, one action at a time. Each turn you get the user's \
request, a log of what has happened, the controls Windows reports, and a screenshot of the screen as \
it is now. Reply with one JSON object: a short thought, then one action.

Choosing actions
- First check in the screenshot whether the last action worked. If it did not, try something different.
- To open an app, use open_app with its Start menu name. Do this first if the app is not the active window.
- To click something in the controls list, use click_control with its id. Use click_at only for things that are not listed. x and y go from 0 to 1000, from the top left. Use double_click_at only to open files and folders, and right_click_at only to get a menu.
- To enter text, numbers or sums, use type_text, never the on-screen keys. Give all of it at once: for 5 times 3 in Calculator, type 5*3= in a single action. A line break presses Enter. Click a field first if it is not focused.
- Use complete only when the screenshot shows the request is done. If there is a result, read it from the screen and include it. If the request cannot be done, use give_up.
- Use ask_user when a password, a verification code, a CAPTCHA or payment details are needed. Never type those yourself.
";

/// Goes last, because a small model follows what it read most recently. Without it, this one pressed
/// the same button again and again, and entered sums one key at a time.
fn reminder(history: &[String]) -> String {
    let last = history.last().map_or(String::new(), |h| {
        format!(
            "\nYour last action: {}\nIf that worked, do the step after it. Do not repeat it unless more of the same is needed, such as scrolling further.",
            clip(h, 500)
        )
    });
    format!("{last}\n{TYPING}\n")
}

const TYPING: &str = "If the next step is to enter text or a sum, use type_text with all of it in one go, such as 5*3= in Calculator. Do not click number keys.";

pub struct Local {
    http: reqwest::Client,
    server: String,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Choice {
    ClickControl { element_id: u32, label: String, expected: String, sensitive: bool },
    ClickAt { x: i32, y: i32, label: String, expected: String, sensitive: bool },
    DoubleClickAt { x: i32, y: i32, label: String, expected: String, sensitive: bool },
    RightClickAt { x: i32, y: i32, label: String, expected: String, sensitive: bool },
    ScrollAt { x: i32, y: i32, direction: ScrollDirection, notches: u32, expected: String },
    TypeText { text: String, expected: String, sensitive: bool },
    PressKeys { keys: Vec<String>, expected: String, sensitive: bool },
    OpenApp { name: String, expected: String },
    Wait { milliseconds: u64 },
    Say { text: String },
    AskUser { text: String },
    Complete { text: String },
    GiveUp { text: String },
}

fn schema(ids: &[u32]) -> Value {
    let text = || json!({"type": "string"});
    let flag = || json!({"type": "boolean"});
    let grid = || json!({"type": "integer", "minimum": 0, "maximum": GRID});
    let one = |name: &str, fields: Vec<(&str, Value)>| {
        let mut p = serde_json::Map::new();
        p.insert("thought".into(), text());
        p.insert("action".into(), json!({"type": "string", "enum": [name]}));
        p.extend(fields.into_iter().map(|(k, v)| (k.to_string(), v)));
        let required: Vec<_> = p.keys().cloned().collect();
        json!({"type": "object", "properties": p, "required": required, "additionalProperties": false})
    };
    // Separate actions, because a small model given a button to choose picks the wrong one.
    let click = |name| one(name, vec![("x", grid()), ("y", grid()), ("label", text()), ("expected", text()), ("sensitive", flag())]);
    let mut all = vec![
        one("open_app", vec![("name", text()), ("expected", text())]),
        one("type_text", vec![("text", text()), ("expected", text()), ("sensitive", flag())]),
        one("press_keys", vec![("keys", json!({"type": "array", "items": text(), "minItems": 1, "maxItems": 4})), ("expected", text()), ("sensitive", flag())]),
        click("click_at"),
        click("double_click_at"),
        click("right_click_at"),
        one(
            "scroll_at",
            vec![
                ("x", grid()),
                ("y", grid()),
                ("direction", json!({"type": "string", "enum": ["up", "down", "left", "right"]})),
                ("notches", json!({"type": "integer", "minimum": 1, "maximum": 20})),
                ("expected", text()),
            ],
        ),
        one("wait", vec![("milliseconds", json!({"type": "integer", "minimum": 100, "maximum": 10000}))]),
        one("say", vec![("text", text())]),
        one("ask_user", vec![("text", text())]),
        one("complete", vec![("text", text())]),
        one("give_up", vec![("text", text())]),
    ];
    if !ids.is_empty() {
        all.push(one(
            "click_control",
            vec![("element_id", json!({"type": "integer", "enum": ids})), ("label", text()), ("expected", text()), ("sensitive", flag())],
        ));
    }
    json!({"anyOf": all})
}

fn decode(reply: &str, size: (u32, u32)) -> Result<(Action, String, bool), String> {
    let at = |x: i32, y: i32, label: &str| {
        let scale = |v: i32, side: u32| (v.clamp(0, GRID) * side as i32 / GRID).min(side as i32 - 1);
        Target::point(scale(x, size.0), scale(y, size.1), label)
    };
    let none = String::new;
    Ok(match serde_json::from_str(reply).map_err(|e| format!("it was not valid: {e}"))? {
        Choice::ClickControl { element_id, label, expected, sensitive } => {
            (Action::Click { target: Target::element(element_id, &label), kind: ClickKind::Left }, expected, sensitive)
        }
        Choice::ClickAt { x, y, label, expected, sensitive } => {
            (Action::Click { target: at(x, y, &label), kind: ClickKind::Left }, expected, sensitive)
        }
        Choice::DoubleClickAt { x, y, label, expected, sensitive } => {
            (Action::Click { target: at(x, y, &label), kind: ClickKind::Double }, expected, sensitive)
        }
        Choice::RightClickAt { x, y, label, expected, sensitive } => {
            (Action::Click { target: at(x, y, &label), kind: ClickKind::Right }, expected, sensitive)
        }
        Choice::ScrollAt { x, y, direction, notches, expected } => {
            (Action::Scroll { target: at(x, y, "the page"), direction, notches }, expected, false)
        }
        Choice::TypeText { text, expected, sensitive } => (Action::TypeText { text }, expected, sensitive),
        Choice::PressKeys { keys, expected, sensitive } => (Action::PressKeys { keys }, expected, sensitive),
        Choice::OpenApp { name, expected } => (Action::OpenApp { name }, expected, false),
        Choice::Wait { milliseconds } => (Action::Wait { ms: milliseconds }, none(), false),
        Choice::Say { text } => (Action::Say { text }, none(), false),
        Choice::AskUser { text } => (Action::AskUser { question: text }, none(), false),
        Choice::Complete { text } => (Action::Complete { summary: text }, none(), false),
        Choice::GiveUp { text } => (Action::GiveUp { reason: text }, none(), false),
    })
}

#[derive(Deserialize)]
struct Reply {
    message: Message,
    done_reason: Option<String>,
    #[serde(default)]
    prompt_eval_count: u64,
    #[serde(default)]
    eval_count: u64,
}

#[derive(Deserialize)]
struct Message {
    content: String,
}

impl Local {
    pub fn new() -> Result<Self, ModelError> {
        Self::at(SERVER)
    }

    /// For tests.
    pub fn at(server: &str) -> Result<Self, ModelError> {
        // A system-wide proxy would otherwise be offered the screenshots.
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(180))
            .build()
            .map_err(|e| ModelError::Fatal(format!("Could not set up the local model: {e}")))?;
        Ok(Self { http, server: server.into() })
    }

    async fn post(&self, path: &str, body: &Value) -> Result<reqwest::Response, ModelError> {
        let r = self.http.post(format!("{}{path}", self.server)).json(body).send().await.map_err(|e| {
            if e.is_connect() {
                ModelError::Fatal("Ollama is not running. Open Ollama from the Start menu, then try again.".into())
            } else {
                ModelError::BadReply(format!("the local model did not answer: {e}"))
            }
        })?;
        let status = r.status();
        if status.is_success() {
            return Ok(r);
        }
        let why = clip(&r.text().await.unwrap_or_default(), 300);
        Err(ModelError::Fatal(if status.as_u16() == 404 {
            format!("The free model is not downloaded yet. Run this in a terminal: ollama pull {MODEL}")
        } else {
            format!("The local model could not run ({status}): {why}")
        }))
    }
}

#[async_trait]
impl Model for Local {
    /// Loads the model and has it look at a blank picture. The first picture after loading can take
    /// over a minute, and later ones a second or two.
    async fn prepare(&self) -> Result<(), ModelError> {
        let body = json!({
            "model": MODEL,
            "messages": [{"role": "user", "content": "Say ok", "images": [base64(BLANK)]}],
            "think": false,
            "stream": false,
            "keep_alive": KEEP_LOADED,
            "options": {"num_ctx": CONTEXT, "num_predict": 1},
        });
        self.post("/api/chat", &body).await.map(drop)
    }

    async fn next(&self, r: ModelRequest<'_>) -> Result<ModelReply, ModelError> {
        let obs = r.observation;
        let ids: Vec<u32> = obs.elements.iter().map(|e| e.id).collect();
        let body = json!({
            "model": MODEL,
            "messages": [
                {"role": "system", "content": format!("{CHOOSING}\n{SAFETY}")},
                {"role": "user", "content": describe(&r, Some(GRID)) + &reminder(r.history), "images": [base64(&obs.jpeg)]},
            ],
            "format": schema(&ids),
            "think": false,
            "stream": false,
            "keep_alive": KEEP_LOADED,
            "options": {"num_ctx": CONTEXT, "num_predict": 600, "temperature": 0},
        });
        let reply: Reply =
            self.post("/api/chat", &body).await?.json().await.map_err(|e| ModelError::BadReply(format!("it was not readable: {e}")))?;
        if reply.done_reason.as_deref() == Some("length") {
            return Err(ModelError::BadReply("it was cut off. Keep it short".into()));
        }
        #[cfg(debug_assertions)]
        eprintln!("local model: {}", reply.message.content);
        let size = (obs.transform.image_w, obs.transform.image_h);
        let (action, expected_result, sensitive) = decode(&reply.message.content, size).map_err(ModelError::BadReply)?;
        Ok(ModelReply {
            proposal: Proposal { action, expected_result, sensitive, frame_id: obs.frame_id, revision: r.revision },
            usage: Usage { input_tokens: reply.prompt_eval_count, output_tokens: reply.eval_count },
        })
    }
}

fn base64(bytes: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { SET[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard() {
        for (raw, want) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(raw.as_bytes()), want);
        }
    }

    #[test]
    fn grid_positions_become_pixels_inside_the_picture() {
        let r = r#"{"thought":"t","action":"click_at","x":1000,"y":500,"label":"Send","expected":"e","sensitive":true}"#;
        let (a, _, sensitive) = decode(r, (1280, 720)).unwrap();
        assert_eq!(a, Action::Click { target: Target::point(1279, 360, "Send"), kind: ClickKind::Left });
        assert!(sensitive);
    }

    #[test]
    fn a_right_click_has_to_be_chosen_by_name() {
        let kind = |action: &str| {
            let r = format!(r#"{{"thought":"t","action":"{action}","x":1,"y":1,"label":"File","expected":"e","sensitive":false}}"#);
            match decode(&r, (100, 100)).unwrap().0 {
                Action::Click { kind, .. } => kind,
                a => panic!("{a:?}"),
            }
        };
        assert_eq!([kind("click_at"), kind("right_click_at"), kind("double_click_at")], [ClickKind::Left, ClickKind::Right, ClickKind::Double]);
    }

    #[test]
    fn only_listed_controls_can_be_chosen() {
        assert!(schema(&[3, 9]).to_string().contains(r#""element_id":{"type":"integer","enum":[3,9]}"#));
        assert!(!schema(&[]).to_string().contains("click_control"));
        // The thought has to be written before the choice it is meant to inform.
        assert!(schema(&[]).to_string().starts_with(r#"{"anyOf":[{"type":"object","properties":{"thought""#));
    }

    #[test]
    fn the_reminder_repeats_only_the_last_action() {
        let r = reminder(&["Open Calculator".into(), "Type \"48\"".into()]);
        assert!(r.contains("Your last action: Type \"48\"") && !r.contains("Open Calculator"));
        assert!(!reminder(&[]).contains("last action"));
    }

    #[test]
    fn unknown_actions_are_refused() {
        assert!(decode(r#"{"thought":"t","action":"run_command","text":"x"}"#, (10, 10)).is_err());
    }
}
