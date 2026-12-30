//! UI Automation on the bound target only: ElementFromHandleBuildCache on each
//! of the target's top-level windows with one cache request (control view,
//! subtree), then `uia::to_ax`. Field values are read afterwards for plain
//! text fields only; a password field, and anything under one, is never read.
//!
//! A Store app is read from its CoreWindow (winlist::owner), never from the
//! frame host that draws every Store app.
//!
//! Acting never touches the pointer: InvokePattern, TogglePattern,
//! SelectionItemPattern, ExpandCollapsePattern, ValuePattern.SetValue and
//! SetFocus on the element the session picked from the table, and as the last
//! press choice LegacyIAccessible DoDefaultAction (classic Win32 controls with
//! none of those patterns). One action is chosen in `uia::plan_act`; never a
//! password field.

use super::probe;
use crate::background::{self, Msg};
use crate::surface::{self, Axis, Gesture};
use crate::uia::{self, Patterns, UiaAct, UiaElement, property};
use crate::winlist;
use spacelaunch_client_core::backend::{Accessibility, AxAction, SELECTED_FILE};
use spacelaunch_client_core::plan::PlannedEvent;
use spacelaunch_client_core::privacy::{AxNode, TargetBinding};
use spacelaunch_client_core::protocol::AxElement;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, ExpandCollapseState_Expanded, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest,
    IUIAutomationElement, IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern,
    IUIAutomationLegacyIAccessiblePattern, IUIAutomationScrollPattern, IUIAutomationSelectionItemPattern,
    IUIAutomationTextPattern, IUIAutomationTogglePattern, IUIAutomationTreeWalker, IUIAutomationValuePattern,
    TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TextUnit_Character, TreeScope_Children,
    TreeScope_Subtree, UIA_AutomationIdPropertyId, UIA_BoundingRectanglePropertyId, UIA_ClassNamePropertyId,
    UIA_ControlTypePropertyId, UIA_E_TIMEOUT, UIA_ExpandCollapsePatternId, UIA_FullDescriptionPropertyId,
    UIA_HasKeyboardFocusPropertyId, UIA_HelpTextPropertyId, UIA_InvokePatternId, UIA_IsDialogPropertyId,
    UIA_IsEnabledPropertyId, UIA_IsPasswordPropertyId, UIA_LegacyIAccessiblePatternId, UIA_NamePropertyId,
    UIA_NativeWindowHandlePropertyId, UIA_PROPERTY_ID, UIA_ProcessIdPropertyId, UIA_RangeValueMaximumPropertyId,
    UIA_RangeValueValuePropertyId, UIA_ScrollPatternId, UIA_SelectionItemPatternId, UIA_TextPatternId,
    UIA_TogglePatternId, UIA_ValuePatternId, UIA_WindowIsModalPropertyId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, IsWindowVisible, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WM_GETTEXTLENGTH,
};
use windows::core::{BSTR, Interface};

// The pure module's ids are the SDK's: checked when this compiles for Windows.
const _: () = {
    use windows::Win32::UI::Accessibility::{UIA_SelectionItemIsSelectedPropertyId, UIA_ToggleToggleStatePropertyId};
    assert!(UIA_ToggleToggleStatePropertyId.0 == property::TOGGLE_STATE);
    assert!(UIA_SelectionItemIsSelectedPropertyId.0 == property::IS_SELECTED);
    assert!(UIA_BoundingRectanglePropertyId.0 == property::BOUNDING_RECTANGLE);
    assert!(UIA_ProcessIdPropertyId.0 == property::PROCESS_ID);
    assert!(UIA_ControlTypePropertyId.0 == property::CONTROL_TYPE);
    assert!(UIA_NamePropertyId.0 == property::NAME);
    assert!(UIA_IsEnabledPropertyId.0 == property::IS_ENABLED);
    assert!(UIA_AutomationIdPropertyId.0 == property::AUTOMATION_ID);
    assert!(UIA_HelpTextPropertyId.0 == property::HELP_TEXT);
    assert!(UIA_IsPasswordPropertyId.0 == property::IS_PASSWORD);
    assert!(UIA_ClassNamePropertyId.0 == property::CLASS_NAME);
    assert!(UIA_WindowIsModalPropertyId.0 == property::WINDOW_IS_MODAL);
    assert!(UIA_IsDialogPropertyId.0 == property::IS_DIALOG);
    assert!(UIA_HasKeyboardFocusPropertyId.0 == property::HAS_KEYBOARD_FOCUS);
    assert!(UIA_NativeWindowHandlePropertyId.0 == property::NATIVE_WINDOW_HANDLE);
    assert!(windows::Win32::UI::Accessibility::UIA_IsOffscreenPropertyId.0 == property::IS_OFFSCREEN);
};

/// Bounds of one read, so a huge app cannot stall the session.
const MAX_NODES: usize = 3000;
const MAX_DEPTH: usize = 40;
/// How far around its chosen entry a closed drop-down is looked for.
const CLOSED_LIST_DEPTH: usize = 4;

