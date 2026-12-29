use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use spacelaunch_client_core::privacy::{TargetBinding, WindowInfo, is_password_manager};
use spacelaunch_windows::keys::EXTRA_INFO;
use spacelaunch_windows::uia::control;
use spacelaunch_windows::win::{self, monitor::Monitor, probe};
use spacelaunch_windows::winlist;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows::Win32::UI::Controls::{
    CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, HSYNTHETICPOINTERDEVICE, POINTER_FEEDBACK_NONE,
    POINTER_TYPE_INFO,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetLastInputInfo, INPUT, INPUT_0, INPUT_MOUSE, LASTINPUTINFO, MOUSE_EVENT_FLAGS,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK,
    MOUSEINPUT, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_LBUTTON, VK_LWIN, VK_MENU, VK_RBUTTON, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Input::Pointer::{
    InjectSyntheticPointerInput, POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT, POINTER_FLAG_INRANGE, POINTER_FLAG_UP,
    POINTER_FLAG_UPDATE, POINTER_FLAGS, POINTER_INFO, POINTER_PEN_INFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, FindWindowW, GA_ROOT, GWL_EXSTYLE, GetAncestor, GetClassNameW, GetCursorPos,
    GetForegroundWindow, GetSystemMetrics, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowThreadProcessId,
    HWND_NOTOPMOST, HWND_TOPMOST, IDOK, IsIconic, IsWindow, MB_DEFBUTTON2, MB_ICONQUESTION, MB_OKCANCEL,
    MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW, PEN_MASK_PRESSURE, PT_PEN, PostMessageW, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_RESTORE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SetForegroundWindow, SetWindowPos, ShowWindowAsync, WM_CLOSE, WS_EX_TOPMOST, WindowFromPoint,
};
use windows::core::{HSTRING, w};

use super::settings_pages::{PAGES, START};
pub use win::ax::Bar;

use super::{ASK_SECONDS, Chosen, Opened};
use crate::draw::Stroke;
use crate::hand::is_browser;
use crate::until::{Kind, Sign, Window};

pub const NAME: &str = "windows";
pub const STOP_HINT: &str = "Press Esc twice at any time to stop it.";

pub fn init() -> Result<(), String> {
    win::init()
}

/// A process and all it starts. Dropping this ends them, also when we crash.
pub struct Family {
    _job: OwnedHandle,
}

impl Family {
    pub fn of(child: &Child) -> Result<Family, String> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // An AI the user had started in its own window stays.
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        // SAFETY: the job handle is new and owned here, the child's is open, and
        // the size is that of the structure passed.
        unsafe {
            let job = CreateJobObjectW(None, None).map_err(|e| e.to_string())?;
            let family = Family {
                _job: OwnedHandle::from_raw_handle(job.0),
            };
            let size = size_of_val(&limits) as u32;
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size)
                .and_then(|()| AssignProcessToJobObject(job, HANDLE(child.as_raw_handle())))
                .map_err(|e| e.to_string())?;
            Ok(family)
        }
    }
}

pub(super) fn short_name(path: &str) -> String {
    let file = path.rsplit('\\').next().unwrap_or(path);
    let bare = file.strip_suffix(".exe").or_else(|| file.strip_suffix(".EXE"));
    bare.unwrap_or(file).to_string()
}

/// The app a window belongs to, by the name `apps` gives it.
pub fn app_of(window: isize) -> Option<String> {
    let windows = probe::all_windows();
    let (_, w) = windows.iter().find(|(h, _)| *h == window)?;
    let path = probe::image_path(w.owner.pid)?;
    (!is_password_manager(&path, "")).then(|| short_name(&path))
}

/// Whether to keep what the user asks there. Not in a password manager or a private window.
pub fn may_note(window: isize) -> bool {
    app_of(window).is_some_and(|app| !is_browser(&app) || !is_private(window, &probe::title(window)))
}

/// Their text is not among their controls.
const TERMINALS: [&str; 3] = ["CASCADIA_HOSTING_WINDOW_CLASS", "ConsoleWindowClass", "mintty"];

