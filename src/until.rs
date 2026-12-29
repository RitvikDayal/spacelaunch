//! "Tell me when this is done": waits for one window, without an AI and
//! without a picture. It waits for something it can name, or says that it
//! found nothing.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use regex::Regex;
use spacelaunch_client_core::privacy::TargetBinding;

use crate::hand::BROWSERS;
use crate::instant::plain;
use crate::mcp::ruled_out;
use crate::platform;

/// Between two looks, and at least this many times what one took: a big page
/// would get slow otherwise.
const PAUSE: Duration = Duration::from_secs(3);
const REST: u32 = 20;
/// How many looks to find something to wait for.
const TRIES: u32 = 3;
const LONGEST: Duration = Duration::from_secs(12 * 3600);
/// How long a window may be unreadable, such as a minimized Store app.
const UNSEEN: Duration = Duration::from_secs(600);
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
    /// Windows gives the number of a closed window to another app.
    pub owner: TargetBinding,
    pub title: String,
    pub signs: Vec<Sign>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Wait {
    /// Until what shows that it works is gone. `named`: "the pizza" can be
    /// something that is not in the window at all.
    Done { named: bool },
    /// Until these words are there.
    Shows(String),
}

fn re(s: &str) -> Regex {
    Regex::new(&format!("(?i){s}")).unwrap()
}

static DONE: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"^(?:tell me|let me know|notify me|ping me|say so) (?:when|once|as soon as)[,.:\u{2026}]*\s+(?:this|that|it|(the (?:\S+ ){0,3}?\S+?))",
        r"(?:'s|\u{2019}s| is| are| has| have)?(?: been)? (?:done|finished|finishes|ready|complete|completes|completed|through)$"
    ))
});
/// "You see" takes quotes: "a reply from Anna" is not what the page says.
static SHOWS: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"^(?:tell me|let me know|notify me|ping me) (?:when|once|as soon as)[,.:\u{2026}]*\s+",
        r#"(?:(?:it|this|the page|the window) (?:says|shows)(?: that)?[\s,:]+|you see[\s,:]+["\u{201c}])(\S.*)$"#
    ))
});
/// "When this is done, mail it to Anna". A sign or "then" has to part the two:
/// "when it's ready to ship" is not over after "ready".
static THEN: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"^(?:when|once|as soon as|after)[,.:\u{2026}]*\s+(?:(?:this|that|it|(the (?:\S+ ){0,3}?\S+?))",
        r"(?:'s|\u{2019}s| is| are| has| have)?(?: been)? (?:done|finished|finishes|ready|complete|completes|completed|through)",
        r#"|(?:it|this|the page|the window) (?:says|shows)(?: that)?[\s,:]+(["\u{201c}][^"\u{201d}]+["\u{201d}]|\S.*?))"#,
        r"(?:[,.:;\u{2026}]+(?: and)?(?: then)?| then),?\s+(\S.*)$"
    ))
});
/// "Once it's finished, where do I find it?" asks now.
static ASKS: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"^(?:(?:what|where|who|whose|which|why|how)\b",
        r"|(?:do|does|did|should|can|could|will|would|is|are|may) (?:i|we|it|this|that|the|they|he|she|there)\b)"
    ))
});
/// All there is to do then is to say so.
static TELL: LazyLock<Regex> = LazyLock::new(|| re(r"^(?:tell me|let me know|notify me|ping me|say so)$"));
/// Its beginning, while the rest is still to be said.
static BEGINS: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"^(?:(?:tell me|let me know|notify me|ping me|say so) (?:when|once|as soon as)\b",
        r"|(?:when|once|as soon as|after) (?:this|that|it|the)\b)"
    ))
});
static UP: LazyLock<Regex> = LazyLock::new(|| re(r"^up(?: (?:in|on|at|here|there)\b.*)?$"));
/// Those are other AI sessions (crew.rs).
static SESSION: LazyLock<Regex> = LazyLock::new(|| re(r"\bsessions?\b"));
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
        let words = c[1].trim_matches(['"', '\u{201c}', '\u{201d}', '\'', '.', ',', ':', ' ']);
        // "It shows up in my inbox" says nothing about what to read.
        return (!words.is_empty() && !UP.is_match(words)).then(|| Wait::Shows(words.into()));
    }
    let c = DONE.captures(&said).filter(|_| !SESSION.is_match(&said))?;
    Some(Wait::Done {
        named: c.get(1).is_some(),
    })
}

