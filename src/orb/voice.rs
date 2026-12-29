//! Speech to text. The microphone is open only while the user holds the orb,
//! or from one press to the next when hands-free is on.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use sha2::{Digest, Sha256};
use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig};

use super::words;
use crate::agent::{Model, check_url};
use crate::{config, instant};

pub enum Heard {
    /// The microphone is running: speak now.
    Live,
    /// Getting the speech model, in percent.
    Loading(u64),
    /// A command or a part of the request, while the user still speaks. It is not in `Text`.
    Part(String),
    /// What was said, or the rest of it.
    Text(String),
    Failed(String),
}

pub struct Voice {
    hold: Sender<Hold>,
    /// What was heard, and in which take.
    pub heard: Receiver<(u64, Heard)>,
    level: Arc<AtomicU32>,
    /// The orb itself is speaking.
    deaf: Arc<AtomicBool>,
}

/// Longest request kept, so a stuck key cannot fill the memory.
const MAX_SECONDS: usize = 120;
/// The model is let go after this long without a request.
const KEEP_MODEL: Duration = Duration::from_secs(300);
/// Long recordings are read in pieces, to bound the memory.
const PIECE_SECONDS: usize = 28;
/// Tenths of a second without a word that end a command.
const PAUSE: usize = 4;
/// Tenths of a second without a word that end a part of any other request.
const LONG_PAUSE: usize = 8;
/// How many tenths longer a pause has to be when nobody lets go of a key.
const HANDS_FREE_PAUSE: usize = 6;
/// Speech without a pause that goes on longer waits for the end.
const LONGEST_PART: usize = 25;
/// Below this there is no speech.
const SILENCE: f32 = 0.004;

/// NVIDIA's Parakeet TDT 0.6B (CC BY 4.0), made smaller by the sherpa-onnx project.
pub struct Speech {
    pub from: &'static str,
    pub folder: &'static str,
    /// Encoder, decoder, joiner and words: name, size and SHA-256.
    pub files: [(&'static str, u64, &'static str); 4],
}
/// v2: English only, and better at it.
pub static ENGLISH: Speech = Speech {
    from: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/84b478d541cdbf0c296a7ab5f1e20a6f8f998114/",
    folder: "parakeet-tdt-0.6b-v2",
    files: [
        (
            "encoder.int8.onnx",
            652_282_309,
            "92a10bd9c23936ea0566c29f963bc57c2a5df4261b6a8921c39abea66557ca8b",
        ),
        (
            "decoder.int8.onnx",
            7_257_753,
            "4d097bae3bac5c96018d5293ba39f1b657296102b142affda40378f38b020f41",
        ),
        (
            "joiner.int8.onnx",
            1_739_080,
            "77a29f3e5ac7d37074e0af465391b80f314015d5b97f0f90c6c7767f1d56f428",
        ),
        (
            "tokens.txt",
            9_384,
            "ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d",
        ),
    ],
};
/// v3: 25 European languages; it hears which one.
pub static EUROPEAN: Speech = Speech {
    from: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/47ae16ffe8296c615b38407145d645adf5f9e8c0/",
    folder: "parakeet-tdt-0.6b-v3",
    files: [
        (
            "encoder.int8.onnx",
            653_312_901,
            "269c3819b33395c9a85b68afa6378d76cb52ccb2f38cb9e657285c23e0a1ebe8",
        ),
        (
            "decoder.int8.onnx",
            11_845_274,
            "0222a86147299d4dee90edf95b6d13827edb42ad8b7c9cf0b2582f030937c0b5",
        ),
        (
            "joiner.int8.onnx",
            6_355_277,
            "cbd02f3696e9944970111fb439d9c3fd365a80374565f13f2b9c7007d253fc98",
        ),
        (
            "tokens.txt",
            93_939,
            "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d",
        ),
    ],
};
/// The model of version 0.2, which this one replaces.
const OLD_FILES: [&str; 3] = [
    "base.en-encoder.int8.onnx",
    "base.en-decoder.int8.onnx",
    "base.en-tokens.txt",
];

/// The model on this computer, once it is needed, and the user's own words.
#[derive(Default)]
struct Ears {
    words: Vec<String>,
    /// With the words as the model writes them.
    model: Option<(OfflineRecognizer, String)>,
}

impl Ears {
    /// Take the words from the settings, where they may have changed.
    fn learn(&mut self) {
        if let Ok(c) = config::load()
            && c.words != self.words
        {
            (self.words, self.model) = (c.words, None);
        }
    }
}

