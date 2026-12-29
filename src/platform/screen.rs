//! The whole screen for Live, again and again, without what is never shared: password
//! managers, private browser windows and the apps the user rules out are black in it.
//! Whenever that is not certain, there is no picture.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use spacelaunch_client_core::backend::Capture;
use spacelaunch_client_core::privacy::visible_vaults;
use spacelaunch_windows::win::capture::WinCapture;
use spacelaunch_windows::win::{self, ax, probe};
use spacelaunch_windows::winlist::{self, RawWindow};
use windows::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SESSION, WTS_SESSIONSTATE_UNLOCK, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW,
    WTSSessionInfoEx,
};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use super::os::{FILES, Shows, browser_window, says_private, short_name};
use crate::hand::is_browser;
use crate::mcp::ruled_out;

/// A picture comes this often at most, and only of a screen that changed.
/// The services take no more than one a second.
const EVERY: Duration = Duration::from_millis(950);
/// Between two looks at which windows there are.
const LOOK: Duration = Duration::from_millis(100);
/// A picture can be a little older than the list of windows, so what is hidden must not
/// have moved for this long.
const STILL: Duration = Duration::from_millis(500);
/// The longest side that the service takes.
const EDGE: u32 = 1280;
/// Shows the notifications of all apps.
const NOTICES: &str = "ShellExperienceHost";
/// The orb and what it draws. The rest of SpaceLaunch, such as its settings, is hidden.
const ORB: [&str; 3] = ["SpaceLaunch", "SpaceLaunch cursor", "SpaceLaunch marks"];

type Rects = Vec<[f64; 4]>;

pub fn is_here() -> Result<(), String> {
    Ok(())
}

/// Also when Windows does not say.
pub fn is_locked() -> bool {
    let (mut info, mut size) = (windows::core::PWSTR::null(), 0);
    // SAFETY: Windows fills in a block of its own, which is as large as it says and freed once.
    unsafe {
        let asked = WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut info, &mut size);
        if asked.is_err() || info.is_null() {
            return true;
        }
        let is_whole = size as usize >= size_of::<WTSINFOEXW>();
        let is_open = is_whole && {
            let info = info.0.cast::<WTSINFOEXW>().read_unaligned();
            info.Level == 1 && info.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_UNLOCK as i32
        };
        WTSFreeMemory(info.0.cast());
        !is_open
    }
}

/// What is known about a window that is open.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Fine,
    Secret,
    /// The taskbar and the previews of Alt+Tab: they show the names and pictures of all windows.
    Others,
}

/// The visible parts of what has to be black.
fn hidden(windows: &[(RawWindow, Kind)]) -> Result<Rects, String> {
    if windows.is_empty() {
        return Err("Windows does not say which windows there are".into());
    }
    let any = windows.iter().any(|(_, k)| *k == Kind::Secret);
    Ok(visible_vaults(
        windows,
        |(w, k)| w.on_screen() && (*k == Kind::Secret || any && *k == Kind::Others),
        |(w, _)| w.on_screen() && !w.see_through && !w.excluded_from_capture,
        |(w, _)| w.rect(),
    ))
}

/// Whether an app is one that is never shared, by its program and the title of its window.
fn is_never(never: &[String], path: &str, title: &str) -> bool {
    let title = title.to_lowercase();
    // Its program can be called something else. Better one window too many.
    let is_named = |n: &String| !n.trim().is_empty() && title.contains(&n.trim().to_lowercase());
    spacelaunch_client_core::privacy::is_password_manager(path, &title)
        || ruled_out(never, &[path.into()]).is_err()
        || never.iter().any(is_named)
}

fn look(never: &[String]) -> Result<Rects, String> {
    let own = std::env::current_exe().unwrap_or_default();
    let mut all = Vec::new();
    // Menus and dialogs of a browser do not say to which of its windows they belong.
    let (mut parts, mut private) = (Vec::new(), HashSet::new());
    for w in probe::raw_windows().into_iter().filter(|w| w.visible) {
        let title = probe::title(w.hwnd);
        let path = probe::image_path(winlist::owner(&w).0);
        let kind = match path {
            None => Kind::Secret,
            Some(p) if ORB.contains(&&*title) && own == std::path::Path::new(&p) => Kind::Fine,
            Some(p) if is_never(never, &p, &title) => Kind::Secret,
            Some(p) => {
                let name = short_name(&p);
                if is_browser(&name) {
                    let is_part = title.trim().is_empty() || probe::is_owned(probe::hwnd(w.hwnd));
                    let is_plain = match is_part {
                        true => {
                            parts.push((all.len(), p.clone()));
                            true
                        }
                        // One on another desktop does not answer.
                        false if w.cloaked => !says_private(&title),
                        false => browser_window(w.hwnd, &title) == Shows::Plain,
                    };
                    if !is_plain {
                        private.insert(p);
                    }
                    if is_plain { Kind::Fine } else { Kind::Secret }
                } else if name.eq_ignore_ascii_case(NOTICES) {
                    Kind::Secret
                } else if name.eq_ignore_ascii_case("explorer") && !FILES.contains(&&*w.class) {
                    Kind::Others
                } else {
                    Kind::Fine
                }
            }
        };
        all.push((w, kind));
    }
    for (i, _) in parts.iter().filter(|(_, p)| private.contains(p)) {
        all[*i].1 = Kind::Secret;
    }
    hidden(&all)
}

