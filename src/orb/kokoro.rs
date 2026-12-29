//! A natural voice on this computer, for whoever downloads it: Kokoro 82M.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use sherpa_onnx::{GenerationConfig, LinearResampler, OfflineTts, OfflineTtsConfig};

use super::english::English;
use super::voice::{Speech, drop_parts, model_dir};

/// Kokoro 82M v1.0 (Apache 2.0), made ready by the sherpa-onnx project.
pub static KOKORO: Speech = Speech {
    from: "https://huggingface.co/csukuangfj/kokoro-multi-lang-v1_0/resolve/8da34122463e59320677a45b8b86ff182ba07c82/",
    folder: "kokoro-v1.0",
    files: [
        (
            "model.onnx",
            325_560_556,
            "b40f62b166ac8164b0627ef48a0b358eda0985e272fb03ef5252e7206305da11",
        ),
        (
            "voices.bin",
            28_200_960,
            "1c5a5b983d3d50d8586d437a51f3faa2da7919ce76a013c081e65671a3447c29",
        ),
        (
            "tokens.txt",
            687,
            "6ebb6bb288f20f3ae8d004d3c2ca27697da27c037d75e81a60e2a6a663f95425",
        ),
        (
            "lexicon-us-en.txt",
            5_956_885,
            "7daaab53a181be9885b853a8582bf1838186317e5dadacbcef9c426d6fa0da14",
        ),
    ],
};

/// Its best American voices, and their numbers in the model.
pub const VOICES: [(&str, i32); 5] = [
    ("Kokoro Heart", 3),
    ("Kokoro Bella", 2),
    ("Kokoro Michael", 16),
    ("Kokoro Fenrir", 14),
    ("Kokoro Puck", 18),
];
/// The model is let go after this long without an answer to read.
const KEEP_MODEL: Duration = Duration::from_secs(300);

/// The number of the voice called `name`, if it is one of these.
pub fn number(name: &str) -> Option<i32> {
    let is_it = |(n, _): &&(&str, i32)| n.eq_ignore_ascii_case(name.trim());
    VOICES.iter().find(is_it).map(|(_, id)| *id)
}

/// Whether any of it is on the disk, also from a download that was stopped.
pub fn has_files() -> bool {
    model_dir(&KOKORO).is_ok_and(|d| d.read_dir().is_ok_and(|mut files| files.next().is_some()))
}

/// Delete the files, also those of a download that was stopped.
pub fn remove() -> Result<(), String> {
    let dir = model_dir(&KOKORO)?;
    for (name, ..) in KOKORO.files {
        let file = dir.join(name);
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("{}: {e}", file.display()));
            }
            _ => {}
        }
    }
    drop_parts(&dir, Duration::ZERO);
    let _ = std::fs::remove_dir(dir);
    Ok(())
}

struct Order {
    ticket: u64,
    text: String,
    voice: i32,
    speed: f32,
}

/// Which text is read; 0 is none. One with another ticket is no longer wanted.
#[derive(Default)]
pub(super) struct Turn {
    last: AtomicU64,
    pub now: AtomicU64,
    /// Quiet, because the user seems to speak.
    pub dim: AtomicBool,
    /// It can be heard right now.
    sounds: AtomicBool,
    /// The name of the sound output.
    pub output: Mutex<String>,
    /// Samples of this text that were played.
    pub played: AtomicU64,
    /// Where its sentences end: in samples, and in the text.
    ends: Mutex<Vec<(u64, usize)>>,
}

pub struct Reader {
    orders: Sender<Order>,
    turn: Arc<Turn>,
    /// Why the last text could not be read.
    pub failed: Arc<Mutex<Option<String>>>,
}

impl Reader {
    pub fn start() -> Reader {
        let (orders, rx) = channel();
        let turn = Arc::new(Turn::default());
        let failed = Arc::new(Mutex::new(None));
        let (t, f) = (turn.clone(), failed.clone());
        std::thread::spawn(move || work(&rx, &t, &f));
        Reader { orders, turn, failed }
    }

