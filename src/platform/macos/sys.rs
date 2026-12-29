//! Processes and windows, as macOS lists them. Nothing here needs a run loop:
//! the programs an AI starts have none, and NSWorkspace would answer them with
//! what was true when they started.

use std::ffi::c_void;
use std::ptr::NonNull;

use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGRect, ConcreteType,
};
use objc2_core_graphics::{CGWindowListCopyWindowInfo, CGWindowListOption};
use spacelaunch_client_core::privacy::TargetBinding;

/// What macOS keeps over the whole screen, seen or not: the Dock (20),
/// Notification Centre (23), the menu bar and its icons (24, 25).
fn is_cover(layer: i64) -> bool {
    matches!(layer, 20 | 23..=25)
}

/// Whether a process shows the Dock, notifications or the menu bar.
pub fn is_overlay(pid: u32) -> bool {
    const THEY: [&str; 5] = [
        "Dock",
        "NotificationCenter",
        "ControlCenter",
        "MenuBarAgent",
        "SystemUIServer",
    ];
    path(pid).is_some_and(|p| THEY.contains(&app_name(&p).replace(' ', "").as_str()))
}

#[derive(Debug, Clone)]
pub struct Window {
    pub id: u32,
    pub pid: u32,
    pub title: String,
    /// `[x, y, w, h]` in points from the top left of the main screen.
    pub rect: [f64; 4],
    /// 0: an ordinary window. Menus and the like are higher.
    pub layer: i64,
    pub on_screen: bool,
}

/// One value of a dictionary, when it is of this kind.
fn value<T: ConcreteType>(d: &CFDictionary, key: &str) -> Option<CFRetained<T>> {
    let key = CFString::from_str(key);
    // SAFETY: the key is a live string, and every value in these dictionaries is a CF object.
    let v = unsafe { d.value(CFRetained::as_ptr(&key).as_ptr().cast::<c_void>()) };
    // SAFETY: as above; retained before the dictionary can go.
    let v = unsafe { CFRetained::retain(NonNull::new(v as *mut CFType)?) };
    v.downcast::<T>().ok()
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGRectMakeWithDictionaryRepresentation(d: &CFDictionary, rect: *mut CGRect) -> bool;
}

fn read(d: &CFDictionary) -> Option<Window> {
    let number = |k: &str| value::<CFNumber>(d, k).and_then(|n| n.as_i64());
    let bounds = value::<CFDictionary>(d, "kCGWindowBounds")?;
    let mut r = CGRect::default();
    // SAFETY: writes one rectangle to a local.
    if !unsafe { CGRectMakeWithDictionaryRepresentation(&bounds, &mut r) } {
        return None;
    }
    let seen = value::<CFNumber>(d, "kCGWindowAlpha")
        .and_then(|a| a.as_f64())
        .is_none_or(|a| a > 0.0);
    let on_screen = value::<CFBoolean>(d, "kCGWindowIsOnscreen").is_some_and(|b| b.as_bool());
    let layer = number("kCGWindowLayer")?;
    (seen && layer >= 0 && !is_cover(layer)).then(|| Window {
        id: number("kCGWindowNumber").unwrap_or(0) as u32,
        pid: number("kCGWindowOwnerPID").unwrap_or(0) as u32,
        title: value::<CFString>(d, "kCGWindowName").map_or(String::new(), |t| t.to_string()),
        rect: [r.origin.x, r.origin.y, r.size.width, r.size.height],
        layer,
        on_screen,
    })
}

fn list(which: CGWindowListOption, window: u32) -> Vec<Window> {
    let Some(all) = CGWindowListCopyWindowInfo(which, window) else {
        return Vec::new();
    };
    // SAFETY: the list holds one dictionary per window.
    let all: CFRetained<CFArray<CFDictionary>> = unsafe { CFRetained::cast_unchecked(all) };
    all.iter().filter_map(|d| read(&d)).collect()
}

