//! Reads answers aloud, with a voice of the system or the natural one.

use std::cell::Cell;
use std::time::{Duration, Instant};

use super::voice::have_model;
use super::{converse::Place, english, kokoro};

/// Longer than this is for reading, not for listening.
const LONGEST: usize = 400;

/// How answers sound.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Voice {
    /// Part of its name; None is the system's default.
    pub name: Option<String>,
    pub speed: Speed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Speed {
    Slow,
    #[default]
    Normal,
    Fast,
}

/// The voice meant by `part`: the one called that, or else the first with it in the name.
pub fn pick(all: &[String], part: &str) -> Option<usize> {
    let part = part.to_lowercase();
    let at = |fits: &dyn Fn(&str) -> bool| all.iter().position(|n| fits(&n.to_lowercase()));
    at(&|n| n == part).or_else(|| at(&|n| n.contains(&part)))
}

/// The voices of the system, and the natural ones.
#[derive(Default)]
pub struct Speaker {
    system: System,
    natural: Option<kokoro::Reader>,
    /// The text that the natural voice reads.
    reading: String,
    /// The volume, and when it was read: that takes about 2 ms.
    volume: Cell<Option<(Instant, Option<f32>)>>,
}

impl Speaker {
    /// Returns at once; a new text replaces the one being read.
    pub fn say(&mut self, answer: &str, how: &Voice) {
        self.hush();
        let voice = how.name.as_deref().and_then(kokoro::number);
        // After a failure the system's voice reads one answer; then it is tried again.
        let failed = self.natural.as_ref().and_then(|n| n.failed.lock().ok()?.take());
        let ready = failed.is_none() && have_model(&kokoro::KOKORO) == Ok(true) && english::can_read(answer);
        let Some(voice) = voice.filter(|_| ready) else {
            return self.system.say(answer, how);
        };
        let speed = match how.speed {
            Speed::Slow => 0.8,
            Speed::Normal => 1.0,
            Speed::Fast => 1.3,
        };
        let reader = self.natural.get_or_insert_with(kokoro::Reader::start);
        self.reading = spoken(answer);
        reader.say(self.reading.clone(), voice, speed);
    }

    /// Why the natural voice could not read the last text.
    pub fn failure(&self) -> Option<String> {
        self.natural.as_ref()?.failed.lock().ok()?.clone()
    }

    /// Let go of the natural voice and its files.
    pub fn drop_natural(&mut self) {
        self.hush();
        self.natural = None;
    }

    pub fn hush(&self) {
        self.system.hush();
        if let Some(n) = &self.natural {
            n.hush();
        }
    }

    /// While the natural voice reads: its text, where it is heard, and whether
    /// it is right now. The other voices do not tell.
    pub fn natural(&self) -> Option<(&str, Place, bool)> {
        let reader = self.natural.as_ref().filter(|n| n.is_speaking())?;
        let (name, sounds) = reader.output();
        let fresh = self
            .volume
            .get()
            .filter(|(at, _)| at.elapsed() < Duration::from_millis(100));
        let (at, volume) = fresh.unwrap_or_else(|| (Instant::now(), volume()));
        self.volume.set(Some((at, volume)));
        Some((&self.reading, Place { name, volume }, sounds))
    }

    /// What the user heard of the text that the natural voice reads.
    pub fn heard(&self) -> &str {
        let end = self.natural.as_ref().map_or(0, |n| n.heard());
        self.reading.get(..end).unwrap_or_default()
    }

    /// The natural voice reads on quietly, or as loud as before.
    pub fn dim(&self, on: bool) {
        if let Some(n) = &self.natural {
            n.dim(on);
        }
    }

    pub fn is_speaking(&self) -> bool {
        self.system.is_speaking() || self.natural.as_ref().is_some_and(|n| n.is_speaking())
    }
}

/// How loud the sound output is set, from 0 to 1.
#[cfg(windows)]
pub(super) fn volume() -> Option<f32> {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
    let read = || unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let output = all.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let volume: IAudioEndpointVolume = output.Activate(CLSCTX_ALL, None)?;
        let is_mute = volume.GetMute()?.as_bool();
        windows::core::Result::Ok(if is_mute {
            0.0
        } else {
            volume.GetMasterVolumeLevelScalar()?
        })
    };
    read().ok()
}

