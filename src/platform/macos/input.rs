//! Keys, clicks and scrolls. In the background they go to the app alone, and
//! the user's pointer stays where it is.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use objc2_core_foundation::{CFRetained, CGPoint};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, CGScrollEventUnit,
};
use spacelaunch_client_core::backend::Input;
use spacelaunch_client_core::lines::Button;
use spacelaunch_client_core::plan::{Held, PlannedEvent, SCROLL_PX_PER_LINE};
use spacelaunch_client_core::privacy::TargetBinding;
use spacelaunch_client_core::protocol::Mode;
use spacelaunch_client_core::safety::EVENT_TAG;
use spacelaunch_lines::keys::{flags_for, key_code, normalize_key};

use super::{monitor, sys};

/// Between two letters: some apps drop keys that come faster.
const TYPE_GAP: Duration = Duration::from_millis(3);
const EVENT_GAP: Duration = Duration::from_millis(8);
/// The steps of a drag, without which many apps see only a click.
const DRAG_STEPS: i32 = 10;

/// What a real keyboard adds to arrows and function keys. A new event cannot say:
/// it still carries this from the last arrow, and "fn+cmd+v" pastes nothing.
fn of_the_key(code: u16) -> u64 {
    const NUMPAD: u64 = 0x0020_0000;
    const FN: u64 = 0x0080_0000;
    match code {
        123..=126 => NUMPAD | FN,
        // Help, Home, Page Up, Delete forward, End, Page Down, then F1 to F20.
        114..=117 | 119 | 121 => FN,
        122 | 120 | 99 | 118 | 96 | 97 | 98 | 100 | 101 | 109 | 103 | 111 => FN,
        105 | 107 | 113 | 106 | 64 | 79 | 80 | 90 => FN,
        _ => 0,
    }
}

/// Where events go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum To {
    App(u32),
    /// As if from the user's own mouse and keyboard.
    System,
}

pub fn send(event: Option<CFRetained<CGEvent>>, to: To) -> Result<(), String> {
    let event = event.ok_or("macOS made no event")?;
    CGEvent::set_integer_value_field(Some(&event), CGEventField::EventSourceUserData, EVENT_TAG);
    match to {
        To::App(pid) => CGEvent::post_to_pid(pid as i32, Some(&event)),
        To::System => CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event)),
    }
    Ok(())
}

/// The window of this app at a place, the topmost one.
fn window_at(pid: u32, x: f64, y: f64) -> Option<sys::Window> {
    let own = |w: &sys::Window| w.pid == pid && sys::holds(w.rect, x, y);
    sys::on_screen().into_iter().find(own)
}

pub fn mouse(kind: CGEventType, (x, y): (f64, f64), button: CGMouseButton, clicks: i64, to: To) -> Result<(), String> {
    let e = CGEvent::new_mouse_event(None, kind, CGPoint::new(x, y), button);
    CGEvent::set_flags(e.as_deref(), CGEventFlags(0));
    CGEvent::set_integer_value_field(e.as_deref(), CGEventField::MouseEventClickState, clicks);
    aim(e.as_deref(), (x, y), to)?;
    send(e, to)
}

/// Where AppKit looks for the window of an event. Without a name in the headers.
const WINDOW: CGEventField = CGEventField(51);

/// Sets the place of an event in its window. macOS has it, but no header names it.
fn set_place() -> Option<unsafe extern "C" fn(&CGEvent, CGPoint)> {
    // SAFETY: looks a name up; a missing one is null, which is None.
    unsafe {
        let f = libc::dlsym(libc::RTLD_DEFAULT, c"CGEventSetWindowLocation".as_ptr());
        std::mem::transmute::<*mut libc::c_void, Option<unsafe extern "C" fn(&CGEvent, CGPoint)>>(f)
    }
}

/// Without the window an app does not know which of its own is meant.
fn aim(e: Option<&CGEvent>, (x, y): (f64, f64), to: To) -> Result<(), String> {
    let To::App(pid) = to else { return Ok(()) };
    let window = window_at(pid, x, y).ok_or("off_target_window")?;
    for f in [
        CGEventField::MouseEventWindowUnderMousePointer,
        CGEventField::MouseEventWindowUnderMousePointerThatCanHandleThisEvent,
    ] {
        CGEvent::set_integer_value_field(e, f, window.id.into());
    }
    // With a window but without the place in it, all would land in its corner.
    if let (Some(e), Some(place)) = (e, set_place()) {
        CGEvent::set_integer_value_field(Some(e), WINDOW, window.id.into());
        // SAFETY: the function takes a live event and a point.
        unsafe { place(e, CGPoint::new(x - window.rect[0], y - window.rect[1])) };
    }
    Ok(())
}

