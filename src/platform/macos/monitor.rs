//! What the user does with the keyboard and the mouse, so that Esc twice stops
//! everything. It only listens: every event goes on to where it was going.

use std::ffi::c_void;
use std::ptr::{NonNull, null_mut};
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy, CGEventType,
};
use spacelaunch_client_core::safety::{EVENT_TAG, KillSwitch, UserEvent, UserEventKind};

const ESCAPE: i64 = 53;

static SINK: Mutex<Option<Sender<UserEvent>>> = Mutex::new(None);
static USER_INPUT: AtomicU64 = AtomicU64::new(0);
static STOPS: AtomicU64 = AtomicU64::new(0);
static ESCAPES: Mutex<Option<KillSwitch>> = Mutex::new(None);
static TAP: AtomicPtr<CFMachPort> = AtomicPtr::new(null_mut());

/// How many keys, buttons and scrolls came from the user.
pub fn user_input_count() -> u64 {
    USER_INPUT.load(SeqCst)
}

/// How many times the user pressed Esc twice.
pub fn stop_count() -> u64 {
    STOPS.load(SeqCst)
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

/// Whether the tap is on. macOS turns it off when Accessibility is taken away,
/// and leaves it off when it is given back.
fn is_listening() -> bool {
    // SAFETY: the port is kept for as long as the program runs.
    let Some(tap) = (unsafe { TAP.load(SeqCst).as_ref() }) else {
        return false;
    };
    if !CGEvent::tap_is_enabled(tap) {
        CGEvent::tap_enable(tap, true);
    }
    CGEvent::tap_is_enabled(tap)
}

fn heard(listening: bool, secure: bool) -> Result<(), String> {
    if !listening {
        return Err(
            "macOS no longer lets SpaceLaunch see Esc, so nothing could stop it. Ask the user to check \
                    Accessibility in System Settings and then to restart SpaceLaunch, or the AI app that uses it"
                .into(),
        );
    }
    if secure {
        return Err(
            "the keyboard is locked to one app, so Esc could not stop SpaceLaunch. Ask the user to leave the \
                    password field they are in, or to turn off Secure Keyboard Entry, for example in Terminal's menu"
                .into(),
        );
    }
    Ok(())
}

/// Before anything is done in an app: Esc twice must be able to stop it.
pub fn need() -> Result<(), String> {
    // SAFETY: a plain question.
    heard(is_listening(), unsafe { IsSecureEventInputEnabled() } != 0)
}

fn now() -> f64 {
    static CLOCK: OnceLock<Instant> = OnceLock::new();
    CLOCK.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// What this event says about the user. Moves and releases stop nothing here,
/// and a key that repeats while it is held was pressed once.
fn seen(kind: CGEventType, key: i64, repeats: bool, tag: i64) -> Option<UserEventKind> {
    match kind {
        _ if tag == EVENT_TAG || repeats => None,
        CGEventType::KeyDown => Some(UserEventKind::KeyDown { escape: key == ESCAPE }),
        CGEventType::LeftMouseDown | CGEventType::RightMouseDown | CGEventType::OtherMouseDown => {
            Some(UserEventKind::MouseDown)
        }
        CGEventType::ScrollWheel => Some(UserEventKind::Scroll),
        _ => None,
    }
}

unsafe extern "C-unwind" fn on_event(
    _: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    _: *mut c_void,
) -> *mut CGEvent {
    if matches!(
        kind,
        CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput
    ) {
        // SAFETY: the port is kept for as long as the program runs.
        if let Some(tap) = unsafe { TAP.load(SeqCst).as_ref() } {
            CGEvent::tap_enable(tap, true);
        }
        return event.as_ptr();
    }
    // SAFETY: a live event, for as long as this runs.
    let e = Some(unsafe { event.as_ref() });
    let field = |f| CGEvent::integer_value_field(e, f);
    let repeats = kind == CGEventType::KeyDown && field(CGEventField::KeyboardEventAutorepeat) != 0;
    let tag = field(CGEventField::EventSourceUserData);
    if let Some(kind) = seen(kind, field(CGEventField::KeyboardEventKeycode), repeats, tag) {
        USER_INPUT.fetch_add(1, SeqCst);
        let t = now();
        if kind == (UserEventKind::KeyDown { escape: true })
            && let Ok(mut escapes) = ESCAPES.lock()
            && escapes.get_or_insert_with(KillSwitch::new).on_escape(t)
        {
            STOPS.fetch_add(1, SeqCst);
        }
        if let Ok(sink) = SINK.lock()
            && let Some(tx) = sink.as_ref()
        {
            let _ = tx.send(UserEvent { kind, tag, t });
        }
    }
    event.as_ptr()
}

/// The thread that listens, once per program.
fn listen() -> Result<(), String> {
    static STARTED: OnceLock<bool> = OnceLock::new();
    let ok = STARTED.get_or_init(|| {
        let (tx, ready) = channel();
        std::thread::spawn(move || {
            let kinds = [
                CGEventType::KeyDown,
                CGEventType::LeftMouseDown,
                CGEventType::RightMouseDown,
                CGEventType::OtherMouseDown,
                CGEventType::ScrollWheel,
            ];
            let mask = kinds.iter().fold(0u64, |m, k| m | 1 << k.0);
            // SAFETY: the callback uses nothing but statics.
            let tap = unsafe {
                CGEvent::tap_create(
                    CGEventTapLocation::SessionEventTap,
                    CGEventTapPlacement::HeadInsertEventTap,
                    CGEventTapOptions::ListenOnly,
                    mask,
                    Some(on_event),
                    null_mut(),
                )
            };
            let source = tap
                .as_ref()
                .and_then(|t| CFMachPort::new_run_loop_source(None, Some(t), 0));
            let (Some(tap), Some(source), Some(here)) = (tap, source, CFRunLoop::current()) else {
                let _ = tx.send(false);
                return;
            };
            // SAFETY: a constant of the system.
            here.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
            TAP.store(CFRetained::into_raw(tap).as_ptr(), SeqCst);
            let _ = tx.send(true);
            CFRunLoop::run();
        });
        ready.recv().unwrap_or(false)
    });
    match ok {
        true => Ok(()),
        false => {
            Err("macOS does not let SpaceLaunch see Esc, so nothing could stop it; allow it under Accessibility".into())
        }
    }
}

pub struct Monitor(Receiver<UserEvent>);

impl Monitor {
    /// One at a time: a new one takes over from the last.
    pub fn start() -> Result<Monitor, String> {
        listen()?;
        heard(is_listening(), false)?;
        let (tx, rx) = channel();
        *SINK.lock().map_err(|e| e.to_string())? = Some(tx);
        Ok(Monitor(rx))
    }

    /// Everything the user did since the last call.
    pub fn drain(&self) -> Vec<UserEvent> {
        self.0.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_done_while_esc_cannot_be_heard() {
        assert!(heard(true, false).is_ok());
        assert!(heard(false, false).is_err_and(|e| e.contains("Accessibility")));
        assert!(heard(true, true).is_err_and(|e| e.contains("Secure Keyboard Entry")));
    }

    #[test]
    fn only_the_users_own_new_presses_count() {
        let key = |code, repeats, tag| seen(CGEventType::KeyDown, code, repeats, tag);
        assert_eq!(key(ESCAPE, false, 0), Some(UserEventKind::KeyDown { escape: true }));
        assert_eq!(key(0, false, 0), Some(UserEventKind::KeyDown { escape: false }));
        assert_eq!(key(ESCAPE, true, 0), None, "held down is not pressed twice");
        assert_eq!(key(ESCAPE, false, EVENT_TAG), None, "our own");
        assert_eq!(seen(CGEventType::MouseMoved, 0, false, 0), None);
    }
}
