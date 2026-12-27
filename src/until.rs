//! "Tell me when this is done": waits for one window, without an AI and
//! without a picture. It waits for something it can name, or says that it
//! found nothing.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use regex::Regex;

use crate::hand::BROWSERS;
use crate::instant::plain;
use crate::platform;

/// Between two looks, and at least this many times what one took: a big page
/// would get slow otherwise.
const PAUSE: Duration = Duration::from_secs(3);
const REST: u32 = 20;
/// How many looks to find something to wait for.
const TRIES: u32 = 3;
const LONGEST: Duration = Duration::from_secs(12 * 3600);
const MOST: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// How far, from 0 to 1, when the app says so.
    Bar(Option<f64>),
    Button,
    Text,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sign {
    pub kind: Kind,
    pub name: String,
}

/// What a window shows at the moment.
pub struct Window {
    pub title: String,
    pub signs: Vec<Sign>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Wait {
    /// Until what shows that it works is gone.
    Done,
    /// Until these words are there.
    Shows(String),
}

fn re(s: &str) -> Regex {
    Regex::new(&format!("(?i){s}")).unwrap()
}

static DONE: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"^(?:tell me|let me know|notify me|ping me|say so) (?:when|once|as soon as) (?:this|that|it|the (?:\S+ ){0,3}?(\S+))",
        r"(?:'s|\u{2019}s| is| are| has| have)?(?: been)? (?:done|finished|finishes|ready|complete|completes|completed|over|through)$"
    ))
});
static SHOWS: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"^(?:tell me|let me know|notify me|ping me) (?:when|once|as soon as) ",
        r"(?:(?:it|this|the page|the window) (?:says|shows)|you see) (\S.*)$"
    ))
});
static FORGET: LazyLock<Regex> =
    LazyLock::new(|| re(r"^(?:forget|cancel|drop) what(?: waits|(?:'s| is|\u{2019}s) waiting)$"));
/// Longer names are a page's own text, such as "Cancel my subscription".
static WORKS: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"^(?:(?:stop|pause|abort)(?: \w+){0,2}|cancel(?: (?:download|upload|export|import|build|update|copy\w*|install\w*))?)$",
    )
});
static PERCENT: LazyLock<Regex> = LazyLock::new(|| re(r"(\d{1,3})(?:[.,]\d+)?\s?%"));
static NUMBERS: LazyLock<Regex> = LazyLock::new(|| re(r"\d+(?:[.,:]\d+)*"));

/// What to wait for, when the request is about that.
pub fn heard(said: &str) -> Option<Wait> {
    let said = plain(said);
    if let Some(c) = SHOWS.captures(&said) {
        let words = c[1].trim_matches(['"', '\u{201c}', '\u{201d}', '\'']).trim();
        return (!words.is_empty()).then(|| Wait::Shows(words.into()));
    }
    let c = DONE.captures(&said)?;
    // Those are other AI sessions (crew.rs).
    let is_session = c.get(1).is_some_and(|w| w.as_str().eq_ignore_ascii_case("session"));
    (!is_session).then_some(Wait::Done)
}

pub fn is_forget(said: &str) -> bool {
    FORGET.is_match(&plain(said))
}

/// The same sign later has the same key: "45% of 3 files" and "80% of 3 files".
fn key(name: &str) -> String {
    NUMBERS.replace_all(name.trim(), "#").to_lowercase()
}

fn percent(s: &Sign) -> Option<u32> {
    (s.kind == Kind::Text).then(|| PERCENT.captures(&s.name)?[1].parse().ok())?
}

impl Sign {
    /// Whether it shows by itself that something goes on.
    fn works(&self) -> bool {
        match self.kind {
            Kind::Bar(part) => part.is_none_or(|p| p < 1.0),
            Kind::Button => WORKS.is_match(self.name.trim()),
            Kind::Text => false,
        }
    }

    fn told(&self) -> String {
        match self.kind {
            Kind::Bar(_) => "the progress bar".into(),
            Kind::Button => format!("the button \u{201c}{}\u{201d}", self.name.trim()),
            Kind::Text => "the percentage".into(),
        }
    }
}

/// The best sign that this window works. `before`: an earlier look, because a
/// percentage counts only when it moves; a discount and a zoom do not.
fn working(now: &[Sign], before: Option<&[Sign]>) -> Option<Sign> {
    let rank = |s: &&Sign| match s.kind {
        Kind::Bar(_) => 0,
        _ if s.name.trim().to_lowercase().starts_with("cancel") => 2,
        _ => 1,
    };
    let moves = |s: &&Sign| {
        percent(s).is_some_and(|p| {
            let same = |o: &&Sign| percent(o).is_some() && key(&o.name) == key(&s.name);
            let mut olds = before.unwrap_or_default().iter().filter(same).peekable();
            p < 100 && olds.peek().is_some() && olds.all(|o| percent(o) != Some(p))
        })
    };
    let firm = now.iter().filter(|s| s.works()).min_by_key(rank);
    firm.or_else(|| now.iter().find(moves)).cloned()
}

