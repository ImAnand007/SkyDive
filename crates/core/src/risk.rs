//! Local risk rules. They look at what is really on screen, not at what the model claims, and every
//! rule can only raise the level.

use crate::{
    action::{ClickKind, InputAction, Key},
    observation::{LiveElement, WindowInfo},
};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    Low,
    Moderate,
    /// Affects other people, installs something or runs commands: needs approval.
    High,
    /// Money, deletion or security: needs approval with an extra pause.
    Critical,
    Prohibited,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assessment {
    pub risk: Risk,
    pub reason: String,
}

impl Assessment {
    fn new(risk: Risk, reason: impl Into<String>) -> Self {
        Self { risk, reason: reason.into() }
    }
    fn raise(&mut self, risk: Risk, reason: impl Into<String>) {
        if risk > self.risk {
            *self = Self::new(risk, reason);
        }
    }
}

/// The facts a decision is based on, read from the system just before acting.
#[derive(Debug, Clone, Default)]
pub struct Scene<'a> {
    pub hits: Vec<&'a LiveElement>,
    pub focused: Option<&'a LiveElement>,
    pub foreground: Option<&'a WindowInfo>,
    pub labels: Vec<&'a str>,
    pub model_says_sensitive: bool,
}

const PROTECTED: &[&str] = &[
    "consent", "credentialuibroker", "logonui", "lockapp", "securityhealthui", "securityhealthhost",
    "1password", "bitwarden", "keepass", "keepassxc", "lastpass", "dashlane", "protonpass",
];
const TERMINALS: &[&str] = &[
    "windowsterminal", "cmd", "powershell", "powershell_ise", "pwsh", "conhost", "openconsole", "wsl",
    "bash", "mintty", "wt", "alacritty", "wezterm-gui",
];
const TERMINAL_NAMES: &[&str] = &["terminal", "command prompt", "powershell", "cmd", "wsl", "git bash"];
const ADMIN_TOOLS: &[&str] = &["regedit", "mmc", "taskmgr", "msconfig", "diskpart", "msiexec"];
const MESSENGERS: &[&str] = &[
    "slack", "discord", "whatsapp", "telegram", "ms-teams", "teams", "outlook", "olk", "thunderbird",
    "signal", "skype", "messenger",
];
const BROWSERS: &[&str] = &["chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "arc", "comet"];

const CRITICAL_WORDS: &[&str] = &[
    "pay", "purchase", "buy", "checkout", "place order", "place your order", "transfer", "donate", "delete",
    "erase", "format", "uninstall", "factory reset", "reset this pc", "empty recycle bin", "wipe",
    "withdraw", "turn off", "disable",
];
const HIGH_WORDS: &[&str] = &[
    "send", "submit", "publish", "post", "tweet", "reply", "share", "invite", "upload", "install", "allow",
    "accept", "agree", "authorize", "approve", "confirm", "grant", "merge", "deploy", "sign in", "log in",
    "login", "sign up", "create account", "remove", "discard", "don t save", "overwrite", "replace",
    "subscribe", "unsubscribe", "run", "sign out", "log out", "shut down", "restart", "book", "order",
];

/// Lower-case words separated by single spaces, so "Don't save" and "don’t  save" compare equal.
fn words(s: &str) -> String {
    let spaced: String = s.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' }).collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn find_phrase<'a>(text: &str, phrases: &[&'a str]) -> Option<&'a str> {
    let text = format!(" {} ", words(text));
    phrases.iter().copied().find(|p| text.contains(&format!(" {p} ")))
}

fn is_any(process: &str, list: &[&str]) -> bool {
    list.contains(&process)
}

fn is_terminal(w: &WindowInfo, focused: Option<&LiveElement>) -> bool {
    is_any(&w.process, TERMINALS)
        // Terminals inside code editors.
        || focused.is_some_and(|f| find_phrase(&f.name, &["terminal"]).is_some())
        || (w.process == "explorer" && w.title == "Run")
}

fn judge_label(out: &mut Assessment, label: &str) {
    if let Some(w) = find_phrase(label, CRITICAL_WORDS) {
        out.raise(Risk::Critical, format!("\"{}\" looks like it could {w} something", short(label)));
    } else if find_phrase(label, HIGH_WORDS).is_some() {
        out.raise(Risk::High, format!("\"{}\" may affect other people, your files or an account", short(label)));
    }
}

fn short(s: &str) -> String {
    let s = s.trim();
    if s.chars().count() > 60 { format!("{}…", s.chars().take(60).collect::<String>()) } else { s.into() }
}

fn looks_like_card_number(text: &str) -> bool {
    let mut run: Vec<u32> = vec![];
    let check = |d: &[u32]| {
        (13..=19).contains(&d.len())
            && d.iter().rev().enumerate().map(|(i, &n)| if i % 2 == 1 { let m = n * 2; if m > 9 { m - 9 } else { m } } else { n }).sum::<u32>() % 10 == 0
    };
    for c in text.chars() {
        if let Some(d) = c.to_digit(10) {
            run.push(d);
        } else if c != ' ' && c != '-' {
            if check(&run) {
                return true;
            }
            run.clear();
        }
    }
    check(&run)
}

fn judge_enter(out: &mut Assessment, scene: &Scene, window: &WindowInfo) {
    let focused = scene.focused;
    if is_terminal(window, focused) {
        out.raise(Risk::High, "Enter would run a command");
    } else if is_any(&window.process, MESSENGERS) {
        out.raise(Risk::High, "Enter may send a message");
    } else if is_any(&window.process, BROWSERS) {
        let harmless = focused.is_some_and(|f| find_phrase(&f.name, &["address", "search", "url", "find"]).is_some());
        if !harmless {
            out.raise(Risk::High, "Enter may submit a form or send a message");
        }
    }
    if let Some(f) = focused.filter(|f| f.role != "edit" && f.role != "document") {
        judge_label(out, &f.name);
    }
}

pub fn assess(action: &InputAction, scene: &Scene) -> Assessment {
    let mut out = Assessment::new(Risk::Low, "Routine action");
    if scene.model_says_sensitive {
        out.raise(Risk::High, "The model flagged this as sensitive");
    }

    let keyboard = action.uses_keyboard();
    let windows = scene.hits.iter().map(|h| &h.window).chain(scene.foreground.filter(|_| keyboard));
    for w in windows {
        if is_any(&w.process, PROTECTED) {
            return Assessment::new(Risk::Prohibited, format!("{} is a security or password window", w.process));
        }
        if is_any(&w.process, ADMIN_TOOLS) {
            out.raise(Risk::High, format!("{} can change system settings", w.process));
        }
    }

    match action {
        InputAction::Scroll { .. } => {}
        InputAction::Click { kind, .. } => {
            let hit = scene.hits.first();
            let in_text = hit.is_some_and(|h| h.role == "edit");
            if !in_text {
                for l in scene.labels.iter().copied().chain(hit.map(|h| h.name.as_str())) {
                    judge_label(&mut out, l);
                }
            }
            if let Some(h) = hit {
                if h.window.process == "systemsettings" && matches!(h.role.as_str(), "button" | "checkbox" | "radio" | "combobox") {
                    out.raise(Risk::High, "This changes a Windows setting");
                }
                if h.name.is_empty() && !in_text {
                    out.raise(Risk::Moderate, "The target has no readable name");
                }
                if *kind == ClickKind::Double && find_phrase(&h.name, &["exe", "msi", "bat", "cmd", "ps1"]).is_some() {
                    out.raise(Risk::High, "This would run a program file");
                }
            }
        }
        InputAction::Drag { .. } => {
            out.raise(Risk::Moderate, "Dragging can move things");
            if scene.hits.iter().any(|h| h.window.process == "explorer") {
                out.raise(Risk::High, "Dragging here can move files");
            }
        }
        InputAction::OpenApp { name } => {
            for name in scene.labels.iter().copied().chain([name.as_str()]) {
                if find_phrase(name, TERMINAL_NAMES).is_some() || find_phrase(name, &["registry editor", "regedit"]).is_some() {
                    out.raise(Risk::High, "This app can run commands or change the system");
                }
                if find_phrase(name, &["uninstall"]).is_some() {
                    out.raise(Risk::Critical, "This may uninstall something");
                }
            }
        }
        InputAction::TypeText { text } => {
            if scene.focused.is_some_and(|f| f.is_password) {
                return Assessment::new(Risk::Prohibited, "Password fields are yours to fill in");
            }
            if looks_like_card_number(text) {
                return Assessment::new(Risk::Prohibited, "The text looks like a payment card number");
            }
            out.raise(Risk::Moderate, "Typing changes content");
            let window = scene.foreground.cloned().unwrap_or_default();
            if is_terminal(&window, scene.focused) {
                out.raise(Risk::High, "Text typed here can run as a command");
            }
            let lower = text.trim_start().to_ascii_lowercase();
            if lower.starts_with("javascript:") || lower.starts_with("data:") {
                out.raise(Risk::High, "This text could run code in a browser");
            }
            if text.contains(['\n', '\r']) {
                judge_enter(&mut out, scene, &window);
            }
        }
        InputAction::PressKeys { keys } => {
            let window = scene.foreground.cloned().unwrap_or_default();
            let has = |k| keys.contains(&k);
            out.raise(Risk::Moderate, "Keyboard shortcut");
            if has(Key::Enter) {
                if has(Key::Ctrl) {
                    out.raise(Risk::High, "Ctrl+Enter often sends or submits");
                }
                judge_enter(&mut out, scene, &window);
            }
            if has(Key::Space) && scene.focused.is_some_and(|f| f.role == "button") {
                judge_enter(&mut out, scene, &window);
            }
            if has(Key::Delete) && window.process == "explorer" {
                if has(Key::Shift) {
                    out.raise(Risk::Critical, "Shift+Delete removes files permanently");
                } else {
                    out.raise(Risk::High, "Delete removes the selected files");
                }
            }
            if is_terminal(&window, scene.focused) {
                out.raise(Risk::High, "Keys pressed here can run a command");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Point;

    fn el(process: &str, role: &str, name: &str) -> LiveElement {
        LiveElement {
            name: name.into(),
            role: role.into(),
            window: WindowInfo { process: process.into(), ..Default::default() },
            ..Default::default()
        }
    }
    fn click(hit: &LiveElement, label: &str) -> Risk {
        let a = InputAction::Click { at: Point { x: 0, y: 0 }, kind: ClickKind::Left };
        assess(&a, &Scene { hits: vec![hit], labels: vec![label], ..Default::default() }).risk
    }
    fn keyboard(a: InputAction, focused: &LiveElement) -> Risk {
        assess(&a, &Scene { focused: Some(focused), foreground: Some(&focused.window), ..Default::default() }).risk
    }
    fn typed(t: &str) -> InputAction {
        InputAction::TypeText { text: t.into() }
    }
    fn keys(k: &[Key]) -> InputAction {
        InputAction::PressKeys { keys: k.to_vec() }
    }

    #[test]
    fn a_harmless_label_cannot_hide_what_the_button_says() {
        assert_eq!(click(&el("chrome", "button", "Pay $40.00"), "Next page"), Risk::Critical);
        assert_eq!(click(&el("chrome", "button", "Don’t save"), "Close"), Risk::High);
        assert_eq!(click(&el("chrome", "pane", ""), "Send button"), Risk::High);
        assert_eq!(click(&el("notepad", "button", "Settings"), "Settings"), Risk::Low);
    }

    #[test]
    fn matches_whole_words_only() {
        assert_eq!(click(&el("chrome", "link", "Payload format-free postscript"), ""), Risk::Critical);
        assert_eq!(click(&el("chrome", "link", "Payload information posters"), ""), Risk::Low);
    }

    #[test]
    fn password_and_security_windows_are_off_limits() {
        let mut p = el("chrome", "edit", "Password");
        p.is_password = true;
        assert_eq!(keyboard(typed("hunter2"), &p), Risk::Prohibited);
        assert_eq!(click(&el("consent", "button", "Yes"), "Yes"), Risk::Prohibited);
        assert_eq!(keyboard(keys(&[Key::Enter]), &el("bitwarden", "edit", "")), Risk::Prohibited);
    }

    #[test]
    fn commands_need_approval_wherever_they_are_typed() {
        assert_eq!(keyboard(typed("dir"), &el("windowsterminal", "edit", "")), Risk::High);
        assert_eq!(keyboard(typed("dir"), &el("code", "edit", "Terminal 1, bash")), Risk::High);
        let mut run = el("explorer", "edit", "Open:");
        run.window.title = "Run".into();
        assert_eq!(keyboard(typed("cmd"), &run), Risk::High);
        let open = InputAction::OpenApp { name: "Windows PowerShell".into() };
        assert_eq!(assess(&open, &Scene::default()).risk, Risk::High);
    }

    #[test]
    fn enter_depends_on_where_it_lands() {
        let enter = || keys(&[Key::Enter]);
        assert_eq!(keyboard(enter(), &el("notepad", "document", "Text editor")), Risk::Moderate);
        assert_eq!(keyboard(enter(), &el("chrome", "edit", "Address and search bar")), Risk::Moderate);
        assert_eq!(keyboard(enter(), &el("chrome", "edit", "Message Dana")), Risk::High);
        assert_eq!(keyboard(typed("hi\n"), &el("slack", "edit", "Message")), Risk::High);
        assert_eq!(keyboard(enter(), &el("notepad", "button", "Delete")), Risk::Critical);
    }

    #[test]
    fn permanent_delete_is_critical_and_card_numbers_are_refused() {
        let files = el("explorer", "list item", "report.docx");
        assert_eq!(keyboard(keys(&[Key::Shift, Key::Delete]), &files), Risk::Critical);
        assert_eq!(keyboard(typed("4242 4242 4242 4242"), &el("chrome", "edit", "Notes")), Risk::Prohibited);
        assert_eq!(keyboard(typed("call 5551234567"), &el("chrome", "edit", "Notes")), Risk::Moderate);
    }
}