/// How long a press waits for a slow click; the brain gives a command 30 s.
const CLICK_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// Presses a Windows Forms button with a posted click; None for anything else.
/// Such a button answers UI Automation only when its click code is over. If that
/// shows a dialog, the call waits for the dialog to close and UI Automation reads
/// nothing of the app until then. The same click as a message leaves both free.
/// A button that is off, or behind the dialog of its own window, is left to UI
/// Automation, which refuses it; the message would press it.
/// An error that says "click sent" must not lead to a second press: the brain
/// stops the task at it.
fn click_forms_button(live: &IUIAutomationElement) -> Option<Result<(), String>> {
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    use windows::Win32::UI::WindowsAndMessaging::{
        BM_CLICK, GA_ROOT, GetAncestor, GetClassNameW, IsWindow, PostMessageW, SMTO_NORMAL, SendMessageTimeoutW,
        WM_NULL,
    };
    // SAFETY: a property read on a live element, a class name into our buffer,
    // and messages without pointers to the element's own window.
    unsafe {
        let hwnd = live.CurrentNativeWindowHandle().ok().filter(|h| !h.is_invalid())?;
        let mut class = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..n]).to_ascii_lowercase();
        let on = IsWindowEnabled(hwnd).as_bool() && IsWindowEnabled(GetAncestor(hwnd, GA_ROOT)).as_bool();
        if !class.starts_with("windowsforms10.button.") || !on {
            return None;
        }
        if let Err(e) = PostMessageW(Some(hwnd), BM_CLICK, WPARAM(0), LPARAM(0)) {
            return Some(Err(err("act")(e)));
        }
        // Until the app answers again, so the next picture shows what a slow
        // click did; an open dialog answers at once. Twice, because an app that
        // was busy answers the first before it gets to the click. No answer from
        // a button that is gone is fine: the click closed its window.
        let end = Instant::now() + CLICK_WAIT;
        for _ in 0..2 {
            std::thread::sleep(Duration::from_millis(30));
            let left = end.saturating_duration_since(Instant::now()).as_millis() as u32;
            if SendMessageTimeoutW(hwnd, WM_NULL, WPARAM(0), LPARAM(0), SMTO_NORMAL, left.max(1), None).0 == 0 {
                if IsWindow(Some(hwnd)).as_bool() {
                    let s = CLICK_WAIT.as_secs();
                    return Some(Err(format!(
                        "click sent, effect unknown: the app has not answered for {s} seconds"
                    )));
                }
                break;
            }
        }
        Some(Ok(()))
    }
}

/// Press a button in one of Office's old dialogs, such as Find and Replace, with a posted
/// click. `Invoke` there returns only once the message that it opens is closed, and until
/// then Office answers no other question, so nobody could close that. None: not such a button.
fn click_office_dialog(live: &IUIAutomationElement, target: TargetBinding) -> Option<Result<(), String>> {
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP};
    // The window that the button is in, whatever lies over it on the screen.
    let hwnd = office_dialog(live, target)?;
    // SAFETY: property reads on a live element, and messages without pointers to a window
    // of the target.
    unsafe {
        // `Invoke` would wait for the message that is open.
        if !IsWindowEnabled(hwnd).as_bool() || !live.CurrentIsEnabled().is_ok_and(|b| b.as_bool()) {
            return Some(Err("element_disabled: close the message in front of it first".into()));
        }
        let r = live.CurrentBoundingRectangle().ok()?;
        let mut at = POINT {
            x: (r.left + r.right) / 2,
            y: (r.top + r.bottom) / 2,
        };
        if !ScreenToClient(hwnd, &mut at).as_bool() {
            return None;
        }
        let place = LPARAM(((at.y << 16) | (at.x & 0xffff)) as isize);
        let sent = [(WM_LBUTTONDOWN, 1), (WM_LBUTTONUP, 0)]
            .into_iter()
            .try_for_each(|(m, held)| PostMessageW(Some(hwnd), m, WPARAM(held), place));
        Some(sent.map_err(err("act")))
    }
}

/// The old Office dialog that this control is in.
fn office_dialog(e: &IUIAutomationElement, target: TargetBinding) -> Option<HWND> {
    let is_one = |class: &str, pid: u32| class.starts_with("bosa_sdm") && pid == target.pid;
    // Going up from a control asks the app at each step, and hardly any app has such a window.
    let any = probe::raw_windows()
        .iter()
        .any(|w| w.visible && is_one(&w.class, w.pid));
    let h = any.then(|| window_around(e)).flatten()?;
    (is_one(&probe::class_name(h), probe::pid_of(h)) && !probe::is_aside(h)).then_some(h)
}

/// The nearest window that this control is in.
fn window_around(e: &IUIAutomationElement) -> Option<HWND> {
    // SAFETY: plain calls on COM objects made here and live elements.
    unsafe {
        let client: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        let walker = client.ControlViewWalker().ok()?;
        std::iter::successors(Some(e.clone()), |e| walker.GetParentElement(e).ok())
            .take(32)
            .find_map(|e| e.CurrentNativeWindowHandle().ok().filter(|h| !h.is_invalid()))
    }
}

fn err(what: &'static str) -> impl Fn(windows::core::Error) -> String {
    move |e| format!("uia: {what}: {e}")
}

/// A cached boolean property; false when it is not cached, not supported or
/// not a boolean.
unsafe fn cached_bool(e: &IUIAutomationElement, id: i32) -> bool {
    // SAFETY: a cached read on an element from this thread's UIA client.
    unsafe { e.GetCachedPropertyValue(UIA_PROPERTY_ID(id)) }
        .ok()
        .and_then(|v| bool::try_from(&v).ok())
        .unwrap_or(false)
}

