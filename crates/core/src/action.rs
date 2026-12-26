use crate::geometry::Point;
use serde::{Deserialize, Serialize};

/// What the model points at. An element id from the current observation is preferred, because it
/// can be checked by name; coordinates are for things UI Automation cannot see.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub element_id: Option<u32>,
    pub x: Option<i32>,
    pub y: Option<i32>,
    /// The model's own description. It can only raise the risk level, never lower it.
    pub label: String,
}

impl Target {
    pub fn element(id: u32, label: &str) -> Self {
        Self { element_id: Some(id), x: None, y: None, label: label.into() }
    }
    pub fn point(x: i32, y: i32, label: &str) -> Self {
        Self { element_id: None, x: Some(x), y: Some(y), label: label.into() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickKind {
    Left,
    Double,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrollDirection {
    Up,
    Down,
    Left,
    Right,
}

/// Everything the model may ask for. There is deliberately no "run a command" action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Click { target: Target, kind: ClickKind },
    Drag { from: Target, to: Target },
    Scroll { target: Target, direction: ScrollDirection, notches: u32 },
    TypeText { text: String },
    PressKeys { keys: Vec<String> },
    OpenApp { name: String },
    Wait { ms: u64 },
    Say { text: String },
    AskUser { question: String },
    Complete { summary: String },
    GiveUp { reason: String },
}

/// An action whose targets have been turned into desktop coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputAction {
    Click { at: Point, kind: ClickKind },
    Drag { from: Point, to: Point },
    Scroll { at: Point, direction: ScrollDirection, notches: u32 },
    TypeText { text: String },
    PressKeys { keys: Vec<Key> },
    OpenApp { name: String },
}

impl InputAction {
    pub fn points(&self) -> Vec<Point> {
        match self {
            Self::Click { at, .. } | Self::Scroll { at, .. } => vec![*at],
            Self::Drag { from, to } => vec![*from, *to],
            _ => vec![],
        }
    }
    pub fn uses_keyboard(&self) -> bool {
        matches!(self, Self::TypeText { .. } | Self::PressKeys { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Ctrl,
    Alt,
    Shift,
    Win,
    Enter,
    Tab,
    Escape,
    Backspace,
    Delete,
    Insert,
    Space,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
    F(u8),
    Char(char),
}

impl Key {
    pub fn parse(name: &str) -> Option<Key> {
        let n = name.trim().to_ascii_lowercase();
        Some(match n.as_str() {
            "ctrl" | "control" => Key::Ctrl,
            "alt" => Key::Alt,
            "shift" => Key::Shift,
            "win" | "windows" | "meta" | "super" => Key::Win,
            "enter" | "return" => Key::Enter,
            "tab" => Key::Tab,
            "esc" | "escape" => Key::Escape,
            "backspace" => Key::Backspace,
            "delete" | "del" => Key::Delete,
            "insert" => Key::Insert,
            "space" => Key::Space,
            "home" => Key::Home,
            "end" => Key::End,
            "pageup" | "page_up" => Key::PageUp,
            "pagedown" | "page_down" => Key::PageDown,
            "up" => Key::Up,
            "down" => Key::Down,
            "left" => Key::Left,
            "right" => Key::Right,
            _ => {
                if let Some(f) = n.strip_prefix('f').and_then(|d| d.parse::<u8>().ok()) {
                    return (1..=12).contains(&f).then_some(Key::F(f));
                }
                let mut chars = n.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) if c.is_ascii_graphic() => Key::Char(c),
                    _ => return None,
                }
            }
        })
    }
}

/// One decision from the model, tied to the exact screen and instructions it was based on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    pub action: Action,
    pub expected_result: String,
    /// The model may flag an action as sensitive. Saying it is safe has no effect.
    pub sensitive: bool,
    pub frame_id: u64,
    pub revision: u64,
}