/// What to wait for, and what to do then besides saying so.
pub fn heard_then(said: &str) -> Option<(Wait, Option<String>)> {
    if let Some(wait) = heard(said) {
        return Some((wait, None));
    }
    let said = plain(said);
    let c = THEN.captures(&said)?;
    let then = c[3].to_string();
    if SESSION.is_match(&said[..c.get(3)?.start()]) || ASKS.is_match(&then) {
        return None;
    }
    let wait = match c.get(2) {
        Some(words) => {
            let words = words.as_str();
            // Cut in the middle of what was quoted.
            if words.starts_with(['"', '\u{201c}']) && !words.ends_with(['"', '\u{201d}']) {
                return None;
            }
            let words = words.trim_matches(['"', '\u{201c}', '\u{201d}', '\'', ' ']);
            Wait::Shows(Some(words).filter(|w| !w.is_empty() && !UP.is_match(w))?.into())
        }
        None => Wait::Done {
            named: c.get(1).is_some(),
        },
    };
    Some((wait, (!TELL.is_match(&then)).then_some(then)))
}

/// Whether what is being said is, or may become, one of these.
pub fn may_begin(said: &str) -> bool {
    cfg!(windows) && (BEGINS.is_match(&plain(said)) || is_forget(said))
}

/// Whether what is to be done then is still to be said, or may go on.
pub fn is_open(said: &str) -> bool {
    cfg!(windows) && BEGINS.is_match(&plain(said)) && heard(said).is_none()
}

pub fn is_forget(said: &str) -> bool {
    FORGET.is_match(&plain(said))
}

/// The same sign later has the same key. After a percentage comes how long it
/// still takes, in ever other words.
fn key(name: &str) -> String {
    let end = PERCENT.find(name).map_or(name.len(), |m| m.end());
    NUMBERS.replace_all(name[..end].trim(), "#").to_lowercase()
}

/// How far, in thousandths, when the sign says so.
fn part(s: &Sign) -> Option<u32> {
    match s.kind {
        Kind::Bar(part) => part.map(|p| (p * 1000.0) as u32),
        Kind::Button => None,
        Kind::Text => PERCENT.captures(&s.name)?[1].parse::<u32>().ok().map(|p| p * 10),
    }
}

fn same(a: &Sign, b: &Sign) -> bool {
    std::mem::discriminant(&a.kind) == std::mem::discriminant(&b.kind) && key(&a.name) == key(&b.name)
}

