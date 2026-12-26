//! Drives a real window with the real mouse and keyboard. Run it on a desktop nobody is using:
//! `cargo test -p skydive-windows --test live -- --ignored --nocapture`
#![cfg(windows)]

use async_trait::async_trait;
use skydive_core::{action::*, agent::*, broker::Rules, observation::*, ports::*, stop::*};
use skydive_windows::WinDesktop;
use std::{
    collections::VecDeque,
    path::PathBuf,
    process::{Child, Command},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

struct Fixture(Child, PathBuf);

impl Fixture {
    fn open() -> Self {
        let dir = std::env::temp_dir().join(format!("skydive-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (exe, state) = (dir.join("fixture.exe"), dir.join("state.txt"));
        let csc = PathBuf::from(std::env::var_os("WINDIR").unwrap()).join(r"Microsoft.NET\Framework64\v4.0.30319\csc.exe");
        let source = concat!(env!("CARGO_MANIFEST_DIR"), r"\tests\fixture.cs");
        let built = Command::new(csc).args(["/nologo", "/target:winexe"]).arg(format!("/out:{}", exe.display())).arg(source).status().unwrap();
        assert!(built.success());
        let child = Command::new(exe).arg(&state).spawn().unwrap();
        for _ in 0..100 {
            if state.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // Let the opening animation finish.
        std::thread::sleep(Duration::from_millis(400));
        Self(child, state)
    }
    /// Bold clicks, Send clicks, password length, notes.
    fn state(&self) -> (u32, u32, u32, String) {
        std::thread::sleep(Duration::from_millis(250));
        let s = std::fs::read_to_string(&self.1).unwrap();
        let mut p = s.splitn(4, '\n');
        let mut n = || p.next().unwrap().parse().unwrap();
        let (a, b, c) = (n(), n(), n());
        (a, b, c, p.next().unwrap().into())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_dir_all(self.1.parent().unwrap());
    }
}

fn find<'a>(o: &'a Observation, name: &str) -> &'a UiElement {
    o.elements.iter().find(|e| e.name == name).unwrap_or_else(|| panic!("no {name} in {:#?}", o.elements))
}

/// Picks targets by name from what was really observed, as a model would.
enum Do {
    Click(&'static str),
    ClickAt(&'static str),
    Type(&'static str),
}

struct Script(Mutex<VecDeque<Do>>);

#[async_trait]
impl Model for Script {
    async fn next(&self, r: ModelRequest<'_>) -> Result<ModelReply, ModelError> {
        let o = r.observation;
        let click = |target| Action::Click { target, kind: ClickKind::Left };
        let action = match self.0.lock().unwrap().pop_front() {
            Some(Do::Click(n)) => click(Target::element(find(o, n).id, n)),
            Some(Do::ClickAt(n)) => {
                let (x, y) = o.transform.to_image(find(o, n).rect.center()).unwrap();
                click(Target::point(x, y, "a harmless spot"))
            }
            Some(Do::Type(t)) => Action::TypeText { text: t.into() },
            None => Action::Complete { summary: "done".into() },
        };
        let proposal = Proposal { action, expected_result: "a change".into(), sensitive: false, frame_id: o.frame_id, revision: r.revision };
        Ok(ModelReply { proposal, usage: Usage::default() })
    }
}

#[derive(Default)]
struct SaysNo(Mutex<Vec<String>>);

#[async_trait]
impl Human for SaysNo {
    async fn approve(&self, r: ApprovalRequest) -> bool {
        self.0.lock().unwrap().push(r.reason);
        false
    }
    async fn answer(&self, _: String) -> Option<String> {
        None
    }
}

struct Print;
impl Events for Print {
    fn emit(&self, e: AgentEvent) {
        if !matches!(e, AgentEvent::Looking | AgentEvent::Thinking) {
            println!("  {e:?}");
        }
    }
}

/// Input without our signature, which is what a person's looks like to the hook.
fn person_presses_shift() {
    let k = |flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_SHIFT, dwFlags: flags, ..Default::default() } } };
    unsafe { SendInput(&[k(KEYBD_EVENT_FLAGS(0)), k(KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32) };
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the real mouse and keyboard"]
async fn drives_a_real_window() {
    let _ = unsafe { windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let fixture = Fixture::open();
    let desktop = WinDesktop::new();
    assert!(desktop.takeover_ready());
    let ours = desktop.foreground().unwrap();
    assert_eq!(ours.title, "SkyDive test window", "the test window did not get the focus");

    let t = Instant::now();
    let o = desktop.observe().unwrap();
    println!("look: {:?}, {} controls, {} KB, {}x{}", t.elapsed(), o.elements.len(), o.jpeg.len() / 1024, o.transform.image_w, o.transform.image_h);
    assert!(find(&o, "Password").is_password);
    assert!(!find(&o, "Notes").is_password);

    println!("agent:");
    let human = Arc::new(SaysNo::default());
    let steps = [
        Do::Click("Notes"),
        Do::Type("Hello, wörld ✓ 🪂\nline 2"),
        Do::Click("Bold"),
        // By element, then by bare coordinates with a misleading label.
        Do::Click("Send"),
        Do::ClickAt("Send"),
        Do::Click("Password"),
        Do::Type("hunter2"),
    ];
    let agent = Agent {
        desktop: desktop.clone(),
        model: Arc::new(Script(Mutex::new(steps.into()))),
        human: human.clone(),
        events: Arc::new(Print),
        rules: Rules::default(),
        limits: Limits::default(),
    };
    let mut history = vec![];
    let outcome = agent.run("test", Arc::default(), StopToken::default(), &mut history).await;
    assert_eq!(outcome, Outcome::Completed { summary: "done".into() }, "{history:#?}");
    assert_eq!(fixture.state(), (1, 0, 0, "Hello, wörld ✓ 🪂\nline 2".into()), "{history:#?}");
    assert_eq!(human.0.lock().unwrap().len(), 2, "both ways of clicking Send must ask");
    assert!(history.last().unwrap().contains("Password fields are yours"), "{history:#?}");

    // A person's key press must cut off typing that is under way.
    let o = desktop.observe().unwrap();
    let stop = StopToken::default();
    desktop.perform(&InputAction::Click { at: find(&o, "Notes").rect.center(), kind: ClickKind::Left }, &stop).unwrap();
    let before = fixture.state().3.len();
    desktop.set_takeover(Some(stop.clone()));
    let (d, s) = (desktop.clone(), stop.clone());
    let typing = std::thread::spawn(move || (d.perform(&InputAction::TypeText { text: "x".repeat(2000) }, &s), Instant::now()));
    std::thread::sleep(Duration::from_millis(1000));
    let pressed = Instant::now();
    person_presses_shift();
    let (result, ended) = typing.join().unwrap();
    desktop.set_takeover(None);
    let typed = fixture.state().3.len() - before;
    println!("takeover: input ended {:?} after the key press, {typed} of 2000 typed", ended - pressed);
    assert!(result.is_err());
    assert_eq!(stop.reason(), Some(StopReason::Takeover));
    assert!((1..2000).contains(&typed));
    assert!(ended - pressed < Duration::from_millis(100));
}
