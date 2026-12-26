//! Watches for the person's own mouse and keyboard use and stops the task at once. It runs on its
//! own thread and involves neither the model nor the UI.

use crate::input::SIGNATURE;
use skydive_core::stop::{StopReason, StopToken};
use std::{
    sync::{
        Mutex, Once,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::*,
    UI::WindowsAndMessaging::*,
};

/// Ignores the tail of the click or key press that started the task.
const GRACE: Duration = Duration::from_millis(600);
/// More than a bumped desk, less than a deliberate move.
const DISTANCE: i32 = 40;
const WITHIN: Duration = Duration::from_millis(500);

struct Watch {
    stop: StopToken,
    since: Instant,
    anchor: Option<(POINT, Instant)>,
}

static WATCH: Mutex<Option<Watch>> = Mutex::new(None);
static READY: AtomicBool = AtomicBool::new(false);

pub fn ready() -> bool {
    READY.load(Ordering::Acquire)
}

pub fn arm(stop: Option<StopToken>) {
    *WATCH.lock().unwrap() = stop.map(|stop| Watch { stop, since: Instant::now(), anchor: None });
}

#[derive(Debug, Clone, Copy)]
enum Seen {
    Ours,
    Moved(POINT),
    Pressed,
}

fn saw(what: Seen) {
    let Ok(mut guard) = WATCH.lock() else { return };
    let Some(w) = guard.as_mut() else { return };
    let now = Instant::now();
    if now - w.since < GRACE {
        return;
    }
    let takeover = match what {
        // Our own moves shift the pointer, so measure the person's from here.
        Seen::Ours => {
            w.anchor = None;
            false
        }
        Seen::Pressed => true,
        Seen::Moved(p) => match w.anchor {
            Some((a, t)) if now - t < WITHIN => (p.x - a.x).abs().max((p.y - a.y).abs()) > DISTANCE,
            _ => {
                w.anchor = Some((p, now));
                false
            }
        },
    };
    if takeover && !w.stop.is_stopped() {
        #[cfg(debug_assertions)]
        eprintln!("takeover by {what:?}, {:?} after arming", now - w.since);
        w.stop.stop(StopReason::Takeover);
    }
}

unsafe extern "system" fn on_mouse(code: i32, kind: WPARAM, data: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 {
            let m = &*(data.0 as *const MSLLHOOKSTRUCT);
            saw(match kind.0 as u32 {
                _ if m.dwExtraInfo == SIGNATURE => Seen::Ours,
                WM_MOUSEMOVE => Seen::Moved(m.pt),
                WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP => return CallNextHookEx(None, code, kind, data),
                _ => Seen::Pressed,
            });
        }
        CallNextHookEx(None, code, kind, data)
    }
}

unsafe extern "system" fn on_key(code: i32, kind: WPARAM, data: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 && matches!(kind.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
            let k = &*(data.0 as *const KBDLLHOOKSTRUCT);
            if k.dwExtraInfo != SIGNATURE {
                saw(Seen::Pressed);
            }
        }
        CallNextHookEx(None, code, kind, data)
    }
}

pub fn start() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("takeover-hooks".into())
            .spawn(move || unsafe {
                let ok = SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), None, 0).is_ok()
                    && SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0).is_ok();
                READY.store(ok, Ordering::Release);
                let _ = tx.send(());
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
            })
            .expect("could not start the takeover thread");
        let _ = rx.recv();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn armed(age: Duration) -> StopToken {
        let stop = StopToken::default();
        *WATCH.lock().unwrap() = Some(Watch { stop: stop.clone(), since: Instant::now() - age, anchor: None });
        stop
    }

    // One test, because the watch is shared by the whole process.
    #[test]
    fn tells_a_takeover_from_noise() {
        let at = |x| Seen::Moved(POINT { x, y: 0 });
        let old = Duration::from_secs(5);

        let s = armed(old);
        saw(at(0));
        saw(at(30));
        assert!(!s.is_stopped(), "a nudge");
        saw(at(60));
        assert_eq!(s.reason(), Some(StopReason::Takeover));

        let s = armed(old);
        saw(at(0));
        saw(Seen::Ours);
        saw(at(900));
        assert!(!s.is_stopped(), "the agent moved the pointer, not the person");
        saw(Seen::Pressed);
        assert!(s.is_stopped());

        let s = armed(Duration::ZERO);
        saw(Seen::Pressed);
        assert!(!s.is_stopped(), "still the key press that started the task");

        arm(None);
        saw(Seen::Pressed);
    }
}
