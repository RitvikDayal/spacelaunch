//! Speech to text. The microphone is open only while the user holds the orb.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use sha2::{Digest, Sha256};
use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig};

use crate::agent::{Model, check_url};

pub enum Heard {
    /// The microphone is running: speak now.
    Live,
    /// Getting the speech model, in percent.
    Loading(u64),
    Text(String),
    Failed(String),
}

pub struct Voice {
    hold: Sender<Hold>,
    /// What was heard, and in which take.
    pub heard: Receiver<(u64, Heard)>,
    level: Arc<AtomicU32>,
}

/// Longest request kept, so a stuck key cannot fill the memory.
const MAX_SECONDS: usize = 120;
/// The model is let go after this long without a request.
const KEEP_MODEL: Duration = Duration::from_secs(300);
/// Whisper hears at most 30 seconds at once.
const PIECE_SECONDS: usize = 28;

const FROM: &str =
    "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base.en/resolve/59eea950fc76df2453efb57e6c0fd334548e8ffe/";
const FILES: [(&str, u64, &str); 3] = [
    (
        "base.en-encoder.int8.onnx",
        29_120_534,
        "ef6b936f4c9b1d90a3b68634b60c4ed8576b26172b33c2535ec0e933c9edb823",
    ),
    (
        "base.en-decoder.int8.onnx",
        130_669_978,
        "f7162ad6db2dbef16cfaeaa7f945b9d7dd9c1b8d472f6aca82f2273d185e4d41",
    ),
    (
        "base.en-tokens.txt",
        835_554,
        "306cd27f03c1a714eca7108e03d66b7dc042abe8c258b44c199a7ed9838dd930",
    ),
];

#[derive(PartialEq)]
enum Hold {
    /// The number of the take.
    On(u64),
    Off,
    /// Let go, and forget what was said.
    Cancel,
}