/// What was hidden the last time, and since when.
struct Calm(Option<Rects>, Instant);

impl Calm {
    /// What to hide, once it has stayed the same for long enough.
    fn see(&mut self, now: Instant, seen: Option<Rects>) -> Option<&Rects> {
        if seen.is_none() || seen != self.0 {
            *self = Calm(seen, now);
        }
        self.0.as_ref().filter(|_| now - self.1 >= STILL)
    }
}

/// The black parts of a picture that was just taken. `before`: those just before it.
fn certain(before: &Rects, after: Result<Rects, String>, fields: Result<Rects, String>) -> Result<Rects, String> {
    let mut after = after?;
    if after != *before {
        return Err("something hidden moved".into());
    }
    after.extend(fields?);
    Ok(after)
}

/// Takes pictures for as long as it is kept.
pub struct Screen {
    newest: Arc<Mutex<Option<Vec<u8>>>>,
    over: Arc<AtomicBool>,
}

impl Screen {
    pub fn start(never: Vec<String>) -> Result<Screen, String> {
        let (newest, over) = (Arc::new(Mutex::new(None)), Arc::new(AtomicBool::new(false)));
        let (n, o) = (newest.clone(), over.clone());
        let (began, begins) = channel();
        std::thread::spawn(move || watch(&never, &n, &o, &began));
        begins.recv().map_err(|_| "The screen cannot be seen.")??;
        Ok(Screen { newest, over })
    }

    /// The newest picture, once.
    pub fn take(&self) -> Option<Vec<u8>> {
        self.newest.lock().ok()?.take()
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.over.store(true, Relaxed);
    }
}

fn watch(never: &[String], newest: &Mutex<Option<Vec<u8>>>, over: &AtomicBool, began: &Sender<Result<(), String>>) {
    let mut capture = match win::init().and_then(|()| WinCapture::new(None)) {
        Ok(c) => c,
        Err(e) => {
            let _ = began.send(Err(e));
            return;
        }
    };
    let _ = began.send(Ok(()));
    let (mut calm, mut taken, mut display) = (Calm(None, Instant::now()), None::<Instant>, 1);
    let mut last = Vec::new();
    while !over.load(Relaxed) {
        std::thread::sleep(LOOK);
        let now = Instant::now();
        let is_due = taken.is_none_or(|t| now - t >= EVERY);
        if let Some(before) = calm.see(now, look(never).ok()).filter(|_| is_due) {
            // SAFETY: it takes nothing and only returns a handle.
            let front = unsafe { GetForegroundWindow() };
            display = screen_of(&mut capture, front.0 as isize).unwrap_or(display);
            // shortcut: password fields of the window in front only; asking all windows is slow.
            let fields = || match front.is_invalid() {
                true => Ok(vec![]),
                false => ax::passwords(front),
            };
            let picture = capture.screen(display, EDGE, || certain(before, look(never), fields()));
            let Ok(picture) = picture else { continue };
            taken = Some(now);
            // Exactly: a letter more can be what the user asks about.
            if picture != last
                && let Ok(mut newest) = newest.lock()
            {
                last.clone_from(&picture);
                *newest = Some(picture);
            }
        }
    }
}

