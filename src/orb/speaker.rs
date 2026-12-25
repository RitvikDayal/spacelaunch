//! Reads answers aloud with the voice of the system.

/// Longer than this is for reading, not for listening.
const LONGEST: usize = 400;

/// shortcut: Windows and macOS only; on Linux speech-dispatcher could do it.
#[derive(Default)]
pub struct Speaker {
    #[cfg(windows)]
    voice: Option<windows::Win32::Media::Speech::ISpVoice>,
    #[cfg(target_os = "macos")]
    voice: std::cell::RefCell<Option<std::process::Child>>,
}

#[cfg(target_os = "macos")]
impl Speaker {
    /// Returns at once; a new text replaces the one being read.
    pub fn say(&mut self, answer: &str) {
        use std::io::Write;
        use std::process::{Command, Stdio};
        self.hush();
        // The text goes in by a pipe, so it cannot be taken for an option.
        let Ok(mut voice) = Command::new("/usr/bin/say").stdin(Stdio::piped()).spawn() else {
            return; // without a voice the answer is only shown
        };
        if let Some(mut to) = voice.stdin.take() {
            let _ = to.write_all(spoken(answer).as_bytes());
        }
        *self.voice.borrow_mut() = Some(voice);
    }

    pub fn hush(&self) {
        if let Some(mut voice) = self.voice.borrow_mut().take() {
            let _ = voice.kill();
            let _ = voice.wait();
        }
    }

    pub fn is_speaking(&self) -> bool {
        let mut voice = self.voice.borrow_mut();
        voice.as_mut().is_some_and(|v| matches!(v.try_wait(), Ok(None)))
    }
}

#[cfg(target_os = "macos")]
impl Drop for Speaker {
    fn drop(&mut self) {
        self.hush();
    }
}

#[cfg(windows)]
impl Speaker {
    /// Returns at once; a new text replaces the one being read.
    pub fn say(&mut self, answer: &str) {
        use windows::Win32::Media::Speech::SpVoice;
        use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
        if self.voice.is_none() {
            // SAFETY: the window library has started COM on this thread, and the
            // voice never leaves it. Without a voice the answer is only shown.
            self.voice = unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_ALL) }.ok();
        }
        self.speak(&spoken(answer));
    }

    pub fn hush(&self) {
        self.speak("");
    }

    pub fn is_speaking(&self) -> bool {
        use windows::Win32::Media::Speech::{SPRS_IS_SPEAKING, SPVOICESTATUS};
        let mut now = SPVOICESTATUS::default();
        // SAFETY: the status outlives the call.
        let asked = self
            .voice
            .as_ref()
            .map(|v| unsafe { v.GetStatus(&mut now, std::ptr::null_mut()) });
        asked.is_some_and(|r| r.is_ok()) && now.dwRunningState == SPRS_IS_SPEAKING.0 as u32
    }

    fn speak(&self, text: &str) {
        use windows::Win32::Media::Speech::{SPF_ASYNC, SPF_IS_NOT_XML, SPF_PURGEBEFORESPEAK};
        let how = (SPF_ASYNC.0 | SPF_IS_NOT_XML.0 | SPF_PURGEBEFORESPEAK.0) as u32;
        if let Some(v) = &self.voice {
            // SAFETY: the text ends in a zero and is copied before the call returns.
            let _ = unsafe { v.Speak(&windows::core::HSTRING::from(text), how, None) };
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
impl Speaker {
    pub fn say(&mut self, answer: &str) {
        let _ = spoken(answer);
    }
    pub fn hush(&self) {}
    pub fn is_speaking(&self) -> bool {
        false
    }
}

/// An answer as one would say it: no Markdown signs, no addresses, not endless.
fn spoken(answer: &str) -> String {
    let words = answer.split_whitespace().map(|w| {
        let is_link = w.contains("://");
        let w = if is_link {
            w.split("](").next().unwrap_or_default()
        } else {
            w
        };
        let w = if w.contains("://") { "a link" } else { w };
        w.replace(['*', '`', '#', '|', '[', ']'], "")
    });
    let text = words.filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let Some((end, _)) = text.char_indices().nth(LONGEST) else {
        return text;
    };
    let end = text[..end].rfind(['.', '!', '?']).map_or(end, |i| i + 1);
    format!("{} The rest is on the screen.", &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_an_answer_without_its_signs() {
        assert_eq!(spoken("## Done\n- **Two** `files`"), "Done - Two files");
        assert_eq!(spoken("See https://a.b/c now"), "See a link now");
        assert_eq!(spoken("See [the page](https://a.b/c)"), "See the page");
        let long = spoken(&"Ünder ten words. ".repeat(60));
        assert!(long.ends_with("words. The rest is on the screen."), "{long}");
        assert!(long.chars().count() < LONGEST + 40);
    }

    /// Makes a sound: `cargo test starts_and_stops_reading -- --ignored`.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn starts_and_stops_reading() {
        let mut s = Speaker::default();
        assert!(!s.is_speaking());
        s.say("This is a long answer, long enough to be still going on when it is looked at.");
        std::thread::sleep(std::time::Duration::from_millis(700));
        assert!(s.is_speaking());
        s.hush();
        assert!(!s.is_speaking());
    }

    /// Needs a sound device: `cargo test speaks_and_stops -- --ignored`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn speaks_and_stops() {
        use windows::Win32::Media::Speech::{SPRS_IS_SPEAKING, SPVOICESTATUS};
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
        // SAFETY: this thread has not started COM yet.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.unwrap();
        let mut s = Speaker::default();
        s.hush();
        s.say("");
        let voice = s.voice.clone().expect("this system has a voice");
        // SAFETY: the voice is used on this thread only.
        unsafe { voice.SetVolume(0) }.unwrap();
        let speaks = || {
            std::thread::sleep(std::time::Duration::from_millis(700));
            let mut now = SPVOICESTATUS::default();
            // SAFETY: the status is written to a structure of the right type.
            unsafe { voice.GetStatus(&mut now, std::ptr::null_mut()) }.unwrap();
            now.dwRunningState == SPRS_IS_SPEAKING.0 as u32
        };
        assert!(!speaks());
        s.say("This is a long answer, long enough to be still going on when it is looked at, and then some more.");
        assert!(speaks());
        s.hush();
        assert!(!speaks());
    }
}