/// What is on the screen now, front to back.
pub fn on_screen() -> Vec<Window> {
    let which = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    list(which, 0)
}

/// Also minimized and hidden windows, and those on another desktop.
pub fn all() -> Vec<Window> {
    list(CGWindowListOption::ExcludeDesktopElements, 0)
}

pub fn window(id: u32) -> Option<Window> {
    list(CGWindowListOption::OptionIncludingWindow, id).into_iter().next()
}

/// The path of a process's program.
pub fn path(pid: u32) -> Option<String> {
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the size given is that of the buffer.
    let n = unsafe { libc::proc_pidpath(pid as i32, buf.as_mut_ptr().cast(), buf.len() as u32) };
    (n > 0).then(|| String::from_utf8_lossy(&buf[..n as usize]).into_owned())
}

/// When a process started, in microseconds: its number can be used again.
pub fn start_time(pid: u32) -> Option<u64> {
    // SAFETY: plain numbers and bytes, for which zero is a value.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = size_of::<libc::proc_bsdinfo>() as i32;
    // SAFETY: the size given is that of the structure.
    let n = unsafe { libc::proc_pidinfo(pid as i32, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    (n == size).then(|| info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
}

pub fn binding(pid: u32) -> Option<TargetBinding> {
    Some(TargetBinding {
        pid,
        start_time: start_time(pid)?,
    })
}

/// The app a program is part of: the outermost bundle, because a browser keeps
/// more of them inside its own.
pub fn bundle(path: &str) -> Option<&str> {
    path.find(".app/").map(|i| &path[..i + 4])
}

/// What people call the app: the name of its bundle in Finder.
pub fn app_name(path: &str) -> String {
    let own = bundle(path).unwrap_or(path).trim_end_matches('/');
    let file = own.rsplit('/').next().unwrap_or(own);
    file.strip_suffix(".app").unwrap_or(file).to_string()
}

#[repr(C)]
#[derive(Default)]
struct Serial(u32, u32);

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    // Old, but the only public way to ask that is right without a run loop.
    fn GetFrontProcess(p: *mut Serial) -> i32;
    fn GetProcessPID(p: *const Serial, pid: *mut i32) -> i32;
}

/// The app that has the keyboard.
pub fn front() -> Option<u32> {
    let (mut p, mut pid) = (Serial::default(), 0);
    // SAFETY: both write to locals.
    let ok = unsafe { GetFrontProcess(&mut p) == 0 && GetProcessPID(&p, &mut pid) == 0 };
    (ok && pid > 0).then_some(pid as u32)
}

pub fn holds(rect: [f64; 4], x: f64, y: f64) -> bool {
    x >= rect[0] && y >= rect[1] && x < rect[0] + rect[2] && y < rect[1] + rect[3]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_is_called_what_finder_calls_it() {
        for (path, name) in [
            (
                "/Applications/Visual Studio Code.app/Contents/MacOS/Electron",
                "Visual Studio Code",
            ),
            (
                "/Applications/Google Chrome.app/Contents/Frameworks/X.framework/Helpers/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper",
                "Google Chrome",
            ),
            ("/usr/local/bin/tool", "tool"),
        ] {
            assert_eq!(app_name(path), name);
        }
    }

    #[test]
    fn what_macos_lays_over_the_screen_is_in_nobodys_way() {
        assert!([20, 23, 24, 25].into_iter().all(is_cover));
        // Windows, floating panels, and open menus are.
        assert!(![0, 3, 101].into_iter().any(is_cover));
    }

    #[test]
    fn knows_this_process() {
        let me = std::process::id();
        assert_eq!(start_time(me), start_time(me));
        assert!(start_time(me).is_some_and(|t| t > 1_600_000_000_000_000));
        let ours = std::env::current_exe().unwrap().canonicalize().unwrap();
        assert_eq!(path(me).map(Into::into), Some(ours));
        assert_eq!(start_time(u32::MAX >> 1), None);
    }
}
