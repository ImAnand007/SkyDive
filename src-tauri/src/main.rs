#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod session;
mod settings;

use session::Session;
use settings::{Settings, Shortcuts, Status};
use skydive_core::stop::StopReason;
use skydive_windows::WinDesktop;
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, RunEvent, State, WebviewWindow, WindowEvent,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

const WIDTH: f64 = 380.0;

type Reply<T> = Result<T, String>;

fn panel(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window("panel")
}

fn show(app: &AppHandle) {
    if let Some(w) = panel(app) {
        let _ = w.show();
        let _ = w.set_focus();
        let _ = w.emit("shown", ());
    }
}

/// Bottom right of the main monitor, clear of the taskbar.
fn place(w: &WebviewWindow) -> tauri::Result<()> {
    if let Some(m) = w.primary_monitor()? {
        let (area, size, gap) = (m.work_area(), w.outer_size()?, (16.0 * m.scale_factor()) as i32);
        w.set_position(PhysicalPosition::new(
            area.position.x + area.size.width as i32 - size.width as i32 - gap,
            area.position.y + area.size.height as i32 - size.height as i32 - gap,
        ))?;
    }
    Ok(())
}

#[tauri::command]
fn status(app: AppHandle, session: State<Session>) -> Status {
    Status { settings: settings::load(&app), has_key: settings::has_key(), shortcuts: session.shortcuts.clone() }
}

#[tauri::command]
fn save_settings(app: AppHandle, session: State<Session>, settings: Settings) -> Reply<Status> {
    settings::save(&app, &settings)?;
    Ok(status(app, session))
}

#[tauri::command]
fn save_key(app: AppHandle, session: State<Session>, key: String) -> Reply<Status> {
    settings::save_key(&key)?;
    Ok(status(app, session))
}

#[tauri::command]
fn start(app: AppHandle, session: State<Session>, goal: String) -> Reply<()> {
    session.start(&app, goal)
}

#[tauri::command]
fn resume(app: AppHandle, session: State<Session>, note: String) -> Reply<()> {
    session.resume(&app, note)
}

#[tauri::command]
fn correct(session: State<Session>, text: String) -> Reply<()> {
    session.correct(text)
}

#[tauri::command]
fn stop(session: State<Session>) {
    session.stop(StopReason::User);
}

#[tauri::command]
fn approve(session: State<Session>, id: u64, yes: bool) {
    session.approve(id, yes);
}

#[tauri::command]
fn answer(session: State<Session>, id: u64, text: String) {
    session.answer(id, text);
}

#[tauri::command]
fn hide(window: WebviewWindow) -> Reply<()> {
    window.hide().map_err(|e| e.to_string())
}

/// Grows upwards, so the bottom edge stays where the person put it.
#[tauri::command]
fn fit(window: WebviewWindow, height: f64) -> Reply<()> {
    let go = || -> tauri::Result<()> {
        let (before, at) = (window.outer_size()?, window.outer_position()?);
        let size = LogicalSize::new(WIDTH, height.clamp(60.0, 800.0));
        let after = size.to_physical::<u32>(window.scale_factor()?);
        window.set_size(size)?;
        window.set_position(PhysicalPosition::new(at.x, at.y + before.height as i32 - after.height as i32))
    };
    go().map_err(|e| e.to_string())
}

fn main() {
    let ctrl_alt = Modifiers::CONTROL | Modifiers::ALT;
    let halts = [(ctrl_alt, Code::Backspace, "Ctrl+Alt+Backspace"), (ctrl_alt, Code::End, "Ctrl+Alt+End")];
    let opens = [
        (ctrl_alt, Code::Space, "Ctrl+Alt+Space"),
        (Modifiers::CONTROL | Modifiers::SHIFT, Code::Space, "Ctrl+Shift+Space"),
        (ctrl_alt, Code::KeyS, "Ctrl+Alt+S"),
    ];

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    if halts.iter().any(|(m, c, _)| *shortcut == Shortcut::new(Some(*m), *c)) {
                        app.state::<Session>().stop(StopReason::User);
                    } else {
                        show(app);
                    }
                })
                .build(),
        )
        .invoke_handler(tauri::generate_handler![status, save_settings, save_key, start, resume, correct, stop, approve, answer, hide, fit])
        .setup(move |app| {
            let desktop = WinDesktop::new();
            // Other apps may hold a shortcut already, so take the first free one.
            let claim = |options: &[(Modifiers, Code, &str)]| {
                options.iter().find(|(m, c, _)| app.global_shortcut().register(Shortcut::new(Some(*m), *c)).is_ok()).map(|(_, _, name)| name.to_string())
            };
            let shortcuts = Shortcuts { show: claim(&opens), stop: claim(&halts) };
            let window = app.get_webview_window("panel").ok_or("the panel window is missing")?;
            desktop.set_panel(window.hwnd()?.0 as isize);
            app.manage(Session::new(desktop, shortcuts));
            place(&window)?;

            let item = |id, text| MenuItem::with_id(app, id, text, true, None::<&str>);
            let menu = Menu::with_items(app, &[&item("show", "Show Tiller")?, &item("stop", "Stop the task")?, &item("quit", "Quit")?])?;
            TrayIconBuilder::new()
                .icon(app.default_window_icon().ok_or("the icon is missing")?.clone())
                .tooltip("Tiller")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, e| match e.id().as_ref() {
                    "show" => show(app),
                    "stop" => app.state::<Session>().stop(StopReason::User),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, e| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                        show(tray.app_handle());
                    }
                })
                .build(app)?;
            show(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing hides the panel. Quit is in the tray menu.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("Tiller could not start")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                app.state::<Session>().stop(StopReason::Shutdown);
            }
        });
}
