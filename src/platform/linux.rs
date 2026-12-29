use std::process::{Child, Command, Stdio};

use spacelaunch_client_core::privacy::is_password_manager;
use spacelaunch_client_core::protocol::Mode;
use spacelaunch_linux::atspi_dbus::DbusSource;

use super::{ASK_SECONDS, Opened};

pub const NAME: &str = "linux";
pub const STOP_HINT: &str = "Press Esc twice (X11) or the stop shortcut (Wayland) at any time to stop it.";

pub fn init() -> Result<(), String> {
    Ok(())
}

/// A process and all it starts. Dropping this ends them.
pub struct Family(u32);

impl Family {
    /// The child must have been started with `process_group(0)`.
    pub fn of(child: &Child) -> Result<Family, String> {
        Ok(Family(child.id()))
    }
}

impl Drop for Family {
    fn drop(&mut self) {
        let _ = Command::new("kill")
            .args(["-KILL", "--", &format!("-{}", self.0)])
            .stderr(Stdio::null())
            .status();
    }
}

pub fn apps() -> Result<Vec<String>, String> {
    let mut out: Vec<String> = DbusSource::connect()?.app_names().into_iter().map(|(_, n)| n).collect();
    out.retain(|n| !n.is_empty() && !is_password_manager(n, ""));
    out.sort();
    out.dedup();
    Ok(out)
}

pub fn find(_: &str) -> Result<(), String> {
    Ok(()) // `open` waits for the app to register, and says so when it does not
}

/// What the app of a process is called: its program and its accessibility name.
pub fn names(pid: u32) -> Vec<String> {
    let apps = DbusSource::connect().map(|mut d| d.app_names()).unwrap_or_default();
    let mut out = spacelaunch_linux::proc::names(pid);
    out.extend(apps.into_iter().filter(|(p, _)| *p == pid).map(|(_, n)| n));
    out
}

pub fn open(app: &str) -> Result<Opened, String> {
    let real = spacelaunch_linux::real_backends(Mode::Background, Some(app))?;
    let monitor = spacelaunch_linux::require_monitor(Mode::Background, real.monitor)
        .map_err(|e| spacelaunch_linux::with_cause(e, real.monitor_error))?;
    Ok(Opened {
        backends: real.backends,
        target: real.target.ok_or("no app was bound")?,
        monitor: spacelaunch_linux::user_monitor(monitor),
        pen: Box::new(|_, _, _| Err("drawing works on Windows only so far".into())),
        // shortcut: not known here; it matters once the orb takes a key here.
        holding: Box::new(|| false),
    })
}

/// Without zenity every question is a no. kdialog is not used: it reads names
/// as HTML and starts on Continue.
pub fn ask(question: &str) -> bool {
    // stdout is the MCP channel: the dialog must never write to it.
    Command::new("zenity")
        .args(["--question", "--no-markup", "--default-cancel", "--title=SpaceLaunch"])
        .arg(format!("--timeout={ASK_SECONDS}"))
        .arg(format!("--text={question}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .inspect_err(|e| eprintln!("spacelaunch: install zenity, so it can ask you; until then the answer is no ({e})"))
        .is_ok_and(|s| s.success())
}

/// Apps that can be started, as name and system id.
pub fn installed() -> Result<Vec<(String, String)>, String> {
    Err("starting apps works on Windows only so far; ask the user to open it".into())
}
pub fn launch(_: &str) -> Result<(), String> {
    installed().map(|_| ())
}

/// Open an address in the user's browser.
pub fn visit(address: &str, _: Option<&str>, _: Option<isize>) -> Result<(), String> {
    let done = std::process::Command::new("xdg-open").arg(address).status();
    match done {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("xdg-open: {s}")),
        Err(e) => Err(format!("xdg-open: {e}")),
    }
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