/// What this window shows of being at work. None: it is closed.
pub fn signs(window: isize) -> Result<Option<Window>, String> {
    let windows = probe::all_windows();
    let Some((_, w)) = windows.iter().find(|(h, _)| *h == window) else {
        return Ok(None);
    };
    let Some(app) = app_of(window) else {
        return Ok(None);
    };
    if app.eq_ignore_ascii_case("ApplicationFrameHost") {
        return Err("it is minimized".into());
    }
    if TERMINALS.contains(&&*probe::class_name(probe::hwnd(window))) {
        return Err("I cannot read what a terminal shows".into());
    }
    let found = win::ax::signs(probe::hwnd(window))?;
    let signs = found.into_iter().map(|(kind, name, value, most)| Sign {
        kind: match kind {
            control::BUTTON => Kind::Button,
            control::PROGRESS_BAR => Kind::Bar((most > 0.0).then_some(value / most)),
            _ => Kind::Text,
        },
        name,
    });
    Ok(Some(Window {
        owner: w.owner,
        title: probe::title(window),
        signs: signs.collect(),
    }))
}

fn has_title(h: isize) -> bool {
    // SAFETY: a plain question about a window handle.
    unsafe { GetWindowTextLengthW(HWND(h as *mut _)) > 0 }
}

/// Whether one of Office's own dialogs, such as Excel's "Go To", has the
/// keyboard. No program can read what is in them.
pub fn is_unreadable() -> bool {
    let mut name = [0u16; 32];
    // SAFETY: the buffer is ours and outlives the call.
    let n = unsafe { GetClassNameW(GetForegroundWindow(), &mut name) };
    String::from_utf16_lossy(&name[..n.max(0) as usize]).starts_with("bosa_sdm")
}

/// Whether the user is in this app right now.
pub fn is_front(app: &str) -> bool {
    // SAFETY: only asks which window is in front.
    let front = unsafe { GetForegroundWindow() };
    app_of(front.0 as isize).is_some_and(|a| a.eq_ignore_ascii_case(app))
}

/// See `Bar`; of the app's topmost window.
pub fn bar(app: &str) -> Option<Bar> {
    let owner = target(app).ok()?;
    let windows = probe::windows();
    let (h, _) = windows
        .iter()
        .find(|(h, w)| w.on_screen && w.owner == owner && has_title(*h))?;
    Bar::of(probe::hwnd(*h))
}

/// The title of the app's topmost window. For the user's eyes only: it can hold private text.
pub fn title(app: &str) -> Option<String> {
    let owner = target(app).ok()?;
    let windows = probe::windows();
    let (h, _) = windows.iter().find(|(_, w)| w.on_screen && w.owner == owner)?;
    Some(probe::title(*h)).filter(|t| !t.trim().is_empty())
}

/// The app's windows and their titles, the topmost first, also those set aside. No private ones.
pub fn windows_of(app: &str) -> Vec<(isize, String)> {
    let mut all = all_windows_of(app);
    all.retain(|(h, t)| !is_browser(app) || !is_private(*h, t));
    all
}

/// Whether this is a browser with a private window open. One program can have both
/// kinds, and a step does not tell which it was done in.
pub fn has_private(app: &str) -> bool {
    if !is_browser(app) {
        return false;
    }
    let all = all_windows_of(app);
    // Closed, or not found: nothing is known then.
    all.is_empty() || all.iter().any(|(h, title)| browser_window(*h, title) == Shows::Private)
}

/// What a browser window is.
#[derive(PartialEq)]
pub(super) enum Shows {
    Private,
    /// It does not say that it is private, but it is new.
    Unsure,
    Plain,
}

pub(super) fn browser_window(h: isize, title: &str) -> Shows {
    // Asking takes a while, and a window never changes its kind. A new one can still
    // be without the name that tells, so it has to say so twice, some seconds apart.
    static PLAIN: Mutex<Vec<(isize, Instant, bool)>> = Mutex::new(vec![]);
    let Ok(mut plain) = PLAIN.lock() else {
        return Shows::Private;
    };
    // One list for all browsers, so only what is closed goes.
    // SAFETY: a plain question about a window handle.
    plain.retain(|(h, ..)| unsafe { IsWindow(Some(HWND(*h as *mut _))) }.as_bool());
    let known = plain.iter_mut().find(|(p, ..)| *p == h);
    if known.as_ref().is_some_and(|(_, _, sure)| *sure) && !says_private(title) {
        return Shows::Plain;
    }
    if is_private(h, title) {
        return Shows::Private;
    }
    match known {
        Some((_, since, sure)) => *sure = since.elapsed() > Duration::from_secs(5),
        None => plain.push((h, Instant::now(), false)),
    }
    Shows::Unsure
}

