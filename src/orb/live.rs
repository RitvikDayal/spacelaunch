//! What Live has of this computer: the microphone, the sound output and the screen.
//! And how the orb starts and ends it.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use sherpa_onnx::LinearResampler;

use super::converse::{Converse, Do, Place};
use super::kokoro::{Output, Turn};
use super::speaker::volume;
use super::voice::{Mic, loudness};
use crate::config;
use crate::live::{Body, Kind};
use crate::platform::Family;
use crate::platform::screen::{self, Screen};

/// What is still in the sound card or the room after the last sound of an answer.
const TAIL: Duration = Duration::from_millis(400);
/// A device that was pulled out gives or takes nothing more.
const GONE: Duration = Duration::from_secs(3);
/// All services speak with so many samples a second.
const SPOKEN: i32 = 24000;

/// It has this long to say goodbye to the service.
const GOODBYE: Duration = Duration::from_millis(1500);

/// Live, in a program of its own: when that is gone, nothing can be sent any more.
pub struct Running {
    pub company: &'static str,
    /// The service listens.
    pub is_on: bool,
    says: Receiver<String>,
    ended: Option<Instant>,
    child: Child,
    _family: Family,
    input: ChildStdin,
}

impl Running {
    pub fn start(k: &Kind, wake: impl Fn() + Send + 'static) -> Result<Running, String> {
        let own = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut program = Command::new(own);
        program.args(["live", k.name]).env(super::BY_ORB, "1");
        Running::of(program, k.company, wake)
    }