    /// Returns at once; a new text replaces the one being read.
    pub fn say(&self, text: String, voice: i32, speed: f32) {
        let ticket = self.turn.last.fetch_add(1, Relaxed) + 1;
        // The old text ends first, so that it adds nothing to the new one.
        self.turn.now.store(0, Relaxed);
        self.dim(false);
        self.turn.sounds.store(false, Relaxed);
        self.turn.played.store(0, Relaxed);
        if let Ok(mut ends) = self.turn.ends.lock() {
            ends.clear();
        }
        self.turn.now.store(ticket, Relaxed);
        let order = Order {
            ticket,
            text,
            voice,
            speed,
        };
        // Hands-free hears nothing for as long as this speaks.
        if self.orders.send(order).is_err() {
            self.hush();
        }
    }

    pub fn hush(&self) {
        self.turn.now.store(0, Relaxed);
    }

    /// Read on quietly, or as loud as before.
    pub fn dim(&self, on: bool) {
        self.turn.dim.store(on, Relaxed);
    }

    /// How far the text was read, up to the end of a sentence.
    pub fn heard(&self) -> usize {
        let played = self.turn.played.load(Relaxed);
        let ends = self.turn.ends.lock();
        ends.map_or(0, |e| {
            e.iter().rev().find(|(s, _)| *s <= played).map_or(0, |(_, end)| *end)
        })
    }

    /// Where it is heard, and whether it is right now.
    pub fn output(&self) -> (String, bool) {
        let name = self.turn.output.lock().map(|n| n.clone()).unwrap_or_default();
        (name, self.turn.sounds.load(Relaxed))
    }

    /// Also while it gets ready to.
    pub fn is_speaking(&self) -> bool {
        self.turn.now.load(Relaxed) != 0
    }
}