fn all_windows_of(app: &str) -> Vec<(isize, String)> {
    let app = app.to_lowercase();
    let app = app.trim_end_matches(".exe");
    let all = probe::all_windows().into_iter();
    let own = all.filter(|(h, w)| {
        // SAFETY: a plain question about a window handle.
        let is_open = w.on_screen || unsafe { IsIconic(HWND(*h as *mut _)) }.as_bool();
        is_open && has_title(*h) && app_of(*h).is_some_and(|a| a.eq_ignore_ascii_case(app))
    });
    own.map(|(h, _)| (h, probe::title(h))).collect()
}

/// How browsers mark a private window in its title or its name.
/// shortcut: in English only; add other languages when someone needs them.
const PRIVATE: [&str; 4] = ["InPrivate", "(Incognito)", "Private Browsing", "(Private)"];

/// All its windows are private. A page about it can have the name elsewhere in its title.
const TOR: &str = "Tor Browser";

pub(super) fn says_private(name: &str) -> bool {
    PRIVATE.iter().any(|p| name.contains(p)) || name.ends_with(TOR)
}

fn is_private(window: isize, title: &str) -> bool {
    // Chrome says it only to those who ask what is in the window. No answer counts as private.
    says_private(title)
        || win::ax::names(probe::hwnd(window)).is_none_or(|n| n.is_empty() || n.iter().any(|n| says_private(n)))
}

/// Windows Explorer's folders and the desktop.
pub(super) const FILES: [&str; 4] = ["CabinetWClass", "ExploreWClass", "Progman", "WorkerW"];

/// The app at this place on the screen, and which of its controls is there.
/// Never one of a password manager, a private browser window or of our own.
pub fn under(at: [f32; 2]) -> Option<(String, String)> {
    let point = POINT {
        x: at[0] as i32,
        y: at[1] as i32,
    };
    // SAFETY: plain questions about a place and a window handle.
    let window = unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) };
    let (pid, _) = probe::owner_of(window);
    let path = probe::image_path(pid).filter(|_| pid != std::process::id())?;
    // The taskbar and its previews name the windows of all apps.
    let is_shell = short_name(&path).eq_ignore_ascii_case("explorer") && !FILES.contains(&&*probe::class_name(window));
    let title = probe::title(window.0 as isize);
    if is_shell || is_password_manager(&path, &title) || is_private(window.0 as isize, &title) {
        return None;
    }
    Some((short_name(&path), win::ax::under(point, pid)?))
}

/// Use one window of the app until this is called again: the one with `part`
/// in its title, else for a browser the one in front, as its windows are often
/// about different things.
pub fn choose(app: &str, part: Option<&str>) -> Chosen {
    if part.is_none() && !is_browser(app) {
        probe::use_only(None);
        return Chosen::default();
    }
    let mut own: Vec<(isize, String, bool)> = Vec::new();
    let mut aside = Vec::new();
    for (h, w) in probe::all_windows() {
        let title = probe::title(h);
        let path = probe::image_path(w.owner.pid).unwrap_or_default();
        let is_one = !title.trim().is_empty() && !probe::is_owned(probe::hwnd(h));
        if !is_one || !winlist::exe_matches(&path, app) || is_password_manager(&path, &title) {
            continue;
        }
        aside.push(h);
        // SAFETY: a plain question about a window handle.
        let is_minimized = !w.on_screen && unsafe { IsIconic(probe::hwnd(h)) }.as_bool();
        // The others are on another desktop.
        if w.on_screen || is_minimized {
            own.push((h, title, w.on_screen));
        }
    }
    let named = part.and_then(|part| {
        let part = part.to_lowercase();
        own.iter()
            .position(|(_, title, _)| title.trim().to_lowercase() == part)
            .or_else(|| {
                own.iter()
                    .position(|(_, title, _)| title.to_lowercase().contains(&part))
            })
    });
    // Not the foreground window: a request can have waited, and the user gone elsewhere.
    let first = |is: &dyn Fn(isize) -> bool| own.iter().position(|(h, _, on_screen)| *on_screen && is(*h));
    let one = named.or_else(|| first(&|h| !floats(h))).or_else(|| first(&|_| true));
    // They can all be minimized.
    let one = one.or_else(|| (!own.is_empty()).then_some(0));
    let Some((window, title, _)) = one.map(|i| own.remove(i)) else {
        probe::use_only(None);
        return Chosen::default();
    };
    aside.retain(|h| *h != window);
    probe::use_only(Some((window, aside)));
    own.retain(|(h, title, _)| !is_private(*h, title));
    Chosen {
        window: Some(window),
        process: Some(probe::pid_of(probe::hwnd(window))),
        title: Some(title),
        others: own.into_iter().map(|(_, title, _)| title).collect(),
        is_missing: part.is_some() && named.is_none(),
    }
}