#[derive(PartialEq)]
enum Hold {
    /// The number of the take.
    On(u64),
    /// Only say how loud it is, until the next one.
    Try(u64),
    /// Listen until the next one, and hand over what is said between long pauses.
    Open(u64),
    Off,
    /// Let go, and forget what was said.
    Cancel,
}

impl Voice {
    /// `online`: a speech service to use instead of `local`, the model on this computer.
    /// `parts`: hand over all that was said at a pause, not only commands.
    /// `wake` is called whenever there is something new in `heard`.
    pub fn start(
        online: Option<Model>,
        local: &'static Speech,
        mic: Option<String>,
        parts: bool,
        wake: impl Fn() + Send + 'static,
    ) -> Voice {
        let (hold, holds) = channel();
        let (tx, heard) = channel();
        let level = Arc::new(AtomicU32::new(0));
        let loud = level.clone();
        let deaf = Arc::new(AtomicBool::new(false));
        let is_deaf = deaf.clone();
        std::thread::spawn(move || {
            let mut ears = Ears::default();
            loop {
                match holds.recv_timeout(KEEP_MODEL) {
                    Ok(Hold::On(take)) => {
                        ears.learn();
                        let say = |h| {
                            let _ = tx.send((take, h));
                            wake();
                        };
                        match request(
                            &holds,
                            online.as_ref().ok_or(local),
                            mic.as_deref(),
                            parts,
                            &mut ears,
                            &loud,
                            &say,
                        ) {
                            Ok(Some(text)) => say(Heard::Text(text)),
                            Ok(None) => {}
                            Err(e) => say(Heard::Failed(e)),
                        }
                    }
                    Ok(Hold::Try(take)) => {
                        let say = |h| {
                            let _ = tx.send((take, h));
                            wake();
                        };
                        let tried = microphone(mic.as_deref())
                            .and_then(|(d, _)| record(&d, &holds, &loud, None, &say, &mut |_, _, _| false));
                        if let Err(e) = tried {
                            say(Heard::Failed(e));
                        }
                    }
                    Ok(Hold::Open(take)) => {
                        ears.learn();
                        let say = |h| {
                            let _ = tx.send((take, h));
                            wake();
                        };
                        let by = online.as_ref().ok_or(local);
                        let done = stay_open(&holds, by, mic.as_deref(), &mut ears, &loud, &is_deaf, &say);
                        if let Err(e) = done {
                            say(Heard::Failed(e));
                        }
                    }
                    Ok(_) => {}
                    Err(RecvTimeoutError::Timeout) => ears.model = None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });
        Voice {
            hold,
            heard,
            level,
            deaf,
        }
    }

    /// What the model on this computer hears in a recording.
    #[cfg(test)]
    pub fn text_of(local: &Speech, samples: &[f32], rate: usize) -> Result<String, String> {
        read(local, &mut Ears::default(), samples, rate)
    }

    pub fn start_take(&self, take: u64) {
        let _ = self.hold.send(Hold::On(take));
    }

    /// Find out whether the microphone hears the user. `cancel` ends it.
    pub fn try_out(&self, take: u64) {
        let _ = self.hold.send(Hold::Try(take));
    }

    /// Hear every request until `cancel`.
    pub fn open(&self, take: u64) {
        let _ = self.hold.send(Hold::Open(take));
    }

    /// Hear nothing for now when hands-free, or the orb would obey itself.
    pub fn set_deaf(&self, deaf: bool) {
        self.deaf.store(deaf, Relaxed);
    }

    pub fn end_take(&self) {
        let _ = self.hold.send(Hold::Off);
    }

    pub fn cancel(&self) {
        let _ = self.hold.send(Hold::Cancel);
    }

    /// How loud it is right now, 0 to 1.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Relaxed))
    }
}

/// One request: from the press to the text, or None when it was cancelled.
/// `by`: the speech service, or the model on this computer.
fn request(
    holds: &Receiver<Hold>,
    by: Result<&Model, &Speech>,
    mic: Option<&str>,
    parts: bool,
    ears: &mut Ears,
    level: &Arc<AtomicU32>,
    say: &impl Fn(Heard),
) -> Result<Option<String>, String> {
    if let Err(local) = by
        && !have_model(local)?
    {
        fetch_model(local, say)?;
        return Err("The speech model is ready. Hold and speak.".into());
    }
    let (device, name) = microphone(mic)?;
    // While the user speaks, a service would have to be paid for every pause.
    let mut now = |samples: &[f32], rate, long| {
        let text = match by {
            Ok(_) => return false,
            Err(local) => read(local, ears, samples, rate).unwrap_or_default(),
        };
        // One word is more often a breath or a "so" than a request.
        let whole = parts && long && text.split_whitespace().nth(1).is_some();
        let enough = whole || instant::is_clear(&text);
        if enough {
            say(Heard::Part(text));
        }
        enough
    };
    let Some((rate, mut samples, done)) = record(&device, holds, level, None, say, &mut now)? else {
        return Ok(None);
    };
    samples.drain(..done);
    let silent = samples.len() < rate / 4 || loudest(&samples, rate) < SILENCE;
    if silent && done > 0 {
        return Ok(Some(String::new()));
    }
    // Speech models can make up words when they are given silence.
    if silent {
        return Err(format!(
            "I heard nothing from {name}. Is it the right microphone? \"mic\" in the settings picks another."
        ));
    }
    let text = match by {
        Ok(service) => ask_service(service, &ears.words, &samples, rate)?,
        Err(local) => read(local, ears, &samples, rate)?,
    };
    match text.trim() {
        "" if done == 0 => Err("I did not catch that.".into()),
        t => Ok(Some(t.into())),
    }
}

/// Hands-free: every request that is followed by a long pause, until a key.
fn stay_open(
    holds: &Receiver<Hold>,
    by: Result<&Model, &Speech>,
    mic: Option<&str>,
    ears: &mut Ears,
    level: &Arc<AtomicU32>,
    deaf: &Arc<AtomicBool>,
    say: &impl Fn(Heard),
) -> Result<(), String> {
    if let Err(local) = by
        && !have_model(local)?
    {
        fetch_model(local, say)?;
    }
    let (device, _) = microphone(mic)?;
    let mut now = |samples: &[f32], rate, long| {
        if long {
            ears.learn();
            let text = match by {
                Ok(service) => ask_service(service, &ears.words, samples, rate),
                Err(local) => read(local, ears, samples, rate),
            };
            match text {
                Ok(t) if t.trim().is_empty() => {}
                Ok(t) => say(Heard::Text(t.trim().into())),
                Err(e) => say(Heard::Failed(e)),
            }
        }
        long
    };
    record(&device, holds, level, Some(deaf), say, &mut now).map(|_| ())
}

fn rms(s: &[f32]) -> f32 {
    (s.iter().map(|v| v * v).sum::<f32>() / s.len().max(1) as f32).sqrt()
}

/// From 0 to 1, as `Voice::level` gives it.
pub(super) fn loudness(s: &[f32]) -> f32 {
    (rms(s) * 9.0).min(1.0)
}

/// Finds what can be handed over in a recording that still grows.
#[derive(Default)]
struct Parts {
    /// Samples that need no more reading: they were handed over.
    done: usize,
    /// Where the last pause that was read began, and whether it was a long one.
    read: (usize, bool),
    /// Tenths that a long pause has to be longer.
    patience: usize,
}

impl Parts {
    /// `now` reads some speech, knows if the pause was long, and says whether it took it.
    fn find(&mut self, tape: &Mutex<Vec<f32>>, rate: usize, now: &mut dyn FnMut(&[f32], usize, bool) -> bool) {
        let speech = {
            let Ok(tape) = tape.lock() else { return };
            let new = &tape[self.done..];
            if new.len() > rate * LONGEST_PART {
                return;
            }
            let Some((end, quiet)) = pause(new, rate) else {
                return;
            };
            let (end, long) = (self.done + end, quiet >= LONG_PAUSE + self.patience);
            if (end, long) == self.read {
                return;
            }
            self.read = (end, long);
            tape[self.done..end].to_vec()
        };
        if now(&speech, rate, self.read.1) {
            self.done = self.read.0;
        }
    }
}

/// Keep an open recording short: without what was handed over, without silence,
/// False: it is talk or noise that never pauses.
fn trim(tape: &mut Vec<f32>, parts: &mut Parts, rate: usize) -> bool {
    let quiet = tape.len() > rate * 3 && loudest(tape, rate) < SILENCE;
    let gone = match parts.done {
        0 if quiet => tape.len() - rate,
        done => done,
    };
    if gone > 0 {
        tape.drain(..gone);
        (parts.done, parts.read) = (0, (0, false));
    }
    tape.len() <= rate * LONGEST_PART
}

/// Where the last word ended, when a pause follows it, and the tenths it lasts.
fn pause(samples: &[f32], rate: usize) -> Option<(usize, usize)> {
    let tenth = rate / 10;
    let loud: Vec<f32> = samples.chunks_exact(tenth).map(rms).collect();
    // Not from the loudest two: next to a tap on the desk, speech is silence.
    let mut sorted = loud.clone();
    sorted.sort_by(|a, b| b.total_cmp(a));
    let floor = (sorted.get(2).copied().unwrap_or(0.0) * 0.12).max(SILENCE);
    let last = loud.iter().rposition(|l| *l > floor)?;
    // One more tenth, for the soft end of a word.
    let quiet = loud.len() - 1 - last;
    (quiet >= PAUSE).then_some(((last + 2) * tenth, quiet))
}

/// The loudest tenth of a second.
fn loudest(samples: &[f32], rate: usize) -> f32 {
    samples.chunks(rate / 10).map(rms).fold(0.0, f32::max)
}

pub fn microphones() -> Vec<String> {
    let found = cpal::default_host().input_devices();
    let names = found.into_iter().flatten();
    names
        .filter_map(|d| Some(d.description().ok()?.name().to_string()))
        .collect()
}

/// The one whose name holds `wanted`, or the system's default.
fn microphone(wanted: Option<&str>) -> Result<(cpal::Device, String), String> {
    let host = cpal::default_host();
    let name = |d: &cpal::Device| d.description().map(|d| d.name().to_string()).unwrap_or_default();
    let device = match wanted {
        None => host.default_input_device().ok_or("There is no microphone.")?,
        Some(w) => host
            .input_devices()
            .map_err(|e| e.to_string())?
            .find(|d| name(d).to_lowercase().contains(w))
            .ok_or(format!("There is no microphone called {w:?}."))?,
    };
    let name = name(&device);
    Ok((device, name))
}

fn no_mic(e: cpal::Error) -> String {
    format!("The microphone does not work: {e}")
}

/// An open microphone, for as long as it is kept.
pub(super) struct Mic {
    _stream: cpal::Stream,
    tape: Arc<Mutex<Vec<f32>>>,
    pub rate: i32,
}

impl Mic {
    pub fn open(wanted: Option<&str>) -> Result<Mic, String> {
        let (device, _) = microphone(wanted)?;
        let config = device.default_input_config().map_err(no_mic)?;
        let tape = Arc::new(Mutex::new(Vec::new()));
        let input = Input {
            device: &device,
            config: config.config(),
            tape: tape.clone(),
            level: Arc::default(),
            first: channel().0,
            deaf: None,
        };
        Ok(Mic {
            _stream: input.start(config.sample_format())?,
            tape,
            rate: config.sample_rate() as i32,
        })
    }

