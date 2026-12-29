use super::Opened;

pub const NAME: &str = "macos";
pub const STOP_HINT: &str = "";
const WHY: &str = "SpaceLaunch has no backend for this system yet (Windows and Linux only)";

pub fn init() -> Result<(), String> {
    Err(WHY.into())
}
pub struct Family;
impl Family {
    pub fn of(_: &std::process::Child) -> Result<Family, String> {
        Err(WHY.into())
    }
}
pub fn apps() -> Result<Vec<String>, String> {
    Err(WHY.into())
}
pub fn find(_: &str) -> Result<(), String> {
    Err(WHY.into())
}
pub fn names(_: u32) -> Vec<String> {
    Vec::new()
}
pub fn open(_: &str) -> Result<Opened, String> {
    Err(WHY.into())
}
pub fn ask(_: &str) -> bool {
    false
}

/// Apps that can be started, as name and system id.
pub fn installed() -> Result<Vec<(String, String)>, String> {
    Err("starting apps works on Windows only so far; ask the user to open it".into())
}
pub fn launch(_: &str) -> Result<(), String> {
    installed().map(|_| ())
}
pub fn visit(_: &str, _: Option<&str>, _: Option<isize>) -> Result<(), String> {
    Err(WHY.into())
}

// shortcut: the window in front is not known here; look at it when `app_of` can.
pub fn may_note(_: isize) -> bool {
    true
}

/// shortcut: Windows only; without it the AI asks which app is meant.
pub fn app_of(_: isize) -> Option<String> {
    None
}
// shortcut: private windows are not told apart here; do it with `windows_of`.
pub fn has_private(_: &str) -> bool {
    false
}

pub fn windows_of(_: &str) -> Vec<(isize, String)> {
    vec![]
}
pub fn title(_: &str) -> Option<String> {
    None
}

/// shortcut: Windows only so far; elsewhere "this one" needs a name.
pub fn under(_: [f32; 2]) -> Option<(String, String)> {
    None
}

/// shortcut: only Windows can tell from the browser's buttons that a page is loading.
pub struct Bar;

impl Bar {
    pub fn is_changed(&self) -> bool {
        false
    }
}

pub fn bar(_: &str) -> Option<Bar> {
    None
}

/// shortcut: Windows only so far; elsewhere the AI gets the window in front.
pub fn choose(_: &str, part: Option<&str>) -> super::Chosen {
    super::Chosen {
        is_missing: part.is_some(),
        ..Default::default()
    }
}

pub fn is_elsewhere(_: &str, _: isize) -> bool {
    false
}

pub fn show(_: &str) {}
pub fn is_front(_: &str) -> bool {
    false
}
pub fn is_unreadable() -> bool {
    false
}

/// How long nobody has used the mouse or the keyboard. None: not known here.
pub fn idle() -> Option<std::time::Duration> {
    None
}

pub fn let_others_show() {}

/// shortcut: only Windows finds a window by its title; elsewhere a second one opens.
pub fn raise(_: &str) -> bool {
    false
}

/// shortcut: "tell me when this is done" works on Windows only so far.
pub fn signs(_: isize) -> Result<Option<crate::until::Window>, String> {
    Err("waiting for a window works on Windows only so far".into())
}
