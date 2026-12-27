//! What differs per system: finding an app, its backends, and asking the user.

use spacelaunch_client_core::backend::Backends;
use spacelaunch_client_core::privacy::TargetBinding;
use spacelaunch_client_core::session::UserMonitor;

#[cfg(windows)]
#[path = "windows.rs"]
mod os;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod os;
#[cfg(target_os = "macos")]
#[path = "macos/mod.rs"]
mod os;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
#[path = "unsupported.rs"]
mod os;
#[cfg(windows)]
mod settings_pages;

pub use os::{
    Family, NAME, STOP_HINT, app_of, apps, ask, find, init, installed, is_front, is_unreadable, launch,
    let_others_show, names, open, raise, show, signs, title, visit,
};

#[cfg(target_os = "macos")]
pub use os::access;
#[cfg(target_os = "macos")]
pub(crate) use os::{front_window, owner, pointer, proper, raise_window, to_front};

#[cfg(all(test, target_os = "macos"))]
pub(crate) use os::jpeg;

/// Whether an id from `installed` is a page of the system's settings, not an app.
pub fn is_page(id: &str) -> bool {
    ["ms-settings:", "x-apple.systempreferences:"]
        .iter()
        .any(|p| id.starts_with(p))
}

/// No answer is a no. Codex drops a tool call after 60 seconds, and a late
/// yes must not act after that.
pub const ASK_SECONDS: u64 = 40;

pub struct Opened {
    pub backends: Backends,
    pub target: TargetBinding,
    /// Reports the user's own input, so Esc twice can stop everything.
    pub monitor: UserMonitor,
    pub pen: crate::draw::Pen,
    /// Whether the user holds Ctrl, Shift, Alt or Win, which would turn a scroll into a zoom.
    pub holding: Box<dyn Fn() -> bool>,
}

/// The installed apps, listed once: it takes a second.
pub fn installed_once() -> &'static Result<Vec<(String, String)>, String> {
    static APPS: std::sync::OnceLock<Result<Vec<(String, String)>, String>> = std::sync::OnceLock::new();
    APPS.get_or_init(installed)
}