    /// What it heard since the last time.
    pub fn take(&self) -> Vec<f32> {
        self.tape
            .lock()
            .map(|mut t| std::mem::take(&mut *t))
            .unwrap_or_default()
    }
}

/// The recording up to the next `Hold`, its rate and how much `now` took of it.
/// `open`: go on without an end, except that nothing is heard while this is set.
fn record(
    device: &cpal::Device,
    holds: &Receiver<Hold>,
    level: &Arc<AtomicU32>,
    open: Option<&Arc<AtomicBool>>,
    say: &impl Fn(Heard),
    now: &mut dyn FnMut(&[f32], usize, bool) -> bool,
) -> Result<Option<(usize, Vec<f32>, usize)>, String> {
    let config = device.default_input_config().map_err(no_mic)?;
    let rate = config.sample_rate() as usize;
    let tape = Arc::new(Mutex::new(Vec::new()));
    let (first, live) = channel();
    let input = Input {
        device,
        config: config.config(),
        tape: tape.clone(),
        level: level.clone(),
        first,
        deaf: open.cloned(),
    };
    let stream = input.start(config.sample_format())?;
    if live.recv_timeout(Duration::from_secs(3)).is_ok() {
        say(Heard::Live);
    }
    let started = Instant::now();
    let mut parts = Parts {
        patience: if open.is_some() { HANDS_FREE_PAUSE } else { 0 },
        ..Default::default()
    };
    let end = loop {
        match holds.recv_timeout(Duration::from_millis(50)) {
            Err(RecvTimeoutError::Timeout) if open.is_some() => {
                parts.find(&tape, rate, now);
                if tape.lock().is_ok_and(|mut t| !trim(&mut t, &mut parts, rate)) {
                    level.store(0, Relaxed);
                    return Err("I heard no pause for 25 seconds, so I stopped listening.".into());
                }
            }
            Err(RecvTimeoutError::Timeout) if started.elapsed().as_secs() < MAX_SECONDS as u64 => {
                parts.find(&tape, rate, now);
            }
            end => break end,
        }
    };
    drop(stream);
    level.store(0, Relaxed);
    let samples = std::mem::take(&mut *tape.lock().map_err(|e| e.to_string())?);
    Ok((end != Ok(Hold::Cancel)).then_some((rate, samples, parts.done)))
}

struct Input<'a> {
    device: &'a cpal::Device,
    config: cpal::StreamConfig,
    tape: Arc<Mutex<Vec<f32>>>,
    level: Arc<AtomicU32>,
    first: Sender<()>,
    deaf: Option<Arc<AtomicBool>>,
}

