//! The controls of an app, read and used through the accessibility API.

use std::ffi::c_void;
use std::ptr::{NonNull, null};
use std::time::{Duration, Instant};

use objc2_application_services::{AXCopyMultipleAttributeOptions, AXError, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFNumber, CFRange, CFRetained, CFString, CFType, CGPoint, CGSize, ConcreteType,
};
use objc2_core_graphics::{CGEventType, CGMouseButton};
use spacelaunch_client_core::backend::{Accessibility, AxAction, may_replace};
use spacelaunch_client_core::privacy::{AxNode, SECURE_ROLE, TargetBinding};
use spacelaunch_client_core::protocol::AxElement;

use super::input::{self, To};
use super::{monitor, sys};

/// A page can hold tens of thousands of elements; what is read stays below this.
const MOST: usize = 6000;
const LONGEST_READ: Duration = Duration::from_secs(3);
/// An app that is busy may take this long for one answer.
const PATIENCE: f32 = 1.5;
const DEEPEST: usize = 60;
const MAX_VALUE: usize = 200;
const LONGEST_NAME: usize = 100;

pub type Element = CFRetained<AXUIElement>;

/// What a click at this place would reach, in this app or on the whole screen.
fn element_at(el: &AXUIElement, (x, y): (f64, f64)) -> Option<Element> {
    let mut v: *const AXUIElement = null();
    // SAFETY: writes one element, which is ours to release.
    let e = unsafe { el.copy_element_at_position(x as f32, y as f32, NonNull::from(&mut v)) };
    let v = NonNull::new(v.cast_mut()).filter(|_| e == AXError::Success)?;
    // SAFETY: as above.
    Some(unsafe { CFRetained::from_raw(v) })
}

/// The process whose control is at this place of the screen.
pub fn pid_at(at: (f64, f64)) -> Option<u32> {
    // SAFETY: takes nothing.
    let all = unsafe { AXUIElement::new_system_wide() };
    // SAFETY: a plain setting.
    unsafe { all.set_messaging_timeout(PATIENCE) };
    let el = element_at(&all, at)?;
    let mut pid = 0;
    // SAFETY: writes one number.
    let e = unsafe { el.pid(NonNull::from(&mut pid)) };
    (e == AXError::Success).then_some(pid as u32)
}

/// Whether `a` is `b` or inside it.
fn is_within(a: &Element, b: &AXUIElement) -> bool {
    let mut at = Some(a.clone());
    for _ in 0..DEEPEST {
        match at {
            Some(e) if *e == *b => return true,
            Some(e) => at = get::<AXUIElement>(&e, "AXParent"),
            None => return false,
        }
    }
    false
}

pub fn app(pid: u32) -> Element {
    // SAFETY: any number will do; one without an app only answers with errors.
    let el = unsafe { AXUIElement::new_application(pid as i32) };
    // SAFETY: a plain setting.
    unsafe { el.set_messaging_timeout(PATIENCE) };
    el
}

pub fn get<T: ConcreteType>(el: &AXUIElement, name: &str) -> Option<CFRetained<T>> {
    let mut v: *const CFType = null();
    // SAFETY: writes one object, which is ours to release.
    let e = unsafe { el.copy_attribute_value(&CFString::from_str(name), NonNull::from(&mut v)) };
    let v = NonNull::new(v.cast_mut()).filter(|_| e == AXError::Success)?;
    // SAFETY: as above.
    unsafe { CFRetained::from_raw(v) }.downcast::<T>().ok()
}

fn elements(el: &AXUIElement, name: &str) -> Vec<Element> {
    get::<CFArray>(el, name).map_or(Vec::new(), |a| listed(&a))
}

fn listed(all: &CFArray) -> Vec<Element> {
    // SAFETY: arrays from this API hold CF objects; each is checked below.
    let all: &CFArray<CFType> = unsafe { all.cast_unchecked() };
    all.iter().filter_map(|c| c.downcast::<AXUIElement>().ok()).collect()
}

pub fn set(el: &AXUIElement, name: &str, value: &CFType) -> Result<(), String> {
    // SAFETY: the value is a live object of a kind the attribute takes, or the call fails.
    match unsafe { el.set_attribute_value(&CFString::from_str(name), value) } {
        AXError::Success => Ok(()),
        e => Err(format!("the app refused it ({})", e.0)),
    }
}

fn can_set(el: &AXUIElement, name: &str) -> bool {
    let mut can = 0u8;
    // SAFETY: writes one flag.
    let e = unsafe { el.is_attribute_settable(&CFString::from_str(name), NonNull::from(&mut can)) };
    e == AXError::Success && can != 0
}