impl Sign {
    /// Whether it still shows that something goes on.
    fn works(&self) -> bool {
        match self.kind {
            Kind::Button => WORKS.is_match(self.name.trim()),
            Kind::Bar(None) => true,
            _ => part(self).is_some_and(|p| p < 1000),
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

/// What to wait for, and what looks the same but stands still, such as a
/// discount or how full a disk is.
#[derive(Clone, Debug, PartialEq)]
struct Pick {
    sign: Sign,
    still: Vec<Sign>,
}

/// The best sign that this window works. `before`: an earlier look. `last`:
/// there is no further look, so a weak sign has to do.
fn working(now: &[Sign], before: &[Sign], last: bool) -> Option<Pick> {
    let moves = |s: &Sign| {
        let mut olds = before.iter().filter(|o| same(o, s)).peekable();
        part(s).is_some() && olds.peek().is_some() && olds.all(|o| part(o) != part(s))
    };
    let rank = |s: &&Sign| match s.kind {
        _ if !s.works() => None,
        Kind::Bar(_) if moves(s) => Some(0),
        Kind::Bar(None) => Some(1),
        Kind::Button if s.name.trim().to_lowercase().starts_with("stop") => Some(1),
        // It can also be new words in an answer that is being written.
        Kind::Text if moves(s) => Some(2),
        // "Pause" can belong to a video.
        Kind::Button if !s.name.trim().to_lowercase().starts_with("cancel") => Some(3),
        Kind::Button => Some(4),
        // It may only be slow.
        Kind::Bar(_) => Some(5),
        Kind::Text => None,
    };
    let best = now.iter().filter_map(|s| Some((rank(&s)?, s))).min_by_key(|(r, _)| *r);
    // One look cannot tell what stands still.
    let is_clear = !before.is_empty() || !now.iter().any(|s| s.works() && part(s).is_some());
    let (_, sign) = best.filter(|(r, _)| *r < 4 && is_clear || last)?;
    let is_still = |s: &&Sign| part(s).is_some() && before.contains(s);
    Some(Pick {
        sign: sign.clone(),
        still: now.iter().filter(is_still).cloned().collect(),
    })
}

/// A browser can show its page only once somebody asked for it, so what a later
/// look finds first is compared from then on.
fn learn(before: &mut Vec<Sign>, now: Vec<Sign>) {
    let new = |s: &Sign| part(s).is_some() && !before.iter().any(|o| same(o, s));
    let new: Vec<_> = now.into_iter().filter(new).collect();
    before.extend(new);
}

/// Whether this sign still shows that something goes on.
fn goes_on(pick: &Pick, now: &[Sign]) -> bool {
    let mut still = pick.still.clone();
    now.iter().any(|s| {
        // Each stands for one: the copy can be 60% done beside a disk that is 60% full.
        if let Some(i) = still.iter().position(|o| o == s) {
            still.swap_remove(i);
            return false;
        }
        same(s, &pick.sign) && s.works()
    })
}

/// A browser by the name at the end of its title, as "msedge" says little.
fn called(app: &str, title: &str) -> String {
    let title = title.replace('\u{2014}', "-");
    let name = title.rsplit(" - ").next().filter(|n| *n != title && n.len() < 40);
    // Edge writes an invisible sign into its own name.
    name.map_or(app.into(), |n| n.replace('\u{200b}', ""))
}

/// Whole words only: "ready" is not in "already".
fn shows(words: &str, w: &Window) -> bool {
    let Ok(find) = Regex::new(&format!(r"(?i)(?:^|\W){}(?:\W|$)", regex::escape(words))) else {
        return false;
    };
    find.is_match(&w.title) || w.signs.iter().any(|s| find.is_match(&s.name))
}

/// What waits, and whether it knows what for.
static WAITING: Mutex<Vec<(u64, bool)>> = Mutex::new(Vec::new());

/// How many requests wait for something in a window.
pub fn waiting() -> usize {
    WAITING.lock().map_or(0, |w| w.len())
}

/// Drop all that waits, and say how many that were.
pub fn forget() -> usize {
    WAITING.lock().map_or(0, |mut w| std::mem::take(&mut *w).len())
}

/// Drop what still finds out what to wait for, and say how many wait on.
pub fn stop() -> usize {
    WAITING.lock().map_or(0, |mut w| {
        w.retain(|(_, knows)| *knows);
        w.len()
    })
}

pub fn leave(id: u64) {
    if let Ok(mut w) = WAITING.lock() {
        w.retain(|(i, _)| *i != id);
    }
}

pub fn waits(id: u64) -> bool {
    WAITING.lock().is_ok_and(|w| w.iter().any(|(i, _)| *i == id))
}

/// A place among what waits, for `start`.
pub fn begin() -> Result<u64, String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut waiting = WAITING.lock().map_err(|e| e.to_string())?;
    if waiting.len() >= MOST {
        return Err("I wait for ten things already. Say \u{201c}forget what waits\u{201d} to drop them.".into());
    }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    waiting.push((id, false));
    Ok(id)
}

/// Find out what to wait for, and wait for it on a thread of its own. Says what
/// it waits for; `news` comes later, with whether it happened. `window` is the one the user was in.
/// None: it seems to be about something else.
pub fn start(
    id: u64,
    wait: Wait,
    window: isize,
    never: &[String],
    news: impl FnOnce(String, bool) + Send + 'static,
) -> Result<Option<String>, String> {
    let said = find(id, wait, window, never, news);
    if !waits(id) {
        return Ok(Some("Forgotten.".into()));
    }
    if !matches!(said, Ok(Some(_))) {
        leave(id);
    }
    said
}

fn find(
    id: u64,
    wait: Wait,
    window: isize,
    never: &[String],
    news: impl FnOnce(String, bool) + Send + 'static,
) -> Result<Option<String>, String> {
    let app =
        platform::app_of(window).ok_or("I cannot see which window you mean. Click it once and say that again.")?;
    ruled_out(never, std::slice::from_ref(&app)).map_err(|e| format!("I do not look at {app}: {e}."))?;
    let look = move || platform::signs(window);
    let closed = || format!("The window of {app} is closed.");
    let first = look()?.ok_or_else(closed)?;
    let is_browser = BROWSERS.contains(&&*app.to_lowercase());
    let app = if is_browser {
        called(&app, &first.title)
    } else {
        app.clone()
    };
    let (pick, said) = match &wait {
        Wait::Shows(words) if shows(words, &first) => {
            return Err(format!("{app} shows \u{201c}{words}\u{201d} already."));
        }
        Wait::Shows(words) => (None, format!("I'll tell you when {app} shows \u{201c}{words}\u{201d}.")),
        Wait::Done { named } => {
            let mut pick = working(&first.signs, &[], false);
            let mut before = first.signs.clone();
            for n in 1..TRIES {
                if pick.is_some() || !waits(id) {
                    break;
                }
                std::thread::sleep(PAUSE);
                let now = look()?.ok_or_else(closed)?;
                pick = working(&now.signs, &before, n + 1 == TRIES);
                learn(&mut before, now.signs);
            }
            let Some(pick) = pick else {
                if *named {
                    return Ok(None);
                }
                return Err(format!(
                    "I see nothing in {app} that shows it is working, such as a progress bar or a Stop button. \
                     Say what to wait for instead: \u{201c}tell me when it says ...\u{201d}"
                ));
            };
            let said = match &pick.sign {
                s if pick.still.contains(s) => {
                    format!("The progress bar in {app} has not moved yet. I'll tell you when it is full or gone.")
                }
                s => format!("I'll tell you when {} in {app} is gone.", s.told()),
            };
            let pick = Pick {
                still: pick.still.into_iter().filter(|s| *s != pick.sign).collect(),
                ..pick
            };
            (Some(pick), said)
        }
    };
    let said = match is_browser {
        true => said + " Leave a part of that window in view: a page that is covered stands still for me.",
        false => said,
    };
    // Dropped in the meantime: `start` says so.
    let mut waiting = WAITING.lock().map_err(|e| e.to_string())?;
    match waiting.iter_mut().find(|(i, _)| *i == id) {
        Some((_, knows)) => *knows = true,
        None => return Ok(None),
    }
    drop(waiting);
    std::thread::spawn(move || {
        let done = match (&wait, &pick) {
            (Wait::Shows(words), _) => format!("{app} shows \u{201c}{words}\u{201d} now."),
            (_, Some(p)) => format!("{app} looks done: {} is gone.", p.sign.told()),
            _ => String::new(),
        };
        let mut title = key(&first.title);
        let is_over = |w: &Window| match (&wait, &pick) {
            (Wait::Shows(words), _) => shows(words, w),
            (_, Some(p)) if goes_on(p, &w.signs) => {
                // A new chat gets its name while the AI writes.
                title = key(&w.title);
                false
            }
            // Another tab hides what is waited for.
            // shortcut: a page that changes its title in the moment it is done is not noticed
            _ => !is_browser || key(&w.title) == title,
        };
        let end = watch(look, is_over, id, first.owner);
        match end {
            Some(End::Over) => news(done, true),
            Some(End::Closed) => news(format!("The window of {app} was closed, so I stopped waiting."), false),
            Some(End::Unseen(why)) => news(format!("I can no longer see {app}, so I stopped waiting: {why}"), false),
            Some(End::Late) => news(
                format!("{app} was not done after 12 hours, so I stopped waiting."),
                false,
            ),
            None => {}
        }
        // Only now, or an update could think that nothing follows.
        leave(id);
    });
    Ok(Some(said))
}

#[derive(Debug, PartialEq)]
enum End {
    Over,
    Closed,
    Unseen(String),
    Late,
}

/// None: the user let it go.
fn watch(
    look: impl Fn() -> Result<Option<Window>, String>,
    mut is_over: impl FnMut(&Window) -> bool,
    id: u64,
    owner: TargetBinding,
) -> Option<End> {
    let start = Instant::now();
    let (mut over, mut unseen) = (0, None);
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
                if unseen.get_or_insert(begun).elapsed() > UNSEEN {
                    return Some(End::Unseen(e));
                }
            }
            Ok(Some(w)) if w.owner != owner => return Some(End::Closed),
            Ok(Some(w)) => {
                unseen = None;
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

    #[test]
    fn a_browser_goes_by_its_own_name() {
        let edge = "Trip to the lake - [InPrivate] - Microsoft\u{200b} Edge";
        assert_eq!(called("msedge", edge), "Microsoft Edge");
        assert_eq!(called("chrome", "ChatGPT"), "chrome");
        assert_eq!(called("zen", "Invoice - Acme \u{2014} Zen Browser"), "Zen Browser");
    }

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
            "Tell me when. This is done.",
        ] {
            let named = said.contains(" the ");
            assert_eq!(heard(said), Some(Wait::Done { named }), "{said}");
        }
        let shows = |w: &str| Some(Wait::Shows(w.into()));
        assert_eq!(
            heard("tell me when it says \"Build succeeded\""),
            shows("Build succeeded")
        );
        assert_eq!(
            heard("tell me when it says that the build is done"),
            shows("the build is done")
        );
        assert_eq!(heard("tell me when it says up to date"), shows("up to date"));
        assert_eq!(
            heard("Tell me when it says, Build succeeded."),
            shows("Build succeeded")
        );
        assert_eq!(
            heard("tell me when it says: \"Build succeeded.\""),
            shows("Build succeeded")
        );
        assert_eq!(
            heard("let me know when you see \"payment received\""),
            shows("payment received")
        );
        assert!(!cfg!(windows) || may_begin("Tell me when") && may_begin("forget what waits") && !may_begin("tell me"));
        for said in [
            "tell me when the web session is done",
            "tell me when the web session's done",
            "tell me when the Claude session in web is done",
            "tell me when the web and api sessions are done",
            "tell me when the meeting is over",
            "let me know when it shows up in my inbox",
            "Let me know when it shows up.",
            "tell me when you see a reply from Anna",
            "tell me when the meeting starts",
            "when this is done, mail it to me",
            "tell me what this is",
        ] {
            assert_eq!(heard(said), None, "{said}");
        }
        assert!(is_forget("forget what waits") && !is_forget("forget it"));
    }

