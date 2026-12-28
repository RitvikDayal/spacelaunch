//! UI Automation elements to the core's normalized accessibility nodes. Pure:
//! the real backend reads these fields with IUIAutomation (cached properties,
//! a cache request scoped to the target's top-level windows) and hands them
//! here, so the mapping and the privacy rules are tested on any OS.

use spacelaunch_client_core::backend::{AxAction, may_replace};
use spacelaunch_client_core::privacy::{AxNode, SECURE_BACKGROUND_FOCUS, SECURE_ROLE, TargetBinding};
use spacelaunch_client_core::protocol::AxElement;

/// UIA_*ControlTypeId values.
pub mod control {
    pub const BUTTON: i32 = 50000;
    pub const CHECK_BOX: i32 = 50002;
    pub const COMBO_BOX: i32 = 50003;
    pub const EDIT: i32 = 50004;
    pub const HYPERLINK: i32 = 50005;
    pub const IMAGE: i32 = 50006;
    pub const LIST_ITEM: i32 = 50007;
    pub const MENU_ITEM: i32 = 50011;
    pub const PROGRESS_BAR: i32 = 50012;
    pub const RADIO_BUTTON: i32 = 50013;
    pub const SLIDER: i32 = 50015;
    pub const SPINNER: i32 = 50016;
    pub const TAB_ITEM: i32 = 50019;
    pub const TEXT: i32 = 50020;
    pub const TREE_ITEM: i32 = 50024;
    pub const DATA_ITEM: i32 = 50029;
    pub const DOCUMENT: i32 = 50030;
    pub const SPLIT_BUTTON: i32 = 50031;
    pub const WINDOW: i32 = 50032;
}

pub fn role(control_type: i32) -> &'static str {
    use control::*;
    match control_type {
        BUTTON | SPLIT_BUTTON => "button",
        EDIT => "field",
        DOCUMENT => "document", // a whole page or document: not a text field for the focus floor
        HYPERLINK => "link",
        TAB_ITEM => "tab",
        MENU_ITEM => "menuitem",
        DATA_ITEM => "cell",
        LIST_ITEM | TREE_ITEM => "row",
        CHECK_BOX => "checkbox",
        RADIO_BUTTON => "radio",
        COMBO_BOX => "combobox",
        SLIDER | SPINNER => "slider",
        TEXT => "text",
        IMAGE => "image",
        WINDOW => "window",
        _ => "group",
    }
}

/// UIA_*PropertyId values the backend's one cache request holds. The value
/// (ValuePattern.Value) is deliberately not cached: it is read afterwards for
/// text fields only, and never for a password field or anything under it.
pub mod property {
    pub const BOUNDING_RECTANGLE: i32 = 30001;
    pub const PROCESS_ID: i32 = 30002;
    pub const CONTROL_TYPE: i32 = 30003;
    pub const NAME: i32 = 30005;
    pub const HAS_KEYBOARD_FOCUS: i32 = 30008;
    pub const IS_ENABLED: i32 = 30010;
    pub const AUTOMATION_ID: i32 = 30011;
    pub const HELP_TEXT: i32 = 30013;
    pub const IS_PASSWORD: i32 = 30019;
    pub const CLASS_NAME: i32 = 30012;
    /// WindowPattern.IsModal.
    pub const WINDOW_IS_MODAL: i32 = 30077;
    /// Windows 10 1809 and later; added to the cache request when the
    /// system knows it (an older one refuses the id).
    pub const IS_DIALOG: i32 = 30174;
    pub const NATIVE_WINDOW_HANDLE: i32 = 30020;
    pub const IS_OFFSCREEN: i32 = 30022;

    pub const CACHED: [i32; 11] = [
        IS_OFFSCREEN,
        BOUNDING_RECTANGLE,
        PROCESS_ID,
        CONTROL_TYPE,
        NAME,
        HAS_KEYBOARD_FOCUS,
        IS_ENABLED,
        AUTOMATION_ID,
        HELP_TEXT,
        IS_PASSWORD,
        NATIVE_WINDOW_HANDLE,
    ];

    /// Cached too, each only when the system accepts it: they tell a dialog
    /// (`uia::is_dialog`), and an unknown one reads as "not a dialog".
    pub const DIALOG: [i32; 3] = [CLASS_NAME, WINDOW_IS_MODAL, IS_DIALOG];

    /// TogglePattern.ToggleState.
    pub const TOGGLE_STATE: i32 = 30086;
    /// SelectionItemPattern.IsSelected.
    pub const IS_SELECTED: i32 = 30079;
    /// Cached too: whether a switch is on (`uia::state`).
    pub const STATE: [i32; 2] = [TOGGLE_STATE, IS_SELECTED];
}