/// Whether another window of the app is in front of the one chosen by now.
pub fn is_elsewhere(app: &str, chosen: isize) -> bool {
    // Not the foreground window: that can be the orb.
    let of_app = |w: &WindowInfo| probe::image_path(w.owner.pid).is_some_and(|p| winlist::exe_matches(&p, app));
    let windows = probe::all_windows();
    let is_one = |h: isize| h == chosen || has_title(h) && !floats(h) && !probe::is_owned(probe::hwnd(h));
    let mut shown = windows.iter().filter(|(h, w)| w.on_screen && is_one(*h));
    shown.find(|(_, w)| of_app(w)).is_some_and(|(h, _)| *h != chosen)
}

/// Not a dialog, and nothing that stays on top.
fn is_main(h: isize) -> bool {
    !floats(h) && !probe::is_owned(probe::hwnd(h))
}

/// The topmost ordinary window.
fn front() -> Option<isize> {
    let mut all = probe::all_windows().into_iter();
    all.find(|(h, w)| w.on_screen && has_title(*h) && is_main(*h))
        .map(|(h, _)| h)
}

/// A small video that stays on top is not what the user means.
fn floats(h: isize) -> bool {
    // SAFETY: a plain question about a window handle.
    unsafe { GetWindowLongPtrW(probe::hwnd(h), GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 }
}

/// Executable names only: window titles can hold private text. Without a
/// title it is a helper that draws nothing for the user.
pub fn apps() -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for (_, w) in probe::all_windows()
        .iter()
        .filter(|(h, w)| w.on_screen && has_title(*h))
    {
        let Some(path) = probe::image_path(w.owner.pid) else {
            continue;
        };
        let name = short_name(&path);
        if !is_password_manager(&path, "") && !out.contains(&name) {
            out.push(name);
        }
    }
    Ok(out)
}

fn target(app: &str) -> Result<spacelaunch_client_core::privacy::TargetBinding, String> {
    winlist::find_target(&probe::windows(), app, &probe::image_path)
}

pub fn find(app: &str) -> Result<(), String> {
    target(app).map(|_| ()).or_else(|e| minimized(app).map(|_| ()).ok_or(e))
}

/// The app's topmost minimized window.
fn minimized(app: &str) -> Option<HWND> {
    probe::windows().into_iter().find_map(|(h, w)| {
        let h = HWND(h as *mut _);
        // SAFETY: a plain question about a window handle.
        let is = !w.on_screen && unsafe { IsIconic(h) }.as_bool();
        let path = is.then(|| probe::image_path(w.owner.pid)).flatten()?;
        (winlist::exe_matches(&path, app) && !is_password_manager(&path, "")).then_some(h)
    })
}

/// Bring the app to the front, out of the taskbar if it is minimized there.
pub fn show(app: &str) {
    let top = || {
        let owner = target(app).ok()?;
        let windows = probe::windows();
        let mut own = windows.iter().filter(|(_, w)| w.on_screen && w.owner == owner);
        // A tooltip or "press F11 to exit" lies on top, has no title, and swallows keys.
        let (h, _) = own.clone().find(|(h, _)| has_title(*h)).or_else(|| own.next())?;
        Some(HWND(*h as *mut _))
    };
    let window = top().or_else(|| {
        let h = minimized(app)?;
        // SAFETY: a plain call with a window handle.
        let _ = unsafe { ShowWindowAsync(h, SW_RESTORE) };
        let until = Instant::now() + Duration::from_secs(2);
        while top().is_none() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        // It is still opening up; a picture now would show it half way.
        std::thread::sleep(Duration::from_millis(300));
        top()
    });
    let Some(h) = window else { return };
    // SAFETY: plain calls with a window handle.
    let front = || unsafe { GetForegroundWindow() == h || SetForegroundWindow(h).as_bool() };
    if !front() {
        // Windows only lets the program with the last input do this. A mouse move by nothing is one.
        let nudge = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: MOUSEEVENTF_MOVE,
                    ..Default::default()
                },
            },
        };
        // SAFETY: one input of the size we name.
        unsafe { SendInput(&[nudge], size_of::<INPUT>() as i32) };
    }
    if !front() {
        // Windows did not let us give it the keyboard; it can still be seen.
        drop(Above::new(h));
    }
}