/// A cached property of a pattern; None when the element does not have it.
/// Without the flag Windows answers with a default, which reads as "off".
unsafe fn cached_state<T: for<'a> TryFrom<&'a windows::Win32::System::Variant::VARIANT>>(
    e: &IUIAutomationElement,
    id: i32,
) -> Option<T> {
    // SAFETY: a cached read on an element from this thread's UIA client.
    unsafe { e.GetCachedPropertyValueEx(UIA_PROPERTY_ID(id), true) }
        .ok()
        .and_then(|v| T::try_from(&v).ok())
}

pub struct WinAx {
    /// Background mode (#747): focus-stealing UIA actions are refused.
    background: bool,
    uia: IUIAutomation,
    cache: IUIAutomationCacheRequest,
    /// Live elements of the last read, indexed by `UiaElement::handle`.
    store: Vec<IUIAutomationElement>,
    last: Vec<UiaElement>,
    /// The last read stopped at one of the limits.
    cut: bool,
}

impl WinAx {
    pub fn new(background: bool) -> Result<WinAx, String> {
        // SAFETY: COM is initialized (MTA) by win::init.
        unsafe {
            let uia: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).map_err(err("CUIAutomation8"))?;
            if background {
                // Otherwise an action first gives its app the keyboard (SpaceLaunch PR #2584).
                uia.cast::<IUIAutomation2>()
                    .and_then(|u| u.SetAutoSetFocus(false))
                    .map_err(err("SetAutoSetFocus"))?;
            }
            let cache = uia.CreateCacheRequest().map_err(err("cache request"))?;
            for id in property::CACHED {
                cache.AddProperty(UIA_PROPERTY_ID(id)).map_err(err("cache property"))?;
            }
            for id in property::DIALOG.into_iter().chain(property::STATE) {
                // An older system refuses IsDialog: the others still tell a dialog.
                let _ = cache.AddProperty(UIA_PROPERTY_ID(id));
            }
            cache.SetTreeScope(TreeScope_Subtree).map_err(err("tree scope"))?;
            cache
                .SetTreeFilter(&uia.ControlViewCondition().map_err(err("control view"))?)
                .map_err(err("tree filter"))?;
            Ok(WinAx {
                background,
                uia,
                cache,
                store: Vec::new(),
                last: Vec::new(),
                cut: false,
            })
        }
    }

    /// One cached element to the pure struct; its value read only when allowed.
    fn read(&mut self, e: &IUIAutomationElement, under_password: bool, depth: usize) -> Result<UiaElement, String> {
        // SAFETY: cached reads on an element from this thread's UIA client.
        unsafe {
            let control_type = e.CachedControlType().map(|c| c.0).unwrap_or(0); // unknown: "group", never listed as a control
            let is_password = e.CachedIsPassword().map(|b| b.as_bool()).unwrap_or(true); // unknown: treat as secret
            let r = e.CachedBoundingRectangle().unwrap_or_default();
            let mut out = UiaElement {
                handle: self.store.len(),
                control_type,
                name: e.CachedName().map(|s| s.to_string()).unwrap_or_default(),
                automation_id: e.CachedAutomationId().map(|s| s.to_string()).unwrap_or_default(),
                help_text: e.CachedHelpText().map(|s| s.to_string()).unwrap_or_default(),
                is_enabled: e.CachedIsEnabled().map(|b| b.as_bool()).unwrap_or(false),
                is_password,
                has_keyboard_focus: e.CachedHasKeyboardFocus().map(|b| b.as_bool()).unwrap_or(false),
                native_window: e.CachedNativeWindowHandle().map(|h| h.0 as isize).unwrap_or(0),
                process_id: e.CachedProcessId().unwrap_or(0) as u32,
                class_name: e.CachedClassName().map(|s| s.to_string()).unwrap_or_default(),
                is_dialog: cached_bool(e, property::IS_DIALOG),
                is_offscreen: cached_bool(e, property::IS_OFFSCREEN),
                is_modal: cached_bool(e, property::WINDOW_IS_MODAL),
                toggle: cached_state(e, property::TOGGLE_STATE),
                selected: cached_state(e, property::IS_SELECTED),
                // Screen rect for now; mapped to frame pixels by `tree`.
                rect: [
                    r.left as i64,
                    r.top as i64,
                    (r.right - r.left) as i64,
                    (r.bottom - r.top) as i64,
                ],
                ..Default::default()
            };
            self.store.push(e.clone());
            if uia::reads_value(control_type, out.has_keyboard_focus, is_password, under_password)
                && let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                && let Ok(v) = p.CurrentValue()
            {
                out.value = Some(uia::clip_value(&v.to_string()));
            }
            if !under_password && uia::is_editor(&out) {
                out.value = editor_text(e).ok();
            }
            if let Ok(children) = e.GetCachedChildren() {
                let n = children.Length().unwrap_or(0);
                for i in 0..n {
                    if depth >= MAX_DEPTH || self.store.len() >= MAX_NODES {
                        self.cut = true;
                        break;
                    }
                    if let Ok(c) = children.GetElement(i) {
                        let child = self.read(&c, under_password || is_password, depth + 1)?;
                        out.children.push(child);
                    }
                }
            }
            Ok(out)
        }
    }

    fn patterns(e: &IUIAutomationElement) -> Patterns {
        // SAFETY: pattern queries on a live element; failures mean "not supported".
        unsafe {
            Patterns {
                invoke: e
                    .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                    .is_ok(),
                toggle: e
                    .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
                    .is_ok(),
                selection_item: e
                    .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
                    .is_ok(),
                expand_collapse: e
                    .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
                    .is_ok(),
                value: e
                    .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                    .is_ok(),
                default_action: e
                    .GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId)
                    .and_then(|p| p.CurrentDefaultAction())
                    .is_ok_and(|a| !a.is_empty()),
            }
        }
    }
}