/// The window class of a classic Win32 dialog box (MessageBox, the common
/// dialogs, DialogBox).
pub const DIALOG_CLASS: &str = "#32770";

/// A dialog or alert: UIA's IsDialog (set by apps and browsers for
/// role="dialog" and role="alertdialog"), a modal window (WindowPattern
/// IsModal), or a classic Win32 dialog box window. Its name and text are the
/// `dialog` of every element in it.
pub fn is_dialog(e: &UiaElement) -> bool {
    e.is_dialog || e.is_modal || (e.control_type == control::WINDOW && e.class_name == DIALOG_CLASS)
}

/// Longest field value put in an element table.
pub const MAX_VALUE_CHARS: usize = 200;

/// Is the value of this element read for the table? Text fields, combo boxes
/// and the one cell with the keyboard, never a password field, never anything
/// under one.
pub fn reads_value(control_type: i32, focused: bool, is_password: bool, under_password: bool) -> bool {
    let is_read = match control_type {
        control::EDIT | control::COMBO_BOX => true,
        // A sheet has too many to read them all.
        control::DATA_ITEM => focused,
        _ => false,
    };
    is_read && !is_password && !under_password
}

/// Signs, not words: Live finds a control by its value too, and "Office" is not
/// the switch that is "off", nor "Page 1" the tab that is "1".
const ON: &str = "[✓]";
const OFF: &str = "[ ]";
const MIXED: &str = "[-]";

/// What a checkbox, switch, radio button or tab shows by a mark, which is
/// easily missed in a scaled-down picture: [`ON`], [`OFF`] or [`MIXED`]. A tab
/// says it only when it is the open one. None: the element has no such state,
/// or does not tell it.
fn state(e: &UiaElement) -> Option<&'static str> {
    match (e.control_type, e.toggle, e.selected) {
        (_, Some(0), _) | (control::RADIO_BUTTON, None, Some(false)) => Some(OFF),
        (_, Some(1), _) | (control::RADIO_BUTTON | control::TAB_ITEM, None, Some(true)) => Some(ON),
        (_, Some(2), _) => Some(MIXED),
        _ => None,
    }
}

/// A field value as the table holds it: at most MAX_VALUE_CHARS characters.
/// SpaceLaunch: a longer one keeps its end too, where typed text lands.
pub fn clip_value(v: &str) -> String {
    let chars: Vec<char> = v.chars().collect();
    if chars.len() <= MAX_VALUE_CHARS {
        return v.into();
    }
    let half = MAX_VALUE_CHARS / 2;
    let end = &chars[chars.len() - (half - 1)..];
    chars[..half].iter().chain(&['…']).chain(end).collect()
}

/// SpaceLaunch: is this a text editor's own area (Notepad, Word), and not a
/// web page? Its text is read in short pieces, however long it is.
pub fn is_editor(e: &UiaElement) -> bool {
    e.control_type == control::DOCUMENT
        && !e.is_password
        && e.native_window != 0
        && !["Chrome_", "Moz", "Internet Explorer"]
            .iter()
            .any(|c| e.class_name.starts_with(c))
}

/// The control patterns an element supports, asked at act time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Patterns {
    pub invoke: bool,
    pub toggle: bool,
    pub selection_item: bool,
    pub expand_collapse: bool,
    pub value: bool,
    /// LegacyIAccessiblePattern: classic Win32 controls that offer none of
    /// the patterns above still have a default action (from public #75).
    pub default_action: bool,
}

/// The UIA properties the backend caches for each element.
#[derive(Debug, Clone, Default)]
pub struct UiaElement {
    /// Index of the live IUIAutomationElement in the backend's store.
    pub handle: usize,
    pub patterns: Patterns,
    pub control_type: i32,
    pub name: String,
    pub automation_id: String,
    pub help_text: String,
    /// ValuePattern.Value; never read for password fields.
    pub value: Option<String>,
    /// TogglePattern.ToggleState: 0 off, 1 on, 2 in between. None: no toggle.
    pub toggle: Option<i32>,
    /// SelectionItemPattern.IsSelected. None: nothing to select.
    pub selected: Option<bool>,
    pub is_enabled: bool,
    /// UIA_IsPasswordPropertyId.
    pub is_password: bool,
    /// UIA_HasKeyboardFocusPropertyId (true only while the app is in front),
    /// or the element is the target's focus window (`mark_focus_window`).
    pub has_keyboard_focus: bool,
    /// UIA_NativeWindowHandlePropertyId (0 for windowless elements).
    pub native_window: isize,
    pub process_id: u32,
    /// BoundingRectangle mapped to frame pixels by the backend.
    pub rect: [i64; 4],
    /// UIA_IsOffscreenPropertyId.
    pub is_offscreen: bool,
    /// UIA_ClassNamePropertyId.
    pub class_name: String,
    /// UIA_IsDialogPropertyId.
    pub is_dialog: bool,
    /// UIA_WindowIsModalPropertyId.
    pub is_modal: bool,
    pub children: Vec<UiaElement>,
}