fn can_do(el: &AXUIElement, action: &str) -> bool {
    let mut names: *const CFArray = null();
    // SAFETY: writes one array, which is ours to release.
    let e = unsafe { el.copy_action_names(NonNull::from(&mut names)) };
    let Some(names) = NonNull::new(names.cast_mut()).filter(|_| e == AXError::Success) else {
        return false;
    };
    // SAFETY: as above, and it holds strings.
    let names: CFRetained<CFArray<CFString>> = unsafe { CFRetained::cast_unchecked(CFRetained::from_raw(names)) };
    names.iter().any(|n| n.to_string() == action)
}

fn perform(el: &AXUIElement, action: &str) -> Result<(), String> {
    // SAFETY: a plain request.
    match unsafe { el.perform_action(&CFString::from_str(action)) } {
        // A button that opens a dialog or a menu answers only once that is closed.
        AXError::Success | AXError::CannotComplete => Ok(()),
        e => Err(format!("bad_command: the app refused it ({})", e.0)),
    }
}

/// Put the window at this place above the app's others.
pub fn raise(app: &AXUIElement, rect: [f64; 4]) {
    let names = ASKED.map(CFString::from_str);
    let asked = CFArray::from_retained_objects(&names);
    // SAFETY: only the type of what it holds is forgotten.
    let asked: &CFArray = unsafe { asked.cast_unchecked() };
    let is = |w: &Element| Answers::of(w, asked).and_then(|a| a.rect()) == Some(rect);
    if let Some(w) = elements(app, "AXWindows").into_iter().find(is) {
        let _ = perform(&w, "AXRaise");
    }
}

/// Take a window of the app out of the Dock.
pub fn unminimize(app: &AXUIElement) {
    let is = |w: &Element| get::<CFBoolean>(w, "AXMinimized").is_some_and(|m| m.as_bool());
    if let Some(w) = elements(app, "AXWindows").into_iter().find(is) {
        let _ = set(&w, "AXMinimized", CFBoolean::new(false).as_ref());
    }
}

/// What is read of every element, in one question to the app.
const ASKED: [&str; 16] = [
    "AXRole",
    "AXSubrole",
    "AXTitle",
    "AXDescription",
    "AXHelp",
    "AXPlaceholderValue",
    "AXIdentifier",
    "AXValue",
    "AXEnabled",
    "AXFocused",
    "AXPosition",
    "AXSize",
    "AXChildren",
    "AXModal",
    "AXSelected",
    "AXTitleUIElement",
];

struct Answers(Vec<CFRetained<CFType>>);

impl Answers {
    fn of(el: &AXUIElement, asked: &CFArray) -> Option<Answers> {
        let mut v: *const CFArray = null();
        // SAFETY: writes one array, which is ours to release.
        let e = unsafe {
            el.copy_multiple_attribute_values(asked, AXCopyMultipleAttributeOptions(0), NonNull::from(&mut v))
        };
        let v = NonNull::new(v.cast_mut()).filter(|_| e == AXError::Success)?;
        // SAFETY: as above; an attribute the element lacks is an error object, which no kind below fits.
        let v: CFRetained<CFArray<CFType>> = unsafe { CFRetained::cast_unchecked(CFRetained::from_raw(v)) };
        let all: Vec<_> = v.iter().collect();
        (all.len() == ASKED.len()).then_some(Answers(all))
    }
    fn at(&self, name: &str) -> &CFType {
        &self.0[ASKED.iter().position(|a| *a == name).unwrap_or(0)]
    }
    fn text(&self, name: &str) -> Option<String> {
        let t = self.at(name).downcast_ref::<CFString>()?.to_string();
        (!t.trim().is_empty()).then_some(t)
    }
    fn is(&self, name: &str) -> Option<bool> {
        self.at(name).downcast_ref::<CFBoolean>().map(|b| b.as_bool())
    }
    fn number(&self, name: &str) -> Option<f64> {
        let v = self.at(name);
        let flag = v.downcast_ref::<CFBoolean>().map(|b| f64::from(u8::from(b.as_bool())));
        flag.or_else(|| v.downcast_ref::<CFNumber>()?.as_f64())
    }
    /// Its place on the screen, in points.
    fn rect(&self) -> Option<[f64; 4]> {
        let (mut p, mut s) = (CGPoint::ZERO, CGSize::ZERO);
        let (at, size) = (self.at("AXPosition"), self.at("AXSize"));
        // SAFETY: each writes the structure its type names, to a local.
        let ok = unsafe {
            at.downcast_ref::<AXValue>()?
                .value(AXValueType::CGPoint, NonNull::from(&mut p).cast::<c_void>())
                && size
                    .downcast_ref::<AXValue>()?
                    .value(AXValueType::CGSize, NonNull::from(&mut s).cast::<c_void>())
        };
        ok.then_some([p.x, p.y, s.width, s.height])
    }
}

/// Where an element is, for what it means there.
#[derive(Clone, Copy, Default)]
struct Around {
    web: bool,
    tabs: bool,
    row: bool,
    bar: bool,
    /// In a list of an app of its own, such as the files of a folder.
    list: bool,
    /// What the scroll areas around it leave to be seen, on the screen.
    clip: Option<[f64; 4]>,
    depth: usize,
}

