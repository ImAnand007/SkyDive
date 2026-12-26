//! Reads real control names through UI Automation, so buttons are found and checked locally.

use crate::window::{self, hwnd, rect};
use skydive_core::{
    geometry::{Point, Rect},
    observation::{LiveElement, UiElement, WindowInfo},
};
use windows::{
    Win32::{Foundation::POINT, System::Com::*, UI::Accessibility::*, UI::WindowsAndMessaging::WindowFromPoint},
    core::{Interface, Result},
};

const MAX_ELEMENTS: usize = 250;

const INTERACTIVE: &[(UIA_CONTROLTYPE_ID, &str)] = &[
    (UIA_ButtonControlTypeId, "button"),
    (UIA_CheckBoxControlTypeId, "checkbox"),
    (UIA_ComboBoxControlTypeId, "combobox"),
    (UIA_EditControlTypeId, "edit"),
    (UIA_HyperlinkControlTypeId, "link"),
    (UIA_ListItemControlTypeId, "list item"),
    (UIA_MenuItemControlTypeId, "menu item"),
    (UIA_RadioButtonControlTypeId, "radio"),
    (UIA_SliderControlTypeId, "slider"),
    (UIA_SpinnerControlTypeId, "spinner"),
    (UIA_SplitButtonControlTypeId, "button"),
    (UIA_TabItemControlTypeId, "tab"),
    (UIA_TreeItemControlTypeId, "tree item"),
    (UIA_DataItemControlTypeId, "data item"),
    (UIA_DocumentControlTypeId, "document"),
];

fn role(id: UIA_CONTROLTYPE_ID) -> &'static str {
    INTERACTIVE.iter().find(|(t, _)| *t == id).map_or("other", |(_, r)| r)
}

struct Uia {
    api: IUIAutomation,
    cache: IUIAutomationCacheRequest,
    interactive: IUIAutomationCondition,
}

impl Uia {
    fn new() -> Result<Self> {
        unsafe {
            // Already initialised is fine.
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let api: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            if let Ok(v2) = api.cast::<IUIAutomation2>() {
                // A hung app must not hang the agent.
                let _ = v2.SetConnectionTimeout(1000);
                let _ = v2.SetTransactionTimeout(1500);
            }
            let cache = api.CreateCacheRequest()?;
            for p in [UIA_NamePropertyId, UIA_ControlTypePropertyId, UIA_BoundingRectanglePropertyId, UIA_IsPasswordPropertyId] {
                cache.AddProperty(p)?;
            }
            let kinds = INTERACTIVE
                .iter()
                .map(|(t, _)| Ok(Some(api.CreatePropertyCondition(UIA_ControlTypePropertyId, &t.0.into())?)))
                .collect::<Result<Vec<_>>>()?;
            let visible = api.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &false.into())?;
            let enabled = api.CreatePropertyCondition(UIA_IsEnabledPropertyId, &true.into())?;
            let usable = api.CreateAndCondition(&visible, &enabled)?;
            let interactive = api.CreateAndCondition(&api.CreateOrConditionFromNativeArray(&kinds)?, &usable)?;
            Ok(Self { api, cache, interactive })
        }
    }
}

thread_local!(static UIA: Option<Uia> = Uia::new().ok());

fn with<T>(f: impl FnOnce(&Uia) -> Result<T>) -> Option<T> {
    UIA.with(|u| u.as_ref().and_then(|u| f(u).ok()))
}

pub fn elements(w: &WindowInfo, display: Rect) -> Vec<UiElement> {
    let Some(area) = w.rect.intersect(&display) else { return vec![] };
    with(|u| unsafe {
        let found = u.api.ElementFromHandle(hwnd(w.handle))?.FindAllBuildCache(TreeScope_Descendants, &u.interactive, &u.cache)?;
        let mut out: Vec<UiElement> = vec![];
        for i in 0..found.Length()? {
            let Ok(e) = found.GetElement(i) else { continue };
            let r = rect(e.CachedBoundingRectangle().unwrap_or_default());
            let role = role(e.CachedControlType().unwrap_or_default());
            let name = String::from_utf16_lossy(&e.CachedName().unwrap_or_default());
            if r.is_empty() || !area.contains(r.center()) || (name.is_empty() && !matches!(role, "edit" | "document")) {
                continue;
            }
            let is_password = e.CachedIsPassword().unwrap_or_default().as_bool();
            out.push(UiElement { id: out.len() as u32 + 1, name, role: role.into(), rect: r, is_password });
            if out.len() == MAX_ELEMENTS {
                break;
            }
        }
        Ok(out)
    })
    .unwrap_or_default()
}

fn live(e: &IUIAutomationElement, window: WindowInfo) -> LiveElement {
    unsafe {
        LiveElement {
            name: String::from_utf16_lossy(&e.CachedName().unwrap_or_default()),
            role: role(e.CachedControlType().unwrap_or_default()).into(),
            rect: rect(e.CachedBoundingRectangle().unwrap_or_default()),
            // If we cannot tell, assume it is one.
            is_password: e.CachedIsPassword().map_or(true, |b| b.as_bool()),
            window,
        }
    }
}

pub fn at(p: Point) -> Option<LiveElement> {
    let pt = POINT { x: p.x, y: p.y };
    let window = window::info(window::root(unsafe { WindowFromPoint(pt) }))?;
    let element = with(|u| unsafe { u.api.ElementFromPointBuildCache(pt, &u.cache) });
    Some(match element {
        Some(e) => live(&e, window),
        // The window is still known, so window rules and the pixel check apply.
        None => LiveElement { role: "other".into(), window, ..Default::default() },
    })
}

pub fn focused() -> Option<LiveElement> {
    let window = window::foreground()?;
    with(|u| unsafe { u.api.GetFocusedElementBuildCache(&u.cache) }).map(|e| live(&e, window))
}
