//! Finds and opens apps by the names Windows shows in the Start menu. Paths and arguments are
//! never accepted.

use skydive_core::ports::DesktopError;
use windows::{
    Win32::{
        System::Com::*,
        UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::{HSTRING, Result, w},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub name: String,
    id: String,
}

fn text(item: &IShellItem, kind: SIGDN) -> Result<String> {
    unsafe {
        let p = item.GetDisplayName(kind)?;
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        Ok(s)
    }
}

/// Shell folders expect a single-threaded apartment, which the async runtime's threads are not.
fn on_shell_thread<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| {
        s.spawn(|| {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            f()
        })
        .join()
        .expect("the shell thread panicked")
    })
}

fn installed() -> Vec<App> {
    let list = || -> Result<Vec<App>> {
        unsafe {
            let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
            let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
            let mut out = vec![];
            loop {
                let mut one = [None];
                let mut n = 0;
                let _ = items.Next(&mut one, Some(&mut n));
                let [Some(item)] = one else { break };
                if n == 0 {
                    break;
                }
                if let (Ok(name), Ok(id)) = (text(&item, SIGDN_NORMALDISPLAY), text(&item, SIGDN_PARENTRELATIVEPARSING)) {
                    out.push(App { name, id });
                }
            }
            Ok(out)
        }
    };
    on_shell_thread(|| list().unwrap_or_default())
}

/// Exact name first, then a name that starts with the request, then one that contains it as whole
/// words. The shortest match wins, and ties are broken by name so the answer never varies.
fn pick(apps: Vec<App>, wanted: &str) -> Option<App> {
    let wanted = wanted.trim().to_lowercase();
    if wanted.is_empty() {
        return None;
    }
    let rank = |a: &App| {
        let n = a.name.to_lowercase();
        if n == wanted {
            Some(0)
        } else if n.starts_with(&wanted) {
            Some(1)
        } else if format!(" {n} ").contains(&format!(" {wanted} ")) {
            Some(2)
        } else {
            None
        }
    };
    apps.into_iter().filter_map(|a| Some((rank(&a)?, a.name.len(), a.name.clone(), a))).min_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2))).map(|t| t.3)
}

pub fn find(name: &str) -> Option<App> {
    pick(installed(), name)
}

pub fn open(name: &str) -> std::result::Result<(), DesktopError> {
    let app = find(name).ok_or(DesktopError(format!("There is no installed app called \"{name}\"")))?;
    let target = HSTRING::from(format!("shell:AppsFolder\\{}", app.id));
    let code = on_shell_thread(|| unsafe { ShellExecuteW(None, w!("open"), &target, None, None, SW_SHOWNORMAL).0 as isize });
    // Documented: anything up to 32 is an error.
    if code > 32 { Ok(()) } else { Err(DesktopError(format!("Windows could not open {} (code {code})", app.name))) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_closest_name() {
        let apps = || ["Notepad++", "Notepad", "Microsoft Edge", "Uninstall Edge Tools"].map(|n| App { name: n.into(), id: n.into() }).to_vec();
        let got = |w| pick(apps(), w).map(|a| a.name);
        assert_eq!(got("notepad"), Some("Notepad".into()));
        assert_eq!(got("edge"), Some("Microsoft Edge".into()));
        assert_eq!(got("pad"), None);
        assert_eq!(got(" "), None);
    }

    #[test]
    fn lists_real_start_menu_apps() {
        let apps = installed();
        assert!(apps.len() > 5, "only {} apps", apps.len());
    }
}