fn role(role: &str, subrole: &str, around: Around) -> &'static str {
    match (role, subrole) {
        ("AXRadioButton", "AXTabButton") => "tab",
        ("AXRadioButton", _) if around.tabs => "tab",
        ("AXButton" | "AXMenuButton" | "AXDisclosureTriangle" | "AXColorWell", _) => "button",
        // The name of a file. It is a field only while it is changed; a password never is a name.
        ("AXTextField", sub) if around.list && !matches!(sub, "AXSecureTextField" | "AXSearchField") => "cell",
        ("AXTextField" | "AXSearchField" | "AXSecureTextField" | "AXDateField" | "AXTimeField", _) => "field",
        // A box to write in on a page; in an app of its own it is the whole text.
        ("AXTextArea", _) if around.web => "field",
        ("AXTextArea" | "AXWebArea", _) => "document",
        ("AXPopUpButton" | "AXComboBox", _) => "combobox",
        ("AXCheckBox" | "AXSwitch", _) => "checkbox",
        ("AXRadioButton", _) => "radio",
        ("AXLink", _) => "link",
        ("AXTab", _) => "tab",
        ("AXMenuBarItem", _) => "menubar",
        ("AXMenuItem", _) if around.bar => "menubar",
        ("AXMenuItem", _) => "menuitem",
        ("AXRow", _) => "row",
        ("AXCell", _) => "cell",
        ("AXSlider" | "AXIncrementor", _) => "slider",
        ("AXStaticText", _) => "text",
        ("AXImage", _) => "image",
        ("AXWindow" | "AXSheet" | "AXDrawer", _) => "window",
        _ => "group",
    }
}

/// The buttons of a window say nothing, or how they work.
fn name_of(subrole: &str) -> Option<String> {
    let name = match subrole {
        "AXCloseButton" => "Close window",
        "AXMinimizeButton" => "Minimize window",
        "AXFullScreenButton" | "AXZoomButton" => "Full screen",
        _ => return None,
    };
    Some(name.into())
}

/// The part of `a` inside `b`, when there is any.
fn overlap(a: [f64; 4], b: [f64; 4]) -> Option<[f64; 4]> {
    let (x, y) = (a[0].max(b[0]), a[1].max(b[1]));
    let (w, h) = ((a[0] + a[2]).min(b[0] + b[2]) - x, (a[1] + a[3]).min(b[1] + b[3]) - y);
    (w > 0.0 && h > 0.0).then_some([x, y, w, h])
}

/// Whether both start at the same corner and are as wide: pages differ in length.
fn same_place(a: [f64; 4], b: [f64; 4]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() <= 2.0)
}

/// Whether its middle was scrolled out at the top or a side. What is further
/// down stays: the list tells of it.
fn is_scrolled_out([x, y, w, h]: [f64; 4], clip: [f64; 4]) -> bool {
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    x < clip[0] || x > clip[0] + clip[2] || y < clip[1]
}

fn is_dialog(role: &str, subrole: &str, modal: bool) -> bool {
    modal
        || role == "AXSheet"
        || matches!(
            subrole,
            "AXDialog" | "AXSystemDialog" | "AXApplicationDialog" | "AXApplicationAlert" | "AXApplicationAlertDialog"
        )
}

/// A mark for what is only drawn: on, off or in between. A tab has it only
/// when it is the open one.
fn state(role: &str, value: Option<f64>) -> Option<String> {
    let mark = match (role, value? as i64) {
        ("checkbox" | "radio" | "tab", 1) => "[✓]",
        ("checkbox" | "radio", 0) => "[ ]",
        ("checkbox", 2) => "[-]",
        _ => return None,
    };
    Some(mark.into())
}

/// A long value keeps its start and its end, where typed text lands.
fn clip(v: &str) -> String {
    let chars: Vec<char> = v.chars().collect();
    if chars.len() <= MAX_VALUE {
        return v.into();
    }
    let half = MAX_VALUE / 2;
    let end = &chars[chars.len() - (half - 1)..];
    chars[..half].iter().chain(&['…']).chain(end).collect()
}

/// The words in an element, for one that has no name of its own.
fn words(children: &[AxNode], first: bool) -> Option<String> {
    fn find<'a>(all: &'a [AxNode], out: &mut Vec<&'a str>) {
        for n in all.iter().filter(|n| !n.secure) {
            let shown = if n.role == "field" { &n.value } else { &n.title };
            if n.role == "cell" && shown.is_some() {
                // A cell already has the words of what is in it.
                out.extend(shown.as_deref());
                continue;
            }
            out.extend(shown.as_deref());
            find(&n.children, out);
        }
    }
    let mut out = Vec::new();
    find(children, &mut out);
    if first {
        out.truncate(1);
    }
    let name: String = out.join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
    (!name.is_empty()).then(|| name.chars().take(LONGEST_NAME).collect())
}