fn non_empty(s: &str) -> Option<String> {
    (!s.trim().is_empty()).then(|| s.to_string())
}

/// `start_time` answers the start time of a pid (GetProcessTimes), so each
/// node carries the app instance it belongs to and the core can drop nodes
/// of any other process.
pub fn to_ax(e: &UiaElement, start_time: &dyn Fn(u32) -> Option<u64>) -> AxNode {
    AxNode {
        role: role(e.control_type).to_string(),
        title: non_empty(&e.name),
        label: non_empty(&e.help_text),
        placeholder: None,
        id: non_empty(&e.automation_id),
        value: match &e.value {
            _ if e.is_password => None,
            Some(text) => Some(text.clone()),
            None => state(e).map(Into::into),
        },
        enabled: e.is_enabled,
        secure: e.is_password,
        focused: e.has_keyboard_focus,
        owner: start_time(e.process_id).map(|start_time| TargetBinding {
            pid: e.process_id,
            start_time,
        }),
        rect: e.rect,
        dialog: !e.is_password && is_dialog(e),
        children: if e.is_password {
            Vec::new()
        } else {
            e.children.iter().map(|c| to_ax(c, start_time)).collect()
        },
    }
}

/// A browser also lists the pages of its other tabs, at the places they would
/// have. Leave those out, unless every page is hidden: another window can
/// cover the browser.
pub fn drop_hidden_pages(window: &mut UiaElement) {
    fn any_seen(e: &UiaElement) -> bool {
        match e.control_type == control::DOCUMENT {
            true => !e.is_offscreen,
            false => e.children.iter().any(any_seen),
        }
    }
    // What is inside a page can be out of view and still be reached by scrolling.
    fn drop(e: &mut UiaElement) {
        e.children
            .retain(|c| c.control_type != control::DOCUMENT || !c.is_offscreen);
        for c in e.children.iter_mut().filter(|c| c.control_type != control::DOCUMENT) {
            drop(c);
        }
    }
    if any_seen(window) {
        drop(window);
    }
}

/// Background mode posts keys to the target's focus window
/// (GetGUIThreadInfo) even while another app is in front, when UIA reports
/// no keyboard focus: the element that is that window counts as focused, so
/// a Win32 password edit there is known to take the typing.
pub fn mark_focus_window(e: &mut UiaElement, hwnd: isize) {
    if hwnd != 0 && e.native_window == hwnd {
        e.has_keyboard_focus = true;
    }
    for c in &mut e.children {
        mark_focus_window(c, hwnd);
    }
}

/// A BoundingRectangle (`[left, top, width, height]` in screen pixels) to
/// pixels of the frame that shows `region` (global points; on Windows the
/// client is per-monitor DPI aware, so points are physical pixels) at `frame`.
pub fn frame_rect(screen: [f64; 4], region: [f64; 4], frame: [u32; 2]) -> [i64; 4] {
    let sx = frame[0] as f64 / region[2];
    let sy = frame[1] as f64 / region[3];
    [
        ((screen[0] - region[0]) * sx).round() as i64,
        ((screen[1] - region[1]) * sy).round() as i64,
        (screen[2] * sx).round() as i64,
        (screen[3] * sy).round() as i64,
    ]
}

/// The live element the session picked from the table: walked with the same
/// rules as the table (other processes and password subtrees skipped), same
/// role and names, rect within a pixel. A password field is found by its
/// role and rect only, as the table lists it. None when it is gone.
pub fn locate<'a>(
    roots: &'a [UiaElement],
    el: &AxElement,
    start_time: &dyn Fn(u32) -> Option<u64>,
    target: TargetBinding,
) -> Option<&'a UiaElement> {
    fn walk<'a>(
        e: &'a UiaElement,
        el: &AxElement,
        start_time: &dyn Fn(u32) -> Option<u64>,
        target: TargetBinding,
    ) -> Option<&'a UiaElement> {
        if start_time(e.process_id) != Some(target.start_time) || e.process_id != target.pid {
            return None;
        }
        let close = |a: i64, b: i64| (a - b).abs() <= 1;
        let rect_close = |r: [i64; 4]| close(r[0], el.x) && close(r[1], el.y) && close(r[2], el.w) && close(r[3], el.h);
        if e.is_password {
            // Never anything under it.
            return (el.role == SECURE_ROLE && rect_close(e.rect)).then_some(e);
        }
        let n = to_ax(
            &UiaElement {
                children: Vec::new(),
                ..e.clone()
            },
            start_time,
        );
        if n.role == el.role
            && (n.title.as_ref(), n.label.as_ref(), n.id.as_ref())
                == (el.title.as_ref(), el.label.as_ref(), el.id.as_ref())
            && close(n.rect[0], el.x)
            && close(n.rect[1], el.y)
            && close(n.rect[2], el.w)
            && close(n.rect[3], el.h)
        {
            return Some(e);
        }
        e.children.iter().find_map(|c| walk(c, el, start_time, target))
    }
    roots.iter().find_map(|r| walk(r, el, start_time, target))
}