/// SpaceLaunch: a text area's start, and the text before the caret, where
/// typing lands. Bounded reads: a document can be huge.
unsafe fn editor_text(e: &IUIAutomationElement) -> windows::core::Result<String> {
    let most = uia::MAX_VALUE_CHARS as i32;
    // SAFETY: text pattern calls on a live element; ranges are its own.
    unsafe {
        let p = e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)?;
        let whole = p.DocumentRange()?.GetText(most + 1)?.to_string();
        let text = if whole.encode_utf16().count() <= most as usize {
            whole
        } else {
            let caret = p.GetSelection()?.GetElement(0)?;
            caret.MoveEndpointByRange(TextPatternRangeEndpoint_End, &caret, TextPatternRangeEndpoint_Start)?;
            caret.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, 1 - most / 2)?;
            let start: String = whole.chars().take(most as usize / 2).collect();
            format!("{start}…{}", caret.GetText(most / 2 - 1)?)
        };
        Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
    }
}

/// The element's own window, when it is a classic edit control of the target.
fn edit_window(e: &IUIAutomationElement, target: TargetBinding) -> Option<HWND> {
    // SAFETY: a property read on a live element; 0 means no window of its own.
    let h = unsafe { e.CurrentNativeWindowHandle() }.ok()?;
    (!h.0.is_null() && probe::pid_of(h) == target.pid && uia::types_by_message(&probe::class_name(h))).then_some(h)
}

/// The edit control of a field in one of Office's old dialogs. The field has no window of its
/// own, takes a text without an error, and does nothing with it; the control lies in it.
fn inner_edit(e: &IUIAutomationElement, dialog: HWND) -> Option<HWND> {
    // SAFETY: a property read on a live element.
    let field = unsafe { e.CurrentBoundingRectangle() }.ok()?;
    probe::children(dialog).into_iter().find(|h| {
        let mut r = RECT::default();
        // SAFETY: plain questions, one with a valid out pointer.
        let is_shown = unsafe { IsWindowVisible(*h).as_bool() && GetWindowRect(*h, &mut r).is_ok() };
        is_shown && lies_in(r, field) && uia::types_by_message(&probe::class_name(*h))
    })
}

/// Edges can differ by a pixel or two where the screen is scaled.
fn lies_in(r: RECT, field: RECT) -> bool {
    const OFF: i32 = 3;
    r.left >= field.left - OFF
        && r.top >= field.top - OFF
        && r.right <= field.right + OFF
        && r.bottom <= field.bottom + OFF
}

/// Whether a text may go into this edit control: no password, not read-only, not disabled.
fn takes_text(style: u32) -> bool {
    const ES_PASSWORD: u32 = 0x20;
    const ES_READONLY: u32 = 0x800;
    const WS_DISABLED: u32 = 0x0800_0000;
    style & (ES_PASSWORD | ES_READONLY | WS_DISABLED) == 0
}

/// One message, sent and waited for (so the text is in before the next
/// command runs), with a bound in case the app hangs.
fn send(h: HWND, msg: u32, wparam: usize, lparam: isize) -> Result<usize, String> {
    let mut out = 0usize;
    // SAFETY: plain values to a window of the target, checked by the caller;
    // no pointers are passed.
    let r = unsafe {
        SendMessageTimeoutW(
            h,
            msg,
            WPARAM(wparam),
            LPARAM(lparam),
            SMTO_ABORTIFHUNG,
            2000,
            Some(&mut out),
        )
    };
    if r.0 == 0 {
        return Err("uia: the text field did not answer".into());
    }
    Ok(out)
}

/// Appends or replaces with `text`, as SetValue would: caret to the end, then each
/// character (Return and Tab as key messages, as in background typing).
fn type_into(h: HWND, text: &str, replace: bool) -> Result<(), String> {
    const EM_SETSEL: u32 = 0x00B1;
    let end = send(h, WM_GETTEXTLENGTH, 0, 0)?;
    // SpaceLaunch: with everything selected, the first character replaces it.
    send(h, EM_SETSEL, if replace { 0 } else { end }, end as isize)?;
    for m in background::messages(&[PlannedEvent::Unicode { text: text.into() }])? {
        match m {
            Msg::Char { unit } => send(h, background::WM_CHAR, unit as usize, 1)?,
            Msg::Key { msg, vk } => send(h, msg, vk as usize, background::key_lparam(msg, 0, false))?,
            _ => return Err("bad_command: element text has no such key".into()),
        };
    }
    Ok(())
}

/// The File Explorer window that lists this file or folder. None for all else, also for the
/// same list in a dialog, where a press has to choose the file.
fn file_window(live: &IUIAutomationElement) -> Option<HWND> {
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor};
    // SAFETY: a property read on a live element, and a plain question about a window.
    unsafe {
        let is_file = live.CurrentClassName().is_ok_and(|c| c == "UIItem");
        let inner = is_file.then(|| window_around(live)).flatten()?;
        let window = GetAncestor(inner, GA_ROOT);
        (probe::class_name(window) == "CabinetWClass").then_some(window)
    }
}

