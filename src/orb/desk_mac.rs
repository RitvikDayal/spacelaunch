//! The desktop of macOS. Every position is in points from the top left of the
//! main screen, on any screen; the window library's own points are the same.

use std::os::fd::AsRawFd;
use std::path::PathBuf;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSScreen, NSWindow, NSWindowCollectionBehavior, NSWorkspace,
};
use objc2_core_graphics::{CGEventSource, CGEventSourceStateID, CGMouseButton};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use crate::platform;

const ESCAPE: u16 = 53;
const AGENT: &str = "com.spacelaunch.orb";

/// Whether no other orb runs for this user. The mark stays until this program ends.
pub fn is_first(name: &str) -> bool {
    let Ok(mark) = std::fs::File::create(std::env::temp_dir().join(format!("{name}.lock"))) else {
        return true;
    };
    // SAFETY: a plain call with a file that is open.
    let first = unsafe { libc::flock(mark.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
    std::mem::forget(mark);
    first
}

/// Only winit on Windows forgets where the pointer is.
pub fn say_pointer(_: &str) {}

pub fn pointer() -> Option<[f32; 2]> {
    let (x, y) = platform::pointer();
    Some([x as f32, y as f32])
}

/// The shortcut library says when it is let go.
pub fn held(_: i32) -> bool {
    true
}

pub fn escape_down() -> bool {
    CGEventSource::key_state(CGEventSourceStateID::HIDSystemState, ESCAPE)
}

pub fn button_down() -> bool {
    [CGMouseButton::Left, CGMouseButton::Right]
        .into_iter()
        .any(|b| CGEventSource::button_state(CGEventSourceStateID::HIDSystemState, b))
}

/// AppKit counts from the bottom of the main screen, which is the first one.
fn main_height(screens: &[Retained<NSScreen>]) -> f64 {
    screens.first().map_or(0.0, |s| s.frame().size.height)
}

/// Left, top, right, bottom, counted from the top.
fn from_top(r: NSRect, height: f64) -> [f32; 4] {
    let (x, y, w, h) = (r.origin.x, r.origin.y, r.size.width, r.size.height);
    [x, height - y - h, x + w, height - y].map(|v| v as f32)
}

/// The part of the screen at a point that the menu bar and the Dock leave free.
pub fn screen_at(at: [f32; 2]) -> Option<[f32; 4]> {
    screen(at, |s| s.visibleFrame())
}

/// The same with the menu bar and the Dock.
pub fn whole_screen_at(at: [f32; 2]) -> Option<[f32; 4]> {
    screen(at, |s| s.frame())
}

fn screen([x, y]: [f32; 2], part: fn(&NSScreen) -> NSRect) -> Option<[f32; 4]> {
    let screens = NSScreen::screens(MainThreadMarker::new()?).to_vec();
    let height = main_height(&screens);
    let has = |s: &&Retained<NSScreen>| {
        let [l, t, r, b] = from_top(s.frame(), height);
        x >= l && x < r && y >= t && y < b
    };
    let screen = screens.iter().find(has).or(screens.first())?;
    Some(from_top(part(screen), height))
}

fn window(title: &str) -> Option<Retained<NSWindow>> {
    let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
    app.windows().iter().find(|w| w.title().to_string() == title)
}

/// Move one of our windows to a point, and give it a size.
pub fn place(title: &str, [x, y]: [f32; 2], size: Option<[f32; 2]>) -> bool {
    let (Some(w), Some(main)) = (window(title), MainThreadMarker::new()) else {
        return false;
    };
    let height = main_height(&NSScreen::screens(main).to_vec());
    if let Some([width, height]) = size {
        w.setContentSize(NSSize::new(width.into(), height.into()));
    }
    w.setFrameTopLeftPoint(NSPoint::new(x.into(), height - f64::from(y)));
    true
}

/// The window the user works in, unless it is one of ours.
pub fn front() -> Option<isize> {
    platform::front_window().filter(|w| platform::owner(*w) != Some(std::process::id()))
}

/// Put that window above the others of its app. False: it is gone.
pub fn raise(window: isize) -> bool {
    platform::raise_window(window)
}

/// Give the keyboard back to that window.
pub fn give_back(front: isize) {
    if let Some(pid) = platform::owner(front) {
        platform::to_front(pid);
    }
}

/// Keep this window on every desktop, also over an app that fills the screen.
pub fn see_through(title: &str) {
    if let Some(w) = window(title) {
        w.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
    }
}

/// Whether this program is one to switch to, with a place in the Dock. The orb is not.
pub fn in_dock(on: bool) {
    let policy = match on {
        true => NSApplicationActivationPolicy::Regular,
        false => NSApplicationActivationPolicy::Accessory,
    };
    if let Some(main) = MainThreadMarker::new() {
        NSApplication::sharedApplication(main).setActivationPolicy(policy);
    }
}

/// The user asked macOS for less motion.
pub fn calm() -> bool {
    // SAFETY: a plain question with a yes or no.
    unsafe { msg_send![&*NSWorkspace::sharedWorkspace(), accessibilityDisplayShouldReduceMotion] }
}

pub fn drop_console() {}

pub fn mic_blocked() -> bool {
    platform::access::mic_blocked()
}

/// SpaceLaunch.app, when this runs from one.
fn bundle() -> Option<PathBuf> {
    let us = std::env::current_exe().ok()?;
    us.ancestors()
        .find(|p| p.extension().is_some_and(|x| x == "app"))
        .map(Into::into)
}

fn agent() -> Option<PathBuf> {
    Some(std::env::home_dir()?.join(format!("Library/LaunchAgents/{AGENT}.plist")))
}

/// `open` starts it as the app, so that it keeps what the user allowed the app.
fn plist(app: &str) -> String {
    let app = app.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{AGENT}</string>
    <key>ProgramArguments</key>
    <array>
        <string>/usr/bin/open</string>
        <string>-a</string>
        <string>{app}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#
    )
}

/// Whether it opens when the user signs in. None when this copy cannot.
pub fn starts_with_system() -> Option<bool> {
    let want = plist(bundle()?.to_str()?);
    Some(std::fs::read_to_string(agent()?).is_ok_and(|now| now == want))
}

pub fn start_with_system(on: bool) -> Result<(), String> {
    let app = bundle().ok_or("only SpaceLaunch.app can open when you sign in")?;
    let file = agent().ok_or("no home folder")?;
    let done = if on {
        std::fs::create_dir_all(file.parent().unwrap_or(&file))
            .and_then(|()| std::fs::write(&file, plist(&app.to_string_lossy())))
    } else if file.exists() {
        std::fs::remove_file(&file)
    } else {
        Ok(())
    };
    done.map_err(|e| format!("{}: {e}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_is_first() {
        let name = format!("spacelaunch test {}", std::process::id());
        assert!(is_first(&name));
        assert!(!is_first(&name));
        std::fs::remove_file(std::env::temp_dir().join(format!("{name}.lock"))).unwrap();
    }

    #[test]
    fn a_screen_is_counted_from_the_top() {
        let above_the_dock = NSRect::new(NSPoint::new(0.0, 80.0), NSSize::new(1470.0, 840.0));
        assert_eq!(from_top(above_the_dock, 956.0), [0.0, 36.0, 1470.0, 876.0]);
        let screen_on_top = NSRect::new(NSPoint::new(0.0, 956.0), NSSize::new(1920.0, 1080.0));
        assert_eq!(from_top(screen_on_top, 956.0), [0.0, -1080.0, 1920.0, 0.0]);
    }

    #[test]
    fn a_path_cannot_change_the_file_it_is_written_in() {
        let text = plist("/A&B/<string>/SpaceLaunch.app");
        assert!(text.contains("/A&amp;B/&lt;string&gt;/SpaceLaunch.app"), "{text}");
    }
}
