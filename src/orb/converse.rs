//! Talking over the orb while it reads an answer aloud. It gets quiet first,
//! and is understood second.

use std::time::{Duration, Instant};

/// Louder than this is somebody speaking; the scale is that of `Voice::level`.
const SPEECH: f32 = 0.04;
/// At the start of an answer. A microphone that filters out the speakers needs a
/// moment for it, and some of the orb's voice gets through until then.
const SPEECH_AT_FIRST: f32 = 0.12;
const AT_FIRST: Duration = Duration::from_secs(3);
/// This long without a break, or it was a click.
const LONG_ENOUGH: Duration = Duration::from_millis(90);
/// A word has gaps this long in it.
const GAP: Duration = Duration::from_millis(60);
/// So much of the orb's voice has to stay out of the microphone to call it a headset.
const MEASURE: Duration = Duration::from_secs(3);
/// Recognised words come within this time after the last sound.
const NO_WORDS: Duration = Duration::from_millis(3500);
/// After this many pauses for nothing, a television is on.
const MOST_PAUSES: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Dim,
    GoOn,
}

/// Where an answer is heard.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub name: String,
    /// From 0 to 1; None where the system does not tell.
    pub volume: Option<f32>,
}

impl Place {
    /// What was not heard at one volume is not heard at a lower one, but may be at a higher one.
    fn covers(&self, now: &Place) -> bool {
        let as_quiet = match (self.volume, now.volume) {
            (Some(then), Some(now)) => now <= then,
            (then, now) => then == now,
        };
        self.name == now.name && as_quiet
    }
}

#[derive(Default)]
pub struct Converse {
    /// The sound output that was measured, and that the microphone does not hear it.
    headset: Option<Place>,
    /// The one being measured, at the lowest volume since then.
    measured: Place,
    /// For how long it has sounded without anything in the microphone.
    silent_for: Duration,
    /// For how long this answer has sounded.
    sounded: Duration,
    /// When a sound began, and when it was last loud.
    loud: Option<(Instant, Instant)>,
    /// The last sound since it fell silent for the user.
    paused: Option<Instant>,
    pauses: u8,
    last: Option<Instant>,
}

impl Converse {
    /// An answer is about to be read.
    pub fn begin(&mut self) {
        // Without a volume, it may have been turned up in between.
        let headset = self.headset.take().filter(|h| h.volume.is_some());
        // Short answers add up.
        let goes_on = self.measured.volume.is_some();
        let (measured, silent_for) = if goes_on {
            (std::mem::take(&mut self.measured), self.silent_for)
        } else {
            Default::default()
        };
        *self = Converse {
            headset,
            measured,
            silent_for,
            ..Default::default()
        };
    }

    /// Whether the microphone may stay open while an answer is read to `output`.
    pub fn hears(&self, output: &Place) -> bool {
        self.is_headset(output)
            && (self.sounded >= AT_FIRST || self.paused.is_some())
            && (self.paused.is_some() || self.pauses < MOST_PAUSES)
    }

    fn is_headset(&self, output: &Place) -> bool {
        self.headset.as_ref().is_some_and(|h| h.covers(output))
    }

    /// Once a picture while an answer is read. `sounds`: it can be heard right now.
    pub fn step(&mut self, now: Instant, output: &Place, sounds: bool, level: f32) -> Option<Do> {
        let passed = self.last.replace(now).map_or(Duration::ZERO, |l| now - l);
        if sounds {
            // A picture that came late proves nothing about the time before it.
            self.sounded += passed.min(Duration::from_millis(100));
        }
        let at_first = self.sounded < AT_FIRST;
        let loud = level > if at_first { SPEECH_AT_FIRST } else { SPEECH };
        if let Some(last) = &mut self.paused {
            if loud {
                *last = now;
            }
            if now - *last < NO_WORDS {
                return None;
            }
            (self.paused, self.loud) = (None, None);
            return Some(Do::GoOn);
        }
        if !self.is_headset(output) {
            if !self.measured.covers(output) {
                self.silent_for = Duration::ZERO;
            }
            self.measured = output.clone();
            // Half as loud is enough to doubt it, and to count from the start again.
            if !at_first && level > SPEECH / 2.0 {
                self.silent_for = Duration::ZERO;
            } else if sounds && !at_first {
                self.silent_for += passed.min(Duration::from_millis(100));
                if self.silent_for >= MEASURE {
                    self.headset = Some(output.clone());
                }
            }
            return None;
        }
        if self.pauses >= MOST_PAUSES {
            return None;
        }
        self.loud = match self.loud {
            Some((since, _)) if loud => Some((since, now)),
            None if loud => Some((now, now)),
            still => still.filter(|(_, last)| now - *last <= GAP),
        };
        if self.loud.is_none_or(|(since, last)| last - since < LONG_ENOUGH) {
            return None;
        }
        self.paused = Some(now);
        self.pauses += 1;
        Some(Do::Dim)
    }