fn kinds(b: Button) -> (CGMouseButton, CGEventType, CGEventType, CGEventType) {
    use CGEventType as T;
    match b {
        Button::Left => (
            CGMouseButton::Left,
            T::LeftMouseDown,
            T::LeftMouseUp,
            T::LeftMouseDragged,
        ),
        Button::Right => (
            CGMouseButton::Right,
            T::RightMouseDown,
            T::RightMouseUp,
            T::RightMouseDragged,
        ),
        Button::Middle => (
            CGMouseButton::Center,
            T::OtherMouseDown,
            T::OtherMouseUp,
            T::OtherMouseDragged,
        ),
    }
}

/// The code and the flags of a key while others are held.
/// shortcut: codes are places on a US keyboard, so letters in shortcuts are off on layouts such as AZERTY; ask UCKeyTranslate when someone has one.
fn key_event(key: &str, held: &[String]) -> Result<(u16, u64), String> {
    // "enter" and the like have a name of their own here.
    let name = normalize_key(key, false).unwrap_or_else(|| key.to_string());
    let code = key_code(&name).ok_or_else(|| format!("bad_command: unknown key {key:?}"))?;
    // "ctrl" and "alt" are names of the user's too.
    let held: Vec<String> = held.iter().filter_map(|k| normalize_key(k, false)).collect();
    let shift = if key == "+" { flags_for(["shift"]) } else { 0 };
    Ok((code, flags_for(held.iter().map(String::as_str)) | shift))
}

/// A scroll as a wheel sends it: some apps take a single long jump for a mistake.
fn in_steps(x: i32, y: i32) -> Vec<(i32, i32)> {
    const LONGEST: u32 = 120;
    // Nothing can stop it in between, so it ends within about a second.
    const MOST: u32 = 120;
    let n = x.unsigned_abs().max(y.unsigned_abs()).div_ceil(LONGEST).min(MOST) as i32;
    let part = |all: i32, i: i32| (i64::from(all) * i64::from(i) / i64::from(n)) as i32;
    (1..=n)
        .map(|i| (part(x, i) - part(x, i - 1), part(y, i) - part(y, i - 1)))
        .collect()
}

/// Whether the next key still goes where it was meant to.
fn may_type(meant: Option<u32>, front: Option<u32>, touched: bool) -> Result<(), String> {
    if touched {
        return Err("the user typed or clicked, so the rest was not typed".into());
    }
    if meant.is_some() && front != meant {
        return Err("another app took the keyboard, so the rest was not typed; look again before you go on".into());
    }
    Ok(())
}

/// Asks before every letter whether to go on.
fn letters(
    text: &str,
    mut may: impl FnMut() -> Result<(), String>,
    mut send: impl FnMut(char) -> Result<(), String>,
) -> Result<(), String> {
    text.chars().try_for_each(|c| may().and_then(|()| send(c)))
}

pub struct MacInput {
    pub scale: Rc<Cell<f64>>,
    /// The app that has to be in front for keys sent as the user's own.
    meant: Option<u32>,
    held: Held,
    at: (f64, f64),
    button: Option<Button>,
    /// Where the last events went, and so where what is held is let go.
    to: To,
}

impl MacInput {
    pub fn new(scale: Rc<Cell<f64>>) -> MacInput {
        MacInput {
            scale,
            meant: None,
            held: Held::default(),
            at: (0.0, 0.0),
            button: None,
            to: To::System,
        }
    }

    fn key(&self, key: &str, down: bool, to: To) -> Result<(), String> {
        let (code, flags) = key_event(key, self.held.keys())?;
        let e = CGEvent::new_keyboard_event(None, code, down);
        CGEvent::set_flags(e.as_deref(), CGEventFlags(of_the_key(code) | flags));
        send(e, to)
    }