impl Input<'_> {
    fn start(self, format: SampleFormat) -> Result<cpal::Stream, String> {
        let stream = match format {
            SampleFormat::F32 => self.stream::<f32>(),
            SampleFormat::I16 => self.stream::<i16>(),
            SampleFormat::U16 => self.stream::<u16>(),
            SampleFormat::I32 => self.stream::<i32>(),
            SampleFormat::U8 => self.stream::<u8>(),
            other => return Err(format!("The microphone gives {other} sound, which is not supported.")),
        }
        .map_err(no_mic)?;
        stream.play().map_err(no_mic)?;
        Ok(stream)
    }

    fn stream<T: SizedSample>(self) -> Result<cpal::Stream, cpal::Error>
    where
        f32: FromSample<T>,
    {
        let channels = self.config.channels.max(1) as usize;
        let most = self.config.sample_rate as usize * MAX_SECONDS;
        let (tape, level, first, deaf) = (self.tape, self.level, self.first, self.deaf);
        self.device.build_input_stream(
            self.config,
            move |data: &[T], _: &_| {
                let mono: Vec<f32> = data
                    .chunks(channels)
                    .map(|f| f.iter().map(|s| f32::from_sample_(*s)).sum::<f32>() / channels as f32)
                    .collect();
                level.store(loudness(&mono).to_bits(), Relaxed);
                let hears = deaf.as_ref().is_none_or(|d| !d.load(Relaxed));
                if hears && let Ok(mut t) = tape.lock() {
                    let room = most.saturating_sub(t.len());
                    t.extend(mono.iter().take(room));
                }
                let _ = first.send(());
            },
            |e| {
                // A gap of a few samples; the words survive it.
                if e.kind() != cpal::ErrorKind::Xrun {
                    eprintln!("spacelaunch: microphone: {e}");
                }
            },
            None,
        )
    }
}