/// A press there selects, as a click does. Its own action would open the file; that is what
/// a double-click is for.
fn select_file(live: &IUIAutomationElement, window: HWND) -> Result<&'static str, String> {
    // SAFETY: calls on a live element of the target.
    unsafe {
        perform(live, &UiaAct::Select).map_err(err("act"))?;
        // Else Shift+Down goes on from another file. Not while the user is in another
        // window, also one of Explorer's: this would bring it to the front.
        if GetForegroundWindow() == window {
            let _ = live.SetFocus();
        }
    }
    Ok(SELECTED_FILE)
}

/// Do one chosen action on a live element of the bound target.
unsafe fn perform(live: &IUIAutomationElement, act: &UiaAct) -> windows::core::Result<()> {
    // SAFETY: pattern calls on a live element; the caller checked whose it is.
    unsafe {
        match act {
            UiaAct::Invoke => live
                .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                .and_then(|p| p.Invoke()),
            UiaAct::Toggle => live
                .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
                .and_then(|p| p.Toggle()),
            UiaAct::Select => live
                .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
                .and_then(|p| p.Select()),
            UiaAct::Expand => live
                .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
                .and_then(|p| p.Expand()),
            UiaAct::Collapse => live
                .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
                .and_then(|p| p.Collapse()),
            UiaAct::DefaultAction => live
                .GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId)
                .and_then(|p| p.DoDefaultAction()),
            UiaAct::Focus => live.SetFocus(),
            UiaAct::SetValue(v) => live
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .and_then(|p| p.SetValue(&BSTR::from(v.as_str()))),
        }
    }
}

/// Setting a value leaves the keyboard where it was, so a Return after it
/// would miss the field. Only while the app is in front: focusing would bring
/// it there. A field that refuses is found out before the next key.
fn take_keyboard(live: &IUIAutomationElement, target: TargetBinding) {
    // SAFETY: a plain query, and a call on a live element of the target.
    unsafe {
        if probe::owner_of(GetForegroundWindow()).0 == target.pid {
            let _ = live.SetFocus();
        }
    }
}

fn map_rects(e: &mut UiaElement, region: [f64; 4], frame: [u32; 2]) {
    let r = e.rect;
    e.rect = uia::frame_rect([r[0] as f64, r[1] as f64, r[2] as f64, r[3] as f64], region, frame);
    for c in &mut e.children {
        map_rects(c, region, frame);
    }
}

impl Accessibility for WinAx {
    fn tree(&mut self, target: TargetBinding, region: [f64; 4], frame: [u32; 2]) -> Result<Vec<AxNode>, String> {
        self.store.clear();
        self.last.clear();
        self.cut = false;
        if probe::start_time(target.pid) != Some(target.start_time) {
            return Err("uia: the target app exited".into());
        }
        // Only the target's own top-level windows: no other process is read.
        // File Explorer's desktop and taskbars are left out (winlist::ax_windows).
        let windows = probe::windows();
        let classes: Vec<(isize, String)> = winlist::paint_order(&windows, target)
            .into_iter()
            .rev()
            .map(|(hwnd, _)| (hwnd, probe::class_name(probe::hwnd(hwnd))))
            .collect();
        let classes: Vec<(isize, &str)> = classes.iter().map(|(h, c)| (*h, c.as_str())).collect();
        for hwnd in winlist::ax_windows(&classes) {
            // A Store app is read from its CoreWindow: the frame around it
            // belongs to the frame host, and to_ax drops other processes' nodes.
            let (pid, root) = probe::owner_of(probe::hwnd(hwnd));
            if pid != target.pid {
                continue; // changed owner between the list and the read
            }
            // SAFETY: a window of the target, checked just above.
            let root = match unsafe { self.uia.ElementFromHandleBuildCache(probe::hwnd(root), &self.cache) } {
                Ok(r) => r,
                Err(_) => {
                    self.cut = true; // closed since, or it does not answer
                    continue;
                }
            };
            let mut e = self.read(&root, false, 0)?;
            uia::drop_hidden_pages(&mut e);
            map_rects(&mut e, region, frame);
            self.last.push(e);
        }
        // Keys in Background go to the target's focus window even while
        // another app is in front (UIA then reports no keyboard focus).
        if let Ok(h) = super::input::focus_window(target) {
            for e in &mut self.last {
                uia::mark_focus_window(e, h.0 as isize);
            }
        }
        let start = probe::memo_start_time();
        Ok(self.last.iter().map(|e| uia::to_ax(e, &start)).collect())
    }

    fn was_cut(&self) -> bool {
        self.cut
    }