/// What the backend does through UI Automation for one action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiaAct {
    Invoke,
    Toggle,
    Select,
    Expand,
    /// Only for a click by position on an open list or menu ([`crate::surface`]).
    Collapse,
    /// LegacyIAccessiblePattern.DoDefaultAction: the last press fallback.
    DefaultAction,
    Focus,
    /// ValuePattern.SetValue with the whole new value.
    SetValue(String),
}

impl UiaAct {
    /// `observed.via` for the result.
    pub fn via(&self) -> &'static str {
        match self {
            UiaAct::Invoke
            | UiaAct::Toggle
            | UiaAct::Select
            | UiaAct::Expand
            | UiaAct::Collapse
            | UiaAct::DefaultAction => "ax-press",
            UiaAct::Focus => "ax-focus",
            UiaAct::SetValue(_) => "ax-value",
        }
    }
}

/// In Background mode, is text typed into this element as WM_CHAR messages
/// sent to its own window instead of ValuePattern.SetValue? Only for the
/// classic edit classes (Edit, RichEdit*: Windows 11 Notepad's text area is
/// RichEditD2DPT), which take WM_CHAR and EM_SETSEL. SetValue on them brings
/// the app to the front (#747); messages to the control leave the
/// foreground alone. Measured on Windows 11 26200: posted characters reached
/// Notepad with the foreground unchanged; SetValue made Notepad the
/// foreground window.
pub fn types_by_message(window_class: &str) -> bool {
    window_class.eq_ignore_ascii_case("Edit")
        || window_class
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("RichEdit"))
}

