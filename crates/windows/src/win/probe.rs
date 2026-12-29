//! Process identity (OpenProcess plus GetProcessTimes) and the top-level
//! window list (EnumWindows, visible, not cloaked). The decisions are in
//! [`crate::winlist`]; this only reads the raw values.

use std::ffi::c_void;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use spacelaunch_client_core::privacy::{ProcessProbe, WindowInfo};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, POINT, RECT, WAIT_TIMEOUT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    QueryFullProcessImageNameW, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, FindWindowExW, GA_ROOT, GUITHREADINFO, GW_OWNER, GWL_EXSTYLE, GetAncestor,
    GetClassNameW, GetGUIThreadInfo, GetWindow, GetWindowDisplayAffinity, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, WS_EX_APPWINDOW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WindowFromPoint,
};
use windows::core::{BOOL, PCWSTR, PWSTR, w};

use crate::winlist::{self, RawWindow};

struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenProcess and is closed once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn open(pid: u32) -> Option<Process> {
    if pid == 0 {
        return None;
    }
    // SAFETY: query access plus SYNCHRONIZE (to tell a live process from an
    // exited one); the handle is owned by Process.
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid) }
        .ok()
        .map(Process)
}

/// The creation time of a running process (FILETIME ticks), None when the
/// pid is gone, has exited, or cannot be opened.
pub fn start_time(pid: u32) -> Option<u64> {
    let p = open(pid)?;
    // A process object outlives its process while anyone holds a handle.
    // Signalled means exited. (GetProcessTimes' exit time is undefined while
    // the process runs, so it cannot answer this.)
    // SAFETY: a zero timeout wait on a handle we own.
    if unsafe { WaitForSingleObject(p.0, 0) } != WAIT_TIMEOUT {
        return None;
    }
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: four valid out pointers for the duration of the call.
    unsafe { GetProcessTimes(p.0, &mut created, &mut exited, &mut kernel, &mut user) }.ok()?;
    let t = winlist::filetime(created.dwLowDateTime, created.dwHighDateTime);
    (t != 0).then_some(t)
}

/// [`start_time`] remembered per pid for one read (a tree has thousands of
/// nodes from a handful of processes).
pub fn memo_start_time() -> impl Fn(u32) -> Option<u64> {
    let seen = std::cell::RefCell::new(std::collections::HashMap::new());
    move |pid| *seen.borrow_mut().entry(pid).or_insert_with(|| start_time(pid))
}

