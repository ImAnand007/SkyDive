use anthropic::types::beta::messages::{BetaTool, BetaToolUseBlock};
use schemars::JsonSchema;
use serde::{Deserialize, de::DeserializeOwned};
use skydive_core::action::{self, Action, ClickKind, ScrollDirection};

/// What to act on. Give element_id, or both x and y.
#[derive(Deserialize, JsonSchema)]
struct Target {
    /// The id from the controls list
    element_id: Option<u32>,
    /// Pixels from the left edge of the screenshot
    x: Option<i32>,
    /// Pixels from the top edge of the screenshot
    y: Option<i32>,
    /// A few words naming the target, such as "Save button"
    label: String,
}

impl From<Target> for action::Target {
    fn from(t: Target) -> Self {
        Self { element_id: t.element_id, x: t.x, y: t.y, label: t.label }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Click {
    Left,
    Double,
    Right,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Deserialize, JsonSchema)]
struct ClickInput {
    target: Target,
    kind: Click,
    /// What the screen should show afterwards
    expected_result: String,
    sensitive: bool,
}

#[derive(Deserialize, JsonSchema)]
struct DragInput {
    from: Target,
    to: Target,
    /// What the screen should show afterwards
    expected_result: String,
    sensitive: bool,
}

#[derive(Deserialize, JsonSchema)]
struct ScrollInput {
    target: Target,
    direction: Direction,
    /// Mouse wheel notches, 1 to 20. Three is about a third of a page
    notches: u32,
    /// What the screen should show afterwards
    expected_result: String,
}

#[derive(Deserialize, JsonSchema)]
struct TypeInput {
    /// Typed exactly as given. A line break presses Enter
    text: String,
    /// What the screen should show afterwards
    expected_result: String,
    sensitive: bool,
}

#[derive(Deserialize, JsonSchema)]
struct KeysInput {
    /// Pressed together, such as ["ctrl", "s"]. Names: ctrl, alt, shift, win, enter, tab, escape, backspace, delete, insert, space, home, end, page_up, page_down, up, down, left, right, f1 to f12, or one character
    keys: Vec<String>,
    /// What the screen should show afterwards
    expected_result: String,
    sensitive: bool,
}

#[derive(Deserialize, JsonSchema)]
struct OpenInput {
    /// The app's name in the Start menu, such as "Notepad"
    name: String,
    /// What the screen should show afterwards
    expected_result: String,
}

#[derive(Deserialize, JsonSchema)]
struct WaitInput {
    /// 100 to 10000
    milliseconds: u64,
}

#[derive(Deserialize, JsonSchema)]
struct TextInput {
    text: String,
}

pub fn all() -> Vec<BetaTool> {
    vec![
        BetaTool::strict_for_type::<ClickInput>("click").description("Click something on the screen"),
        BetaTool::strict_for_type::<DragInput>("drag").description("Press the left button on one place and release it on another"),
        BetaTool::strict_for_type::<ScrollInput>("scroll").description("Turn the mouse wheel over a place"),
        BetaTool::strict_for_type::<TypeInput>("type_text").description("Type text into the focused control"),
        BetaTool::strict_for_type::<KeysInput>("press_keys").description("Press a key or a keyboard shortcut"),
        BetaTool::strict_for_type::<OpenInput>("open_app").description("Open an installed app"),
        BetaTool::strict_for_type::<WaitInput>("wait").description("Wait for something that is loading"),
        BetaTool::strict_for_type::<TextInput>("say").description("Show the user a short message and keep working"),
        BetaTool::strict_for_type::<TextInput>("ask_user").description("Ask the user a question and wait for the answer"),
        BetaTool::strict_for_type::<TextInput>("complete").description("Finish, saying what was done"),
        BetaTool::strict_for_type::<TextInput>("give_up").description("Stop, saying why the request cannot be done"),
    ]
}

pub struct Decoded {
    pub action: Action,
    pub expected: String,
    pub sensitive: bool,
}

pub fn decode(call: &BetaToolUseBlock) -> Result<Decoded, String> {
    fn read<T: DeserializeOwned>(call: &BetaToolUseBlock) -> Result<T, String> {
        call.parse_input::<T>().map_err(|e| format!("the input for {} was not valid: {e}", call.name))
    }
    let done = |action, expected, sensitive| Ok(Decoded { action, expected, sensitive });
    match call.name.as_str() {
        "click" => {
            let i: ClickInput = read(call)?;
            let kind = match i.kind {
                Click::Left => ClickKind::Left,
                Click::Double => ClickKind::Double,
                Click::Right => ClickKind::Right,
            };
            done(Action::Click { target: i.target.into(), kind }, i.expected_result, i.sensitive)
        }
        "drag" => {
            let i: DragInput = read(call)?;
            done(Action::Drag { from: i.from.into(), to: i.to.into() }, i.expected_result, i.sensitive)
        }
        "scroll" => {
            let i: ScrollInput = read(call)?;
            let direction = match i.direction {
                Direction::Up => ScrollDirection::Up,
                Direction::Down => ScrollDirection::Down,
                Direction::Left => ScrollDirection::Left,
                Direction::Right => ScrollDirection::Right,
            };
            done(Action::Scroll { target: i.target.into(), direction, notches: i.notches }, i.expected_result, false)
        }
        "type_text" => {
            let i: TypeInput = read(call)?;
            done(Action::TypeText { text: i.text }, i.expected_result, i.sensitive)
        }
        "press_keys" => {
            let i: KeysInput = read(call)?;
            done(Action::PressKeys { keys: i.keys }, i.expected_result, i.sensitive)
        }
        "open_app" => {
            let i: OpenInput = read(call)?;
            done(Action::OpenApp { name: i.name }, i.expected_result, false)
        }
        "wait" => done(Action::Wait { ms: read::<WaitInput>(call)?.milliseconds }, String::new(), false),
        "say" => done(Action::Say { text: read::<TextInput>(call)?.text }, String::new(), false),
        "ask_user" => done(Action::AskUser { question: read::<TextInput>(call)?.text }, String::new(), false),
        "complete" => done(Action::Complete { summary: read::<TextInput>(call)?.text }, String::new(), false),
        "give_up" => done(Action::GiveUp { reason: read::<TextInput>(call)?.text }, String::new(), false),
        other => Err(format!("there is no tool called {other}")),
    }
}