/// Bring our own open window with this title to the front. False: there is none.
pub fn raise(title: &str) -> bool {
    // SAFETY: plain calls; the handle is used at once, and a stale one only fails.
    unsafe {
        let Ok(h) = FindWindowW(None, &HSTRING::from(title)) else {
            return false;
        };
        let _ = ShowWindowAsync(h, SW_RESTORE);
        let _ = SetForegroundWindow(h);
    }
    true
}

/// How long nobody has used the mouse or the keyboard.
pub fn idle() -> Option<Duration> {
    let mut last = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `last` outlives the call and says its size.
    unsafe { GetLastInputInfo(&mut last) }.as_bool().then(|| {
        // SAFETY: a plain call. Both count in 32 bits and start over together.
        let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount() };
        Duration::from_millis(now.wrapping_sub(last.dwTime).into())
    })
}

/// Let the AI's program bring an app to the front: only the program the user
/// just used may, and that is the orb.
pub fn let_others_show() {
    // SAFETY: a plain call. Refused means `show` cannot give the keyboard.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

/// What the app of a process is called.
pub fn names(pid: u32) -> Vec<String> {
    probe::image_path(pid).into_iter().collect()
}

pub fn open(app: &str) -> Result<Opened, String> {
    let target = target(app)?;
    let backends = win::backends(Some(target), true)?;
    let monitor = Monitor::start()?;
    Ok(Opened {
        backends,
        target,
        monitor: Box::new(move || monitor.drain()),
        pen: Box::new(move |strokes, real, go_on| draw(target, strokes, real, go_on)),
        holding: Box::new(|| {
            // SAFETY: only reads key state.
            let down = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) < 0 };
            [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(down)
        }),
    })
}

/// Pixels between two reports of the pen, and the time between them.
const PEN_STEP: f64 = 6.0;
const PEN_PAUSE: Duration = Duration::from_millis(4);

/// A pen of our own, so the user keeps the mouse. Dropping it lifts the pen.
struct SyntheticPen(HSYNTHETICPOINTERDEVICE, (i64, i64));

impl SyntheticPen {
    fn new() -> Result<SyntheticPen, String> {
        // SAFETY: no pointers are passed; Drop destroys the device.
        let device = unsafe { CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_NONE) };
        Ok(SyntheticPen(device.map_err(|e| format!("no pen: {e}"))?, (0, 0)))
    }

    fn report(&mut self, at: (i64, i64), flags: POINTER_FLAGS) -> Result<(), String> {
        self.1 = at;
        // Pen places count from the corner of all monitors together, which is
        // not 0 0 when one stands left of or above the main one.
        // SAFETY: plain questions.
        let (left, top) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN)) };
        let place = POINT {
            x: at.0 as i32 - left,
            y: at.1 as i32 - top,
        };
        let mut info = POINTER_TYPE_INFO {
            r#type: PT_PEN,
            ..Default::default()
        };
        info.Anonymous.penInfo = POINTER_PEN_INFO {
            pointerInfo: POINTER_INFO {
                pointerType: PT_PEN,
                pointerFlags: flags,
                ptPixelLocation: place,
                ..Default::default()
            },
            penMask: PEN_MASK_PRESSURE,
            pressure: 512,
            ..Default::default()
        };
        // SAFETY: the device is open until Drop, and the call copies `info`.
        unsafe { InjectSyntheticPointerInput(self.0, &[info]) }.map_err(|e| format!("the pen did not move: {e}"))
    }
}