pub fn model_dir(speech: &Speech) -> Result<PathBuf, String> {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
    };
    Ok(base
        .ok_or("no folder for the speech model")?
        .join("spacelaunch")
        .join(speech.folder))
}

/// Files get their name only once their content is checked, so the size is enough here.
pub fn have_model(speech: &Speech) -> Result<bool, String> {
    let dir = model_dir(speech)?;
    let whole = |(name, size, _): &(&str, u64, &str)| dir.join(name).metadata().is_ok_and(|m| m.len() == *size);
    Ok(speech.files.iter().all(whole))
}

impl Speech {
    pub fn megabytes(&self) -> u64 {
        self.files.iter().map(|f| f.1).sum::<u64>() / 1_000_000
    }
}

/// Get the model before the user first speaks. Counts the percent that is
/// here, and goes above 100 when it failed.
pub fn prepare(speech: &'static Speech) -> Arc<AtomicU32> {
    let got = Arc::new(AtomicU32::new(0));
    let count = got.clone();
    std::thread::spawn(move || {
        let say = |h: Heard| {
            if let Heard::Loading(n) = h {
                // 100 means that all of it was checked too.
                count.store((n as u32).min(99), Relaxed);
            }
        };
        let done = have_model(speech).and_then(|have| if have { Ok(()) } else { fetch_model(speech, &say) });
        count.store(if done.is_ok() { 100 } else { 101 }, Relaxed);
    });
    got
}

fn fetch_model(speech: &Speech, say: &impl Fn(Heard)) -> Result<(), String> {
    let dir = model_dir(speech)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    drop_parts(&dir, Duration::from_secs(3600));
    let total: u64 = speech.files.iter().map(|f| f.1).sum();
    let mut got = 0;
    for (name, size, hash) in speech.files {
        fetch(&dir, speech.from, name, size, hash, |n| {
            let before = got * 100 / total;
            got += n;
            if got * 100 / total != before {
                say(Heard::Loading(got * 100 / total));
            }
            true
        })
        .map_err(|e| format!("Could not get the speech model: {e}"))?;
    }
    for old in OLD_FILES {
        let _ = std::fs::remove_file(dir.with_file_name(old));
    }
    Ok(())
}

/// A file that is not whole yet. Whatever ends the download, it does not stay.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Delete what stopped downloads left, when nothing was added to it for so long.
pub fn drop_parts(dir: &Path, age: Duration) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = e.metadata().and_then(|m| m.modified()).map(|t| t.elapsed());
        let is_old = old.is_ok_and(|t| t.unwrap_or_default() >= age);
        if is_old && e.path().extension().is_some_and(|x| x == "part") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// `more` hears how much came, and says whether to go on.