    /// Words came while `answer` was read, `heard` of it so far. False: they are its own.
    pub fn is_user(&mut self, words: &str, answer: &str, heard: &str) -> bool {
        self.paused = None;
        // Too faint to be the user, or it would have got quieter for them.
        if self.pauses == 0 {
            return false;
        }
        let is_echo = !is_asking(answer, heard) && is_echo(words, answer);
        if is_echo {
            // So the microphone does hear it; measure again.
            (self.headset, self.silent_for) = (None, Duration::ZERO);
        }
        !is_echo
    }
}

fn words(s: &str) -> Vec<String> {
    let bare = |w: &str| {
        w.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_lowercase()
    };
    s.split_whitespace().map(bare).filter(|w| !w.is_empty()).collect()
}

/// It has come to the question at its end. Whoever answers that uses its words.
fn is_asking(answer: &str, heard: &str) -> bool {
    let answer = answer.trim_end();
    let before = answer.trim_end_matches('?');
    before.len() < answer.len() && heard.len() >= before.rfind(['.', '!', '?']).map_or(0, |i| i + 1)
}

/// Nearly all of it is in the answer, in the same order. A few words prove
/// nothing: whoever replies to an answer takes them from it.
fn is_echo(heard: &str, answer: &str) -> bool {
    let (heard, answer) = (words(heard), words(answer));
    if heard.len() < 6 {
        return false;
    }
    // The longest row of words that both have in this order.
    let mut row = vec![0; answer.len() + 1];
    for h in &heard {
        let mut before = 0;
        for (i, a) in answer.iter().enumerate() {
            let up = row[i + 1];
            row[i + 1] = if h == a { before + 1 } else { up.max(row[i]) };
            before = up;
        }
    }
    row[answer.len()] * 10 >= heard.len() * 8
}

/// For the AI, after the user spoke over its answer.
pub fn cut_note(heard: &str) -> String {
    let heard = match heard.trim() {
        "" => "They heard no full sentence of it.".into(),
        h => format!("The last they heard of it was the end of: \u{201c}{h}\u{201d}"),
    };
    format!("\nThe user spoke over your last answer while it was read aloud. {heard} They may not know the rest.\n")
}

