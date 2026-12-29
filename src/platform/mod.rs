//! What differs per system: finding an app, its backends, and asking the user.

use spacelaunch_client_core::backend::Backends;
use spacelaunch_client_core::privacy::TargetBinding;
use spacelaunch_client_core::session::UserMonitor;

use crate::timetable::Now;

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
pub mod screen;
#[cfg(not(windows))]
#[path = "no_screen.rs"]
pub mod screen;
#[cfg(windows)]
mod settings_pages;

pub use os::{
    Bar, Family, NAME, STOP_HINT, app_of, apps, ask, bar, choose, find, has_private, idle, init, installed,
    is_elsewhere, is_front, is_unreadable, launch, let_others_show, may_note, names, open, raise, show, signs, title,
    under, visit, windows_of,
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

/// The user's own date and time.
#[cfg(windows)]
pub fn clock() -> Now {
    // SAFETY: it takes nothing and only returns the time.
    let t = unsafe { ::windows::Win32::System::SystemInformation::GetLocalTime() };
    Now {
        day: format!("{}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay),
        weekday: usize::from(t.wDayOfWeek + 6) % 7,
        minute: t.wHour * 60 + t.wMinute,
    }
}

/// The user's own date and time.
#[cfg(unix)]
pub fn clock() -> Now {
    // SAFETY: both get a place of ours that is as large as they need, and all
    // zeros are a valid value for it. A null in the first only means "return it".
    let t = unsafe {
        let (now, mut t) = (libc::time(std::ptr::null_mut()), std::mem::zeroed());
        libc::localtime_r(&now, &mut t);
        t
    };
    let small = |n: libc::c_int| u16::try_from(n).unwrap_or(0);
    Now {
        day: format!("{}-{:02}-{:02}", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday),
        weekday: usize::from(small(t.tm_wday) + 6) % 7,
        minute: small(t.tm_hour) * 60 + small(t.tm_min),
    }
}

/// The window of an app that is used.
#[derive(Default)]
pub struct Chosen {
    pub window: Option<isize>,
    pub process: Option<u32>,
    pub title: Option<String>,
    /// The titles of the others, without private ones.
    pub others: Vec<String>,
    /// The words were in no title, so it is the one in front.
    pub is_missing: bool,
}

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