/// Whether this sign still shows that something goes on.
fn goes_on(sign: &Sign, now: &[Sign]) -> bool {
    now.iter()
        .filter(|s| {
            std::mem::discriminant(&s.kind) == std::mem::discriminant(&sign.kind) && key(&s.name) == key(&sign.name)
        })
        .any(|s| s.works() || percent(s).is_some_and(|p| p < 100))
}

fn shows(words: &str, w: &Window) -> bool {
    let words = words.to_lowercase();
    let has = |s: &str| s.to_lowercase().contains(&words);
    has(&w.title) || w.signs.iter().any(|s| has(&s.name))
}

static WAITING: Mutex<Vec<u64>> = Mutex::new(Vec::new());

/// Drop all that waits. False: nothing did.
pub fn forget() -> bool {
    WAITING.lock().is_ok_and(|mut w| !std::mem::take(&mut *w).is_empty())
}

fn waits(id: u64) -> bool {
    WAITING.lock().is_ok_and(|w| w.contains(&id))
}

/// Find out what to wait for, and wait for it on a thread of its own. Says what
/// it waits for; `news` comes later. `window` is the one the user was in.
pub fn start(wait: Wait, window: isize, news: impl FnOnce(String) + Send + 'static) -> Result<String, String> {
    let app =
        platform::app_of(window).ok_or("I cannot see which window you mean. Click it once and say that again.")?;
    if WAITING.lock().map_err(|e| e.to_string())?.len() >= MOST {
        return Err("I wait for ten things already. Say \u{201c}forget what waits\u{201d} to drop them.".into());
    }
    let look = move || platform::signs(window);
    let closed = || format!("The window of {app} is closed.");
    let first = look()?.ok_or_else(closed)?;
    let (sign, said) = match &wait {
        Wait::Shows(words) if shows(words, &first) => {
            return Err(format!("{app} shows \u{201c}{words}\u{201d} already."));
        }
        Wait::Shows(words) => (None, format!("I tell you when {app} shows \u{201c}{words}\u{201d}.")),
        Wait::Done => {
            let mut sign = working(&first.signs, None);
            for _ in 1..TRIES {
                if sign.is_some() {
                    break;
                }
                std::thread::sleep(PAUSE);
                sign = working(&look()?.ok_or_else(closed)?.signs, Some(&first.signs));
            }
            let sign = sign.ok_or_else(|| {
                format!(
                    "I see nothing in {app} that shows it is working, such as a progress bar or a Stop button. \
                     Say what to wait for instead: \u{201c}tell me when it says ...\u{201d}"
                )
            })?;
            let said = format!("I tell you when {} in {app} is gone.", sign.told());
            (Some(sign), said)
        }
    };
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    WAITING.lock().map_err(|e| e.to_string())?.push(id);
    std::thread::spawn(move || {
        let is_over = |w: &Window| match (&wait, &sign) {
            (Wait::Shows(words), _) => shows(words, w),
            // Another tab hides what is waited for.
            // shortcut: a page that changes its title when it is done is not noticed
            (_, Some(s)) => {
                let is_other_tab = BROWSERS.contains(&&*app.to_lowercase()) && key(&w.title) != key(&first.title);
                !goes_on(s, &w.signs) && !is_other_tab
            }
            _ => true,
        };
        let done = match (&wait, &sign) {
            (Wait::Shows(words), _) => format!("{app} shows \u{201c}{words}\u{201d} now."),
            (_, Some(s)) => format!("{app} looks done: {} is gone.", s.told()),
            _ => String::new(),
        };
        let word = watch(look, is_over, id).map(|end| match end {
            End::Over => done,
            End::Closed => format!("The window of {app} was closed, so I stopped waiting."),
            End::Unseen(why) => format!("I can no longer see {app}, so I stopped waiting: {why}"),
            End::Late => format!("{app} was not done after 12 hours, so I stopped waiting."),
        });
        if let Ok(mut w) = WAITING.lock() {
            w.retain(|i| *i != id);
        }
        if let Some(word) = word {
            news(word);
        }
    });
    Ok(said)
}

#[derive(Debug, PartialEq)]
enum End {
    Over,
    Closed,
    Unseen(String),
    Late,
}