    #[test]
    fn hears_what_to_do_then() {
        let done = |named, then: &str| Some((Wait::Done { named }, Some(then.to_string())));
        for (said, named, then) in [
            ("When this is done, mail it to Anna.", false, "mail it to Anna"),
            ("once it's finished then close the tab", false, "close the tab"),
            (
                "When the export is done. Then open the folder.",
                true,
                "open the folder",
            ),
            ("after that is complete, and then, press Next", false, "press Next"),
        ] {
            assert_eq!(heard_then(said), done(named, then), "{said}");
        }
        assert_eq!(
            heard_then("when it says \"Build succeeded\", run the tests"),
            Some((Wait::Shows("Build succeeded".into()), Some("run the tests".into())))
        );
        assert_eq!(
            heard_then("when it says \"Done, all good\", run the tests"),
            Some((Wait::Shows("Done, all good".into()), Some("run the tests".into())))
        );
        assert!(heard_then("when this is done, can you mail it to Anna?").is_some());
        assert_eq!(
            heard_then("when this is done, tell me"),
            Some((Wait::Done { named: false }, None))
        );
        assert_eq!(
            heard_then("tell me when this is done"),
            Some((Wait::Done { named: false }, None))
        );
        for said in [
            "when it's ready to ship, tell Anna",
            "once it's finished, where do I find the file?",
            "when this is done, is it safe to close the window?",
            "when it says \"Done, all good\" run the tests",
            "when the web session is done, tell it to run the tests",
            "when is this done?",
            "when it shows up, open it",
            "when this is done",
        ] {
            assert_eq!(heard_then(said), None, "{said}");
        }
        assert!(!cfg!(windows) || may_begin("When this is") && !may_begin("open the page when"));
    }