/// Only asks for silence; there is nothing to do.
pub fn only_quiet(said: &str) -> bool {
    let said = words(said).join(" ");
    matches!(
        said.as_str(),
        "stop"
            | "stop stop"
            | "stop talking"
            | "stop it"
            | "wait"
            | "wait wait"
            | "wait a moment"
            | "hold on"
            | "quiet"
            | "be quiet"
            | "enough"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = "I sorted the table by revenue, and the best region was West. Do you want me to stop here?";

    fn at(name: &str, volume: Option<f32>) -> Place {
        let name = name.into();
        Place { name, volume }
    }

    struct Run(Converse, Instant, Place);
    impl Run {
        fn new() -> Run {
            Run(Converse::default(), Instant::now(), at("Headset", Some(0.5)))
        }
        /// So many seconds of an answer with this in the microphone.
        fn hear(&mut self, seconds: f32, level: f32) -> Vec<Do> {
            let step = |_| {
                self.1 += Duration::from_millis(32);
                self.0.step(self.1, &self.2, true, level)
            };
            (0..(seconds / 0.032) as usize).filter_map(step).collect()
        }
        /// The user speaks over it.
        fn spoken_over() -> Run {
            let mut r = Run::with_headset();
            assert_eq!(r.hear(0.2, 0.2), [Do::Dim]);
            r
        }
        fn hears(&self) -> bool {
            self.0.hears(&self.2)
        }
        fn with_headset() -> Run {
            let mut r = Run::new();
            assert_eq!(r.hear(7.0, 0.01), []);
            r.0.begin();
            assert_eq!(r.hear(3.1, 0.01), []);
            r
        }
    }

    #[test]
    fn listens_only_after_a_silent_answer() {
        let mut r = Run::new();
        assert!(!r.hears());
        assert_eq!(r.hear(5.0, 0.01), []);
        assert!(!r.hears(), "too short to know");
        // The next answer counts on.
        r.0.begin();
        r.hear(4.5, 0.01);
        assert!(r.hears());
        assert!(
            !r.0.hears(&at("Speakers", Some(0.5))),
            "another output is measured again"
        );
    }

    #[test]
    fn a_higher_volume_is_measured_again() {
        let mut r = Run::new();
        r.2 = at("Speakers", Some(0.02));
        r.hear(7.0, 0.01);
        assert!(r.hears(), "nobody hears these");
        r.2.volume = Some(0.01);
        assert!(r.hears());
        r.2.volume = Some(0.4);
        assert!(!r.hears());
        assert_eq!(r.hear(5.0, 0.8), [], "its own voice does not pause it");
        assert!(!r.hears());

        // Turned up halfway: the time before that proves nothing.
        let mut r = Run::new();
        r.hear(5.0, 0.01);
        r.2.volume = Some(0.9);
        r.hear(2.0, 0.01);
        assert!(!r.hears());
        r.hear(2.0, 0.01);
        assert!(r.hears());
    }

    #[test]
    fn without_a_volume_every_answer_is_measured() {
        let mut r = Run::new();
        r.2.volume = None;
        r.hear(7.0, 0.01);
        assert!(r.hears());
        r.0.begin();
        assert!(!r.hears());
        r.hear(7.0, 0.01);
        assert!(r.hears());
    }

    #[test]
    fn stays_deaf_when_its_voice_is_in_the_microphone() {
        let mut r = Run::new();
        // Speech has gaps, and they prove nothing.
        for _ in 0..10 {
            assert_eq!(r.hear(2.0, 0.06), []);
            assert_eq!(r.hear(1.0, 0.01), []);
        }
        assert!(!r.hears());
        // Loud speakers never pause it.
        assert_eq!(r.hear(3.0, 0.8), []);
    }

    #[test]
    fn a_noise_only_starts_the_measuring_again() {
        let mut r = Run::new();
        r.hear(5.5, 0.01);
        r.hear(0.1, 0.5);
        r.hear(2.0, 0.01);
        assert!(!r.hears());
        r.hear(1.2, 0.01);
        assert!(r.hears(), "in the same answer");
    }

    #[test]
    fn its_first_words_are_not_the_user() {
        // As measured on a laptop: some of its voice gets through at the start.
        let mut r = Run::with_headset();
        r.0.begin();
        assert_eq!(r.hear(2.9, 0.064), []);
        assert!(!r.hears());
        assert_eq!(r.hear(0.5, 0.02), []);
        assert!(r.hears());
        // The user is much louder than that.
        r.0.begin();
        assert_eq!(r.hear(0.5, 0.3), [Do::Dim]);
        assert!(r.hears());
    }

    #[test]
    fn a_voice_pauses_it_and_a_click_does_not() {
        let mut r = Run::with_headset();
        assert_eq!(r.hear(0.07, 0.5), []);
        assert_eq!(r.hear(0.5, 0.01), []);
        assert_eq!(r.hear(0.2, 0.045), [Do::Dim], "a calm voice");
        assert!(r.0.paused.is_some());
    }

    #[test]
    fn goes_on_after_nothing_and_then_gives_up() {
        let mut r = Run::with_headset();
        for _ in 0..2 {
            assert_eq!(r.hear(0.5, 0.5), [Do::Dim]);
            assert_eq!(r.hear(3.0, 0.01), [], "words may still come");
            assert_eq!(r.hear(1.0, 0.01), [Do::GoOn]);
        }
        assert!(!r.hears());
        assert_eq!(r.hear(5.0, 0.5), [], "a television");
        r.0.begin();
        r.hear(3.1, 0.01);
        assert_eq!(r.hear(0.5, 0.5), [Do::Dim]);
    }

    #[test]
    fn its_own_words_are_not_the_user() {
        let mut r = Run::spoken_over();
        r.hear(0.5, 0.5);
        // As the speech model really heard it.
        assert!(!r.0.is_user("table by reference and the best region was west.", ANSWER, ""));
        assert!(!r.hears(), "it does hear the speaker");
        for said in [
            "Stop.",
            "stop here",
            "No, sort it by units.",
            "Wait, make it a pie chart instead.",
        ] {
            assert!(Run::spoken_over().0.is_user(said, ANSWER, ""), "{said}");
        }
    }

    #[test]
    fn a_reply_in_its_own_words_is_the_user() {
        let two = "I found the draft and the final report. Which one should I open?";
        for (answer, said) in [
            ("Should I sort it by revenue or by units?", "sort it by units"),
            (two, "open the final report"),
            ("Should I send it to Anna or to Bob?", "to Bob please"),
            ("Shall I use Word or Excel for this list?", "use Excel for this list"),
        ] {
            assert!(Run::spoken_over().0.is_user(said, answer, ""), "{said}");
        }
        // Six words of it: its own while it reads them, a reply once it asks.
        let said = "the draft and the final report";
        assert!(!Run::spoken_over().0.is_user(said, two, ""));
        assert!(
            Run::spoken_over()
                .0
                .is_user(said, two, "I found the draft and the final report.")
        );
    }

    #[test]
    fn faint_words_are_not_the_user() {
        let mut r = Run::with_headset();
        assert_eq!(r.hear(2.0, 0.03), []);
        for said in ["Stop.", "best region was West", "You're a tent."] {
            assert!(!r.0.is_user(said, ANSWER, ""), "{said}");
        }
        // Words can take longer than it stays quiet for them.
        assert_eq!(r.hear(0.2, 0.2), [Do::Dim]);
        assert_eq!(r.hear(4.0, 0.0), [Do::GoOn]);
        assert!(r.0.is_user("Stop.", ANSWER, ""));
    }

    #[test]
    fn tells_the_ai_where_it_was_cut() {
        assert!(cut_note("The report is ready.").contains("The report is ready."));
        assert!(cut_note(" ").contains("no full sentence"));
    }

    #[test]
    fn asks_for_silence() {
        for said in ["Stop.", "Wait!", "Hold on.", "Stop, stop."] {
            assert!(only_quiet(said), "{said}");
        }
        for said in ["Stop the music", "Wait, make a chart", "No"] {
            assert!(!only_quiet(said), "{said}");
        }
    }
}
