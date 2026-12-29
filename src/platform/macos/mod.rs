//! macOS: apps through the accessibility API, ScreenCaptureKit and events.

pub mod access;
mod ax;
mod capture;
mod input;
mod monitor;
mod pages;
mod pen;
mod sys;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

use objc2_core_foundation::{CFBoolean, CFOptionFlags, CFString, CFUserNotification};
use objc2_core_graphics::{CGEventSource, CGEventSourceStateID};
use spacelaunch_client_core::backend::Backends;
use spacelaunch_client_core::privacy::{ProcessProbe, is_password_manager};

use super::{ASK_SECONDS, Opened};
use crate::hand::BROWSERS;

#[cfg(test)]
pub(crate) use capture::jpeg;
pub(crate) use pen::pointer;

pub const NAME: &str = "macos";
pub const STOP_HINT: &str = "Press Esc twice at any time to stop it.";

pub fn init() -> Result<(), String> {
    Ok(()) // what is missing is said when an app is used, where the user sees it
}

/// A process and all it starts. Dropping this ends them.
pub struct Family(u32);

impl Family {
    /// The child was started in a group of its own.
    pub fn of(child: &Child) -> Result<Family, String> {
        Ok(Family(child.id()))
    }
}

impl Drop for Family {
    fn drop(&mut self) {
        // SAFETY: a plain signal to the group; one that is gone is an error we do not need.
        unsafe { libc::killpg(self.0 as i32, libc::SIGKILL) };
    }
}

/// What shows the system's questions, and our own: nothing but the user may answer them.
const ASKERS: [&str; 5] = [
    "UserNotificationCenter",
    "universalAccessAuthWarn",
    "CoreServicesUIAgent",
    "coreautha",
    "tccd",
];

/// Whether the program or the app it is part of holds passwords, or asks the user something.
fn is_secret(path: &str) -> bool {
    let name = sys::app_name(path);
    is_password_manager(path, "") || is_password_manager(&name, "") || ASKERS.contains(&name.as_str())
}

/// A window someone works in, not a line or a shadow.
fn is_window(w: &sys::Window) -> bool {
    w.layer == 0 && w.rect[2] >= 60.0 && w.rect[3] >= 60.0
}

fn app_of_pid(pid: u32) -> Option<String> {
    let path = sys::path(pid)?;
    (!is_secret(&path)).then(|| sys::app_name(&path))
}

/// Whether to keep what the user asks there. Not in a password manager.
/// shortcut: private browser windows are not told apart; do it when `windows_of` does.
pub fn may_note(window: isize) -> bool {
    app_of(window).is_some()
}

/// The app a window belongs to, by the name `apps` gives it.
pub fn app_of(window: isize) -> Option<String> {
    app_of_pid(sys::window(window as u32)?.pid)
}

/// Names only: titles can hold private text.
pub fn apps() -> Result<Vec<String>, String> {
    access::need()?;
    let mut out: Vec<String> = Vec::new();
    for w in sys::on_screen().iter().filter(|w| is_window(w)) {
        if let Some(name) = app_of_pid(w.pid)
            && !out.contains(&name)
        {
            out.push(name);
        }
    }
    Ok(out)
}

/// Whether an app goes by this name: that of its bundle or of its program.
fn is_called(path: &str, app: &str) -> bool {
    let wanted = app.trim().trim_end_matches(".app");
    let file = path.rsplit('/').next().unwrap_or(path);
    sys::app_name(path).eq_ignore_ascii_case(wanted) || file.eq_ignore_ascii_case(wanted)
}

/// The app's topmost window among these.
fn top(windows: Vec<sys::Window>, app: &str) -> Option<sys::Window> {
    let mut own = windows
        .into_iter()
        .filter(|w| is_window(w) && sys::path(w.pid).is_some_and(|p| is_called(&p, app) && !is_secret(&p)));
    let first = own.next()?;
    // A helper window without a title can lie on top.
    let named = |w: &sys::Window| w.pid == first.pid && !w.title.trim().is_empty();
    if named(&first) {
        return Some(first);
    }
    own.find(named).or(Some(first))
}

/// Any window of the app: minimized, hidden or on another desktop too.
fn somewhere(app: &str) -> Option<sys::Window> {
    top(sys::on_screen(), app).or_else(|| top(sys::all(), app))
}

pub fn find(app: &str) -> Result<(), String> {
    access::need()?;
    if somewhere(app).is_some() {
        return Ok(());
    }
    let open = apps()?.join(", ");
    Err(format!("no window of an app called {app:?}. Open apps: {open}"))
}

/// Whether the user is in this app right now.
pub fn is_front(app: &str) -> bool {
    sys::front().and_then(sys::path).is_some_and(|p| is_called(&p, app))
}

pub fn is_unreadable() -> bool {
    false
}

/// What Finder calls the app that goes by this name.
pub fn proper(app: &str) -> Option<String> {
    app_of_pid(somewhere(app)?.pid)
}