    #[test]
    fn finds_what_shows_that_it_works() {
        let button = |n| sign(Kind::Button, n);
        let bar = |p| sign(Kind::Bar(p), "");
        let pick = |now: &[Sign], before: &[Sign], last| working(now, before, last).map(|p| p.sign);
        let all = [button("Cancel"), bar(Some(0.6)), button("Stop generating")];
        assert_eq!(pick(&all[2..], &[], false), Some(button("Stop generating")));
        assert_eq!(pick(&all, &[], false), None, "the bar may move");
        assert_eq!(pick(&all, &all, false), Some(button("Stop generating")));
        assert_eq!(pick(&all[..2], &[], false), None, "it looks again first");
        let table = [sign(Kind::Text, "10%"), button("Stop generating")];
        let grown = [
            sign(Kind::Text, "10%"),
            sign(Kind::Text, "25%"),
            button("Stop generating"),
        ];
        assert_eq!(pick(&grown, &table, false), Some(button("Stop generating")));
        assert_eq!(pick(&grown[1..2], &table[..1], false), Some(sign(Kind::Text, "25%")));
        let video = [button("Pause"), sign(Kind::Text, "Uploading 46%")];
        let mut before = vec![button("Reload")];
        learn(&mut before, vec![button("Pause"), sign(Kind::Text, "Uploading 45%")]);
        assert_eq!(pick(&video, &before, false), Some(sign(Kind::Text, "Uploading 46%")));
        assert_eq!(pick(&all[..2], &all[..2], true), Some(button("Cancel")));
        assert_eq!(
            pick(&all[1..2], &all[1..2], true),
            Some(bar(Some(0.6))),
            "it may be slow"
        );
        let later = [button("Stop"), bar(Some(0.7))];
        assert_eq!(pick(&later, &all, false), Some(bar(Some(0.7))));
        let idle = [
            button("Cancel my subscription"),
            button("Stop sharing my location with this site"),
            bar(Some(1.0)),
            sign(Kind::Text, "Stop"),
        ];
        assert_eq!(pick(&idle, &idle, true), None);
    }