pub fn fetch(
    dir: &Path,
    from: &str,
    name: &str,
    size: u64,
    hash: &str,
    mut more: impl FnMut(u64) -> bool,
) -> Result<(), String> {
    let mut from = ureq::get(format!("{from}{name}"))
        .config()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        // Long enough for a slow line, but a dead one must end.
        .timeout_recv_body(Some(Duration::from_secs(3600)))
        .build()
        .call()
        .map_err(|e| e.to_string())?
        .into_body()
        .into_reader()
        .take(size + 1);
    // One of its own: two that wrote the same file would mix up their parts.
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    let number = NUMBER.fetch_add(1, Relaxed);
    let part = Part(dir.join(format!("{name}.{}-{number}.part", std::process::id())));
    let mut to = std::fs::File::create(&part.0).map_err(|e| e.to_string())?;
    let (mut sum, mut buf) = (Sha256::new(), vec![0; 1 << 16]);
    loop {
        let n = from.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        sum.update(&buf[..n]);
        to.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        if !more(n as u64) {
            return Err("stopped".into());
        }
    }
    drop(to);
    let sum: String = sum.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if sum != hash {
        return Err(format!("{name} is not the expected file"));
    }
    // Stopped after the last part came.
    if !more(0) {
        return Err("stopped".into());
    }
    std::fs::rename(&part.0, dir.join(name)).map_err(|e| e.to_string())
}

fn read(speech: &Speech, ears: &mut Ears, samples: &[f32], rate: usize) -> Result<String, String> {
    if ears.model.is_none() {
        let dir = model_dir(speech)?;
        let file = |i: usize| Some(dir.join(speech.files[i].0).to_string_lossy().into_owned());
        let mut c = OfflineRecognizerConfig::default();
        c.model_config.transducer.encoder = file(0);
        c.model_config.transducer.decoder = file(1);
        c.model_config.transducer.joiner = file(2);
        c.model_config.tokens = file(3);
        c.model_config.model_type = Some("nemo_transducer".into());
        c.model_config.num_threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(8)) as i32 / 2 + 1;
        let tokens = std::fs::read_to_string(dir.join(speech.files[3].0)).unwrap_or_default();
        let hints = words::hints(&ears.words, &tokens);
        if !hints.is_empty() {
            c.decoding_method = Some("modified_beam_search".into());
            c.hotwords_score = words::STRENGTH;
        }
        ears.model = OfflineRecognizer::create(&c).map(|m| (m, hints));
    }
    let (m, hints) = ears.model.as_ref().ok_or("The speech model could not be opened.")?;
    // shortcut: a word on the 28-second edge can be cut; look for a pause there if long requests matter.
    let piece = |s: &[f32]| {
        let stream = match &**hints {
            "" => m.create_stream(),
            own => {
                let stream = m.create_stream_with_hotwords(own);
                // Without this it can leave out whole sentences.
                stream.set_option("length_reward", "0.5");
                stream
            }
        };
        stream.accept_waveform(rate as i32, s);
        m.decode(&stream);
        stream.get_result().map(|r| r.text.trim().to_string())
    };
    let text: Option<Vec<String>> = samples.chunks(PIECE_SECONDS * rate).map(piece).collect();
    Ok(text.ok_or("The speech model gave no answer.")?.join(" "))
}

fn wav(samples: &[f32], rate: usize) -> Vec<u8> {
    let (rate, size) = (rate as u32, samples.len() as u32 * 2);
    let mut out = Vec::with_capacity(44 + size as usize);
    out.extend(b"RIFF");
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend(rate.to_le_bytes());
    out.extend((rate * 2).to_le_bytes());
    out.extend(b"\x02\0\x10\0data");
    out.extend(size.to_le_bytes());
    out.extend(
        samples
            .iter()
            .flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()),
    );
    out
}