fn frame_rect(on: [f64; 4], region: [f64; 4], frame: [u32; 2]) -> [i64; 4] {
    let (sx, sy) = (frame[0] as f64 / region[2], frame[1] as f64 / region[3]);
    let px = |v: f64, by: f64| (v * by).round() as i64;
    [
        px(on[0] - region[0], sx),
        px(on[1] - region[1], sy),
        px(on[2], sx),
        px(on[3], sy),
    ]
}

/// Whether all of it is so far off that no scroll soon brings it.
fn is_far([x, y, w, h]: [f64; 4], [left, top, width, height]: [f64; 4]) -> bool {
    w > 0.0 && h > 0.0 && (x + w < left || x > left + width || y + h < top || y > top + 2.0 * height)
}

struct Reader<'a> {
    target: TargetBinding,
    region: [f64; 4],
    frame: [u32; 2],
    asked: &'a CFArray,
    until: Instant,
    /// Something could not be read, or was too much to read.
    missed: bool,
    found: Vec<(AxNode, Element)>,
}

/// What stands for a focus that the list does not show: typing then asks first,
/// as it does for a password field. `focus`: whether it is on a password, if known.
fn unseen_focus(target: TargetBinding, focus: Option<bool>, missed: bool, listed: bool) -> Option<AxNode> {
    (!listed && focus.unwrap_or(missed)).then(|| AxNode {
        role: "field".into(),
        secure: true,
        focused: true,
        owner: Some(target),
        ..Default::default()
    })
}

/// None when the app does not say what it is.
fn is_password(el: &AXUIElement) -> Option<bool> {
    let secure = |r: CFRetained<CFString>| r.to_string() == "AXSecureTextField";
    let own = secure(get::<CFString>(el, "AXRole")?);
    Some(own || get::<CFString>(el, "AXSubrole").is_some_and(secure))
}