    fn act(&mut self, target: TargetBinding, element: &AxElement, action: &AxAction) -> Result<&'static str, String> {
        let start = probe::memo_start_time();
        let found = uia::locate(&self.last, element, &start, target)
            .ok_or("stale_target")?
            .clone();
        let live = self.store.get(found.handle).ok_or("stale_target")?.clone();
        let mut e = found;
        e.patterns = Self::patterns(&live);
        // The current text, to append to (never read for a password field:
        // plan_act refuses those before anything is read or written).
        let current = if matches!(action, AxAction::Insert(_) | AxAction::Replace(_)) && !e.is_password {
            // SAFETY: ValuePattern on a live, non-password element of the target.
            unsafe {
                let p = live
                    .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                    .ok();
                if let Some(p) = &p
                    && p.CurrentIsReadOnly().map(|b| b.as_bool()).unwrap_or(true)
                {
                    return Err("bad_command: the field is read-only".into());
                }
                p.and_then(|p| p.CurrentValue().ok()).map(|v| v.to_string())
            }
        } else {
            None
        };
        let act = uia::plan_act(&e, action, current.as_deref(), self.background)?;
        if act == UiaAct::Invoke
            && e.patterns.selection_item
            && let Some(window) = file_window(&live)
        {
            return select_file(&live, window);
        }
        // Background: text for a classic edit control goes to the control's
        // own window as messages, which leave the foreground alone; SetValue
        // would bring the app to the front (#747).
        let mut dialog = None;
        if self.background
            && let (UiaAct::SetValue(_), AxAction::Insert(text) | AxAction::Replace(text)) = (&act, action)
        {
            let mut edit = edit_window(&live, target);
            if edit.is_none() {
                dialog = office_dialog(&live, target);
                edit = dialog.and_then(|d| inner_edit(&live, d));
                // SAFETY: a plain question about a window handle.
                if edit.is_some_and(|h| !takes_text(unsafe { GetWindowLongPtrW(h, GWL_STYLE) } as u32)) {
                    return Err("bad_command: that field takes no text from here".into());
                }
            }
            if let Some(h) = edit {
                type_into(h, text, matches!(action, AxAction::Replace(_)))?;
                take_keyboard(&live, target);
                return Ok("ax-insert");
            }
        }
        if matches!(act, UiaAct::Invoke | UiaAct::DefaultAction)
            && let Some(clicked) = click_forms_button(&live).or_else(|| click_office_dialog(&live, target))
        {
            return clicked.map(|()| act.via());
        }
        // SAFETY: a live element of the bound target.
        unsafe { perform(&live, &act) }.map_err(err("act"))?;
        if let UiaAct::SetValue(wanted) = &act {
            // Such a field can take a text without an error and stay as it is.
            // SAFETY: ValuePattern on a live element of the target.
            let now = unsafe {
                live.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                    .and_then(|p| p.CurrentValue())
            };
            if dialog.is_some() && now.is_ok_and(|v| v != wanted.as_str()) {
                return Err("the field did not take the text; press it and type instead".into());
            }
            take_keyboard(&live, target);
        }
        Ok(act.via())
    }
}

/// The control at a point of this process, as `button "Save"`; the nearest one
/// around it that has a name. Never a password field.
pub fn under(point: POINT, pid: u32) -> Option<String> {
    // SAFETY: plain calls on COM objects made here and live elements.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let client: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        let walker = client.ControlViewWalker().ok()?;
        let mut next = client.ElementFromPoint(point).ok();
        // Browsers look into the page only after the first question.
        if (next.as_ref()).is_some_and(|e| e.CurrentControlType().is_ok_and(|c| c.0 == uia::control::DOCUMENT)) {
            std::thread::sleep(std::time::Duration::from_millis(80));
            next = client.ElementFromPoint(point).ok();
        }
        for _ in 0..4 {
            let e = next.filter(|e| e.CurrentProcessId().is_ok_and(|p| p as u32 == pid))?;
            if e.CurrentIsPassword().map_or(true, |p| p.as_bool()) {
                return None;
            }
            let name: String = e.CurrentName().ok()?.to_string().chars().take(80).collect();
            let kind = e.CurrentControlType().ok()?.0;
            if !name.trim().is_empty() {
                return Some(format!("{} {name:?}", uia::role(kind)));
            }
            next = walker.GetParentElement(&e).ok();
        }
        None
    }
}

/// The buttons around a page and what they say they do. Browsers keep the name
/// of "Reload" while a page loads, but describe it as "Stop" then.
pub struct Bar(Vec<(IUIAutomationElement, String)>);

fn describes(e: &IUIAutomationElement) -> Option<String> {
    // SAFETY: a plain question to a live element; a dead one is an error.
    let said = unsafe { e.GetCurrentPropertyValue(UIA_FullDescriptionPropertyId) }.ok()?;
    BSTR::try_from(&said).ok().map(|s| s.to_string())
}

impl Bar {
    pub fn of(window: HWND) -> Option<Self> {
        // Around a page there are few; this is against a window that is not a browser.
        const MOST: usize = 400;
        let mut bar = Vec::new();
        // SAFETY: plain calls on COM objects made here and live elements.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            let all = uia.ControlViewCondition().ok()?;
            let ask = uia.CreateCacheRequest().ok()?;
            ask.AddProperty(UIA_ControlTypePropertyId).ok()?;
            let (mut open, mut seen) = (vec![uia.ElementFromHandle(window).ok()?], 0);
            while let Some(e) = open.pop() {
                let Ok(inner) = e.FindAllBuildCache(TreeScope_Children, &all, &ask) else {
                    continue;
                };
                for i in 0..inner.Length().unwrap_or(0) {
                    let Ok(e) = inner.GetElement(i) else { continue };
                    seen += 1;
                    match e.CachedControlType().map_or(0, |c| c.0) {
                        // A page can hold thousands.
                        uia::control::DOCUMENT => {}
                        uia::control::BUTTON => bar.extend(describes(&e).filter(|d| !d.is_empty()).map(|d| (e, d))),
                        _ if seen < MOST => open.push(e),
                        _ => {}
                    }
                }
            }
        }
        Some(Self(bar))
    }

    /// Whether one of them does something else now.
    pub fn is_changed(&self) -> bool {
        self.0
            .iter()
            .any(|(e, was)| describes(e).is_some_and(|now| now != *was))
    }
}