    fn of(mut program: Command, company: &'static str, wake: impl Fn() + Send + 'static) -> Result<Running, String> {
        super::without_window(&mut program);
        program
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = program.spawn().map_err(|e| format!("It did not start: {e}"))?;
        let family = Family::of(&child).inspect_err(|_| {
            let _ = child.kill();
        })?;
        let (Some(input), Some(out)) = (child.stdin.take(), child.stdout.take()) else {
            return Err("no pipes".into());
        };
        let (tx, says) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let _ = tx.send(line);
                wake();
            }
            drop(tx);
            wake();
        });
        Ok(Running {
            company,
            is_on: false,
            says,
            ended: None,
            child,
            _family: family,
            input,
        })
    }

    pub fn end(&mut self) {
        self.ended.get_or_insert_with(Instant::now);
        let _ = writeln!(self.input);
    }

    /// Why it is over, once it is. Then this has to be dropped.
    pub fn over(&mut self) -> Option<String> {
        let mut why = None;
        loop {
            match self.says.try_recv() {
                Ok(s) if s == "on" => self.is_on = true,
                Ok(s) => why = Some(s),
                Err(TryRecvError::Empty) if why.is_none() => {
                    let is_late = self.ended.is_some_and(|t| t.elapsed() > GOODBYE);
                    return is_late.then(|| "You ended it.".into());
                }
                Err(TryRecvError::Empty) => return why,
                Err(TryRecvError::Disconnected) => return Some(why.unwrap_or("It closed.".into())),
            }
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Decides what of the microphone is sent while an answer sounds, so that the answer
/// does not interrupt itself. It relies on `Converse`: only a sound output that the
/// microphone was measured not to hear lets it stay open.
struct Gate {
    converse: Converse,
    /// The last of what was held back: the first word of whoever starts to speak.
    held: VecDeque<i16>,
    /// Samples of that, 300 milliseconds.
    most: usize,
}

impl Gate {
    fn new(rate: u32) -> Gate {
        Gate {
            converse: Converse::default(),
            held: VecDeque::new(),
            most: rate as usize * 3 / 10,
        }
    }

    /// `sounds`: where an answer is heard, or None when there is none.
    fn pass(&mut self, now: Instant, new: Vec<i16>, loud: f32, sounds: Option<&Place>) -> (Vec<i16>, Option<Do>) {
        let Some(place) = sounds else {
            self.held.clear();
            return (new, None);
        };
        let does = self.converse.step(now, place, true, loud);
        let many = new.len();
        self.held.extend(new);
        if self.converse.hears(place) {
            return (self.held.drain(..).collect(), does);
        }
        self.held.drain(..self.held.len().saturating_sub(self.most));
        (vec![0; many], does)
    }
}

pub struct Computer {
    mic: Mic,
    /// To the samples a second that the service takes.
    to: LinearResampler,
    heard: Instant,
    gate: Gate,
    turn: Arc<Turn>,
    output: Option<Output>,
    /// When an answer was last heard, and how much of it was played then.
    sounded: Option<(Instant, u64)>,
    /// When more of it was last played.
    moved: Instant,
    screen: Screen,
}

impl Computer {
    /// `hears`: the samples a second that the service takes.
    pub fn open(hears: u32, never: Vec<String>) -> Result<Computer, String> {
        let screen = Screen::start(never)?;
        let mic = Mic::open(config::load()?.mic.as_deref())?;
        let to = LinearResampler::create(mic.rate, hears as i32).ok_or("no resampler")?;
        let turn = Arc::new(Turn::default());
        turn.now.store(1, Relaxed);
        let now = Instant::now();
        Ok(Computer {
            mic,
            to,
            heard: now,
            gate: Gate::new(hears),
            turn,
            output: None,
            sounded: None,
            moved: now,
            screen,
        })
    }

    fn left(&self) -> usize {
        let tape = self.output.as_ref().and_then(|o| o.tape.lock().ok());
        tape.map_or(0, |t| t.len())
    }
}

fn to_i16(s: &f32) -> i16 {
    (s * 32767.0) as i16
}

impl Body for Computer {
    fn listen(&mut self) -> Result<Vec<i16>, String> {
        let now = Instant::now();
        let new = self.mic.take();
        if !new.is_empty() {
            self.heard = now;
        }
        if now - self.heard > GONE {
            return Err("The microphone stopped.".into());
        }
        let played = self.turn.played.load(Relaxed);
        if self.sounded.is_none_or(|(_, p)| p != played) || self.left() == 0 {
            self.moved = now;
        }
        if now - self.moved > GONE {
            return Err("The sound output stopped.".into());
        }
        if self.left() > 0 {
            self.sounded = Some((now, played));
        }
        let place = self.speaks().then(|| Place {
            name: self.turn.output.lock().map(|o| o.clone()).unwrap_or_default(),
            volume: volume(),
        });
        let loud = loudness(&new);
        let new = self.to.resample(&new, false).iter().map(to_i16).collect();
        let (sent, does) = self.gate.pass(now, new, loud, place.as_ref());
        if let Some(does) = does {
            self.turn.dim.store(does == Do::Dim, Relaxed);
        }
        Ok(sent)
    }

    fn play(&mut self, sound: &[i16]) -> Result<(), String> {
        if self.output.is_none() {
            self.output = Some(Output::open(SPOKEN, 1, self.turn.clone())?);
            self.moved = Instant::now();
        }
        let sound: Vec<f32> = sound.iter().map(|s| f32::from(*s) / 32768.0).collect();
        if let Some(o) = &self.output {
            o.add(&sound)?;
        }
        self.sounded = Some((Instant::now(), self.turn.played.load(Relaxed)));
        Ok(())
    }

    fn speaks(&self) -> bool {
        self.left() > 0 || self.sounded.is_some_and(|(t, _)| t.elapsed() < TAIL)
    }

    fn hush(&mut self) -> u64 {
        if let Some(mut tape) = self.output.as_ref().and_then(|o| o.tape.lock().ok()) {
            tape.clear();
        }
        self.turn.dim.store(false, Relaxed);
        self.sounded = None;
        let rate = self.output.as_ref().map_or(1, |o| u64::from(o.rate));
        self.turn.played.load(Relaxed) * 1000 / rate
    }

    fn begin(&mut self) {
        // Opened anew: the user can have put on headphones.
        self.output = None;
        self.sounded = None;
        self.turn.played.store(0, Relaxed);
        self.turn.dim.store(false, Relaxed);
        self.gate.converse.begin();
    }

    fn is_user(&mut self, words: &str, answer: &str) -> bool {
        let is_user = self.gate.converse.is_user(words, answer, "");
        if !is_user {
            self.turn.dim.store(false, Relaxed);
        }
        is_user
    }

    fn picture(&mut self) -> Option<Vec<u8>> {
        self.screen.take()
    }

    fn is_locked(&mut self) -> bool {
        screen::is_locked()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: Duration = Duration::from_millis(100);

    /// Send so many tenths of a second through it, and give the last of what came out.
    fn run(g: &mut Gate, at: &mut Instant, tenths: usize, loud: f32, sounds: Option<&Place>) -> (Vec<i16>, Vec<Do>) {
        let (mut last, mut all) = (vec![], vec![]);
        for _ in 0..tenths {
            *at += TICK;
            let (out, does) = g.pass(*at, vec![7; 1600], loud, sounds);
            last = out;
            all.extend(does);
        }
        (last, all)
    }

    #[test]
    #[cfg(windows)]
    fn it_ends_even_when_it_does_not_listen() {
        let start = |script: &str| {
            let mut c = Command::new("cmd");
            c.args(["/D", "/C", script]);
            Running::of(c, "Test", || {}).unwrap()
        };
        let over = |r: &mut Running| {
            let since = Instant::now();
            loop {
                if let Some(why) = r.over() {
                    return (why, since.elapsed());
                }
                assert!(since.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let mut r = start("echo(on& ping -n 30 127.0.0.1 >nul");
        while !r.is_on {
            assert_eq!(r.over(), None);
        }
        r.end();
        let (why, after) = over(&mut r);
        assert_eq!(why, "You ended it.");
        assert!(after >= GOODBYE && after < GOODBYE * 2, "{after:?}");
        let mut r = start("echo(on& echo The computer is locked.");
        assert_eq!(over(&mut r).0, "The computer is locked.");
    }

    #[test]
    fn an_answer_does_not_interrupt_itself() {
        let speakers = Place {
            name: "Speakers".into(),
            volume: Some(0.5),
        };
        let (mut g, mut at) = (Gate::new(16000), Instant::now());
        assert_eq!(run(&mut g, &mut at, 1, 0.3, None).0, [7; 1600], "nothing sounds");
        // The microphone hears the answer all the time: silence goes out instead, and it stays as loud.
        g.converse.begin();
        let (out, does) = run(&mut g, &mut at, 200, 0.3, Some(&speakers));
        assert_eq!((out, does), (vec![0; 1600], vec![]));
        assert_eq!(run(&mut g, &mut at, 1, 0.0, None).0, [7; 1600], "it is over");
    }

    #[test]
    fn the_user_is_heard_over_a_headset() {
        let headset = Place {
            name: "Headset".into(),
            volume: Some(0.5),
        };
        let (mut g, mut at) = (Gate::new(16000), Instant::now());
        g.converse.begin();
        assert_eq!(
            run(&mut g, &mut at, 10, 0.0, Some(&headset)).0,
            [0; 1600],
            "not known yet"
        );
        assert_eq!(run(&mut g, &mut at, 80, 0.0, Some(&headset)).0, [7; 1600]);
        // The next answer is new to the filter of the microphone, so only a loud voice opens it,
        // and what it began with goes along.
        g.converse.begin();
        run(&mut g, &mut at, 5, 0.0, Some(&headset));
        at += TICK;
        assert_eq!(g.pass(at, vec![7; 1600], 0.5, Some(&headset)).1, None);
        at += TICK;
        let (out, does) = g.pass(at, vec![7; 1600], 0.5, Some(&headset));
        assert_eq!(does, Some(Do::Dim));
        assert_eq!(out, [7; 6400]);
        assert!(g.converse.is_user("open my mail", "It is sunny.", ""));
    }
}