impl Reader<'_> {
    /// Zen lists the pages of tabs that are not shown too, each at the place of the one that is.
    fn is_other_tab(&self, page: &Element, on: [f64; 4]) -> bool {
        let middle = (on[0] + on[2] / 2.0, on[1] + on[3] / 2.0);
        let mut at = element_at(&app(self.target.pid), middle);
        let mut shown = None;
        for _ in 0..DEEPEST {
            let Some(e) = at else { break };
            at = get::<AXUIElement>(&e, "AXParent");
            // The outermost page: a frame in it is one as well.
            if get::<CFString>(&e, "AXRole").is_some_and(|r| r.to_string() == "AXWebArea") {
                shown = Some(e);
            }
        }
        let Some(shown) = shown.filter(|s| s != page) else {
            return false;
        };
        let rect = Answers::of(&shown, self.asked).and_then(|a| a.rect());
        rect.is_some_and(|r| overlap(r, self.region).is_some_and(|r| same_place(r, on)))
    }

    fn read(&mut self, el: Element, around: Around) -> Option<AxNode> {
        if self.found.len() >= MOST || around.depth > DEEPEST || Instant::now() > self.until {
            self.missed = true;
            return None;
        }
        let Some(a) = Answers::of(&el, self.asked) else {
            self.missed = true;
            return None;
        };
        let (own, sub) = (a.text("AXRole")?, a.text("AXSubrole").unwrap_or_default());
        let focused = a.is("AXFocused").unwrap_or(false);
        let as_name = Around {
            list: around.list && !focused,
            ..around
        };
        let mut kind = role(&own, &sub, as_name);
        let mut on = a.rect();
        let in_menu_bar = around.bar || own == "AXMenuBar";
        // Log out and Shut Down are in there.
        if own == "AXMenuBarItem" && a.text("AXTitle").as_deref() == Some("Apple") {
            return None;
        }
        // It is there, but nobody can see it: a closed menu, a button that waits for the mouse.
        if on.is_some_and(|r| r[2] < 1.0 || r[3] < 1.0)
            || around.clip.zip(on).is_some_and(|(c, r)| is_scrolled_out(r, c))
        {
            kind = "group";
        }
        if own == "AXWebArea" {
            // As long as all of the page; its middle can be far below the window.
            on = on.and_then(|r| overlap(r, self.region)).or(on);
        }
        if own == "AXWebArea" && !around.web && on.is_some_and(|r| self.is_other_tab(&el, r)) {
            return None;
        }
        if !in_menu_bar && on.is_some_and(|r| is_far(r, self.region)) {
            return None;
        }
        let secure = sub == "AXSecureTextField" || own == "AXSecureTextField";
        let place = |r| frame_rect(r, self.region, self.frame);
        let mut node = AxNode {
            role: kind.into(),
            enabled: a.is("AXEnabled").unwrap_or(true),
            secure,
            focused,
            owner: Some(self.target),
            rect: on.map(place).unwrap_or_default(),
            ..Default::default()
        };
        if secure {
            self.found.push((node.clone(), el));
            return Some(node);
        }
        let mut names = [a.text("AXTitle"), a.text("AXDescription"), a.text("AXHelp")]
            .into_iter()
            .flatten();
        (node.title, node.label) = match name_of(&sub) {
            Some(name) => (Some(name), None),
            None => (names.next(), names.next()),
        };
        node.label = node.label.filter(|l| Some(l) != node.title.as_ref());
        node.placeholder = a.text("AXPlaceholderValue");
        // Only names someone chose; "_NS:9" says nothing.
        node.id = a.text("AXIdentifier").filter(|i| !i.starts_with("_NS:"));
        node.dialog = is_dialog(&own, &sub, a.is("AXModal").unwrap_or(false));
        node.value = match kind {
            "text" => None,
            "document" if own == "AXWebArea" => None,
            "field" | "document" | "combobox" => Some(
                a.at("AXValue")
                    .downcast_ref::<CFString>()
                    .map_or(String::new(), |v| clip(&v.to_string())),
            ),
            "slider" => a.number("AXValue").map(|v| v.to_string()),
            "cell" if node.focused => a.text("AXValue").map(|v| clip(&v)),
            _ => state(kind, a.number("AXValue")),
        };
        if kind == "text" {
            node.title = a.text("AXValue").or(node.title);
        }
        if kind == "cell" && own == "AXTextField" {
            node.title = a.text("AXValue").or(node.title);
        }
        if node.title.is_none()
            && let Some(label) = a.at("AXTitleUIElement").downcast_ref::<AXUIElement>()
        {
            let text = |n| get::<CFString>(label, n).map(|t| t.to_string());
            node.title = text("AXValue")
                .or_else(|| text("AXTitle"))
                .filter(|t| !t.trim().is_empty());
        }
        // A menu that is closed still lists all that is in it.
        let closed = matches!(own.as_str(), "AXMenuBarItem" | "AXMenuItem") && a.is("AXSelected") != Some(true);
        if !closed && let Some(all) = a.at("AXChildren").downcast_ref::<CFArray>() {
            let inside = Around {
                web: around.web || own == "AXWebArea",
                tabs: own == "AXTabGroup",
                row: around.row || kind == "row",
                bar: in_menu_bar,
                list: !around.web
                    && own != "AXWebArea"
                    && (around.list || matches!(own.as_str(), "AXList" | "AXBrowser" | "AXOutline" | "AXTable")),
                clip: match on.filter(|_| own == "AXScrollArea") {
                    Some(r) => around.clip.map_or(Some(r), |c| overlap(c, r)).or(Some(r)),
                    None => around.clip,
                },
                depth: around.depth + 1,
            };
            let mut all = listed(all);
            if all.len() > 200 {
                // A long list says which of its rows can be seen.
                let seen = ["AXVisibleRows", "AXVisibleChildren"].map(|n| elements(&el, n));
                all = seen.into_iter().find(|s| !s.is_empty()).unwrap_or(all);
            }
            node.children = all.into_iter().filter_map(|c| self.read(c, inside)).collect();
        }
        let borrows = matches!(
            kind,
            "button" | "link" | "tab" | "row" | "menuitem" | "menubar" | "checkbox" | "radio"
        );
        if node.title.is_none() && node.label.is_none() && (borrows || kind == "cell" && !around.row) {
            node.title = words(&node.children, matches!(kind, "row" | "cell"));
        }
        let shallow = AxNode {
            children: Vec::new(),
            ..node.clone()
        };
        self.found.push((shallow, el));
        Some(node)
    }
}

#[derive(Default)]
pub struct MacAx {
    /// The app that was told to list its controls.
    woken: Option<TargetBinding>,
    /// What the last list was made of. The session reads it anew right before it acts.
    found: Vec<(AxNode, Element)>,
    /// Something could not be read, or was too much to read.
    cut: bool,
}

/// Browsers and apps made with one list their pages only when asked to.
fn wake(target: TargetBinding, app: &AXUIElement) {
    let yes: &CFType = CFBoolean::new(true).as_ref();
    let _ = set(app, "AXManualAccessibility", yes);
    let path = sys::path(target.pid).unwrap_or_default();
    let bundle = sys::bundle(&path);
    // Firefox and what is built on it.
    let is_gecko = bundle.is_some_and(|b| std::path::Path::new(b).join("Contents/MacOS/XUL").exists());
    let parts = bundle.and_then(|b| std::fs::read_dir(format!("{b}/Contents/Frameworks")).ok());
    let is_chromium = parts.into_iter().flatten().flatten().any(|e| {
        let own = e.file_name() != "Electron Framework.framework";
        own && e
            .path()
            .join("Versions/Current/Helpers/chrome_crashpad_handler")
            .exists()
    });
    if is_chromium || is_gecko {
        let _ = set(app, "AXEnhancedUserInterface", yes);
    }
}