/// What the outermost parts of a window call themselves, which can say more
/// than its title. None when one of them does not answer.
pub fn names(window: HWND) -> Option<Vec<String>> {
    // SAFETY: plain calls on COM objects made here; a closed window is an error.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        let (window, all) = (uia.ElementFromHandle(window).ok()?, uia.ControlViewCondition().ok()?);
        let parts = window.FindAll(TreeScope_Children, &all).ok()?;
        let name = |i| parts.GetElement(i).and_then(|e| e.CurrentName());
        (0..parts.Length().ok()?)
            .map(|i| Some(name(i).ok()?.to_string()))
            .collect()
    }
}

/// The element at a screen point and the ones around it, for a click or a
/// scroll by position where posted messages do nothing ([`crate::surface`]).
/// The buttons, texts and progress bars of one window: control type, name, and
/// the value and maximum of a bar. For a thread of its own: it can take long.
pub fn signs(window: HWND) -> Result<Vec<(i32, String, f64, f64)>, String> {
    // SAFETY: plain calls on COM objects made here; a closed window is an error.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let uia: IUIAutomation =
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).map_err(err("CUIAutomation8"))?;
        let cache = uia.CreateCacheRequest().map_err(err("cache request"))?;
        for id in [
            UIA_ControlTypePropertyId,
            UIA_NamePropertyId,
            UIA_IsPasswordPropertyId,
            UIA_RangeValueValuePropertyId,
            UIA_RangeValueMaximumPropertyId,
        ] {
            cache.AddProperty(id).map_err(err("cache property"))?;
        }
        let is = |kind: i32| uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(kind));
        let any = is(uia::control::BUTTON)
            .and_then(|a| uia.CreateOrCondition(&a, &is(uia::control::TEXT)?))
            .and_then(|a| uia.CreateOrCondition(&a, &is(uia::control::PROGRESS_BAR)?))
            .map_err(err("condition"))?;
        let root = uia.ElementFromHandle(window).map_err(err("window"))?;
        let found = root
            .FindAllBuildCache(TreeScope_Subtree, &any, &cache)
            .map_err(err("controls"))?;
        let number = |e: &IUIAutomationElement, id| {
            e.GetCachedPropertyValue(id)
                .ok()
                .and_then(|v| f64::try_from(&v).ok())
                .unwrap_or(0.0)
        };
        let mut out = Vec::new();
        for i in 0..found.Length().map_err(err("controls"))? {
            let Ok(e) = found.GetElement(i) else { continue };
            if e.CachedIsPassword().is_ok_and(|p| p.as_bool()) {
                continue;
            }
            let (Ok(kind), Ok(name)) = (e.CachedControlType(), e.CachedName()) else {
                continue;
            };
            out.push((
                kind.0,
                name.to_string(),
                number(&e, UIA_RangeValueValuePropertyId),
                number(&e, UIA_RangeValueMaximumPropertyId),
            ));
        }
        Ok(out)
    }
}

pub struct AtPoint {
    uia: IUIAutomation,
    walker: IUIAutomationTreeWalker,
}

