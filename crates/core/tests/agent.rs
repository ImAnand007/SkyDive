use async_trait::async_trait;
use skydive_core::{action::*, agent::*, broker::*, geometry::*, observation::*, ports::*, risk::Risk, stop::*};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const SCREEN: Rect = Rect::new(0, 0, 320, 240);

#[derive(Clone)]
struct World {
    window: WindowInfo,
    button: UiElement,
    focused: LiveElement,
    /// Overrides what is under the pointer.
    cover: Option<LiveElement>,
    shade: u8,
    frame: u64,
    performed: Vec<InputAction>,
    takeover: Vec<bool>,
    age: Duration,
    inert: bool,
}

struct FakeDesktop(Mutex<World>);

fn window(handle: isize, title: &str) -> WindowInfo {
    WindowInfo { handle, pid: 1, title: title.into(), process: "notepad".into(), rect: SCREEN }
}

impl FakeDesktop {
    fn new(button: &str) -> Arc<Self> {
        let w = window(1, "Editor");
        Arc::new(Self(Mutex::new(World {
            focused: LiveElement { role: "document".into(), window: w.clone(), ..Default::default() },
            window: w,
            button: UiElement { id: 1, name: button.into(), role: "button".into(), rect: Rect::new(100, 100, 40, 20), is_password: false },
            cover: None,
            shade: 0,
            frame: 0,
            performed: vec![],
            takeover: vec![],
            age: Duration::ZERO,
            inert: false,
        })))
    }
    fn edit(&self, f: impl FnOnce(&mut World)) {
        f(&mut self.0.lock().unwrap())
    }
    fn performed(&self) -> Vec<InputAction> {
        self.0.lock().unwrap().performed.clone()
    }
}

impl Desktop for FakeDesktop {
    fn observe(&self) -> Result<Observation, DesktopError> {
        let gray = Arc::new(self.capture_gray(SCREEN)?);
        let mut w = self.0.lock().unwrap();
        w.frame += 1;
        Ok(Observation {
            frame_id: w.frame,
            captured_at: Instant::now().checked_sub(w.age).unwrap(),
            jpeg: Arc::default(),
            gray,
            transform: FrameTransform { display: SCREEN, image_w: 320, image_h: 240 },
            window: w.window.clone(),
            elements: vec![w.button.clone()],
        })
    }
    fn foreground(&self) -> Option<WindowInfo> {
        Some(self.0.lock().unwrap().window.clone())
    }
    fn element_at(&self, _: Point) -> Option<LiveElement> {
        let w = self.0.lock().unwrap();
        Some(w.cover.clone().unwrap_or(LiveElement {
            name: w.button.name.clone(),
            role: "button".into(),
            rect: w.button.rect,
            is_password: false,
            window: w.window.clone(),
        }))
    }
    fn focused_element(&self) -> Option<LiveElement> {
        Some(self.0.lock().unwrap().focused.clone())
    }
    fn find_app(&self, name: &str) -> Option<String> {
        match name {
            "Term" => Some("Windows Terminal".into()),
            "Notepad" => Some("Notepad".into()),
            _ => None,
        }
    }
    fn capture_gray(&self, r: Rect) -> Result<GrayFrame, DesktopError> {
        let shade = self.0.lock().unwrap().shade;
        Ok(GrayFrame { rect: r, data: vec![shade; (r.w * r.h) as usize] })
    }
    fn focus_window(&self, _: &WindowInfo) -> Result<(), DesktopError> {
        Ok(())
    }
    fn perform(&self, a: &InputAction, stop: &StopToken) -> Result<(), DesktopError> {
        assert!(!stop.is_stopped(), "input after a stop");
        let mut w = self.0.lock().unwrap();
        w.performed.push(a.clone());
        if !w.inert {
            w.shade = w.shade.wrapping_add(60);
        }
        Ok(())
    }
    fn set_takeover(&self, stop: Option<StopToken>) {
        self.edit(|w| w.takeover.push(stop.is_some()));
    }
}

type Hook = Box<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Script {
    actions: Mutex<VecDeque<Action>>,
    /// Runs after the decision is made and before it is used: the window in which screens go stale.
    before_reply: Option<Hook>,
    seen_history: Mutex<Vec<String>>,
}

#[async_trait]
impl Model for Script {
    async fn next(&self, r: ModelRequest<'_>) -> Result<ModelReply, ModelError> {
        *self.seen_history.lock().unwrap() = r.history.to_vec();
        let action = self.actions.lock().unwrap().pop_front().unwrap_or(Action::Complete { summary: "done".into() });
        if let Some(h) = &self.before_reply {
            h();
        }
        Ok(ModelReply {
            proposal: Proposal { action, expected_result: "x".into(), sensitive: false, frame_id: r.observation.frame_id, revision: r.revision },
            usage: Usage { input_tokens: 100, output_tokens: 10 },
        })
    }
}