impl Voice {
    /// `online`: a speech service to use instead of the model on this computer.
    /// `wake` is called whenever there is something new in `heard`.
    pub fn start(online: Option<Model>, mic: Option<String>, wake: impl Fn() + Send + 'static) -> Voice {
        let (hold, holds) = channel();
        let (tx, heard) = channel();
        let level = Arc::new(AtomicU32::new(0));
        let loud = level.clone();
        std::thread::spawn(move || {
            let mut model = None;
            loop {
                match holds.recv_timeout(KEEP_MODEL) {
                    Ok(Hold::On(take)) => {
                        let say = |h| {
                            let _ = tx.send((take, h));
                            wake();
                        };
                        match request(&holds, online.as_ref(), mic.as_deref(), &mut model, &loud, &say) {
                            Ok(Some(text)) => say(Heard::Text(text)),
                            Ok(None) => {}
                            Err(e) => say(Heard::Failed(e)),
                        }
                    }
                    Ok(_) => {}
                    Err(RecvTimeoutError::Timeout) => model = None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });
        Voice { hold, heard, level }
    }

    pub fn start_take(&self, take: u64) {
        let _ = self.hold.send(Hold::On(take));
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
fn request(
    holds: &Receiver<Hold>,
    online: Option<&Model>,
    mic: Option<&str>,
    model: &mut Option<OfflineRecognizer>,
    level: &Arc<AtomicU32>,
    say: &impl Fn(Heard),
) -> Result<Option<String>, String> {
    if online.is_none() && !have_model()? {
        fetch_model(say)?;
        return Err("The speech model is ready. Hold and speak.".into());
    }
    let (device, name) = microphone(mic)?;
    let Some((rate, samples)) = record(&device, holds, level, say)? else {
        return Ok(None);
    };
    // Whisper makes up words when it is given silence.
    if samples.len() < rate / 4 || loudest(&samples, rate) < 0.004 {
        return Err(format!(
            "I heard nothing from {name}. Is it the right microphone? \"mic\" in the settings picks another."
        ));
    }
    let text = match online {
        Some(m) => ask_service(m, &samples, rate)?,
        None => read(model, &samples, rate)?,
    };
    match text.trim() {
        "" => Err("I did not catch that.".into()),
        t => Ok(Some(t.into())),
    }
}

fn rms(s: &[f32]) -> f32 {
    (s.iter().map(|v| v * v).sum::<f32>() / s.len().max(1) as f32).sqrt()
}

/// The loudest tenth of a second.
fn loudest(samples: &[f32], rate: usize) -> f32 {
    samples.chunks(rate / 10).map(rms).fold(0.0, f32::max)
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

fn record(
    device: &cpal::Device,

    holds: &Receiver<Hold>,
    level: &Arc<AtomicU32>,
    say: &impl Fn(Heard),
) -> Result<Option<(usize, Vec<f32>)>, String> {
    let no_mic = |e: cpal::Error| format!("The microphone does not work: {e}");
    let config = device.default_input_config().map_err(no_mic)?;
    let rate = config.sample_rate() as usize;
    let tape = Arc::new(Mutex::new(Vec::new()));
    let (first, live) = channel();
    let open = Open {
        device,
        config: config.config(),
        tape: tape.clone(),
        level: level.clone(),
        first,
    };
    let stream = match config.sample_format() {
        SampleFormat::F32 => open.stream::<f32>(),
        SampleFormat::I16 => open.stream::<i16>(),
        SampleFormat::U16 => open.stream::<u16>(),
        SampleFormat::I32 => open.stream::<i32>(),
        SampleFormat::U8 => open.stream::<u8>(),
        other => return Err(format!("The microphone gives {other} sound, which is not supported.")),
    }
    .map_err(no_mic)?;
    stream.play().map_err(no_mic)?;
    if live.recv_timeout(Duration::from_secs(3)).is_ok() {
        say(Heard::Live);
    }
    let end = holds.recv_timeout(Duration::from_secs(MAX_SECONDS as u64));
    drop(stream);
    level.store(0, Relaxed);
    let samples = std::mem::take(&mut *tape.lock().map_err(|e| e.to_string())?);
    Ok((end != Ok(Hold::Cancel)).then_some((rate, samples)))
}

struct Open<'a> {
    device: &'a cpal::Device,
    config: cpal::StreamConfig,
    tape: Arc<Mutex<Vec<f32>>>,
    level: Arc<AtomicU32>,
    first: Sender<()>,
}

impl Open<'_> {
    fn stream<T: SizedSample>(self) -> Result<cpal::Stream, cpal::Error>
    where
        f32: FromSample<T>,
    {
        let channels = self.config.channels.max(1) as usize;
        let most = self.config.sample_rate as usize * MAX_SECONDS;
        let (tape, level, first) = (self.tape, self.level, self.first);
        self.device.build_input_stream(
            self.config,
            move |data: &[T], _: &_| {
                let mono: Vec<f32> = data
                    .chunks(channels)
                    .map(|f| f.iter().map(|s| f32::from_sample_(*s)).sum::<f32>() / channels as f32)
                    .collect();
                level.store((rms(&mono) * 9.0).min(1.0).to_bits(), Relaxed);
                if let Ok(mut t) = tape.lock() {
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

fn model_dir() -> Result<PathBuf, String> {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
    };
    Ok(base.ok_or("no folder for the speech model")?.join("spacelaunch"))
}

/// Files get their name only once their content is checked, so the size is enough here.
fn have_model() -> Result<bool, String> {
    let dir = model_dir()?;
    let whole = |(name, size, _): &(&str, u64, &str)| dir.join(name).metadata().is_ok_and(|m| m.len() == *size);
    Ok(FILES.iter().all(whole))
}

fn fetch_model(say: &impl Fn(Heard)) -> Result<(), String> {
    let dir = model_dir()?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let total: u64 = FILES.iter().map(|f| f.1).sum();
    let mut got = 0;
    for (name, size, hash) in FILES {
        fetch(&dir, name, size, hash, |n| {
            let before = got * 100 / total;
            got += n;
            if got * 100 / total != before {
                say(Heard::Loading(got * 100 / total));
            }
        })
        .map_err(|e| format!("Could not get the speech model: {e}"))?;
    }
    Ok(())
}

fn fetch(dir: &Path, name: &str, size: u64, hash: &str, mut more: impl FnMut(u64)) -> Result<(), String> {
    let mut from = ureq::get(format!("{FROM}{name}"))
        .config()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        // Long enough for a slow line, but a dead one must end.
        .timeout_recv_body(Some(Duration::from_secs(900)))
        .build()
        .call()
        .map_err(|e| e.to_string())?
        .into_body()
        .into_reader()
        .take(size + 1);
    let part = dir.join(format!("{name}.part"));
    let mut to = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let (mut sum, mut buf) = (Sha256::new(), vec![0; 1 << 16]);
    loop {
        let n = from.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        sum.update(&buf[..n]);
        to.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        more(n as u64);
    }
    drop(to);
    let sum: String = sum.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if sum != hash {
        return Err(format!("{name} is not the expected file"));
    }
    std::fs::rename(&part, dir.join(name)).map_err(|e| e.to_string())
}

fn read(model: &mut Option<OfflineRecognizer>, samples: &[f32], rate: usize) -> Result<String, String> {
    if model.is_none() {
        let dir = model_dir()?;
        let file = |i: usize| Some(dir.join(FILES[i].0).to_string_lossy().into_owned());
        let mut c = OfflineRecognizerConfig::default();
        c.model_config.whisper.encoder = file(0);
        c.model_config.whisper.decoder = file(1);
        c.model_config.tokens = file(2);
        c.model_config.num_threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(8)) as i32 / 2 + 1;
        *model = OfflineRecognizer::create(&c);
    }
    let m = model.as_ref().ok_or("The speech model could not be opened.")?;
    // shortcut: a word on the 28-second edge can be cut; look for a pause there if long requests matter.
    let piece = |s: &[f32]| {
        let stream = m.create_stream();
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
fn ask_service(m: &Model, samples: &[f32], rate: usize) -> Result<String, String> {
    const EDGE: &str = "spacelaunch-3f1c9a7e52d84b60";
    check_url(&m.url)?;
    let mut body = format!(
        "--{EDGE}\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\n{}\r\n--{EDGE}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.wav\"\r\nContent-Type: audio/wav\r\n\r\n",
        m.name
    )
    .into_bytes();
    body.extend(wav(samples, rate));
    body.extend(format!("\r\n--{EDGE}--\r\n").bytes());
    let mut call = ureq::post(format!("{}/audio/transcriptions", m.url.trim_end_matches('/')))
        .config()
        .timeout_global(Some(Duration::from_secs(60)))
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

    #[test]
    fn silence_is_not_speech() {
        assert!(loudest(&vec![0.001; 16000], 16000) < 0.004);
        let mut word = vec![0.0; 16000];
        word[8000..9600].fill(0.05);
        assert!(loudest(&word, 16000) > 0.04);
    }

    #[test]
    fn writes_a_valid_wav() {
        let w = wav(&[0.0, 1.0, -2.0], 16000);
        assert_eq!((w.len(), &w[36..40]), (50, &b"data"[..]));
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()), 42);
        assert_eq!(&w[44..], &[0, 0, 0xff, 0x7f, 1, 0x80]);
    }

    /// Needs the model and a recording: SPACELAUNCH_WAV=file.wav (16-bit mono), run with --ignored.
    #[test]
    #[ignore]
    fn reads_a_recording() {
        let b = std::fs::read(std::env::var("SPACELAUNCH_WAV").unwrap()).unwrap();
        let rate = u32::from_le_bytes(b[24..28].try_into().unwrap()) as usize;
        let s: Vec<f32> = b[44..]
            .as_chunks()
            .0
            .iter()
            .map(|c| i16::from_le_bytes(*c) as f32 / 32768.0)
            .collect();
        if !have_model().unwrap() {
            fetch_model(&|_| ()).unwrap();
        }
        let mut m = None;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            println!("{:?} in {:?}", read(&mut m, &s, rate).unwrap(), t.elapsed());
        }
    }
}
