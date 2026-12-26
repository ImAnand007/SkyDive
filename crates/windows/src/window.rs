use crate::err;
use skydive_core::{geometry::Rect, observation::WindowInfo, ports::DesktopError};
use std::{ffi::c_void, time::Duration};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::Threading::*,
        UI::WindowsAndMessaging::*,
    },
    core::{BOOL, PWSTR, w},
};

pub(crate) fn hwnd(handle: isize) -> HWND {
    HWND(handle as *mut c_void)
}

pub(crate) fn rect(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
}

fn pid_of(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

fn process_name(pid: u32) -> String {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(p);
        if ok.is_err() {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
        let file = path.rsplit('\\').next().unwrap_or_default();
        file.strip_suffix(".exe").unwrap_or(file).into()
    }
}

pub(crate) fn info(h: HWND) -> Option<WindowInfo> {
    if h.is_invalid() {
        return None;
    }
    let mut title = [0u16; 512];
    let mut r = RECT::default();
    let n = unsafe { GetWindowTextW(h, &mut title) } as usize;
    unsafe { GetWindowRect(h, &mut r) }.ok()?;
    let pid = pid_of(h);
    let mut process = process_name(pid);
    if process == "applicationframehost" {
        // Store apps are hosted. The real process owns the inner window.
        if let Ok(inner) = unsafe { FindWindowExW(Some(h), None, w!("Windows.UI.Core.CoreWindow"), None) } {
            process = process_name(pid_of(inner));
        }
    }
    Some(WindowInfo { handle: h.0 as isize, pid, title: String::from_utf16_lossy(&title[..n]), process, rect: rect(r) })
}

pub(crate) fn root(h: HWND) -> HWND {
    unsafe { GetAncestor(h, GA_ROOT) }
}

pub fn foreground() -> Option<WindowInfo> {
    info(unsafe { GetForegroundWindow() })
}

unsafe extern "system" fn first_external(h: HWND, out: LPARAM) -> BOOL {
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut c_void, 4);
        let skip = !IsWindowVisible(h).as_bool()
            || IsIconic(h).as_bool()
            || cloaked != 0
            || ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0
            || pid_of(h) == std::process::id()
            || GetWindowTextLengthW(h) == 0;
        if skip {
            return true.into();
        }
        *(out.0 as *mut isize) = h.0 as isize;
        false.into()
    }
}

/// The highest ordinary window that is not ours, or the desktop itself.
pub(crate) fn topmost_external() -> Option<WindowInfo> {
    let mut found = 0isize;
    // Stopping the enumeration early is reported as an error, so the result is read from `found`.
    let _ = unsafe { EnumWindows(Some(first_external), LPARAM(&mut found as *mut _ as isize)) };
    info(if found != 0 { hwnd(found) } else { unsafe { GetShellWindow() } })
}

pub(crate) fn monitor_of(handle: isize) -> Result<Rect, DesktopError> {
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let ok = unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd(handle), MONITOR_DEFAULTTONEAREST), &mut m) };
    if ok.as_bool() { Ok(rect(m.rcMonitor)) } else { Err(DesktopError("Could not find the monitor".into())) }
}

pub(crate) fn focus(w: &WindowInfo) -> Result<(), DesktopError> {
    let h = hwnd(w.handle);
    unsafe {
        if !IsWindow(Some(h)).as_bool() {
            return Err(DesktopError(format!("\"{}\" was closed", w.title)));
        }
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let front = GetForegroundWindow();
        if front == h {
            return Ok(());
        }
        // Windows only lets the thread that owns the focus give it away.
        let (me, them) = (GetCurrentThreadId(), GetWindowThreadProcessId(front, None));
        let attached = them != 0 && them != me && AttachThreadInput(me, them, true).as_bool();
        let _ = SetForegroundWindow(h);
        if attached {
            let _ = AttachThreadInput(me, them, false);
        }
        for _ in 0..20 {
            if GetForegroundWindow() == h {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    Err(DesktopError(format!("Could not switch to \"{}\"", w.title)))
}

pub(crate) fn prepare_panel(handle: isize) {
    let h = hwnd(handle);
    unsafe {
        let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
    }
}

pub(crate) fn set_click_through(handle: isize, on: bool) {
    if handle == 0 {
        return;
    }
    unsafe {
        // Clicks only pass through a window that is both. The UI toolkit rewrites these styles when
        // it shows the window, so set them every time instead of once.
        let both = (WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0) as isize;
        let h = hwnd(handle);
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, if on { ex | both } else { ex & !both });
        if on {
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
        }
    }
}

#[allow(dead_code)]
pub(crate) fn last_error(what: &str) -> DesktopError {
    err(what)(windows::core::Error::from_thread())
}