struct Person {
    says: bool,
    asked: Mutex<Vec<ApprovalRequest>>,
    meanwhile: Option<Hook>,
}

#[async_trait]
impl Human for Person {
    async fn approve(&self, r: ApprovalRequest) -> bool {
        self.asked.lock().unwrap().push(r);
        if let Some(h) = &self.meanwhile {
            h();
            tokio::task::yield_now().await;
        }
        self.says
    }
    async fn answer(&self, _: String) -> Option<String> {
        Some("blue".into())
    }
}

struct Quiet;
impl Events for Quiet {
    fn emit(&self, _: AgentEvent) {}
}

struct Run {
    outcome: Outcome,
    history: Vec<String>,
    asked: Vec<ApprovalRequest>,
}

struct Setup {
    desktop: Arc<FakeDesktop>,
    actions: Vec<Action>,
    before_reply: Option<Hook>,
    says: bool,
    meanwhile: Option<Hook>,
    stop: StopToken,
    instructions: Arc<Instructions>,
    rules: Rules,
}

impl Setup {
    fn new(desktop: &Arc<FakeDesktop>, actions: Vec<Action>) -> Self {
        Self {
            desktop: desktop.clone(),
            actions,
            before_reply: None,
            says: true,
            meanwhile: None,
            stop: StopToken::default(),
            instructions: Arc::default(),
            rules: Rules::default(),
        }
    }
    async fn run(self) -> Run {
        let person = Arc::new(Person { says: self.says, asked: Mutex::default(), meanwhile: self.meanwhile });
        let agent = Agent {
            desktop: self.desktop,
            model: Arc::new(Script { actions: Mutex::new(self.actions.into()), before_reply: self.before_reply, ..Default::default() }),
            human: person.clone(),
            events: Arc::new(Quiet),
            rules: self.rules,
            limits: Limits { settle: Duration::from_millis(300), max_stuck: 3, max_steps: 8, ..Default::default() },
        };
        let mut history = vec![];
        let outcome = agent.run("goal", self.instructions, self.stop, &mut history).await;
        let asked = person.asked.lock().unwrap().clone();
        Run { outcome, history, asked }
    }
}

fn click() -> Action {
    Action::Click { target: Target::element(1, "the button"), kind: ClickKind::Left }
}
fn completed(o: &Outcome) -> bool {
    matches!(o, Outcome::Completed { .. })
}

#[tokio::test]
async fn a_safe_click_runs_without_asking() {
    let d = FakeDesktop::new("Bold");
    let r = Setup::new(&d, vec![click()]).run().await;
    assert!(completed(&r.outcome));
    assert_eq!(d.performed(), [InputAction::Click { at: Point { x: 120, y: 110 }, kind: ClickKind::Left }]);
    assert!(r.asked.is_empty());
    assert!(r.history[0].contains("the screen changed"), "{:?}", r.history);
}

#[tokio::test]
async fn a_risky_click_waits_for_a_yes_and_a_no_is_final() {
    let d = FakeDesktop::new("Send");
    let r = Setup::new(&d, vec![click()]).run().await;
    assert_eq!((r.asked.len(), r.asked[0].risk, d.performed().len()), (1, Risk::High, 1));

    let d = FakeDesktop::new("Send");
    let mut s = Setup::new(&d, vec![click()]);
    s.says = false;
    let r = s.run().await;
    assert!(d.performed().is_empty());
    assert!(r.history[0].contains("The user said no"));
}

#[tokio::test]
async fn human_input_during_an_approval_is_not_a_takeover() {
    let d = FakeDesktop::new("Send");
    Setup::new(&d, vec![click()]).run().await;
    assert_eq!(d.0.lock().unwrap().takeover, [true, false, true, false]);
}

#[tokio::test]
async fn a_notification_over_the_button_blocks_the_click() {
    let d = FakeDesktop::new("Bold");
    let d2 = d.clone();
    let mut s = Setup::new(&d, vec![click()]);
    s.before_reply = Some(Box::new(move || {
        d2.edit(|w| w.cover = Some(LiveElement { name: "New message".into(), window: window(9, "Toast"), ..Default::default() }))
    }));
    let r = s.run().await;
    assert!(d.performed().is_empty());
    assert!(r.history[0].contains("covered by another window"), "{:?}", r.history);
}

#[tokio::test]
async fn a_changed_screen_blocks_the_click() {
    let d = FakeDesktop::new("Bold");
    let d2 = d.clone();
    let mut s = Setup::new(&d, vec![click()]);
    s.before_reply = Some(Box::new(move || d2.edit(|w| w.shade = 200)));
    let r = s.run().await;
    assert!(d.performed().is_empty());
    assert!(r.history[0].contains("changed around the target"));
}