/// shortcut: not read here, so every answer is measured anew; CoreAudio could tell.
#[cfg(not(windows))]
pub(super) fn volume() -> Option<f32> {
    None
}

/// shortcut: Windows and macOS only; on Linux speech-dispatcher could do it.
#[derive(Default)]
struct System {
    #[cfg(windows)]
    voice: Option<windows::Win32::Media::Speech::ISpVoice>,
    #[cfg(target_os = "macos")]
    voice: std::cell::RefCell<Option<std::process::Child>>,
    /// The name asked for last, and the voice found for it.
    #[cfg(target_os = "macos")]
    found: (Option<String>, Option<String>),
}

/// The names of the voices on this computer.
#[cfg(target_os = "macos")]
pub fn voices() -> Vec<String> {
    let out = std::process::Command::new("/usr/bin/say").args(["-v", "?"]).output();
    let out = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    out.unwrap_or_default().lines().filter_map(name_of).collect()
}

/// The name in a line such as `Samantha            en_US    # Hello!`.
#[cfg(any(target_os = "macos", test))]
fn name_of(line: &str) -> Option<String> {
    let (name, _language) = line.split('#').next()?.trim_end().rsplit_once(char::is_whitespace)?;
    Some(name.trim_end().to_string()).filter(|n| !n.is_empty())
}

