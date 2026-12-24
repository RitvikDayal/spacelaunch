use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use freefall_client_core::privacy::is_password_manager;
use freefall_windows::win::{self, monitor::Monitor, probe};
use freefall_windows::winlist;
use windows::Win32::Foundation::{HANDLE, LPARAM, WPARAM};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
};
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

fn short_name(path: &str) -> String {
    let file = path.rsplit('\\').next().unwrap_or(path);
    file.strip_suffix(".exe").unwrap_or(file).to_string()
}

/// The app a window belongs to, by the name `apps` gives it.
pub fn app_of(window: isize) -> Option<String> {
    let windows = probe::windows();
    let (_, w) = windows.iter().find(|(h, _)| *h == window)?;
    let path = probe::image_path(w.owner.pid)?;
    (!is_password_manager(&path, "")).then(|| short_name(&path))
}

/// The title of the app's topmost window. For the user's eyes only: it can hold private text.
pub fn title(app: &str) -> Option<String> {
    let owner = target(app).ok()?;
    let windows = probe::windows();
    let (h, _) = windows.iter().find(|(_, w)| w.on_screen && w.owner == owner)?;
    Some(probe::title(*h)).filter(|t| !t.trim().is_empty())
}

/// Executable names only: window titles can hold private text.
pub fn apps() -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for (_, w) in probe::windows().iter().filter(|(_, w)| w.on_screen) {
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

fn windows_dir() -> PathBuf {
    std::env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from)
}

/// The apps in the Start menu, as name and system id.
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
    Ok(text.lines().filter_map(app).collect())
}

/// Start an app by an id that `installed` gave.
pub fn launch(id: &str) -> Result<(), String> {
    Command::new(windows_dir().join("explorer.exe"))
        .arg(format!(r"shell:AppsFolder\{id}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}
