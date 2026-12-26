//! Tiller's eyes and hands on Windows.
#![cfg(windows)]

mod apps;
mod capture;
mod input;
mod takeover;
mod uia;
pub mod window;

use skydive_core::{
    action::InputAction,
    geometry::{FrameTransform, Point, Rect, fit_for_model},
    observation::*,
    ports::{Desktop, DesktopError},
    stop::StopToken,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering},
    },
    time::Instant,
};

pub(crate) fn err(what: &str) -> impl Fn(windows::core::Error) -> DesktopError + '_ {
    move |e| DesktopError(format!("{what}: {}", e.message()))
}

/// Limits for current Claude models. A screenshot within them is not resized by the API, so the
/// coordinates that come back match the image that was sent.
const MAX_EDGE: u32 = 2576;
const MAX_VISUAL_TOKENS: u32 = 4784;

/// For a model on this computer, where every extra pixel costs time and graphics memory.
const SMALL_EDGE: u32 = 1288;
const SMALL_VISUAL_TOKENS: u32 = 1250;

pub struct WinDesktop {
    next_frame: AtomicU64,
    panel: AtomicIsize,
    small_images: AtomicBool,
}

impl WinDesktop {
    /// Starts the input hooks. Create one per process.
    pub fn new() -> Arc<Self> {
        takeover::start();
        Arc::new(Self { next_frame: AtomicU64::new(1), panel: AtomicIsize::new(0), small_images: AtomicBool::new(false) })
    }

    /// Hides the app's own panel from screenshots and lets clicks pass through it during input.
    pub fn set_panel(&self, handle: isize) {
        self.panel.store(handle, Ordering::Relaxed);
        window::prepare_panel(handle);
    }

    pub fn set_small_images(&self, small: bool) {
        self.small_images.store(small, Ordering::Relaxed);
    }

    /// Called by the emergency shortcut's owner to check the hooks are really running.
    pub fn takeover_ready(&self) -> bool {
        takeover::ready()
    }

    /// The window the person is working in, even while our own panel has the focus.
    fn working_window(&self) -> Option<WindowInfo> {
        window::foreground().filter(|w| w.pid != std::process::id()).or_else(window::topmost_external)
    }
}

impl Desktop for WinDesktop {
    fn observe(&self) -> Result<Observation, DesktopError> {
        let window = self.working_window().ok_or(DesktopError("There is no open window or desktop to look at".into()))?;
        if window::foreground().is_none_or(|w| w.handle != window.handle) {
            window::focus(&window)?;
        }
        let display = window::monitor_of(window.handle)?;
        let captured_at = Instant::now();
        let shot = capture::Shot::take(display)?;
        let small = self.small_images.load(Ordering::Relaxed);
        let (edge, tokens) = if small { (SMALL_EDGE, SMALL_VISUAL_TOKENS) } else { (MAX_EDGE, MAX_VISUAL_TOKENS) };
        let (w, h) = fit_for_model(display.w as u32, display.h as u32, edge, tokens);
        // Encoding and reading the controls are independent, so do both at once.
        let (jpeg, elements) = std::thread::scope(|s| {
            let elements = s.spawn(|| uia::elements(&window, display));
            (shot.jpeg(w, h), elements.join().unwrap_or_default())
        });
        Ok(Observation {
            frame_id: self.next_frame.fetch_add(1, Ordering::Relaxed),
            captured_at,
            jpeg: Arc::new(jpeg?),
            gray: Arc::new(shot.gray()),
            transform: FrameTransform { display, image_w: w, image_h: h },
            window,
            elements,
        })
    }

    fn foreground(&self) -> Option<WindowInfo> {
        window::foreground()
    }

    fn element_at(&self, p: Point) -> Option<LiveElement> {
        uia::at(p)
    }

    fn focused_element(&self) -> Option<LiveElement> {
        uia::focused()
    }

    fn find_app(&self, name: &str) -> Option<String> {
        apps::find(name).map(|a| a.name)
    }

    fn capture_gray(&self, area: Rect) -> Result<GrayFrame, DesktopError> {
        Ok(capture::Shot::take(area)?.gray())
    }

    fn focus_window(&self, w: &WindowInfo) -> Result<(), DesktopError> {
        window::focus(w)
    }

    fn perform(&self, action: &InputAction, stop: &StopToken) -> Result<(), DesktopError> {
        match action {
            InputAction::OpenApp { name } => apps::open(name),
            _ => input::perform(action, stop),
        }
    }

    fn set_takeover(&self, stop: Option<StopToken>) {
        takeover::arm(stop);
    }

    fn set_input_active(&self, active: bool) {
        window::set_click_through(self.panel.load(Ordering::Relaxed), active);
    }
}