impl AtPoint {
    pub fn new() -> Result<AtPoint, String> {
        // SAFETY: COM is initialized (MTA) by win::init.
        unsafe {
            let uia: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).map_err(err("CUIAutomation8"))?;
            // By default an action gives its app the keyboard, which brings
            // the app to the front. Background mode never does that (#747).
            uia.cast::<IUIAutomation2>()
                .and_then(|u| u.SetAutoSetFocus(false))
                .map_err(err("SetAutoSetFocus"))?;
            let walker = uia.ControlViewWalker().map_err(err("walker"))?;
            Ok(AtPoint { uia, walker })
        }
    }

    /// Do the gesture through the control at its point. None: this surface
    /// takes posted messages, or says nothing to UI Automation. The caller
    /// has checked that the window under the point is the target's.
    pub fn act(&self, gesture: Gesture, target: TargetBinding) -> Result<Option<&'static str>, String> {
        let (x, y) = gesture.point();
        let point = POINT {
            x: x.floor() as i32,
            y: y.floor() as i32,
        };
        // SAFETY: plain reads on this thread's UIA client and live elements.
        unsafe {
            let Ok(innermost) = self.uia.ElementFromPoint(point) else {
                return Ok(None);
            };
            if !innermost.CurrentFrameworkId().is_ok_and(|f| f == surface::FRAMEWORK) {
                return Ok(None);
            }
            if innermost.CurrentProcessId().unwrap_or(0) as u32 != target.pid {
                return Err("off_target_window".into()); // another app came in between
            }
            let mut next = Some(innermost);
            for _ in 0..MAX_DEPTH {
                let Some(e) = next else { break };
                if e.CurrentProcessId().unwrap_or(0) as u32 != target.pid {
                    break; // the frame host around a Store app
                }
                let r = e.CurrentBoundingRectangle().map_err(err("rectangle"))?;
                let rect = [r.left, r.top, r.right - r.left, r.bottom - r.top].map(f64::from);
                if !surface::covers(rect, point.x as f64, point.y as f64) {
                    break; // the elements around it are not under the point
                }
                let done = match gesture {
                    Gesture::Click { .. } if self.shows_in_closed_list(&e) => None,
                    Gesture::Click { .. } => self.click(&e)?,
                    Gesture::Scroll { dx, dy, .. } => Self::scroll(&e, rect, dx, dy)?,
                    Gesture::Other { .. } => {
                        return Err(surface::refused(
                            "only a plain left click or a scroll works by position there",
                        ));
                    }
                };
                if done.is_some() {
                    return Ok(done);
                }
                next = self.walker.GetParentElement(&e).ok();
            }
        }
        Err(surface::refused(match gesture {
            Gesture::Scroll { .. } => "nothing at that point scrolls that way",
            _ => "there is no control at that point",
        }))
    }

    /// The entry a closed drop-down shows as its choice. A click there is for
    /// the drop-down around it: choosing the entry again would do nothing.
    unsafe fn shows_in_closed_list(&self, e: &IUIAutomationElement) -> bool {
        // SAFETY: plain reads on live elements.
        unsafe {
            if !e.CurrentControlType().is_ok_and(|c| c.0 == uia::control::LIST_ITEM) {
                return false;
            }
            let around = std::iter::successors(self.walker.GetParentElement(e).ok(), |e| {
                self.walker.GetParentElement(e).ok()
            });
            let list = around
                .take(CLOSED_LIST_DEPTH)
                .find(|e| e.CurrentControlType().is_ok_and(|c| c.0 == uia::control::COMBO_BOX));
            list.is_some_and(|list| !Self::expanded(&list))
        }
    }

    unsafe fn expanded(e: &IUIAutomationElement) -> bool {
        // SAFETY: a plain read on a live element.
        unsafe {
            e.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
                .and_then(|p| p.CurrentExpandCollapseState())
                .is_ok_and(|s| s == ExpandCollapseState_Expanded)
        }
    }

    /// None: not a control, look at the element around it.
    unsafe fn click(&self, e: &IUIAutomationElement) -> Result<Option<&'static str>, String> {
        // SAFETY: reads and one pattern call on a live element of the target.
        unsafe {
            let control_type = e.CurrentControlType().map(|c| c.0).unwrap_or(0);
            if !surface::is_control(control_type) {
                return Ok(None);
            }
            // Also a button inside a password field: it can show the password.
            let around = std::iter::successors(self.walker.GetParentElement(e).ok(), |e| {
                self.walker.GetParentElement(e).ok()
            });
            let in_password = around
                .take(MAX_DEPTH)
                .any(|e| e.CurrentIsPassword().is_ok_and(|b| b.as_bool()));
            let is_password = e.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(true); // unknown: treat as secret
            let found = UiaElement {
                control_type,
                is_enabled: e.CurrentIsEnabled().is_ok_and(|b| b.as_bool()),
                is_password: is_password || in_password,
                patterns: WinAx::patterns(e),
                ..Default::default()
            };
            let act = surface::click(&found, Self::expanded(e))?;
            perform(e, &act).map_err(|e| {
                if e.code().0 as u32 == UIA_E_TIMEOUT {
                    // It may still happen: nobody must press a second time.
                    "click sent, effect unknown: the app has not answered for 20 seconds".into()
                } else {
                    err("click")(e)
                }
            })?;
            Ok(Some(act.via()))
        }
    }

    /// None: it does not scroll that way, look at the element around it.
    unsafe fn scroll(
        e: &IUIAutomationElement,
        rect: [f64; 4],
        dx: i64,
        dy: i64,
    ) -> Result<Option<&'static str>, String> {
        // SAFETY: reads and one pattern call on a live element of the target.
        unsafe {
            let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationScrollPattern>(UIA_ScrollPatternId) else {
                return Ok(None);
            };
            let horizontal = Axis {
                scrollable: p.CurrentHorizontallyScrollable().is_ok_and(|b| b.as_bool()),
                percent: p.CurrentHorizontalScrollPercent().unwrap_or(surface::NO_SCROLL),
                view_size: p.CurrentHorizontalViewSize().unwrap_or(0.0),
                length: rect[2],
            };
            let vertical = Axis {
                scrollable: p.CurrentVerticallyScrollable().is_ok_and(|b| b.as_bool()),
                percent: p.CurrentVerticalScrollPercent().unwrap_or(surface::NO_SCROLL),
                view_size: p.CurrentVerticalViewSize().unwrap_or(0.0),
                length: rect[3],
            };
            let Some((h, v)) = surface::scroll(horizontal, vertical, dx, dy) else {
                return Ok(None);
            };
            p.SetScrollPercent(h, v).map_err(err("scroll"))?;
            // A page under an open box takes the call and stays where it is.
            let at = || (p.CurrentHorizontalScrollPercent(), p.CurrentVerticalScrollPercent());
            let moved = |to: f64, from: f64, now: windows::core::Result<f64>| {
                to == surface::NO_SCROLL || (to - from).abs() < 0.5 || now.is_ok_and(|n| (n - from).abs() > 0.01)
            };
            for _ in 0..10 {
                let (x, y) = at();
                if moved(h, horizontal.percent, x) && moved(v, vertical.percent, y) {
                    return Ok(Some("ax-value"));
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(surface::refused(
                "it did not scroll; something open in the app may hold it",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_goes_only_into_the_open_box_that_lies_in_its_field() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        // Word's "Find what" and "Replace with".
        let field = rect(774, 479, 1224, 499);
        assert!(lies_in(rect(776, 482, 1206, 496), field));
        assert!(lies_in(rect(773, 478, 1225, 500), field), "a pixel over");
        assert!(!lies_in(rect(776, 542, 1206, 556), field), "the next field");
        assert!(takes_text(0x5000_0004));
        for no in [0x20, 0x800, 0x0800_0000] {
            assert!(!takes_text(0x5000_0004 | no), "{no:x}");
        }
    }
}