/// Whether this is the element the session chose from the list.
fn is_it(n: &AxNode, el: &AxElement) -> bool {
    let near = |a: i64, b: i64| (a - b).abs() <= 1;
    let here = near(n.rect[0], el.x) && near(n.rect[1], el.y) && near(n.rect[2], el.w) && near(n.rect[3], el.h);
    match n.secure {
        true => here && el.role == SECURE_ROLE,
        false => here && (&n.role, &n.title, &n.label, &n.id) == (&el.role, &el.title, &el.label, &el.id),
    }
}

fn text_of(el: &AXUIElement) -> Option<String> {
    get::<CFString>(el, "AXValue").map(|v| v.to_string())
}

/// For what lists no action: a file, or something on a page that only takes a click.
fn click(target: TargetBinding, el: &AXUIElement) -> Result<&'static str, String> {
    let names = ASKED.map(CFString::from_str);
    let asked = CFArray::from_retained_objects(&names);
    // SAFETY: only the type of what it holds is forgotten.
    let asked: &CFArray = unsafe { asked.cast_unchecked() };
    let [x, y, w, h] = Answers::of(el, asked).and_then(|a| a.rect()).ok_or("stale_target")?;
    let at = (x + w / 2.0, y + h / 2.0);
    // Another window of the app can lie over it.
    let hit = element_at(&app(target.pid), at).ok_or("stale_target")?;
    if !is_within(&hit, el) && !is_within(&CFRetained::from(el), &hit) {
        return Err("bad_command: something else of the app lies over it".into());
    }
    for kind in [CGEventType::LeftMouseDown, CGEventType::LeftMouseUp] {
        input::mouse(kind, at, CGMouseButton::Left, 1, To::App(target.pid))?;
    }
    Ok("ax-press")
}

/// Whether a field took the text. It may tidy it up, such as a phone number, but
/// one that was added to when it should be replaced, or at its start, did not take it.
fn has_landed(held: &str, whole: &str, now: Option<&str>, strict: bool) -> bool {
    let bare = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let is_tidied = |now: &str| !bare(whole).is_empty() && bare(now) == bare(whole);
    now.is_some_and(|now| now == whole || now != held && (!strict || is_tidied(now)))
}