/// The screen with the middle of this window.
fn screen_of(capture: &mut WinCapture, window: isize) -> Option<u32> {
    capture.refresh();
    let all = probe::all_windows();
    let [x, y, w, h] = all.iter().find(|(h, _)| *h == window)?.1.rect;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    let holds = |id: &u32| {
        let at = capture.display_bounds(*id);
        at.is_some_and(|[l, t, w, h]| x >= l && x < l + w && y >= t && y < t + h)
    };
    capture.displays().iter().map(|d| d.id).find(holds)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(bounds: [i32; 4], kind: Kind) -> (RawWindow, Kind) {
        let w = RawWindow {
            visible: true,
            bounds,
            ..Default::default()
        };
        (w, kind)
    }

    #[test]
    fn what_is_never_shared_is_black() {
        let bar = window([0, 90, 100, 100], Kind::Others);
        let front = window([0, 0, 50, 50], Kind::Fine);
        let mut secret = window([0, 0, 100, 50], Kind::Secret);
        let back = window([0, 0, 100, 90], Kind::Fine);
        // Only what can be seen of it, and the taskbar that shows its name.
        let all = [bar.clone(), front.clone(), secret.clone(), back.clone()];
        assert_eq!(
            hidden(&all).unwrap(),
            [[0.0, 90.0, 100.0, 10.0], [50.0, 0.0, 50.0, 50.0]]
        );
        // A see-through window hides nothing of it.
        let mut glass = front.clone();
        glass.0.see_through = true;
        let all = [glass, secret.clone(), back.clone()];
        assert_eq!(hidden(&all).unwrap(), [[0.0, 0.0, 100.0, 50.0]]);
        // Minimized, it is still in the taskbar.
        secret.0.iconic = true;
        assert_eq!(hidden(&[bar.clone(), secret]).unwrap(), [[0.0, 90.0, 100.0, 10.0]]);
        assert!(hidden(&[bar, front, back]).unwrap().is_empty());
        assert!(hidden(&[]).is_err());
    }

    #[test]
    fn knows_what_is_never_shared() {
        let never = ["whatsapp".to_string(), " ".into()];
        assert!(is_never(&never, r"C:\x\WhatsApp.exe", ""));
        assert!(is_never(&never, r"C:\x\WhatsApp.Root.exe", "WhatsApp"));
        assert!(is_never(&never, r"C:\x\chrome.exe", "(2) WhatsApp - Google Chrome"));
        assert!(is_never(&[], r"C:\x\KeePassXC.exe", "x"));
        assert!(!is_never(&never, r"C:\x\notepad.exe", "Notes"));
    }

    #[test]
    fn no_picture_when_it_is_not_certain() {
        let (a, b) = (vec![[0.0, 0.0, 9.0, 9.0]], vec![[5.0, 0.0, 9.0, 9.0]]);
        let field = vec![[1.0, 1.0, 2.0, 2.0]];
        let both = certain(&a, Ok(a.clone()), Ok(field.clone())).unwrap();
        assert_eq!(both, [a[0], field[0]]);
        assert!(certain(&a, Ok(b.clone()), Ok(vec![])).is_err());
        assert!(certain(&a, Err("no list".into()), Ok(vec![])).is_err());
        assert!(certain(&a, Ok(a.clone()), Err("no answer".into())).is_err());

        let start = Instant::now();
        let mut calm = Calm(None, start);
        assert!(calm.see(start, Some(a.clone())).is_none());
        assert!(calm.see(start + STILL, Some(a.clone())).is_some());
        assert!(calm.see(start + STILL, Some(b.clone())).is_none(), "it moved");
        assert!(calm.see(start + STILL * 2, None).is_none());
        assert!(calm.see(start + STILL * 2, Some(b)).is_none(), "unknown in between");
    }

    /// Looks at the real screen and keeps nothing: `cargo test sees_this_screen -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn sees_this_screen() {
        win::init().unwrap();
        let t = Instant::now();
        println!("locked: {} in {:?}", is_locked(), t.elapsed());
        for _ in 0..3 {
            let t = Instant::now();
            println!("hidden parts: {:?} in {:?}", look(&[]).map(|r| r.len()), t.elapsed());
            std::thread::sleep(Duration::from_secs(3));
        }
        let t = Instant::now();
        // SAFETY: it takes nothing and only returns a handle.
        let fields = ax::passwords(unsafe { GetForegroundWindow() });
        println!("password fields: {:?} in {:?}", fields.map(|f| f.len()), t.elapsed());
        let mut capture = WinCapture::new(None).unwrap();
        let mut size = |hide: Rects| capture.screen(1, EDGE, || Ok(hide)).unwrap().len();
        let (all, black) = (size(vec![]), size(vec![[-9e4, -9e4, 18e4, 18e4]]));
        println!("picture: {all} bytes, all black {black}");
        assert!(black * 3 < all);
        assert!(capture.screen(1, EDGE, || Err("not certain".into())).is_err());
        let screen = Screen::start(vec![]).unwrap();
        for _ in 0..5 {
            std::thread::sleep(Duration::from_secs(1));
            println!("picture: {:?} bytes", screen.take().map(|p| p.len()));
        }
    }
}