/// Full image path of a process (for `--private NAME`).
pub fn image_path(pid: u32) -> Option<String> {
    let p = open(pid)?;
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: buf holds len u16s; len is updated to the written length.
    unsafe { QueryFullProcessImageNameW(p.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.ok()?;
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

pub fn hwnd(raw: isize) -> HWND {
    HWND(raw as *mut c_void)
}

pub fn pid_of(h: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: valid out pointer; an invalid hwnd yields pid 0.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

unsafe extern "system" fn collect(h: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: lparam is the &mut Vec<HWND> passed to EnumWindows or
    // EnumChildWindows below, alive for the call.
    let out = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
    out.push(h);
    BOOL(1)
}

/// Windows' question which app should open a file.
const OPEN_WITH: PCWSTR = w!("Open With");

/// Such a question has no title, as other windows have that a user can see.
pub fn is_open_with(h: HWND) -> bool {
    // SAFETY: a constant of ours that ends in 0.
    class_name(h) == unsafe { OPEN_WITH.to_string() }.unwrap_or_default()
}

/// Every top-level window, topmost first.
pub fn raw_windows() -> Vec<RawWindow> {
    let mut hwnds: Vec<HWND> = Vec::new();
    // SAFETY: the callback only pushes into `hwnds`, which outlives the call.
    if unsafe { EnumWindows(Some(collect), LPARAM(&mut hwnds as *mut Vec<HWND> as isize)) }.is_err() {
        return Vec::new();
    }
    // Windows leaves this one out of that list. It is always on top.
    let mut questions: Vec<HWND> = Vec::new();
    // SAFETY: a plain question; the end is an error.
    while let Ok(h) = unsafe { FindWindowExW(None, questions.last().copied(), OPEN_WITH, None) } {
        if hwnds.contains(&h) || questions.contains(&h) {
            break;
        }
        questions.push(h);
    }
    hwnds.splice(0..0, questions);
    hwnds.into_iter().map(raw_window).collect()
}

pub fn class_name(h: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: buf is a valid out buffer; a stale handle yields 0 characters.
    let n = unsafe { GetClassNameW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// A window's title (only read to list the windows `--private NAME`
/// considered when none matched).
pub fn title(raw: isize) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: buf is a valid out buffer; a stale handle yields 0 characters.
    let n = unsafe { GetWindowTextW(hwnd(raw), &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// A Store app frame's child windows as (class, pid, hwnd); empty for any
/// other window (only the frame is ever re-attributed, see winlist::owner).
fn hosted(h: HWND, class: &str) -> Vec<(String, u32, isize)> {
    if class != winlist::FRAME_HOST_CLASS {
        return Vec::new();
    }
    children(h)
        .into_iter()
        .map(|c| (class_name(c), pid_of(c), c.0 as isize))
        .collect()
}

/// All windows inside this one.
pub fn children(h: HWND) -> Vec<HWND> {
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: the callback only pushes into `all`, which outlives the call.
    let _ = unsafe { EnumChildWindows(Some(h), Some(collect), LPARAM(&mut all as *mut Vec<HWND> as isize)) };
    all
}

/// The app process a top-level window belongs to, and the window UI
/// Automation starts from (a Store app's CoreWindow, else the window).
pub fn owner_of(h: HWND) -> (u32, isize) {
    let class = class_name(h);
    let pid = pid_of(h);
    let raw = RawWindow {
        hwnd: h.0 as isize,
        pid,
        hosted: hosted(h, &class),
        frame_host: frame_host(pid, &class),
        class,
        ..Default::default()
    };
    winlist::owner(&raw)
}

/// The window's process is ApplicationFrameHost.exe; only asked for windows
/// of the Store frame class (an image path read per frame, not per window).
fn frame_host(pid: u32, class: &str) -> bool {
    class == winlist::FRAME_HOST_CLASS && image_path(pid).is_some_and(|p| winlist::is_frame_host_image(&p))
}

fn raw_window(h: HWND) -> RawWindow {
    // SAFETY: read-only queries on a window handle; a stale handle fails harmlessly.
    unsafe {
        let mut cloaked = 0u32;
        let cloaked =
            DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, 4).is_ok() && cloaked != 0;
        let mut r = RECT::default();
        if DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut RECT as *mut c_void,
            size_of::<RECT>() as u32,
        )
        .is_err()
        {
            let _ = GetWindowRect(h, &mut r);
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let class = class_name(h);
        let pid = pid_of(h);
        RawWindow {
            hwnd: h.0 as isize,
            pid,
            hosted: hosted(h, &class),
            frame_host: frame_host(pid, &class),
            class,
            visible: IsWindowVisible(h).as_bool(),
            cloaked,
            iconic: IsIconic(h).as_bool(),
            tool: ex & WS_EX_TOOLWINDOW.0 != 0 && ex & WS_EX_APPWINDOW.0 == 0,
            bounds: [r.left, r.top, r.right, r.bottom],
            see_through: ex & (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) != 0,
            excluded_from_capture: {
                let mut affinity = 0u32;
                // An unreadable affinity counts as excluded: it never covers a vault.
                GetWindowDisplayAffinity(h, &mut affinity).is_err() || affinity != 0
            },
        }
    }
}

/// The one window of an app that is used, when it has several.
struct One {
    window: isize,
    pid: u32,
    path: Option<String>,
    class: String,
    /// Those there were then, also of another process of that app.
    others: Vec<isize>,
}

static ONE: Mutex<Option<One>> = Mutex::new(None);

/// Leave the other windows of its app out of `windows` from now on. None: use all.
pub fn use_only(window: Option<(isize, Vec<isize>)>) {
    *ONE.lock().unwrap_or_else(PoisonError::into_inner) = window.map(|(window, others)| {
        let pid = pid_of(hwnd(window));
        One {
            window,
            pid,
            path: image_path(pid),
            class: class_name(hwnd(window)),
            others,
        }
    });
}

/// The window under a point, once it is one of these. The orb covers the
/// middle of the screen while the pointer is on it, and lets go when told of
/// a step; it paints 17 times a second at rest.
pub fn wait_under(x: i32, y: i32, is_one: impl Fn(HWND) -> bool) -> Option<HWND> {
    let until = Instant::now() + Duration::from_millis(400);
    loop {
        // SAFETY: a plain question about a place.
        let h = unsafe { WindowFromPoint(POINT { x, y }) };
        if is_one(h) {
            return Some(h);
        }
        if Instant::now() > until {
            return None;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Whether this window, or the one it is in or belongs to, is not to be used.
pub fn is_aside(h: HWND) -> bool {
    let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    one.as_ref().is_some_and(|one| is_beside(one, h))
}

fn is_beside(one: &One, h: HWND) -> bool {
    // SAFETY: a plain query; null for a stale handle.
    let mut top = unsafe { GetAncestor(h, GA_ROOT) };
    // Owner by owner: GA_ROOTOWNER stops at a dialog without WS_POPUP, as WPF makes them.
    for _ in 0..16 {
        if top.0 as isize == one.window {
            return false;
        }
        if one.others.contains(&(top.0 as isize)) {
            return true;
        }
        match owner(top) {
            Some(owner) => top = owner,
            None => break,
        }
    }
    // One that opened since then.
    // shortcut: the lists of web pages in older Chromium, as in some desktop apps, do
    // not say whose they are; let those through when someone needs them.
    let pid = pid_of(top);
    // The path takes a while to get, and this is asked for every open window.
    pid == one.pid || class_name(top) == one.class && one.path.is_some() && image_path(pid) == one.path
}

/// The window that this one was opened for.
fn owner(h: HWND) -> Option<HWND> {
    // SAFETY: plain queries with a valid out pointer; none or a stale handle is an error.
    unsafe {
        if let Ok(owner) = GetWindow(h, GW_OWNER) {
            return Some(owner);
        }
        let mut now = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetGUIThreadInfo(GetWindowThreadProcessId(h, None), &mut now).ok()?;
        // Classic menus and lists have no owner, but only one of them can be open.
        let of = match class_name(h).as_str() {
            "#32768" => now.hwndMenuOwner,
            "ComboLBox" => now.hwndFocus,
            _ => return None,
        };
        Some(GetAncestor(of, GA_ROOT)).filter(|o| !o.is_invalid() && *o != h)
    }
}

/// Visible top-level windows with their app instance, topmost first.
pub fn all_windows() -> Vec<(isize, WindowInfo)> {
    winlist::window_infos(&raw_windows(), &start_time)
}

/// Those that may be used: `all_windows` without the ones set aside.
pub fn windows() -> Vec<(isize, WindowInfo)> {
    let mut all = all_windows();
    all.retain(|(h, _)| !is_aside(hwnd(*h)));
    all
}

/// Whether another window owns this one, as an app's window owns its dialogs.
pub fn is_owned(h: HWND) -> bool {
    // SAFETY: a plain question about a window handle; none or a stale one is an error.
    unsafe { GetWindow(h, GW_OWNER) }.is_ok_and(|o| !o.is_invalid())
}

/// On-screen password manager windows, `[x, y, w, h]` (winlist::password_manager_rects).
pub fn password_manager_windows() -> Vec<[f64; 4]> {
    let seen = std::cell::RefCell::new(std::collections::HashMap::new());
    let exe = |pid: u32| seen.borrow_mut().entry(pid).or_insert_with(|| image_path(pid)).clone();
    winlist::password_manager_rects(&raw_windows(), &exe, &title)
}

/// The real process probe for the frame guard.
pub struct WinProbe;

impl ProcessProbe for WinProbe {
    fn start_time(&self, pid: u32) -> Option<u64> {
        start_time(pid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DestroyWindow, EndMenu, MF_STRING, SetTimer, TPM_LEFTALIGN,
        TrackPopupMenu, WS_CAPTION, WS_POPUP,
    };
    use windows::core::{HSTRING, w};

    #[test]
    fn a_window_that_opens_later_is_left_out_unless_it_belongs_to_the_chosen_one() {
        // Never shown: only their handles count here.
        // SAFETY: plain calls; the windows are closed at the end by this same thread.
        let open = |title: &str, style, owner: Option<HWND>| unsafe {
            CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                &HSTRING::from(title),
                style,
                0,
                0,
                9,
                9,
                owner,
                None,
                None,
                None,
            )
            .unwrap()
        };
        let chosen = open("chosen", WS_POPUP, None);
        let one = One {
            window: chosen.0 as isize,
            pid: std::process::id(),
            path: None,
            class: String::new(),
            others: Vec::new(),
        };
        let later = [
            open("", WS_POPUP, Some(chosen)),
            open("a dialog", WS_CAPTION, Some(chosen)),
            open("other", WS_POPUP, None),
            open("", WS_POPUP, None),
        ];
        assert_eq!(later.map(|h| is_beside(&one, h)), [false, false, true, true]);
        assert!(!is_beside(&one, chosen));
        for h in later.into_iter().chain([chosen]) {
            // SAFETY: see above.
            unsafe { DestroyWindow(h) }.unwrap();
        }
    }

    /// Shows a small menu for a moment: `cargo test -p spacelaunch-windows -- --ignored classic_menu`.
    #[test]
    #[ignore = "opens a menu on the screen"]
    fn a_classic_menu_counts_for_the_window_that_opened_it() {
        // SAFETY: plain calls; the windows and the menu are closed by this same thread.
        unsafe {
            let open = || {
                let (class, none) = (w!("STATIC"), Default::default());
                CreateWindowExW(none, class, None, WS_POPUP, 0, 0, 9, 9, None, None, None, None).unwrap()
            };
            let (chosen, other) = (open(), open());
            let pid = std::process::id();
            let look = std::thread::spawn(move || {
                let started = std::time::Instant::now();
                loop {
                    let menu =
                        |h: &HWND| pid_of(*h) == pid && class_name(*h) == "#32768" && IsWindowVisible(*h).as_bool();
                    let mut all: Vec<HWND> = Vec::new();
                    let _ = EnumWindows(Some(collect), LPARAM(&raw mut all as isize));
                    if let Some(menu) = all.into_iter().find(menu) {
                        break Some(owner(menu).map(|h| h.0 as isize));
                    }
                    if started.elapsed().as_secs() > 5 {
                        break None;
                    }
                }
            });
            let menu = CreatePopupMenu().unwrap();
            AppendMenuW(menu, MF_STRING, 1, w!("test")).unwrap();
            SetTimer(Some(chosen), 1, 700, Some(close_menu));
            let _ = TrackPopupMenu(menu, TPM_LEFTALIGN, 9, 9, None, chosen, None);
            let of = look.join().unwrap();
            for h in [chosen, other] {
                DestroyWindow(h).unwrap();
            }
            assert_eq!(of, Some(Some(chosen.0 as isize)));
        }
    }

    unsafe extern "system" fn close_menu(_: HWND, _: u32, _: usize, _: u32) {
        // SAFETY: a plain call.
        let _ = unsafe { EndMenu() };
    }

    #[test]
    fn a_live_process_has_a_stable_start_time_and_an_exited_one_has_none() {
        let me = std::process::id();
        let t = start_time(me).expect("own start time");
        assert_eq!(start_time(me), Some(t), "the same instance answers the same time");
        assert!(image_path(me).unwrap().to_ascii_lowercase().ends_with(".exe"));

        let mut child = std::process::Command::new("cmd")
            .args(["/C", "exit 0"])
            .spawn()
            .unwrap();
        let pid = child.id();
        child.wait().unwrap();
        // `child` still holds its handle, so the pid cannot be reused yet:
        // the exited process must answer None anyway. (From public #75.)
        assert_eq!(start_time(pid), None);
        assert_eq!(start_time(0), None);
    }

    #[test]
    fn an_ordinary_window_is_its_own_owner() {
        for w in raw_windows()
            .into_iter()
            .filter(|w| w.class != winlist::FRAME_HOST_CLASS)
            .take(20)
        {
            let owner = owner_of(hwnd(w.hwnd));
            // Other programs close windows meanwhile.
            if pid_of(hwnd(w.hwnd)) == w.pid {
                assert_eq!(owner, (w.pid, w.hwnd));
            }
        }
    }
}