/// None: the user let it go.
fn watch(look: impl Fn() -> Result<Option<Window>, String>, is_over: impl Fn(&Window) -> bool, id: u64) -> Option<End> {
    let start = Instant::now();
    let (mut over, mut failed) = (0, 0);
    let mut pause = PAUSE;
    while start.elapsed() < LONGEST {
        let next = Instant::now() + pause;
        while Instant::now() < next {
            std::thread::sleep(Duration::from_millis(500).min(pause));
            if !waits(id) {
                return None;
            }
        }
        let begun = Instant::now();
        match look() {
            Ok(None) => return Some(End::Closed),
            // An app that works hard does not always answer.
            Err(e) => {
                failed += 1;
                if failed == 20 {
                    return Some(End::Unseen(e));
                }
            }
            Ok(Some(w)) => {
                failed = 0;
                over = if is_over(&w) { over + 1 } else { 0 };
                // Seen twice: a page is empty for a moment while it loads.
                if over == 2 {
                    return Some(End::Over);
                }
            }
        }
        pause = PAUSE.max(begun.elapsed() * REST);
    }
    Some(End::Late)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sign(kind: Kind, name: &str) -> Sign {
        Sign {
            kind,
            name: name.into(),
        }
    }

    #[test]
    fn hears_what_to_wait_for() {
        for said in [
            "Tell me when this is done.",
            "please let me know when the download is finished",
            "tell me once it's ready",
            "tell me when the video export has finished",
        ] {
            assert_eq!(heard(said), Some(Wait::Done), "{said}");
        }
        let shows = |w: &str| Some(Wait::Shows(w.into()));
        assert_eq!(
            heard("tell me when it says \"Build succeeded\""),
            shows("Build succeeded")
        );
        assert_eq!(
            heard("let me know when you see payment received"),
            shows("payment received")
        );
        for said in [
            "tell me when the web session is done",
            "tell me when the meeting starts",
            "when this is done, mail it to me",
            "tell me what this is",
        ] {
            assert_eq!(heard(said), None, "{said}");
        }
        assert!(is_forget("forget what waits") && !is_forget("forget it"));
    }

    #[test]
    fn finds_what_shows_that_it_works() {
        let button = |n| sign(Kind::Button, n);
        let bar = sign(Kind::Bar(Some(0.4)), "");
        let all = [button("Cancel"), button("Stop generating"), bar.clone()];
        assert_eq!(working(&all, None), Some(bar));
        assert_eq!(working(&all[..2], None), Some(button("Stop generating")));
        assert_eq!(working(&all[..1], None), Some(button("Cancel")));
        let idle = [
            button("Cancel my subscription"),
            button("Stop sharing my location with this site"),
            sign(Kind::Bar(Some(1.0)), ""),
            sign(Kind::Text, "Stop"),
        ];
        assert_eq!(working(&idle, None), None);
    }

    /// Needs a window that works for a while: `WINDOW=<handle> cargo test waits_for_a_real -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn waits_for_a_real_window() {
        let window = std::env::var("WINDOW").unwrap().parse().unwrap();
        let (to, news) = std::sync::mpsc::channel();
        let begun = Instant::now();
        let said = start(Wait::Done, window, move |n| to.send(n).unwrap());
        println!("{said:?} after {:?}", begun.elapsed());
        said.unwrap();
        let word = news.recv_timeout(Duration::from_secs(60)).unwrap();
        println!("{word} after {:?}", begun.elapsed());
    }

    #[test]
    fn a_percentage_counts_only_when_it_moves() {
        let at = |n| [sign(Kind::Text, "20% off"), sign(Kind::Text, n)];
        assert_eq!(working(&at("Copying 45%"), None), None);
        assert_eq!(working(&at("Copying 45%"), Some(&at("Copying 45%"))), None);
        let moved = working(&at("Copying 46%"), Some(&at("Copying 45%"))).unwrap();
        assert_eq!(moved.name, "Copying 46%");
        assert!(goes_on(&moved, &at("Copying 99%")));
        assert!(!goes_on(&moved, &at("Copying 100%")) && !goes_on(&moved, &at("Copied")));
    }

    #[test]
    fn speaks_after_two_looks_and_not_once_it_is_forgotten() {
        let bar = sign(Kind::Bar(None), "");
        let seen = Mutex::new(vec![vec![], vec![], vec![bar.clone()], vec![], vec![bar.clone()]]);
        let look = || {
            Ok(seen.lock().unwrap().pop().map(|signs| Window {
                title: String::new(),
                signs,
            }))
        };
        WAITING.lock().unwrap().extend([901, 902]);
        assert_eq!(watch(look, |w| !goes_on(&bar, &w.signs), 901), Some(End::Over));
        assert!(seen.lock().unwrap().is_empty(), "one empty look was not enough");
        assert_eq!(watch(look, |_| true, 901), Some(End::Closed));
        WAITING.lock().unwrap().retain(|i| *i != 902);
        assert_eq!(watch(look, |_| true, 902), None);
    }
}
