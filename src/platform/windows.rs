use std::sync::mpsc;
use std::time::Duration;

use freefall_client_core::privacy::is_password_manager;
use freefall_windows::win::{self, monitor::Monitor, probe};
use freefall_windows::winlist;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IDOK, MB_DEFBUTTON2, MB_ICONQUESTION, MB_OKCANCEL, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW,
    PostMessageW, WM_CLOSE,
};
use windows::core::{HSTRING, w};

use super::{ASK_SECONDS, Opened};

pub const NAME: &str = "windows";
pub const STOP_HINT: &str = "Press Esc twice at any time to stop it.";

pub fn init() -> Result<(), String> {
    win::init()
}

/// Executable names only: window titles can hold private text.
pub fn apps() -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for (_, w) in probe::windows().iter().filter(|(_, w)| w.on_screen) {
        let Some(path) = probe::image_path(w.owner.pid) else {
            continue;
        };
        let file = path.rsplit('\\').next().unwrap_or(&path);
        let name = file.strip_suffix(".exe").unwrap_or(file).to_string();
        if !is_password_manager(&path, "") && !out.contains(&name) {
            out.push(name);
        }
    }
    Ok(out)
}

fn target(app: &str) -> Result<freefall_client_core::privacy::TargetBinding, String> {
    winlist::find_target(&probe::windows(), app, &probe::image_path)
}

pub fn find(app: &str) -> Result<(), String> {
    target(app).map(|_| ())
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
    })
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