impl Drop for SyntheticPen {
    fn drop(&mut self) {
        let _ = self.report(self.1, POINTER_FLAG_UP);
        // SAFETY: the device is ours and not used after this.
        unsafe { DestroySyntheticPointerDevice(self.0) };
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Touch {
    Down,
    Move,
    Up,
}

/// What draws.
trait Tip {
    fn go(&mut self, at: (i64, i64), touch: Touch) -> Result<(), String>;
}

impl Tip for SyntheticPen {
    fn go(&mut self, at: (i64, i64), touch: Touch) -> Result<(), String> {
        let touching = POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT;
        self.report(
            at,
            match touch {
                Touch::Down => touching | POINTER_FLAG_DOWN,
                Touch::Move => touching | POINTER_FLAG_UPDATE,
                Touch::Up => POINTER_FLAG_INRANGE | POINTER_FLAG_UP,
            },
        )
    }
}

/// A button of the mouse is down: what it holds would be dragged along.
fn is_held() -> bool {
    // SAFETY: only reads key state.
    [VK_LBUTTON, VK_RBUTTON]
        .iter()
        .any(|k| unsafe { GetAsyncKeyState(k.0.into()) } < 0)
}

/// The user's own mouse, for apps that take nothing else. It is theirs again
/// the moment they touch it.
struct RealMouse {
    at: Option<(i64, i64)>,
    down: bool,
    /// What the user had pressed by then.
    touched: u64,
}

impl RealMouse {
    fn take() -> Result<RealMouse, String> {
        Ok(RealMouse {
            at: None,
            down: false,
            touched: win::monitor::user_input_count(),
        })
    }

    fn is_ours(&self) -> bool {
        let (Some(at), Ok(now)) = (self.at, pointer()) else {
            return self.at.is_none();
        };
        is_near(now, at) && win::monitor::user_input_count() == self.touched
    }

    fn send(&mut self, at: (i64, i64), button: MOUSE_EVENT_FLAGS) -> Result<(), String> {
        // SAFETY: plain questions.
        let [left, top, width, height] = [
            SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN,
            SM_CXVIRTUALSCREEN,
            SM_CYVIRTUALSCREEN,
        ]
        .map(|m| unsafe { GetSystemMetrics(m) } as i64);
        // The middle of the pixel, in 65536ths of all monitors together.
        let part = |v: i64, from: i64, size: i64| (((v - from) * 2 + 1) * 32768 / size.max(1)) as i32;
        let event = |flags| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: part(at.0, left, width),
                    dy: part(at.1, top, height),
                    dwFlags: flags | MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                    dwExtraInfo: EXTRA_INFO,
                    ..Default::default()
                },
            },
        };
        // SAFETY: one input of the size we name.
        match unsafe { SendInput(&[event(button)], size_of::<INPUT>() as i32) } {
            1 => Ok(()),
            _ => Err("Windows did not let the mouse move".into()),
        }
    }
}

impl Tip for RealMouse {
    fn go(&mut self, at: (i64, i64), touch: Touch) -> Result<(), String> {
        if !self.is_ours() {
            return Err("the user took the mouse back; ask before you go on".into());
        }
        self.send(
            at,
            match touch {
                Touch::Down => MOUSEEVENTF_LEFTDOWN,
                Touch::Move => MOUSE_EVENT_FLAGS(0),
                Touch::Up => MOUSEEVENTF_LEFTUP,
            },
        )?;
        self.at = Some(at);
        self.down = touch == Touch::Down || self.down && touch == Touch::Move;
        // It has to be there before the next look at where it is.
        std::thread::sleep(PEN_PAUSE);
        Ok(())
    }
}

impl Drop for RealMouse {
    fn drop(&mut self) {
        if let (true, Some(at)) = (self.down, pointer().ok().or(self.at)) {
            let _ = self.send(at, MOUSEEVENTF_LEFTUP);
        }
    }
}

/// Further off, the user must have moved the mouse.
fn is_near(a: (i64, i64), b: (i64, i64)) -> bool {
    (a.0 - b.0).abs().max((a.1 - b.1).abs()) <= 4
}

fn pointer() -> Result<(i64, i64), String> {
    let mut p = POINT::default();
    // SAFETY: `p` outlives the call.
    unsafe { GetCursorPos(&mut p) }.map_err(|e| format!("no mouse: {e}"))?;
    Ok((p.x as i64, p.y as i64))
}

/// Keeps a window above the others until it is dropped.
struct Above(HWND);

impl Above {
    /// None when the user already keeps it there, which has to stay so.
    fn new(h: HWND) -> Option<Above> {
        // SAFETY: a plain question about a window handle.
        let style = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32;
        let above = (style & WS_EX_TOPMOST.0 == 0).then_some(Above(h))?;
        above.set(HWND_TOPMOST);
        Some(above)
    }