/// Pick the pattern for an action, without the pointer. `current` is the
/// field's ValuePattern.Value read just before (never for a password field);
/// typed text is appended to it. A password field is only focused (`focus`
/// and `press`); the session types keys into it after the user's yes.
/// `background` is the session mode: in Background mode the client must not
/// steal foreground focus (#747), so actions whose whole point is focusing
/// (a password field's too) are refused with a recoverable
/// `background_focus` error the planner can work around (invoke by
/// coordinate, or switch modes). Invoke/SetValue still run: refusing
/// them would break background element work entirely, and whether the
/// target window incidentally activates is the app's doing, reported
/// honestly in the issue thread for the maintainer's call.
pub fn plan_act(e: &UiaElement, action: &AxAction, current: Option<&str>, background: bool) -> Result<UiaAct, String> {
    if background && e.is_password {
        // Every action on it would focus it: click it, then type.
        return Err(SECURE_BACKGROUND_FOCUS.into());
    }
    if background {
        let wants_focus = match action {
            AxAction::Focus => true,
            // Press on a field plans to Focus (below): same refusal.
            // A drop-down that can be opened does not need the focus for it.
            AxAction::Press => match role(e.control_type) {
                "combobox" => !e.patterns.expand_collapse,
                r => matches!(r, "field" | "document"),
            },
            AxAction::Insert(_) | AxAction::Replace(_) => false,
        };
        if wants_focus {
            return Err("background_focus: focusing would steal the foreground in Background mode; use coordinates or Drive mode".into());
        }
    }
    if e.is_password {
        return match action {
            AxAction::Focus | AxAction::Press => Ok(UiaAct::Focus),
            AxAction::Insert(_) | AxAction::Replace(_) => {
                Err("bad_command: secure text fields are never read or typed by element".into())
            }
        };
    }
    let p = e.patterns;
    let field = matches!(role(e.control_type), "field" | "combobox" | "document");
    Ok(match action {
        AxAction::Focus => UiaAct::Focus,
        AxAction::Press if p.invoke => UiaAct::Invoke,
        AxAction::Press if p.toggle => UiaAct::Toggle,
        AxAction::Press if p.selection_item => UiaAct::Select,
        AxAction::Press if p.expand_collapse => UiaAct::Expand,
        // "press #N" on a text field focuses it (the planner prompt says so).
        AxAction::Press if field => UiaAct::Focus,
        // Only when no modern pattern is there: one action, chosen here, never a try-and-fall-through.
        AxAction::Press if p.default_action => UiaAct::DefaultAction,
        AxAction::Press => return Err("bad_command: element has no press action".into()),
        AxAction::Insert(text) if p.value => {
            let current = current.ok_or("bad_command: could not read the current field value")?;
            UiaAct::SetValue(format!("{current}{text}"))
        }
        AxAction::Replace(text) if p.value => {
            may_replace(role(e.control_type), current)?;
            UiaAct::SetValue(text.clone())
        }
        AxAction::Insert(_) | AxAction::Replace(_) => return Err("bad_command: element takes no text".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use spacelaunch_client_core::privacy::element_table;

    #[test]
    fn pages_of_hidden_tabs_are_left_out() {
        let page = |name: &str, is_offscreen, children| UiaElement {
            control_type: control::DOCUMENT,
            name: name.into(),
            is_offscreen,
            children,
            ..Default::default()
        };
        let window = |pages| UiaElement {
            children: vec![UiaElement {
                children: pages,
                ..Default::default()
            }],
            ..Default::default()
        };
        let names = |w: &UiaElement| -> Vec<String> { w.children[0].children.iter().map(|c| c.name.clone()).collect() };
        let frame = page("frame further down", true, vec![]);
        let mut w = window(vec![page("other tab", true, vec![]), page("shown", false, vec![frame])]);
        drop_hidden_pages(&mut w);
        assert_eq!(names(&w), ["shown"]);
        assert_eq!(w.children[0].children[0].children.len(), 1);
        let mut covered = window(vec![page("a", true, vec![]), page("b", true, vec![])]);
        drop_hidden_pages(&mut covered);
        assert_eq!(names(&covered), ["a", "b"]);
    }

    #[test]
    fn a_document_is_not_a_text_field() {
        // The brain treats "field" as a text field that keeps focus; a
        // Document is a whole web page or document.
        assert_eq!(role(control::DOCUMENT), "document");
        assert_eq!(role(control::EDIT), "field");
    }

    #[test]
    fn maps_controls_lists_password_fields_by_role_and_frame_only_and_never_other_processes() {
        let me = TargetBinding {
            pid: 10,
            start_time: 99,
        };
        let el = |control_type, name: &str, pid, rect| UiaElement {
            control_type,
            name: name.into(),
            is_enabled: true,
            process_id: pid,
            rect,
            ..Default::default()
        };
        let mut pw = el(control::EDIT, "Password", 10, [0, 40, 100, 20]);
        pw.is_password = true;
        pw.value = Some("hunter2".into());
        let mut window = el(control::WINDOW, "Sign in", 10, [0, 0, 400, 300]);
        window.children = vec![
            el(control::EDIT, "User", 10, [0, 10, 100, 20]),
            pw,
            el(control::BUTTON, "OK", 10, [0, 80, 50, 20]),
            el(control::BUTTON, "Injected", 11, [0, 120, 50, 20]),
        ];
        let start = |pid: u32| Some(if pid == 10 { 99 } else { 1 });
        let node = to_ax(&window, &start);
        assert_eq!(node.children[1].value, None);
        let (table, _) = element_table(&[node], me, [400, 300]);
        let names: Vec<_> = table.iter().map(|e| (e.role.as_str(), e.title.clone())).collect();
        assert_eq!(
            names,
            vec![
                ("field", Some("User".to_string())),
                ("password", None),
                ("button", Some("OK".to_string()))
            ]
        );
        // The password row: role and frame only, never its name or value.
        assert_eq!((table[1].x, table[1].y, table[1].w, table[1].h), (0, 40, 100, 20));
        let listed = format!("{table:?}");
        assert!(!listed.contains("hunter2") && !listed.contains("Password"), "{listed}");
        assert_eq!(role(control::SPLIT_BUTTON), "button");
        assert_eq!(role(12345), "group");
    }

    #[test]
    fn a_button_in_a_dialog_carries_its_text() {
        let me = TargetBinding {
            pid: 10,
            start_time: 99,
        };
        let start = |pid: u32| (pid == 10).then_some(99);
        let el = |control_type, name: &str, rect| UiaElement {
            control_type,
            name: name.into(),
            is_enabled: true,
            process_id: 10,
            rect,
            ..Default::default()
        };
        type Mark = fn(&mut UiaElement);
        let dialogs: [(&str, Mark); 4] = [
            ("IsDialog", |d| d.is_dialog = true),
            ("modal window", |d| d.is_modal = true),
            ("Win32 dialog box", |d| d.class_name = DIALOG_CLASS.into()),
            ("pane with IsDialog (a web dialog)", |d| {
                d.control_type = 50033; // Pane
                d.is_dialog = true;
            }),
        ];
        for (what, mark) in dialogs {
            let mut d = el(control::WINDOW, "Delete report?", [50, 50, 300, 200]);
            mark(&mut d);
            d.children = vec![
                el(control::TEXT, "This cannot be undone.", [60, 60, 200, 20]),
                el(control::BUTTON, "OK", [60, 150, 50, 20]),
            ];
            let mut main = el(control::WINDOW, "Reports", [0, 0, 400, 300]);
            main.children = vec![el(control::BUTTON, "New", [10, 10, 50, 20]), d];
            let (table, _) = element_table(&[to_ax(&main, &start)], me, [400, 300]);
            let dialog = |t: &str| {
                table
                    .iter()
                    .find(|e| e.title.as_deref() == Some(t))
                    .unwrap()
                    .dialog
                    .clone()
            };
            assert_eq!(
                dialog("OK").as_deref(),
                Some("Delete report? This cannot be undone."),
                "{what}"
            );
            assert_eq!(dialog("New"), None, "{what}: outside the dialog");
        }
        // An ordinary window, and a pane that only has the dialog class name, are not dialogs.
        let mut pane = el(50033, "x", [0, 0, 1, 1]);
        pane.class_name = DIALOG_CLASS.into();
        assert!(!is_dialog(&el(control::WINDOW, "Reports", [0, 0, 1, 1])) && !is_dialog(&pane));
    }

    #[test]
    fn rects_map_into_the_frame() {
        // A 2560-wide region shown in a 1280-wide frame, offset by its origin.
        assert_eq!(
            frame_rect([300.0, 200.0, 100.0, 40.0], [100.0, 100.0, 2560.0, 1600.0], [1280, 800]),
            [100, 50, 50, 20]
        );
        assert_eq!(
            frame_rect([0.0, 0.0, 10.0, 10.0], [0.0, 0.0, 100.0, 100.0], [100, 100]),
            [0, 0, 10, 10]
        );
    }

    fn fixture() -> (UiaElement, TargetBinding) {
        let me = TargetBinding {
            pid: 10,
            start_time: 99,
        };
        let mut field = UiaElement {
            handle: 1,
            control_type: control::EDIT,
            name: "Name".into(),
            is_enabled: true,
            process_id: 10,
            rect: [10, 20, 200, 24],
            ..Default::default()
        };
        field.patterns.value = true;
        let mut button = UiaElement {
            handle: 2,
            control_type: control::BUTTON,
            name: "Press me".into(),
            is_enabled: true,
            process_id: 10,
            rect: [10, 100, 90, 30],
            ..Default::default()
        };
        button.patterns.invoke = true;
        let mut pw = UiaElement {
            handle: 3,
            control_type: control::EDIT,
            name: "Press me".into(),
            is_password: true,
            is_enabled: true,
            process_id: 10,
            rect: [10, 100, 90, 30],
            ..Default::default()
        };
        pw.patterns = Patterns {
            invoke: true,
            value: true,
            ..Default::default()
        };
        let window = UiaElement {
            handle: 0,
            control_type: control::WINDOW,
            name: "Fixture".into(),
            is_enabled: true,
            process_id: 10,
            rect: [0, 0, 400, 300],
            children: vec![pw, field, button],
            ..Default::default()
        };
        (window, me)
    }

    #[test]
    fn locate_finds_the_table_element_and_never_a_password_field() {
        let (window, me) = fixture();
        let start = |pid: u32| (pid == 10).then_some(99);
        let (table, _) = element_table(&[to_ax(&window, &start)], me, [400, 300]);
        let button = table.iter().find(|e| e.role == "button").unwrap();
        // The password field has the same name and rect; it is skipped, the button found.
        assert_eq!(
            locate(std::slice::from_ref(&window), button, &start, me)
                .unwrap()
                .handle,
            2
        );
        let mut moved = button.clone();
        moved.y += 5;
        assert!(locate(std::slice::from_ref(&window), &moved, &start, me).is_none());
        let reused = TargetBinding { pid: 10, start_time: 1 };
        assert!(
            locate(std::slice::from_ref(&window), button, &start, reused).is_none(),
            "pid reused"
        );
        // The password row is found by role and rect (for focus #N and a
        // confirmed type #N), never by a name.
        let pw = table.iter().find(|e| e.role == "password").unwrap();
        assert_eq!(pw.title, None);
        assert_eq!(locate(std::slice::from_ref(&window), pw, &start, me).unwrap().handle, 3);
    }

    #[test]
    fn the_focus_window_marks_a_password_edit_focused() {
        let (mut window, me) = fixture();
        window.children[0].native_window = 0x1234;
        window.children[1].native_window = 0x5678;
        let start = |pid: u32| (pid == 10).then_some(99);
        let typing_secure =
            |w: &UiaElement| spacelaunch_client_core::privacy::types_into_secure(&[to_ax(w, &start)], me, None);
        assert!(!typing_secure(&window));
        let mut plain = window.clone();
        mark_focus_window(&mut plain, 0x5678);
        assert!(!typing_secure(&plain), "the Name field has focus");
        mark_focus_window(&mut window, 0x1234);
        assert!(window.children[0].has_keyboard_focus);
        assert!(typing_secure(&window), "the password edit is the focus window");
        mark_focus_window(&mut window, 0);
        let mut fg = fixture().0;
        fg.children[0].has_keyboard_focus = true; // UIA HasKeyboardFocus, app in front
        assert!(typing_secure(&fg));
    }

    #[test]
    fn actions_pick_a_pattern_without_the_pointer() {
        let (window, _) = fixture();
        let [pw, field, button] = [&window.children[0], &window.children[1], &window.children[2]];
        assert_eq!(plan_act(button, &AxAction::Press, None, false).unwrap(), UiaAct::Invoke);
        assert_eq!(
            plan_act(button, &AxAction::Focus, None, false).unwrap().via(),
            "ax-focus"
        );
        assert!(plan_act(button, &AxAction::Insert("x".into()), None, false).is_err());
        assert_eq!(plan_act(field, &AxAction::Press, None, false).unwrap(), UiaAct::Focus);
        let insert = AxAction::Insert("lo".into());
        let set = plan_act(field, &insert, Some("hel"), false).unwrap();
        assert_eq!((set.via(), set), ("ax-value", UiaAct::SetValue("hello".into())));
        let empty = plan_act(field, &insert, Some(""), false).unwrap();
        assert_eq!(empty, UiaAct::SetValue("lo".into()));
        assert!(plan_act(field, &insert, None, false).is_err());
        assert!(plan_act(pw, &AxAction::Insert("secret".into()), Some(""), false).is_err());
        assert_eq!(plan_act(pw, &AxAction::Press, None, false).unwrap(), UiaAct::Focus);
        assert_eq!(plan_act(pw, &AxAction::Focus, None, false).unwrap(), UiaAct::Focus);
        // Background: every action on a password field would focus it and
        // steal the foreground: refused with the click-then-type hint.
        for a in [AxAction::Press, AxAction::Focus, AxAction::Insert("secret".into())] {
            assert_eq!(plan_act(pw, &a, Some(""), true).unwrap_err(), SECURE_BACKGROUND_FOCUS);
        }
        let mut check = UiaElement {
            control_type: control::CHECK_BOX,
            ..Default::default()
        };
        check.patterns.toggle = true;
        assert_eq!(plan_act(&check, &AxAction::Press, None, false).unwrap(), UiaAct::Toggle);
        let text = UiaElement {
            control_type: control::TEXT,
            ..Default::default()
        };
        assert!(plan_act(&text, &AxAction::Press, None, false).is_err());
    }

    #[test]
    fn default_action_is_the_last_press_fallback_and_never_for_passwords() {
        // A classic Win32 control with only LegacyIAccessible: pressable without the pointer.
        let mut legacy = UiaElement {
            control_type: control::BUTTON,
            ..Default::default()
        };
        legacy.patterns.default_action = true;
        let act = plan_act(&legacy, &AxAction::Press, None, false).unwrap();
        assert_eq!((act.via(), act), ("ax-press", UiaAct::DefaultAction));
        // A modern pattern always wins; a text field is still focused, not "pressed".
        legacy.patterns.invoke = true;
        assert_eq!(
            plan_act(&legacy, &AxAction::Press, None, false).unwrap(),
            UiaAct::Invoke
        );
        let mut field = UiaElement {
            control_type: control::EDIT,
            ..Default::default()
        };
        field.patterns.default_action = true;
        assert_eq!(plan_act(&field, &AxAction::Press, None, false).unwrap(), UiaAct::Focus);
        // Never on a password field, and never for typing.
        let mut pw = UiaElement {
            control_type: control::EDIT,
            is_password: true,
            ..Default::default()
        };
        pw.patterns.default_action = true;
        assert_eq!(
            plan_act(&pw, &AxAction::Press, None, false).unwrap(),
            UiaAct::Focus,
            "focus only"
        );
        let mut other = UiaElement {
            control_type: control::BUTTON,
            ..Default::default()
        };
        other.patterns.default_action = true;
        assert!(plan_act(&other, &AxAction::Insert("x".into()), None, false).is_err());
    }

    #[test]
    fn values_are_read_for_plain_fields_only() {
        assert!(reads_value(control::EDIT, false, false, false));
        assert!(!reads_value(control::EDIT, true, true, false), "password field");
        assert!(!reads_value(control::EDIT, true, false, true), "under a password field");
        assert!(!reads_value(control::BUTTON, true, false, false));
        assert!(
            !reads_value(control::DOCUMENT, true, false, false),
            "documents can be huge"
        );
        assert!(reads_value(control::DATA_ITEM, true, false, false), "the selected cell");
        assert!(
            !reads_value(control::DATA_ITEM, false, false, false),
            "every other cell"
        );
        assert!(!reads_value(control::DATA_ITEM, true, false, true));
        let long = clip_value(&format!("start{}end", "x".repeat(500)));
        assert_eq!(long.chars().count(), MAX_VALUE_CHARS);
        assert!(long.starts_with("start") && long.ends_with("end"));
        let mut e = UiaElement {
            control_type: control::DOCUMENT,
            native_window: 7,
            class_name: "RichEditD2DPT".into(),
            ..Default::default()
        };
        assert!(is_editor(&e));
        e.class_name = "Chrome_RenderWidgetHostHWND".into();
        assert!(!is_editor(&e), "a web page");
        assert!(
            !property::CACHED.contains(&30045) && !property::DIALOG.contains(&30045),
            "the value is never in the cache request"
        );
    }
    #[test]
    fn the_table_says_whether_a_switch_is_on() {
        let shown = |control_type, toggle, selected| {
            let e = UiaElement {
                control_type,
                toggle,
                selected,
                ..Default::default()
            };
            to_ax(&e, &|_| None).value
        };
        for (toggle, says) in [(0, OFF), (1, ON), (2, MIXED)] {
            for kind in [control::CHECK_BOX, control::BUTTON, control::MENU_ITEM] {
                assert_eq!(shown(kind, Some(toggle), None).as_deref(), Some(says));
            }
        }
        assert_eq!(shown(control::CHECK_BOX, Some(9), None), None, "not a state we know");
        assert_eq!(shown(control::RADIO_BUTTON, None, Some(true)).as_deref(), Some(ON));
        assert_eq!(shown(control::RADIO_BUTTON, None, Some(false)).as_deref(), Some(OFF));
        assert_eq!(shown(control::TAB_ITEM, None, Some(true)).as_deref(), Some(ON));
        for (kind, selected) in [
            (control::TAB_ITEM, Some(false)),
            (control::LIST_ITEM, Some(true)),
            (control::BUTTON, None),
        ] {
            assert_eq!(shown(kind, None, selected), None, "{kind}");
        }
        assert!(
            !(ON.to_string() + OFF + MIXED).contains(char::is_alphanumeric),
            "no words"
        );
        let field = UiaElement {
            control_type: control::COMBO_BOX,
            value: Some("Blue".into()),
            toggle: Some(1),
            ..Default::default()
        };
        assert_eq!(to_ax(&field, &|_| None).value.as_deref(), Some("Blue"));
        let secret = UiaElement {
            is_password: true,
            ..field
        };
        assert_eq!(to_ax(&secret, &|_| None).value, None);
    }
    #[test]
    fn background_refuses_focus_stealing_actions() {
        // #747: in Background mode, Focus and Press-on-a-field (which plans
        // to Focus) would steal the foreground window. Refuse recoverably.
        let button = UiaElement {
            control_type: control::BUTTON,
            patterns: Patterns {
                invoke: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let field = UiaElement {
            control_type: control::EDIT,
            patterns: Patterns {
                value: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let err = plan_act(&button, &AxAction::Focus, None, true).unwrap_err();
        assert!(err.starts_with("background_focus"), "{err}");
        let err = plan_act(&field, &AxAction::Press, None, true).unwrap_err();
        assert!(err.starts_with("background_focus"), "{err}");
        // Invoke and SetValue still run in Background.
        assert_eq!(plan_act(&button, &AxAction::Press, None, true).unwrap(), UiaAct::Invoke);
        assert!(matches!(
            plan_act(&field, &AxAction::Insert("x".into()), Some(""), true).unwrap(),
            UiaAct::SetValue(_)
        ));
        // Drive mode (background=false) keeps Focus.
        assert_eq!(plan_act(&button, &AxAction::Focus, None, false).unwrap(), UiaAct::Focus);
    }

    #[test]
    fn only_classic_edit_windows_take_typed_messages() {
        for class in ["Edit", "EDIT", "RichEdit20W", "RICHEDIT50W", "RichEditD2DPT"] {
            assert!(types_by_message(class), "{class}");
        }
        // WinUI and XAML text boxes have no window of their own (the
        // element's window is the app's) and keep SetValue.
        for class in [
            "",
            "Rich",
            "NotepadTextBox",
            "Windows.UI.Core.CoreWindow",
            "Chrome_RenderWidgetHostHWND",
        ] {
            assert!(!types_by_message(class), "{class}");
        }
    }
}