/// An OpenAI-style `/audio/transcriptions` service.
fn ask_service(m: &Model, words: &[String], samples: &[f32], rate: usize) -> Result<String, String> {
    const EDGE: &str = "spacelaunch-3f1c9a7e52d84b60";
    check_url(&m.url)?;
    let mut body = format!(
        "--{EDGE}\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\n{}\r\n--{EDGE}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.wav\"\r\nContent-Type: audio/wav\r\n\r\n",
        m.name
    )
    .into_bytes();
    body.extend(wav(samples, rate));
    if !words.is_empty() {
        let own = words.join(", ");
        body.extend(format!("\r\n--{EDGE}\r\nContent-Disposition: form-data; name=\"prompt\"\r\n\r\n{own}").bytes());
    }
    body.extend(format!("\r\n--{EDGE}--\r\n").bytes());
    let mut call = ureq::post(format!("{}/audio/transcriptions", m.url.trim_end_matches('/')))
        .config()
        .timeout_global(Some(Duration::from_secs(60)))
        .max_redirects(0)
        .build()
        .header("Content-Type", format!("multipart/form-data; boundary={EDGE}"));
    if let Some(k) = &m.key {
        call = call.header("Authorization", format!("Bearer {k}"));
    }
    let answer = call.send(&body[..]).and_then(|mut r| r.body_mut().read_to_string());
    let answer = answer.map_err(|e| format!("The speech service failed: {e}"))?;
    let v: serde_json::Value = serde_json::from_str(&answer).map_err(|_| "The speech service gave no text.")?;
    Ok(v["text"].as_str().ok_or("The speech service gave no text.")?.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `size` bytes from this computer; stopped at the call of `more` with this number.
    fn fetch_and_stop(size: usize, stop_at: usize) -> (Result<(), String>, Vec<String>, usize) {
        use std::io::{BufRead, BufReader};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let from = format!("http://{}/", server.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut s, _) = server.accept().unwrap();
            let asked = BufReader::new(s.try_clone().unwrap());
            asked
                .lines()
                .take_while(|l| l.as_ref().is_ok_and(|l| !l.is_empty()))
                .count();
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n"
            );
            let _ = s.write_all(&vec![7; size]);
        });
        let dir = std::env::temp_dir().join(format!("spacelaunch-fetch-{}-{size}-{stop_at}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let hash: String = Sha256::digest(vec![7u8; size])
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let (mut calls, mut last) = (0, 1);
        let said = fetch(&dir, &from, "setup", size as u64, &hash, |n| {
            (calls, last) = (calls + 1, n);
            calls != stop_at && (n > 0 || stop_at != 0)
        });
        let files = std::fs::read_dir(&dir)
            .unwrap()
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect();
        assert!(said.is_err() == (stop_at != usize::MAX));
        let _ = std::fs::remove_file(dir.join("setup"));
        std::fs::remove_dir(&dir).unwrap();
        (said, files, last as usize)
    }

    #[test]
    fn a_stopped_download_leaves_nothing() {
        let (said, files, _) = fetch_and_stop(300_000, usize::MAX);
        assert_eq!((said, files), (Ok(()), vec!["setup".to_string()]));
        let (said, files, last) = fetch_and_stop(300_000, 1);
        assert!(last > 0 && said.is_err() && files.is_empty(), "at the first part");
        // 0: only once everything came, and before the file gets its name.
        let (said, files, last) = fetch_and_stop(300_000, 0);
        assert!(last == 0 && said.is_err() && files.is_empty(), "after the last part");
    }

    #[test]
    fn an_open_recording_stays_short_and_keeps_new_words() {
        const RATE: usize = 1000;
        let after = |seconds: usize, loud: f32, done: usize| {
            let mut tape = vec![loud; seconds * RATE];
            let mut parts = Parts {
                done,
                read: (done, true),
                ..Default::default()
            };
            assert_eq!(trim(&mut tape, &mut parts, RATE), seconds <= LONGEST_PART);
            (tape.len(), parts.done, parts.read.0)
        };
        assert_eq!(after(10, 0.0, 0), (RATE, 0, 0), "silence");
        assert_eq!(after(10, 0.2, 0), (10 * RATE, 0, 0), "words that are not done");
        assert_eq!(after(10, 0.2, 4000), (6 * RATE, 0, 0), "words after a request");
        after(LONGEST_PART + 1, 0.2, 0);
    }

    #[test]
    fn silence_is_not_speech() {
        assert!(loudest(&vec![0.001; 16000], 16000) < 0.004);
        let mut word = vec![0.0; 16000];
        word[8000..9600].fill(0.05);
        assert!(loudest(&word, 16000) > 0.04);
    }

    #[test]
    fn a_tap_does_not_hide_the_words_after_it() {
        let rate = 16000;
        let tap = [vec![0.0; rate / 2], vec![0.6; rate / 20], vec![0.0; rate / 2]].concat();
        let words = [tap, vec![0.03; rate], vec![0.0; rate]].concat();
        let (end, _) = pause(&words, rate).unwrap();
        assert!(end >= rate * 2, "the words are cut off at {end}");
    }

    #[test]
    fn a_pause_ends_a_command_once() {
        let (rate, mut read) = (16000, vec![]);
        let tape = Mutex::new(vec![0.1; rate]);
        let mut c = Parts::default();
        // A breath between two words is no pause.
        for (quiet, reads) in [(0.2, 0), (0.4, 1), (0.6, 1)] {
            let more = (rate as f32 * quiet) as usize;
            tape.lock().unwrap().extend(vec![0.001; more]);
            c.find(&tape, rate, &mut |s, _, _| {
                read.push(s.len());
                true
            });
            assert_eq!(read.len(), reads, "{quiet}");
        }
        assert_eq!((read[0], c.done), (17600, 17600));
        // A pause is read again once it got long, and then no more.
        let mut c = Parts::default();
        let tape = Mutex::new([vec![0.1; rate], vec![0.001; rate / 2]].concat());
        let mut long = vec![];
        for _ in 0..4 {
            c.find(&tape, rate, &mut |_, _, l| {
                long.push(l);
                false
            });
            tape.lock().unwrap().extend(vec![0.001; rate / 5]);
        }
        assert_eq!(long, [false, true]);
        let mut c = Parts {
            done: 17600,
            ..Default::default()
        };
        let tape = Mutex::new(vec![0.1; 17600]);
        // Only what is new, and it stays when it was no command.
        tape.lock().unwrap().extend(vec![0.1; rate]);
        tape.lock().unwrap().extend(vec![0.001; rate]);
        let mut seen = 0;
        c.find(&tape, rate, &mut |s, _, long| {
            assert!(long);
            seen = s.len();
            false
        });
        assert!(seen > rate && seen < 3 * rate, "{seen}");
        assert_eq!(c.done, 17600);
    }

    #[test]
    fn hands_free_waits_longer_for_the_end() {
        let rate = 16000;
        for (quiet, patience, long) in [
            (1.0, 0, true),
            (1.0, HANDS_FREE_PAUSE, false),
            (1.6, HANDS_FREE_PAUSE, true),
        ] {
            let silence = vec![0.0; (rate as f32 * quiet) as usize];
            let tape = Mutex::new([vec![0.1; rate], silence].concat());
            let mut parts = Parts {
                patience,
                ..Default::default()
            };
            let mut seen = None;
            parts.find(&tape, rate, &mut |_, _, l| {
                seen = Some(l);
                l
            });
            assert_eq!(seen, Some(long), "{quiet} {patience}");
        }
    }

    #[test]
    fn writes_a_valid_wav() {
        let w = wav(&[0.0, 1.0, -2.0], 16000);
        assert_eq!((w.len(), &w[36..40]), (50, &b"data"[..]));
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()), 42);
        assert_eq!(&w[44..], &[0, 0, 0xff, 0x7f, 1, 0x80]);
    }

    /// Needs the model and a folder of recordings (16-bit mono):
    /// SPACELAUNCH_WAVS=folder (and SPACELAUNCH_EUROPEAN=1 for that model), run with --ignored --nocapture.
    #[test]
    #[ignore]
    fn reads_recordings() {
        let local = if std::env::var_os("SPACELAUNCH_EUROPEAN").is_some() {
            &EUROPEAN
        } else {
            &ENGLISH
        };
        if !have_model(local).unwrap() {
            fetch_model(local, &|_| ()).unwrap();
        }
        let own = std::env::var("SPACELAUNCH_WORDS").unwrap_or_default();
        let mut m = Ears {
            words: own.split(',').filter(|w| !w.is_empty()).map(String::from).collect(),
            model: None,
        };
        for file in std::fs::read_dir(std::env::var("SPACELAUNCH_WAVS").unwrap()).unwrap() {
            let file = file.unwrap().path();
            let b = std::fs::read(&file).unwrap();
            let rate = u32::from_le_bytes(b[24..28].try_into().unwrap()) as usize;
            let samples = b[44..].as_chunks().0.iter();
            let s: Vec<f32> = samples.map(|c| i16::from_le_bytes(*c) as f32 / 32768.0).collect();
            // As it would come from the microphone, a twentieth of a second at a time.
            let (tape, mut c) = (Mutex::new(vec![]), Parts::default());
            for more in s.chunks(rate / 20) {
                tape.lock().unwrap().extend_from_slice(more);
                let at = tape.lock().unwrap().len() as f32 / rate as f32;
                c.find(&tape, rate, &mut |s, rate, _| {
                    let text = read(local, &mut m, s, rate).unwrap();
                    let clear = instant::is_clear(&text);
                    if clear {
                        println!("  at {at:.2} s: {text}");
                    }
                    clear
                });
            }
            let t = Instant::now();
            let text = read(local, &mut m, &s[c.done..], rate).unwrap();
            println!(
                "{}\t{}\t{text}",
                file.file_name().unwrap().display(),
                t.elapsed().as_millis()
            );
        }
    }
}
