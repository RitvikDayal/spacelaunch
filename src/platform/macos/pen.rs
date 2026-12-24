//! Draws strokes given in points of the screen.

use std::path::PathBuf;
use std::time::Duration;

use freefall_client_core::privacy::TargetBinding;
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{CGEvent, CGEventType, CGMouseButton, CGWarpMouseCursorPosition};

use super::input::{self, To};
use super::{ax, monitor, sys};
use crate::draw::Stroke;

/// Points between two reports of the pen, and the time between them.
const STEP: f64 = 6.0;
const PAUSE: Duration = Duration::from_millis(4);

pub fn pointer() -> (f64, f64) {
    let p = CGEvent::location(CGEvent::new(None).as_deref());
    (p.x, p.y)
}

/// Further off, the user must have moved the mouse.
fn is_near(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs().max((a.1 - b.1).abs()) <= 4.0
}

/// What draws: a mouse only the app sees, or the user's own, which is theirs
/// again the moment they touch it. Dropping it lifts the button.
struct Mouse {
    to: To,
    at: Option<(f64, f64)>,
    down: bool,
    /// What the user had pressed by then.
    touched: u64,
}

impl Mouse {
    fn go(&mut self, at: (i64, i64), kind: CGEventType) -> Result<(), String> {
        let is_real = matches!(self.to, To::System);
        let moved = self.at.is_some_and(|last| !is_near(last, pointer()));
        if is_real && (moved || monitor::user_input_count() != self.touched) {
            return Err("the user took the mouse back; ask before you go on".into());
        }
        let at = (at.0 as f64, at.1 as f64);
        input::mouse(kind, at, CGMouseButton::Left, 1, self.to)?;
        self.at = Some(at);
        self.down = kind != CGEventType::LeftMouseUp;
        // It has to be there before the next look at where it is.
        std::thread::sleep(PAUSE);
        Ok(())
    }
}

impl Drop for Mouse {
    fn drop(&mut self) {
        if let (true, Some(at)) = (self.down, self.at) {
            let at = if matches!(self.to, To::System) { pointer() } else { at };
            let _ = input::mouse(CGEventType::LeftMouseUp, at, CGMouseButton::Left, 1, self.to);
        }
    }
}

pub fn draw(
    target: TargetBinding,
    strokes: &[Stroke],
    real: bool,
    go_on: &mut dyn FnMut() -> Result<(), String>,
) -> Result<(), String> {
    let us = std::env::current_exe().ok();
    // The orb and its bubble float and let clicks through; the settings do not.
    let is_ours = |w: &sys::Window| w.layer > 0 && sys::path(w.pid).map(PathBuf::from) == us;
    let on_app = |windows: &[sys::Window], &(x, y): &(i64, i64)| {
        let at = windows.iter().find(|w| sys::holds(w.rect, x as f64, y as f64));
        at.is_some_and(|w| w.pid == target.pid)
    };
    let home = pointer();
    let mut pen = Mouse {
        to: if real { To::System } else { To::App(target.pid) },
        at: None,
        down: false,
        touched: monitor::user_input_count(),
    };
    for (i, stroke) in strokes.iter().enumerate() {
        go_on()?;
        let mut windows = sys::on_screen();
        // Behind another window an app still gets what is sent only to it.
        windows.retain(|w| if real { !is_ours(w) } else { w.pid == target.pid });
        if !stroke.iter().all(|p| on_app(&windows, p)) {
            return Err("another window is in front of the place to draw on".into());
        }
        // The Dock and banners are in windows as large as the screen, so the list cannot tell.
        let of_macos = |&(x, y): &(i64, i64)| ax::pid_at((x as f64, y as f64)).is_some_and(sys::is_overlay);
        if real && stroke.iter().any(of_macos) {
            return Err("the Dock, the menu bar or a notification is in front of the place to draw on".into());
        }
        pen.go(stroke[0], CGEventType::LeftMouseDown)?;
        if i == 0 {
            // Some apps take this long to start a shape, and would miss what comes before.
            std::thread::sleep(Duration::from_millis(300));
        }
        for pair in stroke.windows(2) {
            let ((x, y), (to_x, to_y)) = (pair[0], pair[1]);
            let (dx, dy) = ((to_x - x) as f64, (to_y - y) as f64);
            let steps = (dx.hypot(dy) / STEP).ceil().max(1.0);
            for i in 1..=steps as i64 {
                let part = i as f64 / steps;
                let at = (x + (dx * part).round() as i64, y + (dy * part).round() as i64);
                pen.go(at, CGEventType::LeftMouseDragged)?;
            }
            go_on()?;
        }
        pen.go(stroke[stroke.len() - 1], CGEventType::LeftMouseUp)?;
    }
    let end = pen.at;
    drop(pen);
    // The user's pointer goes back, unless they have it by now.
    if real && end.is_some_and(|e| is_near(e, pointer())) {
        CGWarpMouseCursorPosition(CGPoint::new(home.0, home.1));
    }
    Ok(())
}
