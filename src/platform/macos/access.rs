//! What macOS lets SpaceLaunch do. The user turns each on in System Settings.

use block2::RcBlock;
use objc2::msg_send;
use objc2::runtime::{AnyClass, Bool};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFString};
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_foundation::NSString;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Right {
    /// Read controls, click, type and hear Esc.
    Control,
    See,
    Hear,
}

pub const ALL: [Right; 3] = [Right::Control, Right::See, Right::Hear];

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: &CFDictionary) -> bool;
}
#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    static AVMediaTypeAudio: &'static NSString;
}

/// 0: never asked, 1: not possible here, 2: refused, 3: allowed.
fn microphone() -> isize {
    let Some(device) = AnyClass::get(c"AVCaptureDevice") else {
        return 3;
    };
    // SAFETY: this class method takes a media type and gives a number.
    unsafe { msg_send![device, authorizationStatusForMediaType: AVMediaTypeAudio] }
}

pub fn mic_blocked() -> bool {
    matches!(microphone(), 1 | 2)
}

impl Right {
    /// As macOS tells this process. For the screen that stays what it was when
    /// the process started, so `now` asks a new one.
    pub fn is_on(self) -> bool {
        match self {
            // SAFETY: a plain question.
            Right::Control => unsafe { AXIsProcessTrusted() },
            Right::See => CGPreflightScreenCaptureAccess(),
            Right::Hear => microphone() == 3,
        }
    }

    /// Its name in System Settings, under Privacy & Security.
    pub fn name(self) -> &'static str {
        match self {
            Right::Control => "Accessibility",
            Right::See => "Screen & System Audio Recording",
            Right::Hear => "Microphone",
        }
    }

    fn page(self) -> &'static str {
        match self {
            Right::Control => "Privacy_Accessibility",
            Right::See => "Privacy_ScreenCapture",
            Right::Hear => "Privacy_Microphone",
        }
    }

    /// Have macOS put SpaceLaunch on its list, and show the list.
    pub fn request(self) {
        let first = match self {
            Right::Control => {
                let (key, yes) = (CFString::from_str("AXTrustedCheckOptionPrompt"), CFBoolean::new(true));
                let options = CFDictionary::from_slices(&[&*key], &[yes]);
                // SAFETY: only the types of what it holds are forgotten.
                unsafe { AXIsProcessTrustedWithOptions(options.cast_unchecked()) };
                false
            }
            Right::See => {
                CGRequestScreenCaptureAccess();
                false
            }
            Right::Hear => {
                let first = microphone() == 0;
                if let Some(device) = AnyClass::get(c"AVCaptureDevice").filter(|_| first) {
                    let done = RcBlock::new(|_: Bool| ());
                    // SAFETY: takes a media type and a block with one flag, which it copies.
                    unsafe {
                        let _: () =
                            msg_send![device, requestAccessForMediaType: AVMediaTypeAudio, completionHandler: &*done];
                    }
                }
                first
            }
        };
        // The microphone's own question is enough the first time.
        if !first {
            let page = format!(
                "x-apple.systempreferences:com.apple.preference.security?{}",
                self.page()
            );
            let _ = super::launch(&page);
        }
    }
}

/// One digit for each of `ALL`: what `spacelaunch access` prints.
pub fn report() -> String {
    ALL.map(|r| if r.is_on() { '1' } else { '0' }).iter().collect()
}

/// What is on right now, asked by a new process.
pub fn now() -> [bool; 3] {
    let new = std::env::current_exe().ok().and_then(|us| {
        let out = std::process::Command::new(us).arg("access").output().ok()?;
        String::from_utf8(out.stdout).ok()
    });
    let said = new.unwrap_or_default();
    std::array::from_fn(|i| match said.trim().as_bytes().get(i) {
        Some(b) => *b == b'1',
        None => ALL[i].is_on(),
    })
}

/// Err says what the user has to turn on before an app can be used.
pub fn need() -> Result<(), String> {
    let missing: Vec<Right> = [Right::Control, Right::See]
        .into_iter()
        .filter(|r| !r.is_on())
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let on = now();
    let missing: Vec<Right> = missing.into_iter().filter(|r| !on[*r as usize]).collect();
    let Some(first) = missing.first() else { return Ok(()) };
    static ASKED: std::sync::Once = std::sync::Once::new();
    ASKED.call_once(|| first.request());
    let names: Vec<&str> = missing.iter().map(|r| r.name()).collect();
    Err(format!(
        "macOS does not let SpaceLaunch use apps yet. In System Settings, Privacy & Security, turn on SpaceLaunch, or the app that started it, under {}. Then ask again",
        names.join(" and under ")
    ))
}