#[tokio::test]
async fn typing_never_goes_to_a_window_that_took_focus() {
    let d = FakeDesktop::new("Bold");
    let d2 = d.clone();
    let mut s = Setup::new(&d, vec![Action::TypeText { text: "secret".into() }]);
    s.before_reply = Some(Box::new(move || d2.edit(|w| w.window = window(2, "Chat"))));
    let r = s.run().await;
    assert!(d.performed().is_empty());
    assert!(r.history[0].contains("wrong place"));
}

#[tokio::test]
async fn an_approval_does_not_carry_over_to_a_changed_button() {
    let d = FakeDesktop::new("Send");
    let d2 = d.clone();
    let mut s = Setup::new(&d, vec![click()]);
    s.meanwhile = Some(Box::new(move || {
        d2.edit(|w| {
            let window = w.window.clone();
            w.cover = Some(LiveElement { name: "Delete everything".into(), rect: Rect::new(105, 105, 20, 10), window, ..Default::default() })
        })
    }));
    let r = s.run().await;
    assert!(d.performed().is_empty());
    assert!(r.history[0].contains("changed while waiting"), "{:?}", r.history);
}

#[tokio::test]
async fn an_old_screenshot_is_not_acted_on() {
    let d = FakeDesktop::new("Bold");
    d.edit(|w| w.age = Duration::from_secs(61));
    let r = Setup::new(&d, vec![click()]).run().await;
    assert!(d.performed().is_empty());
    assert!(r.history[0].contains("too old"));
}

#[tokio::test]
async fn new_instructions_cancel_what_was_planned_even_done() {
    let d = FakeDesktop::new("Bold");
    let instructions = Arc::new(Instructions::default());
    let (i, once) = (instructions.clone(), Mutex::new(true));
    let mut s = Setup::new(&d, vec![Action::Complete { summary: "too early".into() }]);
    s.instructions = instructions;
    s.before_reply = Some(Box::new(move || {
        if std::mem::take(&mut *once.lock().unwrap()) {
            i.correct("Java, not Python".into());
        }
    }));
    let r = s.run().await;
    assert_eq!(r.outcome, Outcome::Completed { summary: "done".into() });
    assert!(r.history[0].contains("changed the instructions"));
}

#[tokio::test]
async fn stopping_while_the_model_thinks_or_the_person_decides_prevents_input() {
    let d = FakeDesktop::new("Bold");
    let mut s = Setup::new(&d, vec![click()]);
    let stop = s.stop.clone();
    s.before_reply = Some(Box::new(move || {
        stop.stop(StopReason::Takeover);
    }));
    assert_eq!(s.run().await.outcome, Outcome::Stopped { reason: StopReason::Takeover });
    assert!(d.performed().is_empty());

    let d = FakeDesktop::new("Send");
    let mut s = Setup::new(&d, vec![click()]);
    let stop = s.stop.clone();
    s.meanwhile = Some(Box::new(move || {
        stop.stop(StopReason::User);
    }));
    assert_eq!(s.run().await.outcome, Outcome::Stopped { reason: StopReason::User });
    assert!(d.performed().is_empty());
}

#[tokio::test]
async fn a_model_that_gets_nowhere_is_stopped() {
    let d = FakeDesktop::new("Bold");
    d.edit(|w| w.inert = true);
    let r = Setup::new(&d, vec![click(); 8]).run().await;
    assert!(matches!(r.outcome, Outcome::LimitReached { .. }));
    assert_eq!(d.performed().len(), 3);
}

#[tokio::test]
async fn invented_targets_and_paths_are_refused() {
    let d = FakeDesktop::new("Bold");
    let bad = vec![
        Action::Click { target: Target::element(77, "ghost"), kind: ClickKind::Left },
        Action::Click { target: Target::point(5000, 5, "far away"), kind: ClickKind::Left },
        Action::OpenApp { name: r"C:\Windows\System32\cmd.exe".into() },
    ];
    let r = Setup::new(&d, bad).run().await;
    assert!(d.performed().is_empty());
    assert_eq!(r.history.len(), 3);
}

#[tokio::test]
async fn ask_always_covers_harmless_actions_too() {
    let d = FakeDesktop::new("Bold");
    let mut s = Setup::new(&d, vec![click()]);
    s.rules.autonomy = Autonomy::AskAlways;
    assert_eq!(s.run().await.asked.len(), 1);
}

#[tokio::test]
async fn opening_an_app_is_judged_by_the_app_that_would_open() {
    let open = |n: &str| vec![Action::OpenApp { name: n.into() }];
    let d = FakeDesktop::new("Bold");
    let r = Setup::new(&d, open("Term")).run().await;
    assert_eq!(r.asked[0].description, "Open Windows Terminal");
    assert!(Setup::new(&d, open("Notepad")).run().await.asked.is_empty());
    let r = Setup::new(&d, open("Nonsense")).run().await;
    assert!(r.history[0].contains("no installed app"));
}