    fn text(&self, text: &str, to: To) -> Result<(), String> {
        let (before, stops) = (monitor::user_input_count(), monitor::stop_count());
        let may = || {
            monitor::need()?;
            if monitor::stop_count() != stops {
                return Err("the user pressed Esc twice, so the rest was not typed".into());
            }
            match to {
                To::System => may_type(self.meant, sys::front(), monitor::user_input_count() != before),
                To::App(_) => Ok(()),
            }
        };
        letters(text, may, |c| {
            let as_key = match c {
                '\n' | '\r' => Some("return"),
                '\t' => Some("tab"),
                _ => None,
            };
            if let Some(k) = as_key {
                self.key(k, true, to)?;
                self.key(k, false, to)?;
            } else {
                let mut units = [0u16; 2];
                let units = c.encode_utf16(&mut units);
                for down in [true, false] {
                    let e = CGEvent::new_keyboard_event(None, 0, down);
                    CGEvent::set_flags(e.as_deref(), CGEventFlags(0));
                    // SAFETY: the length is that of the letters, which are copied.
                    unsafe { CGEvent::keyboard_set_unicode_string(e.as_deref(), units.len() as _, units.as_ptr()) };
                    send(e, to)?;
                }
            }
            std::thread::sleep(TYPE_GAP);
            Ok(())
        })
    }

    fn one(&mut self, event: &PlannedEvent, clicks: &mut i64, to: To) -> Result<(), String> {
        match event {
            PlannedEvent::MouseMove { x, y } => {
                let Some((b, _, _, dragged)) = self.button.map(kinds) else {
                    mouse(CGEventType::MouseMoved, (*x, *y), CGMouseButton::Left, 0, to)?;
                    self.at = (*x, *y);
                    *clicks = 0;
                    return Ok(());
                };
                let from = self.at;
                for i in 1..=DRAG_STEPS {
                    let part = f64::from(i) / f64::from(DRAG_STEPS);
                    let at = (from.0 + (x - from.0) * part, from.1 + (y - from.1) * part);
                    mouse(dragged, at, b, 1, to)?;
                    self.at = at;
                    std::thread::sleep(EVENT_GAP);
                }
            }
            PlannedEvent::MouseDown { button } => {
                *clicks += 1;
                let (b, down, ..) = kinds(*button);
                mouse(down, self.at, b, *clicks, to)?;
                self.button = Some(*button);
            }
            PlannedEvent::MouseUp { button } => {
                let (b, _, up, _) = kinds(*button);
                self.button = None;
                mouse(up, self.at, b, (*clicks).max(1), to)?;
            }
            PlannedEvent::Scroll { dx, dy } => {
                let points = |lines: i64| ((lines * SCROLL_PX_PER_LINE) as f64 / self.scale.get()).round() as i32;
                let (x, y) = (points(*dx), points(*dy));
                for (x, y) in in_steps(x, y) {
                    let e = CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 2, y, x, 0);
                    CGEvent::set_location(e.as_deref(), CGPoint::new(self.at.0, self.at.1));
                    CGEvent::set_flags(e.as_deref(), CGEventFlags(0));
                    aim(e.as_deref(), self.at, to)?;
                    send(e, to)?;
                    std::thread::sleep(EVENT_GAP);
                }
            }
            PlannedEvent::KeyDown { key } => {
                if matches!(to, To::System) {
                    may_type(self.meant, sys::front(), false)?;
                }
                // A modifier is part of its own event.
                self.held.apply(event);
                self.key(key, true, to)?;
                return Ok(());
            }
            PlannedEvent::KeyUp { key } => {
                self.held.apply(event);
                self.key(key, false, to)?;
            }
            PlannedEvent::Unicode { text } => self.text(text, to)?,
            PlannedEvent::Sleep { ms } => std::thread::sleep(Duration::from_millis(*ms)),
        }
        self.held.apply(event);
        Ok(())
    }

    fn release(&mut self, events: Vec<PlannedEvent>) -> Result<Vec<String>, String> {
        let names = self.held.names();
        let mut clicks = 1;
        let to = self.to;
        let done = events.iter().try_for_each(|e| self.one(e, &mut clicks, to));
        self.held.clear();
        self.button = None;
        done.map(|()| names)
    }
}