    fn set(&self, place: HWND) {
        // SAFETY: a plain call with a window handle; a window that is gone is an error we do not need.
        let _ = unsafe {
            SetWindowPos(
                self.0,
                Some(place),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        };
    }
}

impl Drop for Above {
    fn drop(&mut self) {
        self.set(HWND_NOTOPMOST);
    }
}

const COVERED: &str = "another window is in front of the place to draw on";

/// A pen draws on whatever is at its place, so the app is put on top first,
/// and every point has to be on it.
fn draw(
    target: TargetBinding,
    strokes: &[Stroke],
    real: bool,
    go_on: &mut dyn FnMut() -> Result<(), String>,
) -> Result<(), String> {
    let windows = probe::windows();
    let (h, _) = (windows.iter().find(|(_, w)| w.on_screen && w.owner == target)).ok_or("the app has no window")?;
    let _above = Above::new(HWND(*h as *mut _));
    std::thread::sleep(Duration::from_millis(100));
    let on_app = |&(x, y): &(i64, i64)| {
        let is_app = |h| {
            let mut pid = 0;
            // SAFETY: a plain question; `pid` outlives the call.
            unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
            pid == target.pid && !probe::is_aside(h)
        };
        probe::wait_under(x as i32, y as i32, is_app).is_some()
    };
    let home = pointer().ok();
    let mut pen: Box<dyn Tip> = match real {
        true => Box::new(RealMouse::take()?),
        false => Box::new(SyntheticPen::new()?),
    };
    for (i, stroke) in strokes.iter().enumerate() {
        go_on()?;
        if !stroke.iter().all(on_app) {
            return Err(COVERED.into());
        }
        pen.go(stroke[0], Touch::Down)?;
        if i == 0 {
            // Word takes this long to start a shape, and would miss what comes before.
            std::thread::sleep(Duration::from_millis(300));
        }
        for pair in stroke.windows(2) {
            let ((x, y), (to_x, to_y)) = (pair[0], pair[1]);
            let (dx, dy) = ((to_x - x) as f64, (to_y - y) as f64);
            let steps = (dx.hypot(dy) / PEN_STEP).ceil().max(1.0);
            for i in 1..=steps as i64 {
                let part = i as f64 / steps;
                std::thread::sleep(PEN_PAUSE);
                let at = (x + (dx * part).round() as i64, y + (dy * part).round() as i64);
                // Another window can lie between two points; what has the pen lifts it when dropped.
                if !on_app(&at) {
                    return Err(COVERED.into());
                }
                pen.go(at, Touch::Move)?;
                go_on()?;
            }
        }
        pen.go(stroke[stroke.len() - 1], Touch::Up)?;
        std::thread::sleep(PEN_PAUSE);
    }
    drop(pen);
    // The pointer follows a pen too, a moment later. Unless the user has it by
    // then, it goes back; left there, it would look like something drawn.
    if let (Some(home), Some(end)) = (home, strokes.last().and_then(|s| s.last())) {
        let until = Instant::now() + Duration::from_secs(1);
        while !pointer().is_ok_and(|now| is_near(now, *end)) && Instant::now() < until {
            std::thread::sleep(PEN_PAUSE);
        }
        // Chromium takes each message it is sent for one of the pen's, and ignores the
        // clicks and scrolls among them, until a mouse really moves over it.
        if pointer().is_ok_and(|now| is_near(now, *end) || is_near(now, home)) && !is_held() {
            let mut mouse = RealMouse::take()?;
            for at in [(end.0 - 1, end.1), home] {
                // What is drawn stays drawn, also when the user has the mouse or the PC is locked.
                if mouse.go(at, Touch::Move).is_err() {
                    break;
                }
                std::thread::sleep(PEN_PAUSE * 8);
            }
        }
    }
    Ok(())
}

/// OK/Cancel, not Yes/No: a stray "y" typed as the box opens must not agree.
pub fn ask(question: &str) -> bool {
    let title = HSTRING::from(format!("SpaceLaunch ({})", std::process::id()));
    let (answered, timeout) = mpsc::channel::<()>();
    let box_title = title.clone();
    let closer = std::thread::spawn(move || {
        if timeout.recv_timeout(Duration::from_secs(ASK_SECONDS)) == Err(mpsc::RecvTimeoutError::Timeout) {
            // SAFETY: closes our own message box, found by its unique title.
            unsafe {
                if let Ok(h) = FindWindowW(w!("#32770"), &box_title) {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
        }
    });
    let style = MB_OKCANCEL | MB_DEFBUTTON2 | MB_ICONQUESTION | MB_TOPMOST | MB_SETFOREGROUND;
    // SAFETY: a modal box with no owner; both strings outlive the call.
    let yes = unsafe { MessageBoxW(None, &HSTRING::from(question), &title, style) } == IDOK;
    drop(answered);
    let _ = closer.join();
    yes
}

fn windows_dir() -> PathBuf {
    std::env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from)
}

/// The apps in the Start menu and the pages of Settings, as name and system id.
pub fn installed() -> Result<Vec<(String, String)>, String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const LIST: &str = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; Get-StartApps | ForEach-Object { $_.Name + [char]9 + $_.AppID }";
    let out = Command::new(windows_dir().join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-Command", LIST])
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("cannot list the installed apps: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let app = |l: &str| l.split_once('\t').map(|(name, id)| (name.into(), id.trim().into()));
    let page = |(name, page): &(&str, &str)| (format!("{name} settings"), format!("{START}{page}"));
    Ok(text.lines().filter_map(app).chain(PAGES.iter().map(page)).collect())
}

/// What makes this browser open a page in a private window.
fn private_option(browser: &str) -> &'static str {
    match browser.to_lowercase().trim_end_matches(".exe") {
        "msedge" => "--inprivate",
        "opera" => "--private",
        "firefox" | "zen" | "librewolf" | "waterfox" | "floorp" => "-private-window",
        _ => "--incognito",
    }
}

/// Open an address or a folder, a page in this browser when it is one.
/// `window`: the one in use.
pub fn visit(address: &str, app: Option<&str>, window: Option<isize>) -> Result<(), String> {
    let is_page = address.starts_with("https:");
    let is_it = |h: isize, a: &str| app_of(h).is_some_and(|o| o.eq_ignore_ascii_case(a.trim_end_matches(".exe")));
    // A private window the user is in comes first: the one in use can be left from an earlier request.
    let is_mine = |h: &isize| app_of(*h).is_some_and(|a| is_browser(&a)) && is_private(*h, &probe::title(*h));
    let own = |a: &str| {
        let all: Vec<_> = all_windows_of(a).into_iter().map(|(h, _)| h).collect();
        window
            .filter(|h| is_it(*h, a))
            .or_else(|| all.iter().copied().find(|h| is_main(*h)))
            .or(all.first().copied())
    };
    let browser = app.filter(|a| is_page && is_browser(a));
    let from = front().filter(|h| is_page && is_mine(h)).or_else(|| own(browser?));
    let private = from.is_some_and(|h| is_private(h, &probe::title(h)));
    let path = from.and_then(|h| probe::image_path(probe::pid_of(probe::hwnd(h))));
    if path.is_some() && from.is_some_and(|h| probe::title(h).ends_with(TOR)) {
        return Err("Tor Browser does not let other programs open a page. Press ctrl+t and type the address".into());
    }
    // Without it the page, and what was searched for, lands in the normal window and its history.
    let private = path
        .as_deref()
        .filter(|_| private)
        .map(|p| private_option(&short_name(p)));
    Command::new(path.map_or_else(|| windows_dir().join("explorer.exe"), Into::into))
        .args(private)
        .arg(address)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Start an app by an id that `installed` gave.
pub fn launch(id: &str) -> Result<(), String> {
    let address = match id.starts_with(START) {
        true => id.to_string(),
        false => format!(r"shell:AppsFolder\{id}"),
    };
    Command::new(windows_dir().join("explorer.exe"))
        .arg(address)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_does_not_answer_counts_as_private() {
        assert!(is_private(0, "Bank"));
    }

    #[test]
    fn a_page_about_tor_is_not_private() {
        assert!(says_private("Tides \u{2014} Tor Browser"));
        assert!(!says_private("Download Tor Browser - Google Chrome"));
    }

    #[test]
    fn a_page_from_a_private_window_stays_private() {
        for (browser, option) in [
            ("chrome", "--incognito"),
            ("MSEDGE.EXE", "--inprivate"),
            ("zen", "-private-window"),
        ] {
            assert_eq!(private_option(browser), option);
        }
    }

    #[test]
    fn an_app_has_one_name_however_its_file_is_written() {
        for (path, name) in [
            (r"C:\Office16\EXCEL.EXE", "EXCEL"),
            (r"C:\Edge\msedge.exe", "msedge"),
            ("tool", "tool"),
        ] {
            assert_eq!(short_name(path), name);
        }
    }
}