#[cfg(target_os = "macos")]
impl System {
    /// Returns at once; a new text replaces the one being read.
    pub fn say(&mut self, answer: &str, how: &Voice) {
        use std::io::Write;
        use std::process::{Command, Stdio};
        self.hush();
        // Not found is looked up again: a voice can still be downloading.
        if self.found.0 != how.name || self.found.1.is_none() && how.name.is_some() {
            let name = how.name.as_ref().and_then(|part| {
                let mut all = voices();
                pick(&all, part).map(|i| all.swap_remove(i))
            });
            self.found = (how.name.clone(), name);
        }
        let mut say = Command::new("/usr/bin/say");
        if let Some(name) = &self.found.1 {
            say.args(["-v", name]);
        }
        // Words a minute.
        match how.speed {
            Speed::Slow => _ = say.args(["-r", "130"]),
            Speed::Normal => {}
            Speed::Fast => _ = say.args(["-r", "240"]),
        }
        // The text goes in by a pipe, so it cannot be taken for an option.
        let Ok(mut voice) = say.stdin(Stdio::piped()).spawn() else {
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
impl Drop for System {
    fn drop(&mut self) {
        self.hush();
    }
}

/// The names of the voices on this computer.
#[cfg(windows)]
pub fn voices() -> Vec<String> {
    installed().into_iter().map(|(name, _)| name).collect()
}

/// The voices of Windows, the newer ones first. COM must run on this thread.
#[cfg(windows)]
fn installed() -> Vec<(String, windows::Win32::Media::Speech::ISpObjectToken)> {
    use windows::Win32::Media::Speech::{ISpObjectTokenCategory, SpObjectTokenCategory};
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
    use windows::core::{HSTRING, PCWSTR};
    let mut all: Vec<(String, _)> = Vec::new();
    for kind in ["Speech_OneCore", "Speech"] {
        let id = HSTRING::from(format!(r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\{kind}\Voices"));
        // SAFETY: the texts outlive the calls, and each name is freed once, after it was copied.
        let _ = unsafe {
            (|| -> windows::core::Result<()> {
                let list: ISpObjectTokenCategory = CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL)?;
                list.SetId(&id, false)?;
                let list = list.EnumTokens(PCWSTR::null(), PCWSTR::null())?;
                let mut n = 0;
                list.GetCount(&mut n)?;
                for i in 0..n {
                    // One that is broken does not hide the others.
                    let named = list.Item(i).and_then(|v| Ok((v.GetStringValue(PCWSTR::null())?, v)));
                    let Ok((raw, voice)) = named else { continue };
                    let name = raw.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(raw.0.cast()));
                    // The older kind has most of them once more, as "... Desktop".
                    let newer = name.replace(" Desktop", "");
                    if !name.is_empty() && !all.iter().any(|(n, _)| *n == newer) {
                        all.push((name, voice));
                    }
                }
                Ok(())
            })()
        };
    }
    all
}

#[cfg(windows)]
impl System {
    /// Returns at once; a new text replaces the one being read.
    pub fn say(&mut self, answer: &str, how: &Voice) {
        use windows::Win32::Media::Speech::SpVoice;
        use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
        if self.voice.is_none() {
            // SAFETY: the window library has started COM on this thread, and the
            // voice never leaves it. Without a voice the answer is only shown.
            self.voice = unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_ALL) }.ok();
        }
        self.hush();
        if let Some(v) = &self.voice {
            let chosen = how.name.as_ref().and_then(|part| {
                let mut all = installed();
                let names: Vec<String> = all.iter().map(|(n, _)| n.clone()).collect();
                pick(&names, part).map(|i| all.swap_remove(i).1)
            });
            let rate = match how.speed {
                Speed::Slow => -3,
                Speed::Normal => 0,
                Speed::Fast => 4,
            };
            // SAFETY: both live on this thread. If it fails, the voice from before reads.
            let _ = unsafe { v.SetVoice(chosen.as_ref()).and_then(|()| v.SetRate(rate)) };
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
            unsafe {
                let text = windows::core::HSTRING::from(text);
                if v.Speak(&text, how, None).is_err() && v.SetVoice(None).is_ok() {
                    let _ = v.Speak(&text, how, None);
                }
            }
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn voices() -> Vec<String> {
    Vec::new()
}

#[cfg(not(any(windows, target_os = "macos")))]
impl System {
    pub fn say(&mut self, answer: &str, how: &Voice) {
        let _ = (spoken(answer), pick(&[], how.name.as_deref().unwrap_or_default()));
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

    #[cfg(windows)]
    #[test]
    fn reads_the_volume() {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let volume = volume();
        // A computer without a sound output has none.
        assert!(volume.is_none_or(|v| (0.0..=1.0).contains(&v)));
    }

    #[test]
    fn finds_the_voice_that_was_meant() {
        let all = ["Microsoft Mark - English", "Eva", "Eva Premium"].map(String::from);
        assert_eq!(pick(&all, "mark"), Some(0));
        assert_eq!(pick(&all, "eva"), Some(1), "the whole name comes first");
        assert_eq!(pick(&all, "premium"), Some(2));
        assert_eq!(pick(&all, "nobody"), None);
        let name = |l| name_of(l).unwrap();
        assert_eq!(
            name("Samantha            en_US    # Hello! My name is Samantha."),
            "Samantha"
        );
        assert_eq!(name("Eddy (English (UK)) en_GB    # Hello! #1"), "Eddy (English (UK))");
    }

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
        let mut s = System::default();
        let how = Voice {
            name: voices().pop(),
            speed: Speed::Fast,
        };
        assert!(!s.is_speaking());
        s.say(
            "This is a long answer, long enough to be still going on when it is looked at.",
            &how,
        );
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
        let mut s = System::default();
        s.hush();
        s.say("", &Voice::default());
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
        let all = voices();
        assert!(!all.is_empty());
        for name in all {
            let how = Voice {
                name: Some(name.clone()),
                speed: Speed::Fast,
            };
            s.say(
                "This is a long answer, long enough to be still going on when it is looked at, and then some more.",
                &how,
            );
            // SAFETY: the voice is used on this thread only, and the name is read before it is freed.
            let used = unsafe {
                voice
                    .GetVoice()
                    .and_then(|t| t.GetStringValue(windows::core::PCWSTR::null()))
            }
            .unwrap();
            println!("{name}");
            assert_eq!(unsafe { used.to_string() }.unwrap(), name);
            assert!(speaks(), "{name}");
            s.hush();
            assert!(!speaks(), "{name}");
        }
    }
}