fn work(orders: &Receiver<Order>, turn: &Arc<Turn>, failed: &Mutex<Option<String>>) {
    let mut model = None;
    loop {
        match orders.recv_timeout(KEEP_MODEL) {
            Ok(o) => {
                let done = read(&o, turn, &mut model);
                if let Ok(mut f) = failed.lock() {
                    *f = done.err();
                }
                // Unless a newer text took its place.
                let _ = turn.now.compare_exchange(o.ticket, 0, Relaxed, Relaxed);
            }
            Err(RecvTimeoutError::Timeout) => model = None,
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

type Model = (OfflineTts, English);

fn open() -> Result<Model, String> {
    let dir = model_dir(&KOKORO)?;
    let file = |i: usize| Some(dir.join(KOKORO.files[i].0).to_string_lossy().into_owned());
    let mut c = OfflineTtsConfig::default();
    c.model.kokoro.model = file(0);
    c.model.kokoro.voices = file(1);
    c.model.kokoro.tokens = file(2);
    c.model.kokoro.lexicon = file(3);
    c.model.num_threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 8)) as i32;
    let list = std::fs::read_to_string(dir.join(KOKORO.files[3].0)).map_err(|e| e.to_string())?;
    let tts = OfflineTts::create(&c).ok_or("The Kokoro voice could not be opened.")?;
    Ok((tts, English::new(&list)))
}

/// The sound of one sentence.
fn sound(tts: &OfflineTts, sounds: &str, voice: i32, speed: f32) -> Result<Vec<f32>, String> {
    let how = GenerationConfig {
        sid: voice,
        speed,
        phoneme_codepoints: Some(vec![sounds.chars().map(|c| c as i32).collect()]),
        ..Default::default()
    };
    let made = tts.generate_with_config("", &how, None::<fn(&[f32], f32) -> bool>);
    Ok(made.ok_or("The Kokoro voice gave no sound.")?.samples().to_vec())
}

fn read(o: &Order, turn: &Arc<Turn>, model: &mut Option<Model>) -> Result<(), String> {
    let is_on = || turn.now.load(Relaxed) == o.ticket;
    if !is_on() {
        return Ok(());
    }
    if model.is_none() {
        *model = Some(open()?);
    }
    let (tts, english) = model.as_ref().ok_or("no model")?;
    let mut out: Option<Output> = None;
    let (ends, mut made) = (ends(&o.text, |t| english.sentences(t).len()), 0);
    for (i, sentence) in english.sentences(&o.text).into_iter().enumerate() {
        if !is_on() {
            return Ok(());
        }
        let samples = sound(tts, &sentence, o.voice, o.speed)?;
        let out = match &mut out {
            Some(out) => out,
            none => none.insert(Output::open(tts.sample_rate(), o.ticket, turn.clone())?),
        };
        made += out.add(&samples)?;
        if let Some((_, end)) = ends.iter().rev().find(|(parts, _)| *parts == i + 1)
            && is_on()
        {
            turn.ends.lock().map_err(|e| e.to_string())?.push((made, *end));
        }
    }
    match out {
        Some(out) => out.finish(is_on),
        None => Ok(()),
    }
}

/// Where a sentence of the text can end, and in how many parts it is read up to there.
fn ends(text: &str, parts: impl Fn(&str) -> usize) -> Vec<(usize, usize)> {
    let stops = text
        .char_indices()
        .filter(|(_, c)| ".!?".contains(*c))
        .map(|(i, _)| i + 1);
    let real = stops.filter(|&i| text[i..].is_empty() || text[i..].starts_with(char::is_whitespace));
    real.map(|i| (parts(&text[..i]), i)).collect()
}

/// How loud it reads on while the user seems to speak.
const DIM: f32 = 0.15;

pub(super) struct Output {
    /// Plays for as long as it is kept.
    _stream: cpal::Stream,
    pub tape: Arc<Mutex<VecDeque<f32>>>,
    /// Samples a second that it plays.
    pub rate: u32,
    from: LinearResampler,
}

impl Output {
    pub fn open(rate: i32, ticket: u64, turn: Arc<Turn>) -> Result<Output, String> {
        let no_sound = |e: cpal::Error| format!("The sound output does not work: {e}");
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("There is no sound output.")?;
        let config = device.default_output_config().map_err(no_sound)?;
        let name = device.description().map(|d| d.name().to_string()).unwrap_or_default();
        *turn.output.lock().map_err(|e| e.to_string())? = name;
        let from = LinearResampler::create(rate, config.sample_rate() as i32).ok_or("no resampler")?;
        let tape = Arc::new(Mutex::new(VecDeque::new()));
        let (t, c) = (tape.clone(), config.config());
        let stream = match config.sample_format() {
            SampleFormat::F32 => play::<f32>(&device, c, t, ticket, turn),
            SampleFormat::I16 => play::<i16>(&device, c, t, ticket, turn),
            SampleFormat::U16 => play::<u16>(&device, c, t, ticket, turn),
            SampleFormat::I32 => play::<i32>(&device, c, t, ticket, turn),
            other => return Err(format!("The sound output takes {other}, which is not supported.")),
        }
        .map_err(no_sound)?;
        stream.play().map_err(no_sound)?;
        Ok(Output {
            _stream: stream,
            tape,
            rate: config.sample_rate(),
            from,
        })
    }

    /// How many samples it takes to play.
    pub fn add(&self, samples: &[f32]) -> Result<u64, String> {
        let samples = self.from.resample(samples, false);
        let many = samples.len() as u64;
        self.tape.lock().map_err(|e| e.to_string())?.extend(samples);
        Ok(many)
    }

    /// Wait until all of it was played.
    fn finish(self, is_on: impl Fn() -> bool) -> Result<(), String> {
        let (mut left, mut stuck) = (usize::MAX, 0);
        while is_on() {
            std::thread::sleep(Duration::from_millis(50));
            let now = self.tape.lock().map_err(|e| e.to_string())?.len();
            if now == 0 {
                // What the sound card or the headphones still hold.
                std::thread::sleep(Duration::from_millis(400));
                break;
            }
            // Headphones that were pulled out take nothing more.
            stuck = if now == left { stuck + 1 } else { 0 };
            if stuck > 40 {
                return Err("The sound output stopped.".into());
            }
            left = now;
        }
        Ok(())
    }
}

/// Play what is on the tape, and silence as soon as the text is no longer wanted.
fn play<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    tape: Arc<Mutex<VecDeque<f32>>>,
    ticket: u64,
    turn: Arc<Turn>,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = config.channels.max(1) as usize;
    // From one to the other in a 20th of a second, or it clicks.
    let (mut loud, step) = (1.0_f32, 20.0 / config.sample_rate as f32);
    device.build_output_stream(
        config,
        move |data: &mut [T], _: &_| {
            let is_on = turn.now.load(Relaxed) == ticket;
            let goal = if turn.dim.load(Relaxed) { DIM } else { 1.0 };
            let mut tape = tape.lock().ok().filter(|_| is_on);
            turn.sounds.store(tape.as_ref().is_some_and(|t| !t.is_empty()), Relaxed);
            let before = tape.as_ref().map_or(0, |t| t.len());
            for frame in data.chunks_mut(channels) {
                let sample = tape.as_mut().and_then(|t| t.pop_front()).unwrap_or(0.0);
                loud += (goal - loud).clamp(-step, step);
                frame.fill(T::from_sample_(sample * loud));
            }
            let after = tape.as_ref().map_or(0, |t| t.len());
            turn.played.fetch_add((before - after) as u64, Relaxed);
        },
        |e| {
            if e.kind() != cpal::ErrorKind::Xrun {
                eprintln!("spacelaunch: sound output: {e}");
            }
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orb::voice::{ENGLISH, Voice as Ears};

    #[test]
    fn knows_how_far_it_was_heard() {
        let text = "Dr. No is here. It costs 3.5 dollars! Shall I go on?";
        // As `English::sentences` does it: "Dr." ends nothing.
        let parts = |t: &str| {
            t.replace("Dr.", "Dr")
                .split_inclusive(['.', '!', '?'])
                .filter(|p| p.len() > 2)
                .count()
        };
        let ends = ends(text, |t| parts(&t.replace("3.5", "3")));
        let last = |n| ends.iter().rev().find(|(p, _)| *p == n).map(|(_, end)| &text[..*end]);
        assert_eq!(last(1), Some("Dr. No is here."));
        assert_eq!(last(2), Some("Dr. No is here. It costs 3.5 dollars!"));
        assert_eq!(last(3), Some(text));

        let reader = Reader::start();
        *reader.turn.ends.lock().unwrap() = vec![(100, 15), (200, 37)];
        for (played, end) in [(0, 0), (99, 0), (100, 15), (199, 15), (900, 37)] {
            reader.turn.played.store(played, Relaxed);
            assert_eq!(reader.heard(), end, "{played}");
        }
    }

    #[test]
    fn finds_its_voices_by_name() {
        assert_eq!(number("kokoro heart"), Some(3));
        assert_eq!(number("Microsoft Mark"), None);
        assert_eq!(number(""), None);
    }

    /// Without sound. Needs both models: `cargo test says_every_word -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn says_every_word() {
        let (tts, english) = open().unwrap();
        for text in [
            "Hello. This is how I read my answers to you.",
            "Your meeting is at 14:30 on December 27, and it costs $25.50.",
            "I opened SpaceLaunch 0.8.0 and asked Ritvik about kubectl and PostgreSQL.",
            "The file report-final.pdf is in Downloads. I found three newer copies, but I did not delete them.",
            "I couldn't find Priya's email from John's laptop, 3 of 12 apps are closed, and the battery is at 47%.",
            "If a != b, wait 5-10 minutes. It is −5°C at 3:00 p.m., IT costs $1,200, and ❌ the backup failed.",
            "The song Shape of You by Ed Sheeran is playing on Spotify, and WhatsApp has 2 unread messages.",
        ] {
            let sentences = english.sentences(text);
            let began = std::time::Instant::now();
            let sounds: Vec<f32> = sentences.iter().flat_map(|s| sound(&tts, s, 3, 1.0).unwrap()).collect();
            let took = began.elapsed().as_secs_f32();
            let heard = Ears::text_of(&ENGLISH, &sounds, tts.sample_rate() as usize).unwrap();
            println!(
                "{text}\n  {heard}\n  {}\n  {:.1} s of sound in {took:.1} s",
                sentences.join(" | "),
                sounds.len() as f32 / 24000.0
            );
        }
    }

    /// Makes a sound: `cargo test reads_and_stops -- --ignored`.
    #[test]
    #[ignore]
    fn reads_and_stops() {
        let r = Reader::start();
        let wait = |done: &dyn Fn() -> bool| {
            (0..400).any(|_| {
                std::thread::sleep(Duration::from_millis(50));
                done()
            })
        };
        r.say("One.".into(), 3, 1.0);
        r.say("Done.".into(), 3, 1.0);
        assert!(r.is_speaking());
        assert!(wait(&|| !r.is_speaking()), "it ends by itself");
        assert_eq!(*r.failed.lock().unwrap(), None);
        r.say(
            "This is a long answer. It goes on for a while. And then for a while more.".into(),
            3,
            1.0,
        );
        r.hush();
        assert!(!r.is_speaking());
        std::thread::sleep(Duration::from_secs(2));
        assert_eq!(*r.failed.lock().unwrap(), None);
    }
}