impl Input for MacInput {
    fn name(&self) -> &'static str {
        "cgevent"
    }

    fn post(
        &mut self,
        events: &[PlannedEvent],
        mode: Mode,
        target: Option<TargetBinding>,
    ) -> Result<&'static str, String> {
        let to = match mode {
            Mode::Background => To::App(target.ok_or("no_target_app")?.pid),
            Mode::Drive => To::System,
            Mode::DryRun | Mode::Guide => return Err("bad_command: nothing is posted in this mode".into()),
        };
        if let (To::System, Some(t)) = (to, target)
            && sys::front() != Some(t.pid)
        {
            return Err("key_behind".into());
        }
        if self.held.names().is_empty() {
            self.to = to;
        }
        monitor::need()?;
        self.meant = target.map(|t| t.pid);
        let mut clicks = 0;
        for e in events {
            self.one(e, &mut clicks, to)?;
            std::thread::sleep(EVENT_GAP);
        }
        Ok("cgevent")
    }

    fn held(&self) -> Vec<String> {
        self.held.names()
    }

    fn release_all(&mut self) -> Result<Vec<String>, String> {
        self.release(self.held.release_events())
    }

    fn let_go(&mut self) -> Result<Vec<String>, String> {
        self.release(self.held.let_go_events())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_carries_the_keys_that_are_held() {
        let held = ["cmd".to_string(), "shift".into()];
        assert_eq!(key_event("z", &held), Ok((6, 0x0012_0000)));
        let aliases = ["ctrl".to_string(), "alt".into()];
        assert_eq!(key_event("tab", &aliases).map(|k| k.1), Ok(0x000c_0000));
        assert_eq!(key_event("+", &[]), Ok((24, 0x0002_0000)), "a plus is a shifted =");
        assert_eq!(key_event("enter", &[]), key_event("return", &[]));
        assert!(key_event("nope", &[]).is_err());
    }

    #[test]
    fn only_arrows_and_function_keys_carry_fn() {
        let of = |k| of_the_key(key_code(k).unwrap());
        assert_eq!(
            (of("down"), of("home"), of("f5")),
            (0x00a0_0000, 0x0080_0000, 0x0080_0000)
        );
        for k in ["v", "return", "tab", "cmd", "escape", "space"] {
            assert_eq!(of(k), 0, "{k}");
        }
    }

    #[test]
    fn a_long_scroll_goes_in_steps_and_all_of_it() {
        let steps = in_steps(0, -1000);
        assert!(steps.iter().all(|s| s.1.abs() <= 120) && steps.len() == 9);
        assert_eq!(steps.iter().map(|s| s.1).sum::<i32>(), -1000);
        let far = in_steps(0, i32::MIN + 1);
        assert_eq!((far.len(), far.iter().map(|s| s.1).sum::<i32>()), (120, i32::MIN + 1));
        assert_eq!((in_steps(0, 40), in_steps(0, 0)), (vec![(0, 40)], vec![]));
    }

    #[test]
    fn a_stop_ends_a_text_at_the_next_letter() {
        let (mut left, mut typed) = (3, String::new());
        let may = || {
            left -= 1;
            if left < 0 { Err("stop".to_string()) } else { Ok(()) }
        };
        let done = letters("a long text", may, |c| {
            typed.push(c);
            Ok(())
        });
        assert_eq!((done, typed.as_str()), (Err("stop".into()), "a l"));
    }

    #[test]
    fn typing_stops_when_another_app_takes_the_keyboard() {
        assert!(may_type(Some(7), Some(7), false).is_ok());
        assert!(may_type(None, Some(8), false).is_ok(), "no app was named");
        for (front, touched) in [(Some(8), false), (None, false), (Some(7), true)] {
            assert!(may_type(Some(7), front, touched).is_err(), "{front:?} {touched}");
        }
    }

    #[test]
    fn what_was_pressed_in_one_app_is_let_go_there() {
        // Nothing listens for Esc and this process has no window, so nothing is sent.
        let me = std::process::id();
        let mut input = MacInput::new(Rc::new(Cell::new(1.0)));
        let target = TargetBinding { pid: me, start_time: 0 };
        let down = [PlannedEvent::MouseDown { button: Button::Left }];
        assert!(input.post(&down, Mode::Background, Some(target)).is_err());
        assert_eq!(input.to, To::App(me));
    }
}