// shortcut: private windows are not told apart here; do it with `windows_of`.
pub fn has_private(_: &str) -> bool {
    false
}

/// shortcut: Windows only so far; elsewhere only AI sessions repeat.
pub fn windows_of(_: &str) -> Vec<(isize, String)> {
    vec![]
}

/// The title of the app's topmost window. For the user's eyes only: it can hold private text.
pub fn title(app: &str) -> Option<String> {
    top(sys::on_screen(), app)
        .map(|w| w.title)
        .filter(|t| !t.trim().is_empty())
}

fn wait_for(limit: Duration, is: impl Fn() -> bool) -> bool {
    let until = Instant::now() + limit;
    while !is() {
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    true
}

/// Give the keyboard to an app.
pub(crate) fn to_front(pid: u32) -> bool {
    let there = || sys::front() == Some(pid);
    if there() {
        return true;
    }
    let _ = ax::set(&ax::app(pid), "AXFrontmost", CFBoolean::new(true).as_ref());
    if wait_for(Duration::from_millis(600), there) {
        return true;
    }
    if let Some(path) = sys::path(pid)
        && let Some(b) = sys::bundle(&path)
    {
        let _ = launch(b);
    }
    wait_for(Duration::from_millis(1500), there)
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

/// Bring the app to the front, out of the Dock if it is minimized there.
pub fn show(app: &str) {
    let Some(w) = somewhere(app) else { return };
    let seen = || top(sys::on_screen(), app).is_some();
    let was_seen = seen();
    if !was_seen {
        let own = ax::app(w.pid);
        let _ = ax::set(&own, "AXHidden", CFBoolean::new(false).as_ref());
        ax::unminimize(&own);
    }
    to_front(w.pid);
    if !was_seen {
        wait_for(Duration::from_secs(2), seen);
        // It opens from the Dock or slides in with another desktop; a picture now would show it half way.
        let last = Cell::new(None);
        wait_for(Duration::from_secs(2), || {
            std::thread::sleep(Duration::from_millis(150));
            let now = top(sys::on_screen(), app).map(|w| w.rect);
            now.is_some() && last.replace(now) == now
        });
    }
}

/// Bring our own open window with this title to the front. False: there is none.
pub fn raise(title: &str) -> bool {
    let me = std::process::id();
    let us = sys::path(me);
    let ours = |w: &sys::Window| w.title == title && w.pid != me && sys::path(w.pid) == us;
    let Some(w) = sys::all().into_iter().find(ours) else {
        return false;
    };
    to_front(w.pid);
    true
}

/// How long nobody has used the mouse or the keyboard. None: not known here.
pub fn idle() -> Option<std::time::Duration> {
    None
}

pub fn let_others_show() {}

/// What the app of a process is called.
pub fn names(pid: u32) -> Vec<String> {
    let Some(path) = sys::path(pid) else {
        return Vec::new();
    };
    vec![sys::app_name(&path), path]
}

struct Probe;

impl ProcessProbe for Probe {
    fn start_time(&self, pid: u32) -> Option<u64> {
        sys::start_time(pid)
    }
}

pub fn open(app: &str) -> Result<Opened, String> {
    find(app)?;
    let window = top(sys::on_screen(), app).ok_or("the app has no visible window")?;
    let target = sys::binding(window.pid).ok_or("the app closed")?;
    let monitor = monitor::Monitor::start()?;
    let scale = Rc::new(Cell::new(1.0));
    Ok(Opened {
        backends: Backends {
            capture: Box::new(capture::MacCapture {
                target,
                scale: scale.clone(),
            }),
            ax: Box::new(ax::MacAx::default()),
            input: Box::new(input::MacInput::new(scale)),
            probe: Box::new(Probe),
        },
        target,
        monitor: Box::new(move || monitor.drain()),
        pen: Box::new(move |strokes, real, go_on| pen::draw(target, strokes, real, go_on)),
        holding: Box::new(|| {
            const CTRL_SHIFT_ALT_CMD: u64 = 0x001e_0000;
            CGEventSource::flags_state(CGEventSourceStateID::HIDSystemState).0 & CTRL_SHIFT_ALT_CMD != 0
        }),
    })
}

/// The button that Return presses says no: a stray key as the box opens must not agree.
pub fn ask(question: &str) -> bool {
    const CAUTION: CFOptionFlags = 2;
    const ALLOW: CFOptionFlags = 1;
    let text = CFString::from_str;
    let mut answer: CFOptionFlags = 0;
    // SAFETY: the strings outlive the call, which writes one number.
    let e = unsafe {
        CFUserNotification::display_alert(
            ASK_SECONDS as f64,
            CAUTION,
            None,
            None,
            None,
            Some(&text("SpaceLaunch")),
            Some(&text(question)),
            Some(&text("No")),
            Some(&text("Allow")),
            None,
            &mut answer,
        )
    };
    e == 0 && answer & 3 == ALLOW
}

/// The apps in this folder and in the folders in it.
fn bundles(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        if path.extension().is_some_and(|x| x == "app") {
            out.push(path);
        } else if depth > 0 && path.is_dir() {
            bundles(&path, depth - 1, out);
        }
    }
}

/// The apps in the folders for them and the pages of System Settings, as name and id.
pub fn installed() -> Result<Vec<(String, String)>, String> {
    let mut found = vec![PathBuf::from("/System/Library/CoreServices/Finder.app")];
    let home = std::env::home_dir().map(|h| h.join("Applications"));
    let shared = ["/Applications", "/System/Applications"].map(PathBuf::from);
    for dir in shared.into_iter().chain(home) {
        bundles(&dir, 2, &mut found);
    }
    let app = |p: PathBuf| Some((p.file_stem()?.to_str()?.to_string(), p.to_str()?.to_string()));
    let mut out: Vec<(String, String)> = found.into_iter().filter_map(app).collect();
    // As people say it; the app has a longer name now.
    out.push(("Settings".into(), "/System/Applications/System Settings.app".into()));
    let page = |(name, page): &(&str, &str)| (format!("{name} settings"), format!("{}{page}", pages::START));
    out.extend(pages::PAGES.iter().map(page));
    Ok(out)
}

fn run_open(args: &[&str]) -> Result<(), String> {
    let mut c = Command::new("/usr/bin/open");
    c.args(args).stdin(Stdio::null());
    let out = c.output().map_err(|e| e.to_string())?;
    match out.status.success() {
        true => Ok(()),
        false => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
    }
}

/// Start an app by an id that `installed` gave.
pub fn launch(id: &str) -> Result<(), String> {
    run_open(&[id])
}

/// Open an address or a folder, a page in this browser when it is one.
pub fn visit(address: &str, app: Option<&str>, _: Option<isize>) -> Result<(), String> {
    if let Some(folder) = address.strip_prefix("~/") {
        let home = std::env::home_dir().ok_or("no home folder")?;
        return run_open(&[&home.join(folder).to_string_lossy()]);
    }
    let browser = app.filter(|a| address.starts_with("https:") && BROWSERS.contains(&a.to_lowercase().as_str()));
    let path = browser.and_then(|a| sys::path(somewhere(a)?.pid));
    match path.as_deref().and_then(sys::bundle) {
        Some(b) => run_open(&["-a", b, address]),
        None => run_open(&[address]),
    }
}

/// The window the user works in: the topmost one of the app with the keyboard.
pub(crate) fn front_window() -> Option<isize> {
    let pid = sys::front()?;
    let mut own = sys::on_screen().into_iter().filter(|w| w.pid == pid && is_window(w));
    own.next().map(|w| w.id as isize)
}

/// Put a window above the others of its app. False: it is gone.
pub(crate) fn raise_window(window: isize) -> bool {
    let Some(w) = sys::window(window as u32) else {
        return false;
    };
    ax::raise(&ax::app(w.pid), w.rect);
    true
}

/// The app that has this window; None when it is gone.
pub(crate) fn owner(window: isize) -> Option<u32> {
    sys::window(window as u32).map(|w| w.pid)
}

/// shortcut: "tell me when this is done" works on Windows only so far.
pub fn signs(_: isize) -> Result<Option<crate::until::Window>, String> {
    Err("waiting for a window works on Windows only so far".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_goes_by_its_name_in_finder_and_that_of_its_program() {
        let code = "/Applications/Visual Studio Code.app/Contents/MacOS/Electron";
        for name in ["visual studio code", "Visual Studio Code.app", "Electron"] {
            assert!(is_called(code, name), "{name}");
        }
        assert!(!is_called(code, "Code"));
    }

    #[test]
    fn password_apps_of_macos_are_never_used() {
        for path in [
            "/Applications/1Password.app/Contents/MacOS/1Password",
            "/System/Applications/Passwords.app/Contents/MacOS/Passwords",
            "/System/Library/CoreServices/Applications/Keychain Access.app/Contents/MacOS/Keychain Access",
            "/System/Library/Frameworks/Security.framework/Versions/A/MachServices/SecurityAgent.bundle/Contents/MacOS/SecurityAgent",
            "/System/Library/CoreServices/UserNotificationCenter.app/Contents/MacOS/UserNotificationCenter",
        ] {
            assert!(is_secret(path), "{path}");
        }
        assert!(!is_secret("/System/Applications/TextEdit.app/Contents/MacOS/TextEdit"));
    }

    #[test]
    fn lists_the_apps_and_the_pages_of_settings() {
        let all = installed().unwrap();
        for name in ["TextEdit", "Finder", "Settings", "Bluetooth settings"] {
            assert!(all.iter().any(|(n, _)| n == name), "{name}");
        }
    }
}