    #[test]
    fn what_stands_still_is_not_waited_for() {
        let bars = |a, b| [sign(Kind::Bar(Some(a)), ""), sign(Kind::Bar(Some(b)), "")];
        // One disk is 60% full; the other bar copies.
        let pick = working(&bars(0.6, 0.3), &bars(0.6, 0.2), false).unwrap();
        assert_eq!(pick.sign.kind, Kind::Bar(Some(0.3)));
        assert!(goes_on(&pick, &bars(0.6, 0.9)) && !goes_on(&pick, &bars(0.6, 1.0)));
        assert!(goes_on(&pick, &bars(0.6, 0.6)), "one of them still works");
        let spins = [sign(Kind::Bar(None), ""), sign(Kind::Bar(Some(0.6)), "")];
        assert_eq!(working(&spins, &[], false), None);
        let pick = working(&spins, &spins, false).unwrap();
        assert!(goes_on(&pick, &spins) && !goes_on(&pick, &spins[1..]));
    }

    /// Needs a window that works for a while: `WINDOW=<handle> cargo test waits_for_a_real -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn waits_for_a_real_window() {
        let window = std::env::var("WINDOW").unwrap().parse().unwrap();
        let (to, news) = std::sync::mpsc::channel();
        let begun = Instant::now();
        let said = start(
            begin().unwrap(),
            Wait::Done { named: false },
            window,
            &[],
            move |n, _| to.send(n).unwrap(),
        );
        println!("{said:?} after {:?}", begun.elapsed());
        said.unwrap();
        let word = news.recv_timeout(Duration::from_secs(60)).unwrap();
        println!("{word} after {:?}", begun.elapsed());
    }

    #[test]
    fn a_percentage_counts_only_when_it_moves() {
        let at = |n| [sign(Kind::Text, "20% off"), sign(Kind::Text, n)];
        let (old, new) = (at("Uploading 45%, 2 minutes left"), at("Uploading 46%, 1 minute left"));
        assert_eq!(working(&old, &[], true), None);
        assert_eq!(working(&old, &old, true), None);
        let pick = working(&new, &old, false).unwrap();
        assert_eq!(pick.sign.name, "Uploading 46%, 1 minute left");
        assert!(goes_on(&pick, &at("Uploading 99%, less than a minute left")));
        assert!(!goes_on(&pick, &at("Uploading 100%")) && !goes_on(&pick, &at("Uploaded")));
    }

    #[test]
    fn finds_whole_words_only() {
        let w = |n| window(vec![sign(Kind::Text, n)]);
        assert!(shows("ready", &w("Your order is READY.")) && !shows("ready", &w("already paid")));
        assert!(shows("c++ (2)", &w("found c++ (2)")));
    }

    fn window(signs: Vec<Sign>) -> Window {
        Window {
            owner: OWNER,
            title: String::new(),
            signs,
        }
    }

    const OWNER: TargetBinding = TargetBinding { pid: 1, start_time: 1 };

    #[test]
    fn speaks_after_two_looks_and_not_once_it_is_forgotten() {
        let bar = sign(Kind::Bar(None), "");
        let seen = Mutex::new(vec![vec![], vec![], vec![bar.clone()], vec![], vec![bar.clone()]]);
        let look = || Ok(seen.lock().unwrap().pop().map(window));
        let pick = Pick {
            sign: bar.clone(),
            still: vec![],
        };
        WAITING.lock().unwrap().extend([(901, true), (902, false)]);
        assert_eq!(watch(look, |w| !goes_on(&pick, &w.signs), 901, OWNER), Some(End::Over));
        assert!(seen.lock().unwrap().is_empty(), "one empty look was not enough");
        assert_eq!(watch(look, |_| true, 901, OWNER), Some(End::Closed));
        let other = TargetBinding { pid: 2, start_time: 1 };
        assert_eq!(
            watch(|| Ok(Some(window(vec![]))), |_| true, 901, other),
            Some(End::Closed)
        );
        assert_eq!((stop(), waits(901), waits(902)), (1, true, false));
        assert_eq!(watch(look, |_| true, 902, OWNER), None);
    }
}
