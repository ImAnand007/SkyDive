use crate::window;
use skydive_core::{
    action::{ClickKind, InputAction, Key, ScrollDirection},
    geometry::Point,
    ports::DesktopError,
    stop::StopToken,
};
use std::{thread::sleep, time::Duration};
use windows::Win32::{
    Foundation::POINT,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

/// Marks our own input, so the takeover hook can tell it from the person's.
pub const SIGNATURE: usize = 0x5B1D_1CE5;

fn send(input: INPUT) -> Result<(), DesktopError> {
    if unsafe { SendInput(&[input], size_of::<INPUT>() as i32) } == 1 {
        Ok(())
    } else {
        Err(DesktopError("Windows blocked the input. The window may belong to an app running as administrator".into()))
    }
}

fn mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: SIGNATURE } },
    }
}

fn key(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: SIGNATURE } },
    }
}

/// Lets go of everything still pressed, on success, error, stop or panic.
#[derive(Default)]
struct Held(Vec<INPUT>);

impl Held {
    fn press(&mut self, down: INPUT, up: INPUT) -> Result<(), DesktopError> {
        self.0.push(up);
        send(down)
    }
    fn release_all(&mut self) {
        while let Some(up) = self.0.pop() {
            let _ = send(up);
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.release_all();
    }
}

fn go_on(stop: &StopToken) -> Result<(), DesktopError> {
    if stop.is_stopped() { Err(DesktopError("Stopped".into())) } else { Ok(()) }
}

fn jump(p: Point) -> Result<(), DesktopError> {
    let (x, y, w, h) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    let scale = |v: i32, origin: i32, size: i32| (((v - origin) as f64 + 0.5) * 65536.0 / size as f64) as i32;
    send(mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, scale(p.x, x, w), scale(p.y, y, h), 0))
}

/// A short visible glide, so the person can see where the agent is heading and step in.
fn glide(to: Point, stop: &StopToken) -> Result<(), DesktopError> {
    let mut from = POINT::default();
    unsafe { GetCursorPos(&mut from) }.map_err(crate::err("Could not read the pointer"))?;
    const STEPS: i32 = 12;
    for i in 1..=STEPS {
        go_on(stop)?;
        let t = i as f64 / STEPS as f64;
        let ease = t * t * (3.0 - 2.0 * t);
        let at = |a: i32, b: i32| a + ((b - a) as f64 * ease).round() as i32;
        jump(if i == STEPS { to } else { Point { x: at(from.x, to.x), y: at(from.y, to.y) } })?;
        sleep(Duration::from_millis(9));
    }
    Ok(())
}

fn codes(k: Key) -> Option<(u16, bool, bool)> {
    let plain = |v: VIRTUAL_KEY| Some((v.0, false, false));
    let extended = |v: VIRTUAL_KEY| Some((v.0, true, false));
    match k {
        Key::Ctrl => plain(VK_CONTROL),
        Key::Alt => plain(VK_MENU),
        Key::Shift => plain(VK_SHIFT),
        Key::Win => extended(VK_LWIN),
        Key::Enter => plain(VK_RETURN),
        Key::Tab => plain(VK_TAB),
        Key::Escape => plain(VK_ESCAPE),
        Key::Backspace => plain(VK_BACK),
        Key::Space => plain(VK_SPACE),
        Key::Delete => extended(VK_DELETE),
        Key::Insert => extended(VK_INSERT),
        Key::Home => extended(VK_HOME),
        Key::End => extended(VK_END),
        Key::PageUp => extended(VK_PRIOR),
        Key::PageDown => extended(VK_NEXT),
        Key::Up => extended(VK_UP),
        Key::Down => extended(VK_DOWN),
        Key::Left => extended(VK_LEFT),
        Key::Right => extended(VK_RIGHT),
        Key::F(n) => Some((VK_F1.0 + n as u16 - 1, false, false)),
        Key::Char(c) => {
            // Depends on the keyboard layout. The high byte says whether Shift is needed.
            let scan = unsafe { VkKeyScanW(c as u16) };
            (scan != -1).then(|| ((scan & 0xff) as u16, false, scan & 0x100 != 0))
        }
    }
}

fn press(held: &mut Held, vk: u16, extended: bool) -> Result<(), DesktopError> {
    let flags = if extended { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
    held.press(key(vk, scan, flags), key(vk, scan, flags | KEYEVENTF_KEYUP))
}

fn tap(vk: u16) -> Result<(), DesktopError> {
    press(&mut Held::default(), vk, false)
}

pub fn perform(action: &InputAction, stop: &StopToken) -> Result<(), DesktopError> {
    go_on(stop)?;
    let mut held = Held::default();
    match action {
        InputAction::Click { at, kind } => {
            glide(*at, stop)?;
            sleep(Duration::from_millis(30));
            let (down, up) = match kind {
                ClickKind::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
                _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            };
            for _ in 0..if *kind == ClickKind::Double { 2 } else { 1 } {
                go_on(stop)?;
                held.press(mouse(down, 0, 0, 0), mouse(up, 0, 0, 0))?;
                sleep(Duration::from_millis(25));
                held.release_all();
                sleep(Duration::from_millis(40));
            }
        }
        InputAction::Drag { from, to } => {
            glide(*from, stop)?;
            held.press(mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0), mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0))?;
            sleep(Duration::from_millis(80));
            glide(*to, stop)?;
            sleep(Duration::from_millis(80));
        }
        InputAction::Scroll { at, direction, notches } => {
            glide(*at, stop)?;
            let (flag, amount) = match direction {
                ScrollDirection::Up => (MOUSEEVENTF_WHEEL, 120),
                ScrollDirection::Down => (MOUSEEVENTF_WHEEL, -120),
                ScrollDirection::Right => (MOUSEEVENTF_HWHEEL, 120),
                ScrollDirection::Left => (MOUSEEVENTF_HWHEEL, -120),
            };
            for _ in 0..*notches {
                go_on(stop)?;
                send(mouse(flag, 0, 0, amount))?;
                sleep(Duration::from_millis(20));
            }
        }
        InputAction::TypeText { text } => {
            let home = window::foreground().map(|w| w.handle);
            for (i, c) in text.chars().enumerate() {
                go_on(stop)?;
                if i % 10 == 0 && window::foreground().map(|w| w.handle) != home {
                    return Err(DesktopError(format!("Another window took over after {i} characters")));
                }
                match c {
                    '\r' => {}
                    '\n' => tap(VK_RETURN.0)?,
                    '\t' => tap(VK_TAB.0)?,
                    _ => {
                        for unit in c.encode_utf16(&mut [0; 2]) {
                            send(key(0, *unit, KEYEVENTF_UNICODE))?;
                            send(key(0, *unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP))?;
                        }
                    }
                }
                sleep(Duration::from_millis(5));
            }
        }
        InputAction::PressKeys { keys } => {
            let codes = keys.iter().map(|k| codes(*k).ok_or(DesktopError(format!("{k:?} is not on this keyboard")))).collect::<Result<Vec<_>, _>>()?;
            for (vk, extended, shift) in codes {
                go_on(stop)?;
                if shift && !keys.contains(&Key::Shift) {
                    press(&mut held, VK_SHIFT.0, false)?;
                }
                press(&mut held, vk, extended)?;
                sleep(Duration::from_millis(12));
            }
        }
        InputAction::OpenApp { .. } => unreachable!("handled by the caller"),
    }
    Ok(())
}