/// Firefox answers before it is done, so what was asked for is there a moment later.
fn soon(is: impl Fn() -> bool) -> bool {
    let until = Instant::now() + Duration::from_millis(500);
    loop {
        if is() {
            return true;
        }
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn selection(el: &AXUIElement) -> Option<(isize, isize)> {
    let mut r = CFRange { location: 0, length: 0 };
    let v = get::<AXValue>(el, "AXSelectedTextRange")?;
    // SAFETY: writes the structure its type names, to a local.
    let ok = unsafe { v.value(AXValueType::CFRange, NonNull::from(&mut r).cast::<c_void>()) };
    ok.then_some((r.location, r.length))
}

/// Whether all of a control may be set again. A document would lose its fonts and
/// pictures, and text that only shows up late would be there twice.
fn may_set_all(role: &str, replace: bool, held: &str, tried: bool) -> bool {
    replace || role != "document" || held.is_empty() && !tried
}

/// Put `text` in a field: at the end of what it holds, or in place of it.
fn write(el: &AXUIElement, role: &str, text: &str, replace: bool) -> Result<&'static str, String> {
    let held = text_of(el);
    if replace {
        may_replace(role, held.as_deref())?;
    }
    let held = held.ok_or("bad_command: could not read the current field value")?;
    let strict = replace || role == "field";
    let _ = set(el, "AXFocused", CFBoolean::new(true).as_ref());
    let whole = if replace {
        text.to_string()
    } else {
        format!("{held}{text}")
    };
    let mut tried = false;
    if can_set(el, "AXSelectedText") && can_set(el, "AXSelectedTextRange") {
        // Lengths here count UTF-16 units. This way the app sees it as typed, and can undo it.
        let end = held.encode_utf16().count() as isize;
        let (location, length) = if replace { (0, end) } else { (end, 0) };
        let mut range = CFRange { location, length };
        // SAFETY: reads the structure its type names.
        let range = unsafe { AXValue::new(AXValueType::CFRange, NonNull::from(&mut range).cast::<c_void>()) };
        tried = range.is_some_and(|r| {
            set(el, "AXSelectedTextRange", r.as_ref()).is_ok()
                && soon(|| selection(el) == Some((location, length)))
                && set(el, "AXSelectedText", CFString::from_str(text).as_ref()).is_ok()
        });
        // Some apps say yes and do nothing.
        if tried && soon(|| has_landed(&held, &whole, text_of(el).as_deref(), strict)) {
            return Ok("ax-insert");
        }
    }
    if !may_set_all(role, replace, &held, tried) {
        return Err("bad_command: the document did not show the text; look at it before you type again".into());
    }
    if !can_set(el, "AXValue") {
        return Err("bad_command: element takes no text".into());
    }
    set(el, "AXValue", CFString::from_str(&whole).as_ref()).map_err(|e| format!("bad_command: {e}"))?;
    if !soon(|| has_landed(&held, &whole, text_of(el).as_deref(), strict)) {
        return Err("bad_command: the field holds something else now; look at it".into());
    }
    Ok("ax-value")
}

impl Accessibility for MacAx {
    fn tree(&mut self, target: TargetBinding, region: [f64; 4], frame: [u32; 2]) -> Result<Vec<AxNode>, String> {
        if sys::start_time(target.pid) != Some(target.start_time) {
            return Err("stale_target".into());
        }
        let app = app(target.pid);
        if self.woken != Some(target) {
            wake(target, &app);
            self.woken = Some(target);
        }
        let names = ASKED.map(CFString::from_str);
        let asked = CFArray::from_retained_objects(&names);
        let mut reader = Reader {
            target,
            region,
            frame,
            // SAFETY: only the type of what it holds is forgotten.
            asked: unsafe { asked.cast_unchecked() },
            until: Instant::now() + LONGEST_READ,
            missed: false,
            found: Vec::new(),
        };
        // Its windows, its menu bar and, in some apps, an open menu.
        let mut roots = elements(&app, "AXChildren");
        for w in elements(&app, "AXWindows") {
            if !roots.contains(&w) {
                roots.push(w);
            }
        }
        roots.retain(|r| get::<CFBoolean>(r, "AXMinimized").is_none_or(|m| !m.as_bool()));
        if roots.is_empty() {
            return Err("the app does not list its controls".into());
        }
        // The menu bar shows the menus of the app in front only.
        if sys::front() != Some(target.pid) {
            roots.retain(|r| get::<CFString>(r, "AXRole").is_none_or(|r| r.to_string() != "AXMenuBar"));
        }
        let mut tree: Vec<AxNode> = roots
            .into_iter()
            .filter_map(|r| reader.read(r, Around::default()))
            .collect();
        let focus = get::<AXUIElement>(&app, "AXFocusedUIElement").map(|f| is_password(&f).unwrap_or(true));
        let listed = reader.found.iter().any(|(n, _)| n.secure && n.focused);
        self.cut = reader.missed;
        tree.extend(unseen_focus(target, focus, reader.missed, listed));
        self.found = reader.found;
        Ok(tree)
    }

    fn was_cut(&self) -> bool {
        self.cut
    }

    fn act(&mut self, target: TargetBinding, element: &AxElement, action: &AxAction) -> Result<&'static str, String> {
        monitor::need()?;
        let (node, el) = self
            .found
            .iter()
            .find(|(n, _)| is_it(n, element))
            .ok_or("stale_target")?;
        let writes = matches!(node.role.as_str(), "field" | "document");
        let focus = || match set(el, "AXFocused", CFBoolean::new(true).as_ref()) {
            Ok(()) => Ok("ax-focus"),
            Err(e) => Err(format!("bad_command: {e}")),
        };
        match action {
            AxAction::Insert(_) | AxAction::Replace(_) if node.secure => {
                Err("bad_command: secure text fields are never read or typed by element".into())
            }
            AxAction::Insert(text) => write(el, &node.role, text, false),
            AxAction::Replace(text) => write(el, &node.role, text, true),
            AxAction::Focus => focus(),
            AxAction::Press if writes || node.secure => focus(),
            AxAction::Press if can_do(el, "AXPress") => perform(el, "AXPress").map(|()| "ax-press"),
            AxAction::Press if can_do(el, "AXPick") => perform(el, "AXPick").map(|()| "ax-press"),
            AxAction::Press if can_set(el, "AXSelected") => {
                set(el, "AXSelected", CFBoolean::new(true).as_ref()).map_err(|e| format!("bad_command: {e}"))?;
                Ok("ax-press")
            }
            AxAction::Press => click(target, el),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spacelaunch_client_core::privacy::types_into_secure;

    #[test]
    fn a_control_is_what_it_is_used_as() {
        let (plain, web) = (
            Around::default(),
            Around {
                web: true,
                ..Default::default()
            },
        );
        let tabs = Around {
            tabs: true,
            ..Default::default()
        };
        for (own, sub, around, want) in [
            ("AXTextArea", "", plain, "document"),
            ("AXTextArea", "", web, "field"),
            ("AXWebArea", "", plain, "document"),
            ("AXTextField", "AXSearchField", plain, "field"),
            ("AXRadioButton", "", plain, "radio"),
            ("AXRadioButton", "", tabs, "tab"),
            ("AXCheckBox", "AXSwitch", plain, "checkbox"),
            ("AXMenuBarItem", "", plain, "menubar"),
            ("AXSplitGroup", "", plain, "group"),
        ] {
            assert_eq!(role(own, sub, around), want, "{own} {sub}");
        }
        assert!(is_dialog("AXSheet", "", false) && is_dialog("AXGroup", "AXApplicationAlertDialog", false));
        assert!(!is_dialog("AXWindow", "AXStandardWindow", false));
    }

    #[test]
    fn a_file_in_a_list_is_called_by_its_name() {
        let node = |role: &str, title: Option<&str>, value: Option<&str>| AxNode {
            role: role.into(),
            title: title.map(Into::into),
            value: value.map(Into::into),
            ..Default::default()
        };
        let mut cell = node("cell", None, None);
        cell.children = vec![node("field", None, Some("report.txt"))];
        let row = [cell, node("text", Some("Yesterday"), None)];
        assert_eq!(words(&row, true).as_deref(), Some("report.txt"));
        assert_eq!(words(&row, false).as_deref(), Some("report.txt Yesterday"));
        let mut secret = node("field", None, Some("hunter2"));
        secret.secure = true;
        assert_eq!(words(&[secret], false), None);
    }

    #[test]
    fn marks_and_long_values() {
        assert_eq!(state("checkbox", Some(1.0)).as_deref(), Some("[✓]"));
        assert_eq!(state("tab", Some(0.0)), None);
        let long = clip(&("a".repeat(500) + "END"));
        assert!(long.chars().count() == MAX_VALUE && long.ends_with("END"));
    }

    #[test]
    fn a_file_name_is_no_field_and_what_is_scrolled_out_is_not_there() {
        let list = Around {
            list: true,
            ..Default::default()
        };
        assert_eq!(role("AXTextField", "", list), "cell");
        assert_eq!(
            role("AXTextField", "AXSecureTextField", list),
            "field",
            "its text would be shown"
        );
        assert_eq!(role("AXTextField", "", Around::default()), "field");
        let column = [100.0, 100.0, 200.0, 300.0];
        assert!(is_scrolled_out([-50.0, 150.0, 100.0, 20.0], column));
        assert!(is_scrolled_out([120.0, 70.0, 100.0, 20.0], column));
        assert!(!is_scrolled_out([120.0, 500.0, 100.0, 20.0], column), "further down");
        assert_eq!(
            overlap([0.0, 0.0, 150.0, 9000.0], column),
            Some([100.0, 100.0, 50.0, 300.0])
        );
        assert_eq!(overlap([0.0, 0.0, 50.0, 50.0], column), None);
        assert!(same_place(column, [101.0, 100.0, 200.0, 90.0]));
        assert!(!same_place(column, [100.0, 100.0, 150.0, 300.0]));
    }

    #[test]
    fn a_password_that_could_not_be_read_still_counts() {
        let target = TargetBinding { pid: 1, start_time: 1 };
        let asks = |focus, missed, listed| {
            let n = unseen_focus(target, focus, missed, listed);
            types_into_secure(n.as_slice(), target, None)
        };
        assert!(asks(Some(true), false, false), "left out of the list");
        assert!(asks(None, true, false), "nobody knows");
        assert!(!asks(None, false, false), "all was read, and nothing has the focus");
        assert!(!asks(Some(false), true, false), "the focus is elsewhere");
        assert!(!asks(Some(true), false, true), "the list says it already");
    }

    #[test]
    fn a_document_is_never_set_again_to_add_to_it() {
        assert!(!may_set_all("document", false, "Dear Sam", false));
        assert!(!may_set_all("document", false, "", true), "the text may still show up");
        assert!(may_set_all("document", false, "", false));
        assert!(may_set_all("document", true, "", true) && may_set_all("field", false, "Bo", true));
    }

    #[test]
    fn a_field_that_was_added_to_is_not_replaced() {
        assert!(!has_landed("Bo", "BoX", Some("XBo"), true));
        assert!(has_landed("", "5550100", Some("555-0100"), true));
        assert!(!has_landed("Bo", "Bo", Some("BoBo"), true));
        assert!(has_landed("Al", "Bo", Some("Bo"), true) && has_landed("Bo", "", Some(""), true));
        assert!(
            has_landed("1", "12", Some("1 2"), false),
            "the app may tidy up what is typed"
        );
        assert!(!has_landed("1", "12", Some("1"), false) && !has_landed("1", "12", None, false));
    }

    #[test]
    fn what_is_far_away_is_not_read() {
        let region = [100.0, 100.0, 400.0, 300.0];
        assert!(is_far([0.0, 5000.0, 50.0, 20.0], region));
        assert!(!is_far([120.0, 500.0, 50.0, 20.0], region), "the next page down");
        assert!(!is_far([0.0, 0.0, 0.0, 0.0], region), "no size says nothing");
    }
}
