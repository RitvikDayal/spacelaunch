//! AI sessions that work on their own in the user's project folders: see what
//! runs, start one, tell it more, read its answer, stop it. Claude Code keeps a
//! list of its own. Codex and OpenCode run under `spacelaunch work`, which
//! outlives the orb and keeps one for them.

use std::collections::HashMap;
use std::fs::{self, File, TryLockError};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde_json::{Value, json};

use crate::config::{self, Agent, Config, find_program};
use crate::hand::Consent;
use crate::platform::Family;
use crate::timetable::{self, Entry, Times};

/// What to do with a session.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    List,
    Start {
        who: String,
        folder: String,
        task: String,
        /// In a window of its own, where the user can go on with it.
        terminal: bool,
    },
    Tell {
        which: String,
        words: String,
    },
    Read(String),
    Open(String),
    Stop(String),
    /// The second once the session named first is done.
    After(String, Box<Order>),
    /// Once so many minutes are over.
    In(u64, Box<Order>),
    /// Again and again; None: the time was missing or not clear.
    Every(Option<Times>, Box<Order>),
    /// Drop all that waits for a session or a time.
    Forget,
    /// Drop all that comes again and again.
    ForgetEvery,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stand {
    NeedsYou,
    Working,
    Done,
    Failed,
    Idle,
    Stopped,
}

impl Stand {
    /// A session at its usage limit looks like this.
    fn may_be_cut_off(self) -> bool {
        matches!(self, Stand::Done | Stand::Idle | Stand::Failed)
    }

    const ALL: [(Stand, &str); 6] = [
        (Stand::NeedsYou, "needs you"),
        (Stand::Working, "working"),
        (Stand::Done, "done"),
        (Stand::Failed, "failed"),
        (Stand::Idle, "waiting for work"),
        (Stand::Stopped, "stopped"),
    ];

    fn goes_on(self) -> bool {
        matches!(self, Stand::Working | Stand::NeedsYou)
    }

    fn word(self) -> &'static str {
        Stand::ALL.iter().find(|(s, _)| *s == self).map_or("", |(_, w)| w)
    }

    fn of(word: &str) -> Option<Stand> {
        Stand::ALL.iter().find(|(_, w)| *w == word).map(|(s, _)| *s)
    }
}

/// Who runs a session, which says how to reach it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kept {
    /// Claude Code, in the background.
    Claude,
    /// Claude Code, in a window of the user's.
    Window,
    Ours,
}

#[derive(Clone, Debug)]
pub struct Worker {
    pub who: String,
    pub name: String,
    pub id: String,
    pub folder: PathBuf,
    pub stand: Stand,
    /// What it waits for, or its answer, or why it failed.
    pub note: String,
    kept: Kept,
    /// What its own app calls the talk.
    session: String,
    started: u64,
}

/// Longer than this is no name, and no task to put on a command line.
const LONGEST_TASK: usize = 4000;
/// How long a session of ours may take to come up.
const SOON: u64 = 10;
/// A window of the user's is worth a word only after this much work.
const LONG_WORK: Duration = Duration::from_secs(60);
const LISTED: usize = 12;

const STOPPED: &str = "Stopped.";
pub const OFF: &str = "Sessions are off. Name the folders they may work in on the page Sessions of the settings.";

fn re(s: &str) -> Regex {
    Regex::new(&format!("(?is){s}")).unwrap()
}

static LIST: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"^(?:what(?:'s| is|\u{2019}s) (?:running|everyone doing)|who(?:'s| is|\u{2019}s) working|(?:which|what) sessions? needs? me|",
        r"who needs me|(?:show|list)(?: me)?(?: my| the| all)*(?: ai)? sessions|(?:session|sessions) status|how are (?:my|the) sessions(?: doing)?)$"
    ))
});
static START: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"^(start|launch|run|use|have|ask|let|get)(?: an?)?(?: new)? (\S+)(?: session)?( in a (?:terminal|window))? (?:in|on)(?: the| my)? ",
        r"(.+?)( (?:folder|project|repo|repository))?( in a (?:terminal|window))?(?:(?:\s*[:,]\s*(?:and |to )?|\s+(?:to|and)\s+)(\S.*))?$"
    ))
});
static TELL: LazyLock<Regex> =
    LazyLock::new(|| re(r"^tell(?: the| my)? (.+?) session(?:[\s,:]+(?:to|that))?[\s,:]+(\S.*)$"));
static READ: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"^(?:what (?:did|does|has)(?: the| my)? (.+?) session (?:say|said|answer|answered|find|found|do|done)|read(?: me)?(?: the| my)? (.+?) session)$",
    )
});
static OPEN: LazyLock<Regex> =
    LazyLock::new(|| re(r"^(?:open|show me|show|go to|take me to)(?: the| my)? (.+?) session$"));
static AFTER: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"^(?:when|once|after|as soon as)(?: the| my)? (.+?) session (?:is |has |gets )?(?:done|finished|finishes|ready|over)",
        r"\s*[,:.]?\s+(?:then )?(\S.*)$"
    ))
});
/// The same with the order first.
static AT_LAST: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"^(\S.*?)\s*,?\s+(?:when|once|after|as soon as)(?: the| my)? (\S+(?: \S+){0,5}?) session ",
        r"(?:is |has |gets )?(?:done|finished|finishes|ready|over)$"
    ))
});
/// Its first half, while the rest is still to be said.
static WHEN: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"^(?:when|once|after|as soon as)\b.* session (?:is |has |gets )?(?:done|finished|finishes|ready|over)[,:.\u{2026}]*$",
    )
});
/// Only in front: "fix it in 2 hours" can be part of the task.
static IN: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"^in ((?:\S+ ){1,4}?(?:min(?:ute)?s?|h(?:ou)?rs?)(?:(?: and)? (?:a half|(?:\S+ ){1,2}?min(?:ute)?s?))?)(?: from now)?",
        r"[,:.\u{2026}]*(?:\s+(?:then )?(\S.*))?$"
    ))
});
static IT: LazyLock<Regex> = LazyLock::new(|| re(r"^(tell|read(?: me)?|open|stop) it\b"));
static FORGET: LazyLock<Regex> =
    LazyLock::new(|| re(r"^(?:forget|cancel|drop) what(?: waits|(?:'s| is|\u{2019}s) waiting)$"));
/// Something that is to repeat, in words that `timetable` may not know.
static START_LATER: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"^(?:(?:every|each) (?:(?:single|other|second|third|few|half|\d+\S*) )?(?:\w*days?|weekends?|weeks?|months?|mornings?|afternoons?|evenings?|nights?|noon|midnight|hours?|minutes?)\b",
        r"|(?:daily|hourly|weekly|nightly)\b|on (?:weekends|\w+days)\b|at .{1,30}? (?:every|each|daily|on \w+days)\b)",
        r".*?\b(?:start|launch|run|ask|tell|use|have|get|let) (.+)$"
    ))
});
static FORGET_EVERY: LazyLock<Regex> =
    LazyLock::new(|| re(r"^(?:forget|cancel|drop|stop) (?:what|everything that) repeats$"));
static STOP: LazyLock<Regex> = LazyLock::new(|| re(r"^(?:stop|end|cancel|quit)(?: the| my)? (.+?) session$"));

/// The order in what the user said; None when it is about something else.
/// Whether this is for later, so giving the order is not yet doing it.
pub fn is_for_later(said: &str, settings: &Config) -> bool {
    matches!(heard(said, settings), Some(Order::After(..) | Order::In(..)))
}

pub fn heard(said: &str, settings: &Config) -> Option<Order> {
    let said = crate::instant::plain(said);
    let said = said.trim_end_matches('?').trim();
    // Also when no folder is allowed any more.
    if FORGET_EVERY.is_match(said) {
        return Some(Order::ForgetEvery);
    }
    // What repeats in an app needs no folder either.
    if LIST.is_match(said) && !(settings.projects.is_empty() && settings.repeat.is_empty()) {
        return Some(Order::List);
    }
    if settings.projects.is_empty() {
        return None;
    }
    let one = |r: &Regex| {
        r.captures(said)
            .and_then(|c| Some(c.iter().skip(1).flatten().next()?.as_str().to_string()))
    };
    if FORGET.is_match(said) {
        return Some(Order::Forget);
    }
    let every = timetable::heard(said);
    let then = every.and_then(|(_, then)| heard(then, settings));
    if let (Some((times, _)), Some(Order::Start { task, .. })) = (every, &then)
        && !task.is_empty()
    {
        return Some(Order::Every(times, Box::new(then?)));
    }
    // Only a new session with a task can repeat. An AI would do it now, so what is
    // not clear must not get there.
    let start = || {
        START_LATER
            .captures(said)
            .and_then(|c| heard(&format!("start {}", &c[1]), settings))
    };
    if let Some(order) = then.or_else(start) {
        return Some(Order::Every(None, Box::new(order)));
    }
    if let Some(c) = IN.captures(said) {
        let order = heard(c.get(2)?.as_str(), settings)?;
        return Some(Order::In(minutes(&c[1]).unwrap_or(0), Box::new(order)));
    }
    if let Some(c) = AFTER.captures(said) {
        let then = IT.replace(&c[2], |v: &regex::Captures| format!("{} the {} session", &v[1], &c[1]));
        return Some(Order::After(c[1].into(), Box::new(heard(&then, settings)?)));
    }
    if let Some(c) = AT_LAST.captures(said)
        && let Some(order) = heard(&c[1], settings)
    {
        return Some(Order::After(c[2].into(), Box::new(order)));
    }
    if let Some(c) = START.captures(said) {
        let who = c[2].to_lowercase();
        // "Use the filter in Excel to ..." names no AI.
        if !matches!(settings.agent(&who), Ok((_, Agent::App { .. }))) {
            return None;
        }
        // "Ask claude in Word to fix this" is about an app, also when a project has that name.
        let starts = ["start", "launch", "run"].contains(&c[1].to_lowercase().as_str());
        if !(starts || c.get(5).is_some()) || !is_known(&settings.projects, &c[4]) {
            return None;
        }
        let task = c.get(7).map_or(String::new(), |t| t.as_str().into());
        let terminal = c.get(3).or(c.get(6)).is_some() || task.is_empty();
        return Some(Order::Start {
            who,
            folder: c[4].into(),
            task,
            terminal,
        });
    }
    if let Some(c) = TELL.captures(said) {
        return Some(Order::Tell {
            which: c[1].into(),
            words: c[2].into(),
        });
    }
    one(&READ)
        .map(Order::Read)
        .or_else(|| one(&OPEN).map(Order::Open))
        .or_else(|| one(&STOP).map(Order::Stop))
}

/// "2 hours and 30 minutes", also in words, since speech can come as either.
/// None: it is not clear, and a guess would do the order at the wrong time.
fn minutes(said: &str) -> Option<u64> {
    let ones = "one two three four five six seven eight nine ten eleven twelve".split(' ');
    let tens = "twenty thirty forty fifty sixty seventy eighty ninety".split(' ');
    let (mut all, mut unit, mut n, mut half) = (0, 0, None, false);
    let (mut after_ten, mut after_a, mut after_and) = (false, false, false);
    for w in said.to_lowercase().replace('-', " ").split(' ') {
        let (was_ten, was_a) = (std::mem::take(&mut after_ten), std::mem::take(&mut after_a));
        let was_and = std::mem::take(&mut after_and);
        match w {
            "and" => after_and = true,
            // "half an hour" and "two and a half hours".
            "a" | "an" if half || n.is_some() => after_and = was_and,
            "a" | "an" => (n, after_a) = (Some(1), true),
            "half" if half || n.is_some_and(|n| n > 1) && !was_and => return None,
            // The "a" in "a half" is no hour of its own.
            "half" => (n, half) = (n.filter(|_| was_and && !was_a), true),
            "hour" | "hours" | "hr" | "hrs" | "min" | "mins" | "minute" | "minutes" => {
                unit = if w.starts_with('h') { 60 } else { 1 };
                if n.is_none() && !half || half && unit == 1 {
                    return None;
                }
                all += n.take().unwrap_or(0) * unit + if half { unit / 2 } else { 0 };
                half = false;
            }
            w => {
                let at = |mut l: std::str::Split<char>| l.position(|o| o == w).map(|p| p as u64);
                let ten = at(tens.clone()).map(|t| t * 10 + 20);
                let new = ten.or_else(|| at(ones.clone()).map(|o| o + 1));
                let new = new.or(if w == "fifteen" { Some(15) } else { None });
                let new = new.or_else(|| w.parse::<u16>().ok().map(u64::from))?;
                n = match n {
                    None if !half => Some(new),
                    Some(ten) if was_ten && new < 10 => Some(ten + new),
                    _ => return None,
                };
                after_ten = ten.is_some();
            }
        }
    }
    // "An hour and a half" ends without another unit.
    if half && unit == 60 && all > 0 {
        all += 30;
        half = false;
    }
    (all > 0 && n.is_none() && !half).then_some(all)
}

/// The start of an order that is still being spoken: "start claude in web ...".
pub fn may_begin(said: &str) -> bool {
    is_open(said) || config::load().is_ok_and(|c| heard(said, &c).is_some())
}

/// Whether it is for later, and what is to be done then is still to be said or may go on.
pub fn is_open(said: &str) -> bool {
    config::load().is_ok_and(|c| goes_on(said, &c))
}

fn goes_on(said: &str, settings: &Config) -> bool {
    let said = crate::instant::plain(said);
    let is_time = || timetable::heard(&said).is_some_and(|(_, then)| then.is_empty());
    let begins = || WHEN.is_match(&said) || IN.captures(&said).is_some_and(|c| c.get(2).is_none()) || is_time();
    // Only a task or a message can go on, unless what to wait for came last.
    let is_later = |o| match o {
        Order::After(_, then) | Order::In(_, then) | Order::Every(_, then) => {
            matches!(*then, Order::Start { .. } | Order::Tell { .. }) && !AT_LAST.is_match(&said)
        }
        _ => false,
    };
    // Also without sessions: what follows is not for now.
    begins() || heard(&said, settings).is_some_and(is_later)
}

/// Tell what the sessions have to say, as long as somebody listens.
/// `run` gets what is to be done in an app now.
pub fn watch(mut tell: impl FnMut(String) -> bool, mut run: impl FnMut(Entry) -> bool) {
    let (mut theirs, mut own) = (Watch::default(), Watch::default());
    let mut last: Option<(Vec<Mark>, Instant)> = None;
    let mut broken = false;
    let mut day = String::new();
    loop {
        // What was done yesterday is deleted, also when nobody looks.
        let now = crate::platform::clock().day;
        if std::mem::replace(&mut day, now) != day {
            crate::diary::read();
        }
        // Off costs nothing, and turning it on needs no restart.
        let on = config::load().map(|c| !c.projects.is_empty());
        if on == Ok(false)
            && let Ok(mut later) = LATER.lock()
        {
            later.clear();
            TIMED.lock().map(|mut t| t.clear()).ok();
        }
        if on.is_ok() {
            match timetable::take_due(&crate::platform::clock()) {
                Ok(None) => broken = false,
                Ok(Some(e)) => {
                    let _busy = Starting::new();
                    let goes_on = match e.app.is_some() {
                        true => run(e),
                        false => tell(do_again(e)),
                    };
                    if !goes_on {
                        return;
                    }
                    last = None;
                    continue;
                }
                // Said once, not every two seconds.
                Err(e) if !std::mem::replace(&mut broken, true) => {
                    if !tell(format!("What repeats does not run: {e}")) {
                        return;
                    }
                }
                Err(_) => {}
            }
        }
        if on == Ok(true) {
            // One at a time, so what is forgotten meanwhile is not done.
            if let Some(news) = do_due(SystemTime::now()) {
                if !tell(news) {
                    return;
                }
                last = None;
                continue;
            }
            let marks = marks();
            if last.as_ref().is_none_or(|(old, at)| is_due(old, &marks, at.elapsed())) {
                // Without an answer from Claude Code its sessions would all look new next time.
                let (listed, own_now) = (claude(), ours());
                let mut news = listed.as_ref().map(|c| theirs.news(c)).unwrap_or_default();
                news.extend(own.news(&own_now));
                let knows_all = listed.is_some();
                let workers: Vec<_> = listed.into_iter().flatten().chain(own_now).collect();
                news.extend(do_later(&workers, knows_all));
                if !news.into_iter().all(&mut tell) {
                    return;
                }
                last = Some((marks, Instant::now()));
            }
        } else {
            (theirs, own, last) = (Watch::default(), Watch::default(), None);
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// A file and when it was last written.
type Mark = (PathBuf, SystemTime);

/// The files that are written when a session changes. Only their times are used:
/// what is in them is not for others, and asking Claude Code takes a third of a second.
fn marks() -> Vec<Mark> {
    let home = claude_home().unwrap_or_default();
    let sessions = fs::read_dir(home.join("sessions"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path());
    let rooms = [Ok(home.join("jobs")), rooms()].into_iter().flatten();
    let states = rooms.flat_map(|r| folders_in(&r)).map(|r| r.join("state.json"));
    let time = |p: PathBuf| Some((p.clone(), fs::metadata(p).ok()?.modified().ok()?));
    let mut all: Vec<Mark> = sessions.chain(states).filter_map(time).collect();
    all.sort();
    all
}

/// Whether to look again. Now and then without a sign too: a program can end without one.
fn is_due(old: &[Mark], new: &[Mark], since: Duration) -> bool {
    let least = if old == new { 60 } else { 4 };
    since >= Duration::from_secs(least)
}

/// An order with all it needs found, so a question about it says what will happen.
pub enum Deed {
    /// Only words for the user.
    Say(String),
    Start {
        who: String,
        folder: PathBuf,
        task: String,
        terminal: bool,
    },
    Tell(Worker, String),
    Open(Worker),
    Stop(Worker),
    /// The order, because "read it" is to read what is said by then.
    After(Worker, Order, Box<Deed>),
    In(u64, Order, Box<Deed>),
    /// A session with this program, in this folder, with this task, in a terminal or not.
    Every(Times, String, PathBuf, String, bool),
    Forget,
    ForgetEvery,
}

/// What waits for a time. The clock goes on while the computer sleeps.
static TIMED: Mutex<Vec<(SystemTime, Order, Deed)>> = Mutex::new(Vec::new());

/// Steps off the lists that are being done, until their session says that it works.
static STARTING: AtomicUsize = AtomicUsize::new(0);

struct Starting;

impl Starting {
    fn new() -> Self {
        STARTING.fetch_add(1, Relaxed);
        Self
    }
}

impl Drop for Starting {
    fn drop(&mut self) {
        STARTING.fetch_sub(1, Relaxed);
    }
}

/// What waits for a session, as long as this program runs.
static LATER: Mutex<Vec<(Worker, Order, Deed)>> = Mutex::new(Vec::new());

/// How it stands now. None: it is gone. One that went on can be listed twice.
fn stands(w: &Worker, workers: &[Worker]) -> Option<Stand> {
    let same = workers.iter().filter(|n| n.session_or_id() == w.session_or_id());
    same.map(|n| n.stand).min_by_key(|s| match s {
        s if s.goes_on() => 0,
        Stand::Done | Stand::Idle => 1,
        _ => 2,
    })
}

/// Do the first of what waited for a time that has come. None: nothing did.
fn do_due(now: SystemTime) -> Option<String> {
    let _busy;
    let (_, order, deed) = {
        let mut timed = TIMED.lock().ok()?;
        let due = timed.iter().enumerate().filter(|(_, (at, ..))| *at <= now);
        let first = due.min_by_key(|(_, (at, ..))| *at)?.0;
        _busy = Starting::new();
        timed.remove(first)
    };
    // It may have to wait for a session as well by now, or not any more.
    let (w, order, deed) = match deed {
        Deed::After(w, order, then) => (w, order, *then),
        Deed::Tell(w, words) if stands(&w, &all()).is_some_and(Stand::goes_on) => {
            (w.clone(), order, Deed::Tell(w, words))
        }
        deed => {
            let brief = deed.brief();
            let done = config::load().and_then(|s| {
                let deed = match deed {
                    Deed::Say(_) => look_up(&order, &s, false)?.ok_or("that session is gone")?,
                    d => d,
                };
                deed.act(&s, s.mode, &|| true)
            });
            return Some(done.unwrap_or_else(|e| format!("It is time to {brief}, but that failed: {e}")));
        }
    };
    let said = format!("It is time to {}, once {} is done.", deed.brief(), w.name);
    LATER.lock().ok()?.push((w, order, deed));
    Some(said)
}

/// Start a session that is due, and say how it went.
fn do_again(e: Entry) -> String {
    let brief = format!("start {} in {}", e.who, last_part(&e.folder));
    let order = Order::Start {
        who: e.who,
        folder: e.folder.display().to_string(),
        task: e.task,
        terminal: e.terminal,
    };
    // Only where that is still allowed.
    let done = config::load().and_then(|s| {
        let deed = look_up(&order, &s, false)?.ok_or("nothing to start")?;
        deed.act(&s, s.mode, &|| true)
    });
    let done = done.unwrap_or_else(|why| format!("it did not {brief}: {why}"));
    format!("{}: {done}", e.when)
}

#[derive(Debug, PartialEq)]
enum Next {
    Wait,
    Do,
    /// It did not finish.
    Leave,
}

/// What to do with what waits for a session that stands like this. `limit`: its
/// usage limit cut it off, and until when. `listed`: all sessions of its kind are.
fn next(stand: Option<Stand>, limit: Option<Option<u64>>, now: u64, listed: bool) -> Next {
    match (stand, limit) {
        (None, _) if !listed => Next::Wait,
        (Some(s), _) if s.goes_on() => Next::Wait,
        // Claude Code can go on by itself a moment after the limit. Longer than a week is no limit.
        (_, Some(Some(until))) if until < now + 8 * 86400 && now < until + 600 => Next::Wait,
        (Some(Stand::Done | Stand::Idle), None) => Next::Do,
        _ => Next::Leave,
    }
}

/// Do what waited for sessions that are over now. `workers`: all there are,
/// or without those of Claude Code when it did not answer (`all` is false).
fn do_later(workers: &[Worker], all: bool) -> Vec<String> {
    let (mut due, mut _busy) = (Vec::new(), None);
    if let Ok(mut later) = LATER.lock() {
        for (w, order, deed) in std::mem::take(&mut *later) {
            let stand = stands(&w, workers);
            let limit = stand.filter(|s| s.may_be_cut_off()).and_then(|_| limit(&w));
            match next(stand, limit.map(|(until, _)| until), now(), all || w.kept == Kept::Ours) {
                Next::Wait => later.push((w, order, deed)),
                n => due.push((w, order, deed, n == Next::Do)),
            }
        }
        _busy = (!due.is_empty()).then(Starting::new);
    }
    // An answer is gone once the session is told something new.
    due.sort_by_key(|(_, _, d, _)| !matches!(d, Deed::Say(_)));
    let (mut said, mut told) = (Vec::new(), Vec::new());
    for (w, order, deed, well) in due {
        if !well {
            said.push(format!(
                "{} did not finish, so this was left out: {}",
                w.name,
                deed.brief()
            ));
            continue;
        }
        // One thing at a time: it waits until that session is done as well.
        if let Deed::Tell(to, _) | Deed::Stop(to) | Deed::Open(to) = &deed {
            let busy = stands(to, workers).is_some_and(Stand::goes_on) && !matches!(deed, Deed::Open(_));
            if busy || told.contains(&to.session_or_id()) {
                if let Ok(mut later) = LATER.lock() {
                    later.push((to.clone(), order, deed));
                }
                continue;
            }
            told.push(to.session_or_id());
        }
        let done = config::load().and_then(|s| {
            // Read what it says by now, and start only where that is still allowed.
            let deed = match deed {
                Deed::Say(_) | Deed::Start { .. } => look_up(&order, &s, false)?.ok_or("that session is gone")?,
                d => d,
            };
            deed.act(&s, s.mode, &|| true)
        });
        said.push(done.unwrap_or_else(|e| format!("{} is done, but what should follow failed: {e}", w.name)));
    }
    said
}

/// How many steps wait for a session or a time.
pub fn waiting() -> usize {
    LATER.lock().map_or(0, |l| l.len()) + TIMED.lock().map_or(0, |t| t.len())
}

/// Whether a session works or starts that is a program of ours, and ends with it.
pub fn is_ours_busy() -> bool {
    STARTING.load(Relaxed) > 0
        || ours()
            .iter()
            .any(|w| matches!(w.stand, Stand::Working | Stand::NeedsYou))
}

impl Deed {
    /// A few words on it.
    fn brief(&self) -> String {
        match self {
            Deed::Say(_) => "read an answer".into(),
            Deed::Start { who, folder, .. } => format!("start {who} in {}", last_part(folder)),
            Deed::Tell(w, words) => format!("tell {}: {}", w.name, cut(words, 60)),
            Deed::Open(w) => format!("open {}", w.name),
            Deed::Stop(w) => format!("stop {}", w.name),
            Deed::After(w, _, then) => format!("after {}, {}", w.name, then.brief()),
            Deed::In(m, _, then) => format!("in {}, {}", length(*m), then.brief()),
            Deed::Every(times, who, folder, ..) => format!("start {who} in {}. {times}", last_part(folder)),
            Deed::Forget => "forget what waits".into(),
            Deed::ForgetEvery => "forget what repeats".into(),
        }
    }

    /// What it is about in short, and the whole of it as a question. None: it changes nothing.
    pub fn question(&self) -> Option<(String, String)> {
        let of = |w: &Worker| format!("{} session {:?} in {}", w.who, w.name, w.folder.display());
        Some(match self {
            Deed::Say(_) => return None,
            Deed::Start {
                who,
                folder,
                task,
                terminal,
            } => {
                let way = if *terminal { " in a terminal" } else { "" };
                let folder = folder.display();
                (
                    format!("start {who}"),
                    format!("Start {who}{way} in {folder} with this? It can change files there.\n\n{task}"),
                )
            }
            Deed::Tell(w, words) => (
                format!("tell {}", w.id),
                format!("Tell the {} this? It can change files there.\n\n{words}", of(w)),
            ),
            Deed::Open(w) => (format!("open {}", w.id), format!("Open the {} in a terminal?", of(w))),
            Deed::Stop(w) => (format!("stop {}", w.id), format!("Stop the {}?", of(w))),
            Deed::After(w, _, then) => (
                format!("after {}: {}", w.id, then.brief()),
                format!("When the {} is done: {}?", of(w), then.brief()),
            ),
            Deed::In(m, _, then) => (self.brief(), format!("In {}: {}?", length(*m), then.brief())),
            Deed::Every(times, who, folder, task, terminal) => {
                let way = if *terminal { " in a terminal" } else { "" };
                (
                    format!("{times}: start {who}"),
                    format!(
                        "{times}: start {who}{way} in {} with this? It can change files there.\n\n{task}",
                        folder.display()
                    ),
                )
            }
            Deed::Forget => (self.brief(), "Forget all that waits?".into()),
            Deed::ForgetEvery => (self.brief(), "Forget all that repeats?".into()),
        })
    }

    /// Do it, or only say what it would be. The answer is short enough to be read aloud.
    /// `wanted` turns false when the user stops it.
    pub fn act(self, settings: &Config, consent: Consent, wanted: &dyn Fn() -> bool) -> Result<String, String> {
        // Looking up a session can take seconds, and the user can have chosen it since.
        let shows_now = || !cfg!(test) && config::load().is_ok_and(|c| c.mode == Consent::Guide);
        self.act_unless(settings, consent, wanted, &shows_now)
    }

    /// `shows_now`: whether the user chose "Only show me" by now.
    fn act_unless(
        self,
        settings: &Config,
        consent: Consent,
        wanted: &dyn Fn() -> bool,
        shows_now: &dyn Fn() -> bool,
    ) -> Result<String, String> {
        if let (Consent::DryRun, Some((_, question))) = (consent, self.question()) {
            return Ok(format!("DRY RUN: would ask: {question}"));
        }
        // Ending or forgetting something is no work.
        let ends = matches!(self, Deed::Stop(_) | Deed::Forget | Deed::ForgetEvery);
        if !ends && self.question().is_some() && (consent == Consent::Guide || shows_now()) {
            return Err(SHOWS.into());
        }
        // The user may have thought about it for a while.
        let now = |w: Worker| {
            let list = match w.kept {
                Kept::Ours => ours(),
                _ => claude().ok_or("Claude Code did not answer. Try again.")?,
            };
            // It can have another id once it went on.
            let same = list.iter().find(|n| n.id == w.id);
            let same = same.or_else(|| list.iter().find(|n| n.session_or_id() == w.session_or_id()));
            let same = same.cloned();
            let same = same.ok_or_else(|| format!("{} is gone.", w.name))?;
            match same.folder == w.folder {
                _ if !wanted() => Err(STOPPED.into()),
                _ if !ends && shows_now() => Err(SHOWS.into()),
                true => Ok(same),
                false => Err(format!("{} moved to another folder. Ask again.", w.name)),
            }
        };
        match self {
            Deed::Say(words) => Ok(words),
            Deed::Start {
                who,
                folder,
                task,
                terminal,
            } => start(settings, &who, &folder, &task, terminal, wanted),
            Deed::Tell(w, words) => tell(settings, &now(w)?, &words, wanted, shows_now),
            Deed::Open(w) => open(settings, &now(w)?),
            Deed::Stop(w) => stop(&now(w)?),
            Deed::After(w, order, then) => {
                let w = now(w)?;
                if !w.stand.goes_on() {
                    return Err(format!("{} is not working now. Ask without the \"when\".", w.name));
                }
                let said = format!(
                    "When {} is done: {}. SpaceLaunch has to stay open.",
                    w.name,
                    then.brief()
                );
                LATER.lock().map_err(|e| e.to_string())?.push((w, order, *then));
                Ok(said)
            }
            Deed::In(m, order, then) => {
                if !wanted() {
                    return Err(STOPPED.into());
                }
                let said = format!("In {}: {}. SpaceLaunch has to stay open.", length(m), then.brief());
                let at = SystemTime::now() + Duration::from_secs(m * 60);
                TIMED.lock().map_err(|e| e.to_string())?.push((at, order, *then));
                Ok(said)
            }
            Deed::Every(times, who, folder, task, terminal) => {
                if !wanted() {
                    return Err(STOPPED.into());
                }
                let place = last_part(&folder);
                let trust = match who == "claude" && !terminal {
                    true => " Claude has to trust that folder by then, or it opens and asks you first.",
                    false => "",
                };
                timetable::add(Entry {
                    when: times,
                    who: who.clone(),
                    folder,
                    app: None,
                    title: String::new(),
                    task,
                    terminal,
                })?;
                Ok(format!(
                    "{times}: start {who} in {place}. If SpaceLaunch is closed then, it happens once it is open, on the same day.{trust}"
                ))
            }
            Deed::ForgetEvery => Ok(if timetable::clear()? == 0 {
                "Nothing repeats."
            } else {
                "Forgotten."
            }
            .into()),
            Deed::Forget => {
                let n = waiting() + crate::until::forget();
                LATER.lock().map_err(|e| e.to_string())?.clear();
                TIMED.lock().map_err(|e| e.to_string())?.clear();
                Ok(if n == 0 { "Nothing waits." } else { "Forgotten." }.into())
            }
        }
    }
}

/// Find what an order is about. None: no session is called that, so the words
/// meant something else. `by_ai`: only what is in the folders the user named.
pub fn look_up(order: &Order, settings: &Config, by_ai: bool) -> Result<Option<Deed>, String> {
    let roots = &settings.projects;
    let needs_none = *order == Order::ForgetEvery || *order == Order::List && !by_ai;
    if roots.is_empty() && !needs_none {
        return Err(OFF.into());
    }
    if let Order::Start {
        who,
        folder: at,
        task,
        terminal,
    } = order
    {
        let folder = folder(roots, at)?;
        program(settings, who)?;
        return Ok(Some(Deed::Start {
            who: who.clone(),
            folder,
            task: words(task)?,
            terminal: *terminal,
        }));
    }
    let mut workers = all();
    workers.retain(|w| !by_ai || is_inside(roots, &w.folder));
    let one = |which: &str, loose| find(&workers, which, loose);
    // Later another one can have that name.
    let pinned = |then: &Order| -> Result<Order, String> {
        Ok(match then {
            Order::Read(name) => one(name, true)?.map(|w| Order::Read(w.session_or_id())),
            _ => None,
        }
        .unwrap_or(then.clone()))
    };
    Ok(match order {
        Order::List if by_ai => {
            workers.retain(|w| w.stand != Stand::Stopped);
            workers.truncate(LISTED);
            Some(Deed::Say(table(&workers)))
        }
        Order::List | Order::Start { .. } => {
            let later = LATER.lock().map_err(|e| e.to_string())?;
            let waits = later
                .iter()
                .map(|(w, _, d)| format!("\nAfter {}: {}.", w.name, d.brief()));
            let timed = TIMED.lock().map_err(|e| e.to_string())?;
            let left = |at: &SystemTime| {
                at.duration_since(SystemTime::now())
                    .map_or(0, |d| d.as_secs())
                    .div_ceil(60)
            };
            let times = timed
                .iter()
                .map(|(at, _, d)| format!("\nIn {}: {}.", length(left(at)), d.brief()));
            let repeats = settings.repeat.iter();
            let repeats = repeats.map(|e| match &e.app {
                Some(app) => format!("\n{}: {} in {app}.", e.when, e.task),
                None => format!("\n{}: start {} in {}.", e.when, e.who, last_part(&e.folder)),
            });
            Some(Deed::Say(
                sum_up(&workers) + &waits.chain(times).chain(repeats).collect::<String>(),
            ))
        }
        Order::After(which, then) => match (one(which, false)?, look_up(then, settings, by_ai)?) {
            (Some(w), Some(deed)) => Some(Deed::After(w, pinned(then)?, Box::new(deed))),
            _ => None,
        },
        Order::In(0, _) => return Err("Say the time in minutes or hours, like \"in 90 minutes\".".into()),
        Order::In(m, then) => match look_up(then, settings, by_ai)? {
            Some(deed) => Some(Deed::In(*m, pinned(then)?, Box::new(deed))),
            None => None,
        },
        Order::Every(None, _) => {
            return Err(
                "Only starting an AI with a task can repeat. Say the days and the time first: \"every weekday at 9, start claude in web to run the tests\".".into(),
            );
        }
        Order::Every(Some(times), then) => match look_up(then, settings, by_ai)? {
            Some(Deed::Start {
                who,
                folder,
                task,
                terminal,
            }) => Some(Deed::Every(*times, who, folder, task, terminal)),
            _ => None,
        },
        Order::Forget => Some(Deed::Forget),
        Order::ForgetEvery => Some(Deed::ForgetEvery),
        Order::Tell { which, words: said } => match one(which, false)? {
            Some(w) => Some(Deed::Tell(w, words(said)?)),
            None => None,
        },
        Order::Read(which) => one(which, true)?.map(|w| Deed::Say(last_words(&w))),
        Order::Open(which) => one(which, false)?.map(Deed::Open),
        Order::Stop(which) => one(which, false)?.map(Deed::Stop),
    })
}

pub fn length(minutes: u64) -> String {
    let of = |n: u64, unit: &str| format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
    match (minutes / 60, minutes % 60) {
        (0, m) => of(m, "minute"),
        (h, 0) => of(h, "hour"),
        (h, m) => format!("{} and {}", of(h, "hour"), of(m, "minute")),
    }
}

fn last_words(w: &Worker) -> String {
    let said = match w.kept {
        Kept::Ours => w.note.clone(),
        _ => claude_said(&w.session).unwrap_or_default(),
    };
    match said.trim() {
        "" => format!("{} is {} and has said nothing yet.", w.name, w.stand.word()),
        said => format!("{} ({}): {said}", w.name, w.stand.word()),
    }
}

/// Every session on this computer that can be seen, those that need the user first.
pub fn all() -> Vec<Worker> {
    sorted(claude().unwrap_or_default())
}

fn sorted(mut found: Vec<Worker>) -> Vec<Worker> {
    let old = now().saturating_sub(7 * 24 * 3600);
    let ours = ours().into_iter();
    found.extend(ours.filter(|w| w.stand == Stand::Working || w.started > old));
    let place = |w: &Worker| Stand::ALL.iter().position(|(s, _)| *s == w.stand);
    found.sort_by_key(|w| (place(w), std::cmp::Reverse(w.started)));
    found
}

/// A line for each, with the id an AI needs to name one.
pub fn table(workers: &[Worker]) -> String {
    let line = |w: &Worker| {
        let note = match w.note.split_whitespace().collect::<Vec<_>>().join(" ") {
            n if n.is_empty() => n,
            n => format!(": {}", cut(&n, 120)),
        };
        let (id, stand, folder) = (&w.id, w.stand.word(), w.folder.display());
        format!("{id}  {stand}  {}  {:?}  {folder}{note}", w.who, w.name)
    };
    match workers {
        [] => "No sessions.".into(),
        w => w.iter().map(line).collect::<Vec<_>>().join("\n"),
    }
}

fn sum_up(workers: &[Worker]) -> String {
    let mut parts = Vec::new();
    for (stand, word) in Stand::ALL {
        let those: Vec<_> = workers.iter().filter(|w| w.stand == stand).collect();
        if those.is_empty() || stand == Stand::Stopped {
            continue;
        }
        // What still goes on matters more than what is over.
        let most = if matches!(stand, Stand::NeedsYou | Stand::Working) {
            4
        } else {
            2
        };
        let names: Vec<_> = those.iter().take(most).map(|w| cut(&w.name, 34)).collect();
        let more = match those.len() - names.len() {
            0 => String::new(),
            n => format!(" and {n} more"),
        };
        let mut word = word.to_string();
        word[..1].make_ascii_uppercase();
        parts.push(format!("{word}: {}{more}.", names.join(", ")));
    }
    if parts.is_empty() {
        return "Nothing is running.".into();
    }
    parts.join("\n")
}

fn cut(s: &str, most: usize) -> String {
    match s.char_indices().nth(most) {
        Some((at, _)) => format!("{}\u{2026}", s[..at].trim_end()),
        None => s.into(),
    }
}

/// "Money Manager" and "money-manager" are one name.
fn bare(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn last_part(p: &Path) -> String {
    p.file_name().map_or(String::new(), |n| n.to_string_lossy().into())
}

/// Whether this folder is one of `roots` or in one. Links and ".." are followed
/// first, so they lead nowhere else.
fn is_inside(roots: &[PathBuf], folder: &Path) -> bool {
    let real = |p: &Path| fs::canonicalize(p).ok();
    real(folder).is_some_and(|f| f.is_dir() && roots.iter().filter_map(|r| real(r)).any(|r| f.starts_with(r)))
}

/// The roots, what is in them, and what is in that.
fn levels(roots: &[PathBuf]) -> [Vec<PathBuf>; 3] {
    let below = |l: &[PathBuf]| l.iter().flat_map(|p| folders_in(p)).collect::<Vec<_>>();
    let first = below(roots);
    let second = below(&first);
    [roots.to_vec(), first, second]
}

/// Whether a project is called this, or nearly so.
fn is_known(roots: &[PathBuf], wanted: &str) -> bool {
    let name = bare(wanted);
    !name.is_empty()
        && levels(roots)
            .iter()
            .flatten()
            .any(|p| is_near(&bare(&last_part(p)), &name))
}

/// The name has the other in it, or the speech model spelled a longer name nearly
/// right: "Spassa Launch" for spacelaunch. At most one change in four letters.
fn is_near(name: &str, said: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (name.chars().collect(), said.chars().collect());
    if name.contains(said) {
        return true;
    }
    if b.len() < 6 {
        return false;
    }
    // Edit distance, one row at a time.
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut last = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let here = row[j + 1];
            row[j + 1] = (last + usize::from(x != y)).min(row[j] + 1).min(here + 1);
            last = here;
        }
    }
    row[b.len()] <= a.len().max(b.len()) / 4
}

/// The project folder with this name, or this path when it is inside one of `roots`.
fn folder(roots: &[PathBuf], wanted: &str) -> Result<PathBuf, String> {
    let wanted = wanted.trim();
    let given = Path::new(wanted);
    if given.is_absolute() {
        return match is_inside(roots, given) {
            true => Ok(given.into()),
            false => Err(format!("{wanted} is not in one of your project folders.")),
        };
    }
    let name = bare(wanted);
    if name.is_empty() {
        return Err("Which project?".into());
    }
    let levels = levels(roots);
    for level in &levels {
        let same: Vec<_> = level.iter().filter(|p| bare(&last_part(p)) == name).collect();
        match same[..] {
            [] => {}
            [one] if !one.is_dir() => return Err(format!("There is no folder {}.", one.display())),
            [one] => return Ok(one.clone()),
            _ => {
                let paths: Vec<_> = same.iter().take(4).map(|p| p.display().to_string()).collect();
                return Err(format!("Which one: {}?", paths.join(", ")));
            }
        }
    }
    // Never a guess: it would work in the wrong place.
    let near = levels.iter().flatten().map(|p| last_part(p));
    let near: Vec<_> = near.filter(|n| is_near(&bare(n), &name)).take(5).collect();
    Err(match &near[..] {
        [] => format!("No project is called {wanted}."),
        n => format!("No project is called {wanted}. There is {}.", n.join(", ")),
    })
}

fn folders_in(p: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(p).into_iter().flatten().flatten();
    entries
        // A link could lead out of the folders the user named.
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .filter(|p| !matches!(last_part(p).as_str(), n if n.starts_with('.') || n == "node_modules" || n == "target"))
        .collect()
}

/// The session with this id, name, folder or task; `loose`: or with a name like it.
fn find(workers: &[Worker], which: &str, loose: bool) -> Result<Option<Worker>, String> {
    if let Some(w) = workers
        .iter()
        .find(|w| w.id == which.trim() || w.session_or_id() == which.trim())
    {
        return Ok(Some(w.clone()));
    }
    let name = bare(which);
    let same = |w: &Worker| {
        let task = w.name.split_once(": ").map_or("", |(_, t)| t);
        [&w.name, &last_part(&w.folder), task].iter().any(|n| bare(n) == name)
    };
    let mut fit: Vec<_> = workers.iter().filter(|w| !name.is_empty() && same(w)).collect();
    if fit.is_empty() && loose && name.len() > 2 {
        fit = workers.iter().filter(|w| bare(&w.name).contains(&name)).collect();
    }
    // Nothing can be done from here with one in a window of the user's.
    if fit.iter().any(|w| w.kept != Kept::Window) {
        fit.retain(|w| w.kept != Kept::Window);
    }
    let goes_on = |w: &&&Worker| matches!(w.stand, Stand::Working | Stand::NeedsYou);
    let active: Vec<_> = fit.iter().filter(goes_on).collect();
    match active[..] {
        // Several that are over: the last one.
        [] => Ok(fit.iter().max_by_key(|w| w.started).map(|w| (**w).clone())),
        [one] => Ok(Some((**one).clone())),
        _ => {
            let names: Vec<_> = active
                .iter()
                .take(5)
                .map(|w| format!("{} ({})", w.name, w.id))
                .collect();
            Err(format!("Which one: {}?", names.join(", ")))
        }
    }
}

// ---- Claude Code

/// Claude Code with these words, unseen.
fn claude_command() -> Result<Command, String> {
    // The settings can name one that is not on PATH.
    let named = config::load().ok().and_then(|s| program(&s, "claude").ok());
    let named = named.filter(|(_, stem, _)| stem == "claude").map(|(p, ..)| p);
    let found = named.or_else(|| find_program("claude"));
    Ok(claude_at(&found.ok_or("Claude Code is not installed.")?))
}

fn claude_at(program: &Path) -> Command {
    let mut c = Command::new(program);
    crate::orb::without_window(&mut c);
    c.stdin(Stdio::null());
    // The project is the current folder, and cmd.exe would look there first.
    c.env("NoDefaultCurrentDirectoryInExePath", "1");
    c
}

/// What it printed, or what went wrong.
fn ask_claude(mut c: Command) -> Result<String, String> {
    // A helper it leaves behind can hold the pipes open, so nobody waits for their end.
    fn all_of(mut from: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
        let (to, got) = channel();
        std::thread::spawn(move || {
            let mut part = [0; 4096];
            while let Ok(n @ 1..) = from.read(&mut part) {
                if to.send(part[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        got
    }
    let failed = |e: std::io::Error| format!("Claude Code did not start: {e}");
    let mut child = c
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    let said = child.stdout.take().map(all_of);
    let wrong = child.stderr.take().map(all_of);
    let asked = Instant::now();
    let ended = loop {
        if let Some(e) = child.try_wait().map_err(failed)? {
            break e;
        }
        if asked.elapsed() > Duration::from_secs(30) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Claude Code did not answer. Try again.".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let until = Instant::now() + Duration::from_secs(1);
    let words = |got: Option<Receiver<Vec<u8>>>| {
        let next = || {
            got.as_ref()?
                .recv_timeout(until.saturating_duration_since(Instant::now()))
                .ok()
        };
        let all: Vec<u8> = std::iter::from_fn(next).flatten().collect();
        String::from_utf8_lossy(&all).trim().to_string()
    };
    let (said, wrong) = (words(said), words(wrong));
    match ended.success() {
        true => Ok(said),
        false => Err(format!("{wrong} {said}").trim().into()),
    }
}

/// Its sessions; None when it gave no list.
fn claude() -> Option<Vec<Worker>> {
    let Ok(mut c) = claude_command() else {
        return Some(Vec::new());
    };
    c.args(["agents", "--json", "--all"]);
    let list: Vec<Value> = serde_json::from_str(&ask_claude(c).ok()?).ok()?;
    Some(list.iter().filter_map(from_claude).collect())
}

fn from_claude(v: &Value) -> Option<Worker> {
    let word = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    let session = v["sessionId"].as_str()?.to_string();
    let folder = PathBuf::from(word("cwd"));
    let lives = v["pid"].is_u64();
    let (state, status) = (word("state"), word("status"));
    let window = v["kind"] == "interactive";
    let stand = match (state.as_str(), status.as_str()) {
        ("done", _) => Stand::Done,
        ("failed", _) => Stand::Failed,
        // It waited when it was closed; nothing goes on until it is opened again.
        _ if !lives => Stand::Stopped,
        ("blocked", _) | (_, "waiting") => Stand::NeedsYou,
        ("working", _) | (_, "busy") => Stand::Working,
        ("stopped", _) => Stand::Stopped,
        _ => Stand::Idle,
    };
    let name = match word("name") {
        n if n.trim().is_empty() => last_part(&folder),
        n => n,
    };
    Some(Worker {
        who: "claude".into(),
        id: v["id"].as_str().unwrap_or(session.get(..8)?).into(),
        name,
        folder,
        stand,
        note: word("waitingFor"),
        kept: if window { Kept::Window } else { Kept::Claude },
        session,
        started: v["startedAt"].as_u64().unwrap_or_default() / 1000,
    })
}

fn claude_home() -> Option<PathBuf> {
    let set = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
    set.or_else(|| Some(std::env::home_dir()?.join(".claude")))
}

/// The last answer in the talk that Claude Code saved.
fn claude_said(session: &str) -> Option<String> {
    last_answer(&claude_talk(session)?)
}

/// The usage limit that stopped this session: until when, if it is known, and in Claude Code's words.
fn limit(w: &Worker) -> Option<(Option<u64>, String)> {
    match w.kept {
        Kept::Ours => None,
        _ => last_limit(&claude_talk(&w.session)?),
    }
}

/// The limit, when it is the last thing the AI said. What the user typed after it changes nothing.
fn last_limit(talk: &str) -> Option<(Option<u64>, String)> {
    let v = talk.lines().rev().find_map(|l| {
        let v: Value = serde_json::from_str(l).ok()?;
        (v["type"] == "assistant" && v["isSidechain"] != true).then_some(v)
    })?;
    let said = v["message"]["content"][0]["text"].as_str()?;
    (v["isApiErrorMessage"] == true && v["error"] == "rate_limit")
        .then(|| (v["quotaLimits"]["resetsAt"].as_u64(), cut(said, 160)))
}

/// The end of the talk that Claude Code saved.
fn claude_talk(session: &str) -> Option<String> {
    // It becomes part of a path.
    if session.is_empty() || !session.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return None;
    }
    let file = folders_in(&claude_home()?.join("projects"))
        .into_iter()
        .map(|d| d.join(format!("{session}.jsonl")))
        .find(|f| f.is_file())?;
    let mut f = File::open(file).ok()?;
    // Talks grow to many megabytes, and the answer is at the end.
    let from = f.metadata().ok()?.len().saturating_sub(512 * 1024);
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut end = Vec::new();
    f.read_to_end(&mut end).ok()?;
    Some(String::from_utf8_lossy(&end).into_owned())
}

fn last_answer(talk: &str) -> Option<String> {
    talk.lines().rev().find_map(|l| {
        let v: Value = serde_json::from_str(l).ok()?;
        // Those of its helpers are not to the user.
        if v["type"] != "assistant" || v["isSidechain"] == true {
            return None;
        }
        let parts = v["message"]["content"].as_array()?;
        let said: Vec<_> = parts.iter().filter_map(|p| p["text"].as_str()).collect();
        Some(said.join("\n")).filter(|s| !s.trim().is_empty())
    })
}

// ---- Orders

/// How this AI works without a window. None: it only can in one.
fn unseen(stem: &str, args: &[String], session: Option<&str>, words: &str) -> Option<Vec<String>> {
    let list = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let mut out = match stem {
        // Changes files in its folder, and nothing outside it.
        "codex" => [
            args,
            &list(&[
                "exec",
                "--json",
                "--skip-git-repo-check",
                "--sandbox",
                "workspace-write",
            ]),
        ]
        .concat(),
        // Its shared server would go on after a stop.
        "opencode" => [
            &list(&["--standalone", "run", "--format", "json"]),
            &without_run(args)[..],
        ]
        .concat(),
        _ => return None,
    };
    match (stem, session) {
        ("codex", Some(s)) => out.extend(list(&["resume", s])),
        (_, Some(s)) => out.extend(list(&["--session", s])),
        _ => {}
    }
    out.push(words.into());
    Some(out)
}

/// OpenCode's options without the word that has it work outside its own window.
fn without_run(args: &[String]) -> Vec<String> {
    let run = args.iter().position(|a| a == "run");
    let kept = args.iter().enumerate().filter(|(i, _)| Some(*i) != run);
    kept.map(|(_, a)| a.clone()).collect()
}

/// The words for a command line: one line, and no option.
fn words(task: &str) -> Result<String, String> {
    let mut task = task.split_whitespace().collect::<Vec<_>>().join(" ");
    // Alone it could be the name of a command, as in "claude update".
    if !task.is_empty() && !task.contains(' ') && !task.ends_with('.') {
        task.push('.');
    }
    match task.chars().count() {
        _ if task.starts_with('-') => Err("The task cannot start with a dash.".into()),
        n if n > LONGEST_TASK => Err("The task is too long.".into()),
        _ => Ok(task),
    }
}

fn program(settings: &Config, who: &str) -> Result<(PathBuf, String, Vec<String>), String> {
    let (name, agent) = settings.agent(who)?;
    let Agent::App { run, .. } = agent else {
        return Err(format!("{name} has no app of its own; use claude, codex or opencode."));
    };
    let (first, args) = run.split_first().ok_or("no command")?;
    let found = find_program(first).ok_or_else(|| format!("{first} is not installed."))?;
    let stem = found.file_stem().map_or(String::new(), |s| s.to_string_lossy().into());
    Ok((found, stem, args.to_vec()))
}

fn in_terminal(program: &Path, args: &[String], folder: &Path) -> Result<(), String> {
    let mut c = Command::new(program);
    c.args(args).current_dir(folder);
    c.env("NoDefaultCurrentDirectoryInExePath", "1");
    config::in_a_terminal(c)
        .and_then(|mut c| c.spawn())
        .map(|_| ())
        .map_err(|e| format!("No terminal: {e}"))
}

/// The words that open this AI's own app at a task.
fn with_task(stem: &str, args: &[String], task: &str) -> Vec<String> {
    // The options in the settings belong to `opencode run`; its window refuses them.
    let mut out = if stem == "opencode" { Vec::new() } else { args.to_vec() };
    if !task.is_empty() {
        out.extend((stem == "opencode").then(|| "--prompt".into()));
        out.push(task.into());
    }
    out
}

fn start(
    settings: &Config,
    who: &str,
    folder: &Path,
    task: &str,
    terminal: bool,
    wanted: &dyn Fn() -> bool,
) -> Result<String, String> {
    let (found, stem, args) = program(settings, who)?;
    let place = last_part(folder);
    // The user may have thought about it for a while.
    if !is_inside(&settings.projects, folder) {
        return Err(format!("{place} is not in your project folders any more."));
    }
    let show = |why: &str| {
        if !wanted() {
            return Err(STOPPED.into());
        }
        in_terminal(&found, &with_task(&stem, &args, task), folder)?;
        Ok(format!("{who} is open in {place}.{why}"))
    };
    if terminal || task.is_empty() {
        return show("");
    }
    let name = format!("{place}: {}", cut(task, 40));
    if stem != "claude" {
        let Some(command) = unseen(&stem, &args, None, task) else {
            return show(" It cannot work without a window.");
        };
        begin(who, &name, folder, &found, &command, None, wanted)?;
        return Ok(format!("{who} is at it in {place}. I will tell you when it is done."));
    }
    let mut c = claude_at(&found);
    c.args(&args).args(["--bg", "--name", &name, task]).current_dir(folder);
    match ask_claude(c) {
        // It says so on either way out.
        Ok(s) | Err(s) if s.contains("not trusted") => {
            show(" Claude has to ask you first whether you trust that folder.")
        }
        Ok(_) => Ok(format!("claude is at it in {place}. I will tell you when it is done.")),
        Err(e) => Err(format!("Claude did not start: {}", cut(&e, 300))),
    }
}

const SHOWS: &str =
    "You chose \"Only show me\", so I start and tell no session anything. Right-click me to change that.";

fn tell(
    settings: &Config,
    w: &Worker,
    said: &str,
    wanted: &dyn Fn() -> bool,
    shows_now: &dyn Fn() -> bool,
) -> Result<String, String> {
    if said.is_empty() {
        return Err("Tell it what?".into());
    }
    match w.stand {
        // Another process on the same talk would make a second talk of it.
        Stand::Working => {
            return Err(format!(
                "{} is still working. Tell it when it is done, or stop it first.",
                w.name
            ));
        }
        Stand::NeedsYou => {
            return Err(format!(
                "{} waits for you ({}). Say: open the {} session.",
                w.name, w.note, w.name
            ));
        }
        _ if w.kept == Kept::Window => return Err(format!("{} is open in a window of yours; type it there.", w.name)),
        _ => {}
    }
    if w.kept == Kept::Ours {
        let (found, stem, args) = program(settings, &w.who)?;
        let command = unseen(&stem, &args, Some(&w.session), said).filter(|_| !w.session.is_empty());
        let command = command.ok_or_else(|| format!("{} cannot go on with that one.", w.who))?;
        begin(&w.who, &w.name, &w.folder, &found, &command, Some(&w.id), wanted)?;
        return Ok(format!("{} goes on.", w.name));
    }
    // While its process is there, going on with a session makes a copy of it.
    let mut c = claude_command()?;
    c.args(["stop", &w.id]);
    let _ = ask_claude(c);
    if !wanted() {
        return Err(STOPPED.into());
    }
    // That can take a while.
    if shows_now() {
        return Err(SHOWS.into());
    }
    let (found, _, args) = program(settings, &w.who)?;
    let mut c = claude_at(&found);
    c.args(&args)
        .args(["--bg", "--resume", &w.session, said])
        .current_dir(&w.folder);
    ask_claude(c).map_err(|e| cut(&e, 300))?;
    Ok(format!("{} goes on.", w.name))
}

fn open(settings: &Config, w: &Worker) -> Result<String, String> {
    let (found, stem, _) = program(settings, &w.who)?;
    let args: Vec<&str> = match (w.kept, stem.as_str()) {
        (Kept::Window, _) => return Err(format!("{} is open in a window of yours already.", w.name)),
        (Kept::Claude, _) => vec!["attach", &w.id],
        (Kept::Ours, _) if w.stand == Stand::Working => {
            return Err(format!(
                "{} is still working; it can be opened when it is done.",
                w.name
            ));
        }
        (Kept::Ours, _) if w.session.is_empty() => return Err(format!("{} never got to work.", w.name)),
        (Kept::Ours, "codex") => vec!["resume", &w.session],
        (Kept::Ours, _) => vec!["--session", &w.session],
    };
    let args: Vec<String> = args.into_iter().map(String::from).collect();
    in_terminal(&found, &args, &w.folder)?;
    Ok(format!("{} is open.", w.name))
}

fn stop(w: &Worker) -> Result<String, String> {
    match w.kept {
        Kept::Window => return Err(format!("{} is open in a window of yours; close it there.", w.name)),
        _ if matches!(w.stand, Stand::Done | Stand::Failed | Stand::Stopped) => {
            return Ok(format!("{} is not running.", w.name));
        }
        Kept::Ours => {
            let file = room(&w.id)?.join("stop");
            fs::write(&file, "").map_err(|e| format!("{}: {e}", file.display()))?;
            let asked = Instant::now();
            while is_kept(&room(&w.id)?) {
                if asked.elapsed() > Duration::from_secs(5) {
                    return Err(format!("{} does not stop.", w.name));
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        Kept::Claude => {
            let mut c = claude_command()?;
            c.args(["stop", &w.id]);
            ask_claude(c).map_err(|e| cut(&e, 300))?;
        }
    }
    Ok(format!("{} is stopped. What it did so far stays.", w.name))
}

// ---- Sessions of our own

fn rooms() -> Result<PathBuf, String> {
    Ok(config::path().ok_or("no settings folder")?.with_file_name("work"))
}

fn room(id: &str) -> Result<PathBuf, String> {
    // It becomes part of a path.
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("no such session".into());
    }
    Ok(rooms()?.join(id))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Write it whole or not at all: others read it at any time.
fn save(room: &Path, state: &Value) -> Result<(), String> {
    let (part, file) = (room.join("state.part"), room.join("state.json"));
    crate::link::write_private(&part, &state.to_string())
        .and_then(|()| fs::rename(&part, &file))
        .map_err(|e| format!("{}: {e}", file.display()))
}

fn load(room: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(room.join("state.json")).ok()?).ok()
}

/// Whether its keeper is there: it holds this file as long as it lives.
fn is_kept(room: &Path) -> bool {
    File::open(room.join("lock")).is_ok_and(|f| matches!(f.try_lock(), Err(TryLockError::WouldBlock)))
}

/// Have a keeper run this command, for a new session or for one it goes on with.
fn begin(
    who: &str,
    name: &str,
    folder: &Path,
    program: &Path,
    args: &[String],
    goes_on: Option<&str>,
    wanted: &dyn Fn() -> bool,
) -> Result<(), String> {
    let id = match goes_on {
        Some(id) => id.to_string(),
        None => {
            let mut b = [0u8; 4];
            getrandom::fill(&mut b).map_err(|e| e.to_string())?;
            b.iter().map(|b| format!("{b:02x}")).collect()
        }
    };
    let room = room(&id)?;
    fs::create_dir_all(&room).map_err(|e| format!("{}: {e}", room.display()))?;
    // Of two orders for one session at the same time, only the first counts.
    let one = File::create(room.join("order")).map_err(|e| e.to_string())?;
    one.lock().map_err(|e| e.to_string())?;
    if from_ours(&room).is_some_and(|w| w.stand == Stand::Working) {
        return Err(format!("{name} is still working."));
    }
    let ours = std::env::current_exe().map_err(|e| e.to_string())?;
    if !wanted() {
        return Err(STOPPED.into());
    }
    let _ = fs::remove_file(room.join("stop"));
    let session = load(&room).map_or(Value::Null, |s| s["session"].clone());
    let mut state = json!({
        "who": who, "name": name, "folder": folder, "program": program, "args": args, "session": session,
        "stand": Stand::Working.word(), "started": now(), "note": "",
    });
    save(&room, &state)?;
    let mut c = Command::new(ours);
    c.args(["work", &id]).current_dir(&room);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // It starts in another folder, where a relative path would lead elsewhere.
    if let Some(p) = config::path().and_then(|p| std::path::absolute(p).ok()) {
        c.env("SPACELAUNCH_CONFIG", p);
    }
    config::on_its_own(&mut c);
    let started = c.spawn().map(|_| ()).map_err(|e| format!("It did not start: {e}"));
    if let Err(why) = &started {
        (state["stand"], state["note"]) = (json!(Stand::Failed.word()), json!(why));
        save(&room, &state)?;
    }
    started
}

fn ours() -> Vec<Worker> {
    let rooms = rooms().map(|r| folders_in(&r)).unwrap_or_default();
    rooms.iter().filter_map(|r| from_ours(r)).collect()
}

fn from_ours(room: &Path) -> Option<Worker> {
    let v = load(room)?;
    let word = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    let started = v["started"].as_u64().unwrap_or_default();
    let mut stand = Stand::of(&word("stand"))?;
    // The computer was restarted, or its keeper was ended.
    if stand == Stand::Working && now().saturating_sub(started) > SOON && !is_kept(room) {
        // It may just have finished, between the two looks.
        stand = Stand::of(load(room)?["stand"].as_str()?)
            .filter(|s| *s != Stand::Working)
            .unwrap_or(Stand::Stopped);
    }
    Some(Worker {
        who: word("who"),
        name: word("name"),
        id: last_part(room),
        folder: word("folder").into(),
        stand,
        note: word("note"),
        kept: Kept::Ours,
        session: word("session"),
        started,
    })
}

/// What an AI told while it worked.
#[derive(Default, Debug, PartialEq)]
struct Told {
    session: String,
    said: String,
    wrong: String,
}

impl Told {
    /// One line of Codex's or OpenCode's own report.
    fn hear(&mut self, line: &str) {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return;
        };
        let word = |v: &Value| v.as_str().map(String::from);
        if let Some(s) = word(&v["thread_id"]).or_else(|| word(&v["sessionID"])) {
            self.session = s;
        }
        match v["type"].as_str() {
            Some("item.completed") if v["item"]["type"] == "agent_message" => {
                self.said = word(&v["item"]["text"]).unwrap_or_default();
            }
            Some("text") => self.said = word(&v["part"]["text"]).unwrap_or_default(),
            Some("error" | "turn.failed") => {
                let e = &v["error"];
                let ways = [&v["message"], &e["message"], &e["data"]["message"]];
                self.wrong = ways.into_iter().find_map(word).unwrap_or_else(|| "it failed".into());
            }
            _ => {}
        }
    }
}

/// `spacelaunch work ID`: run the command of this session, and keep note of it.
pub fn work(id: &str) -> Result<(), String> {
    let room = room(id)?;
    let lock = File::create(room.join("lock")).map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|_| "it runs already")?;
    let state = load(&room).ok_or("no such session")?;
    // It can be stopped before it began.
    let told = match room.join("stop").exists() {
        true => Ok(Told::default()),
        false => keep(&room, &state),
    };
    let stopped = room.join("stop").exists();
    // With the talk's own name, which came while it worked.
    let mut state = load(&room).unwrap_or(state);
    let (stand, note) = match told {
        _ if stopped => (Stand::Stopped, String::new()),
        Ok(t) if t.wrong.is_empty() => (Stand::Done, t.said),
        Ok(t) => (Stand::Failed, t.wrong),
        Err(e) => (Stand::Failed, e),
    };
    (state["stand"], state["note"]) = (json!(stand.word()), json!(note));
    save(&room, &state)
}

fn keep(room: &Path, state: &Value) -> Result<Told, String> {
    let text = |k: &str| state[k].as_str().ok_or("the note on this session is broken");
    let args: Vec<String> = serde_json::from_value(state["args"].clone()).map_err(|e| e.to_string())?;
    let mut c = Command::new(text("program")?);
    c.args(args).current_dir(text("folder")?);
    c.env("NoDefaultCurrentDirectoryInExePath", "1");
    crate::orb::without_window(&mut c);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("it did not start: {e}"))?;
    let family = Family::of(&child).inspect_err(|_| drop(child.kill()))?;
    let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) else {
        return Err("no pipes".into());
    };
    let mut family = Some(family);
    let (to, heard) = std::sync::mpsc::channel();
    let errors = to.clone();
    std::thread::spawn(move || {
        let lines = BufReader::new(err).split(b'\n').map_while(Result::ok);
        lines.for_each(|l| drop(errors.send((false, l))));
    });
    std::thread::spawn(move || {
        let lines = BufReader::new(out).split(b'\n').map_while(Result::ok);
        lines.for_each(|l| drop(to.send((true, l))));
    });
    let stop = room.join("stop");
    let (mut told, mut last) = (Told::default(), String::new());
    let mut over: Option<Instant> = None;
    while !stop.exists() {
        if over.is_none() && child.try_wait().is_ok_and(|e| e.is_some()) {
            over = Some(Instant::now());
        }
        // Its last words are still heard, but a helper it left behind can talk on forever.
        if over.is_some_and(|t| t.elapsed() > Duration::from_secs(1)) {
            break;
        }
        match heard.recv_timeout(Duration::from_millis(if over.is_some() { 100 } else { 500 })) {
            Ok((true, line)) => {
                let before = told.session.clone();
                told.hear(&String::from_utf8_lossy(&line));
                if told.session != before {
                    // Known from now on, also when it is stopped.
                    let mut state = state.clone();
                    state["session"] = json!(told.session);
                    save(room, &state)?;
                }
            }
            Ok((false, line)) if !line.trim_ascii().is_empty() => {
                last = String::from_utf8_lossy(&line).trim().into();
            }
            Ok(_) => {}
            Err(_) if over.is_some() => break,
            // It can close its pipes and go on.
            Err(RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(100)),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    if stop.exists() {
        family = None;
    }
    let ended = child.wait().map_err(|e| e.to_string())?;
    drop(family);
    if !ended.success() && told.wrong.is_empty() {
        told.wrong = match last.is_empty() {
            true => format!("it ended with {ended}"),
            false => last,
        };
    }
    Ok(told)
}

// ---- News

/// What changed since the last look, in words for the user.
#[derive(Default)]
pub struct Watch {
    /// How each one stood, and since when.
    seen: HashMap<String, (Stand, Instant)>,
    looked: bool,
}

impl Watch {
    pub fn news(&mut self, workers: &[Worker]) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = HashMap::new();
        for w in workers {
            let before = self.seen.get(&w.session_or_id()).copied();
            let since = before
                .filter(|(s, _)| *s == w.stand)
                .map_or_else(Instant::now, |(_, t)| t);
            seen.insert(w.session_or_id(), (w.stand, since));
            let worked = before.filter(|(s, _)| *s == Stand::Working).map(|(_, t)| t.elapsed());
            let cut_off = worked.filter(|_| w.stand.may_be_cut_off()).and_then(|_| limit(w));
            let word = match (w.stand, worked) {
                _ if !self.looked || before.is_some_and(|(s, _)| s == w.stand) => continue,
                _ if cut_off.is_some() => format!("stopped: {}", cut_off.unwrap_or_default().1),
                (Stand::NeedsYou, _) if w.note.is_empty() => "needs you".into(),
                (Stand::NeedsYou, _) => format!("needs you: {}", w.note),
                (Stand::Failed, _) => format!("failed: {}", cut(&w.note, 160)),
                (Stand::Done, _) => "is done".into(),
                (Stand::Idle, Some(t)) if t >= LONG_WORK => "is done".into(),
                _ => continue,
            };
            out.push(format!("{} {word}", w.name));
        }
        (self.seen, self.looked) = (seen, true);
        out
    }
}

impl Worker {
    fn session_or_id(&self) -> String {
        match self.kept {
            Kept::Ours => self.id.clone(),
            _ => self.session.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worker(name: &str, stand: Stand, kept: Kept) -> Worker {
        Worker {
            who: "claude".into(),
            name: name.into(),
            id: format!("id-{name}"),
            folder: PathBuf::from(format!("/p/{name}")),
            stand,
            note: String::new(),
            kept,
            session: format!("s-{name}"),
            started: 1,
        }
    }

    /// Two projects, one of them a level deeper.
    fn projects(test: &str) -> (PathBuf, Config) {
        let root = std::env::temp_dir().join(format!("spacelaunch-crew-{test}-{}", std::process::id()));
        for p in ["money-manager/node_modules/web", "apps/web", ".hidden"] {
            fs::create_dir_all(root.join(p)).unwrap();
        }
        let settings = config::parse(&json!({ "projects": [root] }).to_string()).unwrap();
        (root, settings)
    }

    #[test]
    fn only_what_can_take_more_words_is_open() {
        let (root, mut settings) = projects("open");
        for open in [
            "When the web session is done.",
            "When the web session is done, start codex in web to update the client.",
            "In 2 hours, tell the web session to run the tests.",
            "Every day at 9, start claude in web to run the tests.",
        ] {
            assert!(goes_on(open, &settings), "{open}");
        }
        for whole in [
            "Start codex in web to update the client after the api session is done.",
            "Tell the api session to run the tests when the web session is done.",
            "In 2 hours, stop the web session.",
            "What's running?",
        ] {
            assert!(heard(whole, &settings).is_some(), "{whole}");
            assert!(!goes_on(whole, &settings), "{whole}");
        }
        settings.projects.clear();
        assert!(goes_on("In 2 hours.", &settings) && goes_on("Every day at 9.", &settings));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn what_repeats_is_a_start_with_a_task() {
        let (root, settings) = projects("every");
        let hear = |s: &str| heard(s, &settings);
        let start = Order::Start {
            who: "claude".into(),
            folder: "web".into(),
            task: "run the tests".into(),
            terminal: false,
        };
        let Some(Order::Every(Some(times), then)) = hear("Every weekday at 9, start claude in web to run the tests.")
        else {
            panic!("not heard")
        };
        assert_eq!(
            (times.to_string().as_str(), *then),
            ("Every weekday at 9:00", start.clone())
        );
        let every = Deed::Every(
            times,
            "claude".into(),
            root.join("apps/web"),
            "run the tests".into(),
            false,
        );
        assert!(every.question().unwrap().1.contains("run the tests"));
        let unclear = Order::Every(None, Box::new(start));
        assert!(look_up(&unclear, &settings, false).is_err_and(|e| e.contains("days and the time")));
        for unclear in [
            "every weekday at 9 stop the web session",
            "every day at 9 start claude in web",
            "every weekday at half past nine, start claude in web to run the tests",
            "every other day at 9, start claude in web to run the tests",
            "every weekday at 9, ask claude in web to run the tests",
            "at 9 every weekday, start claude in web to run the tests",
            "daily at 9, start claude in web to run the tests",
            "on weekdays at 9 have claude in web to run the tests",
            "every hour run claude in web to run the tests",
        ] {
            assert!(matches!(hear(unclear), Some(Order::Every(None, _))), "{unclear}");
        }
        for other in [
            "every day at 9 scroll down",
            "every start is hard",
            "every test fails, start claude in web to fix them",
            "each time I run claude in web, it fails, why",
        ] {
            assert_eq!(hear(other), None, "{other}");
        }
        // A misheard name stays a repeat, so no AI starts it now, and nothing runs in a guessed folder.
        let misheard = hear("Every weekday at 9 start Claude in Money Manger to run the tests.");
        let Some(misheard @ Order::Every(Some(_), _)) = misheard else {
            panic!("not heard: {misheard:?}")
        };
        let told = look_up(&misheard, &settings, false).err().unwrap_or_default();
        assert!(told.ends_with("There is money-manager."), "{told}");
        assert!(is_near("spacelaunch", "spassalaunch") && is_near("web", "we"));
        assert!(!is_near("work", "word") && !is_near("spacelaunch", "spaceship"));
        assert_eq!(hear("forget what repeats"), Some(Order::ForgetEvery));
        let none = config::parse("{}").unwrap();
        assert_eq!(heard("forget what repeats", &none), Some(Order::ForgetEvery));
        assert!(look_up(&Order::ForgetEvery, &none, false).is_ok());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn hears_orders_and_nothing_else() {
        let (root, settings) = projects("hears");
        let heard = |s: &str| heard(s, &settings);
        for list in [
            "What's running?",
            "who needs me",
            "show me my sessions",
            "Please list sessions.",
        ] {
            assert_eq!(heard(list), Some(Order::List), "{list}");
        }
        let start = |who: &str, folder: &str, task: &str, terminal| {
            Some(Order::Start {
                who: who.into(),
                folder: folder.into(),
                task: task.into(),
                terminal,
            })
        };
        assert_eq!(
            heard("start claude in money manager to fix the login test"),
            start("claude", "money manager", "fix the login test", false)
        );
        assert_eq!(
            heard("Use codex in the web project: add tests and run them"),
            start("codex", "web", "add tests and run them", false)
        );
        assert_eq!(heard("open opencode in web"), None, "that is an app to open");
        assert_eq!(heard("start opencode in web"), start("opencode", "web", "", true));
        assert_eq!(
            heard("start claude in web in a terminal and tidy up"),
            start("claude", "web", "tidy up", true)
        );
        assert_eq!(heard("stop the web session"), Some(Order::Stop("web".into())));
        assert_eq!(
            heard("open the money manager session"),
            Some(Order::Open("money manager".into()))
        );
        assert_eq!(heard("what did the web session say?"), Some(Order::Read("web".into())));
        assert_eq!(
            heard("tell the web session to add a test"),
            Some(Order::Tell {
                which: "web".into(),
                words: "add a test".into()
            })
        );
        let run_tests = Order::Tell {
            which: "money manager".into(),
            words: "run the tests".into(),
        };
        let after = |then: Order| Some(Order::After("money manager".into(), Box::new(then)));
        for said in [
            "When the money manager session is done, tell it to run the tests.",
            "When the money manager session is done. Tell it to run the tests.",
            "once the money manager session finishes tell the money manager session to run the tests",
        ] {
            assert_eq!(heard(said), after(run_tests.clone()), "{said}");
        }
        assert_eq!(
            heard("after the money manager session is done start claude in web to tidy up"),
            after(start("claude", "web", "tidy up", false).unwrap())
        );
        assert_eq!(
            heard("as soon as my money manager session is finished, read it"),
            after(Order::Read("money manager".into()))
        );
        assert_eq!(
            heard("tell the money manager session to run the tests when the money manager session is done"),
            after(run_tests)
        );
        assert_eq!(heard("forget what waits"), Some(Order::Forget));
        let tidy = start("claude", "web", "tidy up", false).unwrap();
        for (said, minutes) in [
            ("In 2 hours, start claude in web to tidy up.", 120),
            ("in twenty minutes start claude in web to tidy up", 20),
            ("In forty-five minutes. Start claude in web to tidy up.", 45),
            ("in half an hour, then start claude in web to tidy up", 30),
            ("in an hour start claude in web to tidy up", 60),
            ("in an hour and a half, start claude in web to tidy up", 90),
            ("in 2 hours and 30 minutes start claude in web to tidy up", 150),
            ("in ninety minutes\u{2026} start claude in web to tidy up", 90),
            ("in two and a half hours, start claude in web to tidy up", 150),
            ("in two and half hours start claude in web to tidy up", 150),
            ("in a half hour start claude in web to tidy up", 30),
            ("in 2 hrs start claude in web to tidy up", 120),
            ("in 2 hours 30 minutes start claude in web to tidy up", 150),
            ("in thirty-five mins start claude in web to tidy up", 35),
            ("in one half hour start claude in web to tidy up", 30),
            ("in one and a half hours start claude in web to tidy up", 90),
            ("in two half hours start claude in web to tidy up", 0),
            ("in two three hours start claude in web to tidy up", 0),
            ("in 5-10 minutes start claude in web to tidy up", 0),
            ("in half a minute start claude in web to tidy up", 0),
            ("in a hundred minutes start claude in web to tidy up", 0),
            ("in 0 minutes start claude in web to tidy up", 0),
            ("in some hours start claude in web to tidy up", 0),
        ] {
            assert_eq!(heard(said), Some(Order::In(minutes, Box::new(tidy.clone()))), "{said}");
        }
        for begun in ["In 2 hours", "in 2 hours,", "in an hour and a half\u{2026}"] {
            assert!(IN.captures(begun).unwrap().get(2).is_none(), "{begun}");
        }
        for no in ["in 10 minutes open Chrome", "in 10 minutes"] {
            assert_eq!(heard(no), None, "{no}");
        }
        assert!(WHEN.is_match("when the web session is done,"), "it is not over");
        assert_eq!(heard("when the web session is done"), None, "it is still being said");
        assert_eq!(
            heard("when the web session is done, open Chrome"),
            None,
            "no order for a session"
        );
        let near = "start claude in money to fix it";
        assert!(heard(near).is_some(), "it says which one there is");
        let start_near = look_up(&heard(near).unwrap(), &settings, false);
        assert!(
            start_near.is_err_and(|e| e.contains("money-manager")),
            "and never guesses"
        );
        for other in [
            "ask claude on the web to find flights",
            "use codex in web to fix the grammar",
            "start claude in chrome to find flights",
            "use claude to search for tides",
            "ask claude in detail to explain this",
            "use filters in web to sort",
            "stop",
            "open Settings",
            "tell Anna I am late",
            "what is this",
        ] {
            assert_eq!(heard(other), None, "{other}");
        }
        assert_eq!(super::heard("what's running", &config::parse("{}").unwrap()), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn finds_projects_only_where_the_user_allows() {
        let (root, settings) = projects("finds");
        let folder = |w: &str| folder(&settings.projects, w);
        assert_eq!(folder("Money Manager").unwrap(), root.join("money-manager"));
        assert!(
            folder("money").unwrap_err().contains("money-manager"),
            "a guess could be wrong"
        );
        assert_eq!(
            folder("web").unwrap(),
            root.join("apps").join("web"),
            "not the one in node_modules"
        );
        assert_eq!(folder(root.join("apps").to_str().unwrap()).unwrap(), root.join("apps"));
        for no in ["hidden", "elsewhere", "", ".."] {
            assert!(folder(no).is_err(), "{no}");
        }
        assert!(
            folder(std::env::temp_dir().to_str().unwrap()).is_err(),
            "above the projects"
        );
        let out = root.join("apps").join("..").join("..");
        assert!(folder(out.to_str().unwrap()).is_err(), "out by ..");
        fs::remove_dir_all(root).unwrap();
    }

    /// With the real Claude Code. The settings name one project folder that it trusts.
    #[test]
    #[ignore]
    fn a_line_of_work_with_claude() {
        let settings = config::load().unwrap();
        let project = last_part(&settings.projects[0]);
        let run = |said: &str| {
            let deed = look_up(&heard(said, &settings).unwrap(), &settings, false)
                .unwrap()
                .unwrap();
            let out = deed.act(&settings, settings.mode, &|| true).unwrap();
            println!("{said}\n  -> {out}");
        };
        run(&format!(
            "in one minute, start claude in {project} to reply with only the word alpha"
        ));
        run("what's running");
        let begun = Instant::now();
        watch(
            |news| {
                println!("{:>4} s {news}", begun.elapsed().as_secs());
                if news.contains("is at it") {
                    run(&format!(
                        "when the {project} session is done, tell it to reply with only the word bravo"
                    ));
                }
                if news.contains("goes on") {
                    run(&format!("when the {project} session is done, read it"));
                }
                assert!(begun.elapsed() < Duration::from_secs(300), "too slow");
                !news.to_lowercase().contains("bravo")
            },
            |_| true,
        );
    }

    /// Lines as Claude Code 2.1.351 writes them, without what does not matter here.
    #[test]
    fn sees_that_a_limit_stopped_a_session() {
        let stop = r#"{"type":"assistant","isApiErrorMessage":true,"error":"rate_limit","quotaLimits":{"status":"rejected","resetsAt":1798160400},"message":{"content":[{"type":"text","text":"You've hit your 5-hour limit"}]}}"#;
        let user = r#"{"type":"user","message":{"content":"go on"}}"#;
        let other = r#"{"type":"queue-operation"}"#;
        let is = Some((Some(1798160400), "You've hit your 5-hour limit".to_string()));
        assert_eq!(last_limit(&format!("{user}\n{stop}\n{other}")), is);
        assert_eq!(last_limit(&format!("{stop}\n{user}")), is, "/usage does not lift it");
        let answer = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Published."}]}}"#;
        assert_eq!(last_limit(&format!("{stop}\n{user}\n{answer}")), None, "it went on");
        assert_eq!(last_limit(&stop.replace("rate_limit", "authentication_failed")), None);
    }

    #[test]
    fn what_waits_for_a_session_waits_out_its_limit() {
        let (done, now, reset) = (Some(Stand::Done), 1_000_000, 1_000_900);
        let at = |stand, limit, now| next(stand, limit, now, true);
        assert_eq!(at(done, None, now), Next::Do);
        assert_eq!(at(done, Some(Some(reset)), now), Next::Wait);
        assert_eq!(at(done, Some(Some(reset)), reset + 599), Next::Wait);
        assert_eq!(at(done, Some(Some(reset)), reset + 600), Next::Leave);
        assert_eq!(at(done, Some(None), now), Next::Leave, "nobody knows until when");
        assert_eq!(at(done, Some(Some(reset * 1000)), now), Next::Leave, "no such limit");
        assert_eq!(at(Some(Stand::Working), None, now), Next::Wait);
        assert_eq!(at(Some(Stand::Failed), None, now), Next::Leave);
        assert_eq!(at(None, None, now), Next::Leave);
        assert_eq!(next(None, None, now, false), Next::Wait, "Claude Code did not answer");
        assert!(!Stand::Stopped.may_be_cut_off() && Stand::Idle.may_be_cut_off());
    }

    #[test]
    fn what_waits_runs_once_the_session_is_over() {
        let wait = |name: &str| {
            let (w, order) = (worker(name, Stand::Working, Kept::Ours), Order::Forget);
            LATER.lock().unwrap().push((w, order, Deed::Forget));
        };
        for name in ["good", "bad", "gone", "asks"] {
            wait(name);
        }
        let now = |name, stand| worker(name, stand, Kept::Ours);
        let first = [
            now("good", Stand::Working),
            now("bad", Stand::Working),
            now("gone", Stand::Idle),
            now("asks", Stand::NeedsYou),
        ];
        // Only one of them is over, and what waited for it drops the rest.
        assert_eq!(do_later(&first, true), ["Forgotten."]);
        assert_eq!(waiting(), 0);
        for name in ["good", "bad", "gone"] {
            wait(name);
        }
        let out = do_later(&[now("good", Stand::Working), now("bad", Stand::Failed)], true);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(
            out[0].starts_with("bad did not finish") && out[1].starts_with("gone did not"),
            "{out:?}"
        );
        assert_eq!(waiting(), 1, "the good one goes on");
        LATER.lock().unwrap().clear();

        // Without an answer from Claude Code, its sessions are not gone.
        let theirs = worker("theirs", Stand::Working, Kept::Claude);
        LATER.lock().unwrap().push((theirs, Order::Forget, Deed::Forget));
        assert!(do_later(&[], false).is_empty());
        assert_eq!(waiting(), 1);
        LATER.lock().unwrap().clear();

        let twice = [now("x", Stand::Stopped), now("x", Stand::Done)];
        assert_eq!(
            stands(&twice[0], &twice),
            Some(Stand::Done),
            "listed twice once it went on"
        );

        // What is for a session that works now waits for that one.
        let tell = Deed::Tell(now("b", Stand::Done), "go".into());
        LATER
            .lock()
            .unwrap()
            .push((now("a", Stand::Working), Order::Forget, tell));
        assert!(do_later(&[now("a", Stand::Done), now("b", Stand::Working)], true).is_empty());
        assert_eq!(LATER.lock().unwrap()[0].0.name, "b");
        LATER.lock().unwrap().clear();

        // The same for a time. In this test, because the lists are shared.
        let begun = SystemTime::now();
        let hour = Duration::from_secs(3600);
        TIMED.lock().unwrap().push((
            begun + hour,
            Order::List,
            Deed::Stop(worker("no such session", Stand::Working, Kept::Ours)),
        ));
        let busy = Starting::new();
        assert!(is_ours_busy(), "a step that is being done is work");
        drop(busy);
        assert_eq!(do_due(begun), None, "too early");
        assert_eq!(TIMED.lock().unwrap().len(), 1);
        assert!(
            do_due(begun + hour).unwrap().contains("no such session"),
            "it says what became of it"
        );
        assert_eq!(do_due(begun + hour), None, "only once");
        let w = worker("web", Stand::Working, Kept::Ours);
        let after = Deed::After(w.clone(), Order::Forget, Box::new(Deed::Forget));
        TIMED.lock().unwrap().push((begun, Order::Forget, after));
        assert!(do_due(begun).unwrap().contains("once web is done"));
        let done = worker("web", Stand::Done, Kept::Ours);
        assert_eq!(
            do_later(&[done], true),
            ["Nothing waits."],
            "also when it was done before the time came"
        );
    }

    #[test]
    fn reads_what_claude_lists() {
        let of = |v: Value| {
            let mut v = v;
            v["sessionId"] = json!("84d10303-f5f4-49db-90da-628a26f81c99");
            v["cwd"] = json!("/p/web");
            from_claude(&v).unwrap()
        };
        let stands = |v: Value| of(v).stand;
        assert_eq!(
            stands(json!({ "kind": "background", "state": "blocked", "pid": 1 })),
            Stand::NeedsYou
        );
        assert_eq!(
            stands(json!({ "kind": "background", "state": "blocked" })),
            Stand::Stopped
        );
        assert_eq!(
            stands(json!({ "kind": "background", "state": "done", "status": "idle", "pid": 1 })),
            Stand::Done
        );
        assert_eq!(
            stands(json!({ "kind": "interactive", "status": "busy", "pid": 1 })),
            Stand::Working
        );
        assert_eq!(
            stands(json!({ "kind": "interactive", "status": "idle", "pid": 1 })),
            Stand::Idle
        );
        let w = of(json!({ "kind": "interactive", "status": "waiting", "waitingFor": "permission prompt", "pid": 1 }));
        assert_eq!(
            (w.stand, w.note.as_str(), w.name.as_str()),
            (Stand::NeedsYou, "permission prompt", "web")
        );
        assert_eq!((w.kept, w.id.as_str()), (Kept::Window, "84d10303"));
        assert!(from_claude(&json!({ "name": "x" })).is_none());
    }

    #[test]
    fn hears_the_last_answer() {
        let talk = [
            json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "first" }] } }),
            json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "the answer" }] } }),
            json!({ "type": "assistant", "isSidechain": true, "message": { "content": [{ "type": "text", "text": "a helper" }] } }),
            json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use" }] } }),
            json!({ "type": "user", "message": { "content": "thanks" } }),
        ];
        let talk = format!("half a line}}\n{}", talk.map(|v| v.to_string()).join("\n"));
        assert_eq!(last_answer(&talk).as_deref(), Some("the answer"));
        assert_eq!(claude_said("../../secret"), None);
    }

    #[test]
    fn understands_codex_and_opencode() {
        let hear = |lines: &[&str]| {
            let mut t = Told::default();
            lines.iter().for_each(|l| t.hear(l));
            t
        };
        let codex = hear(&[
            r#"{"type":"thread.started","thread_id":"0199"}"#,
            r#"{"type":"item.completed","item":{"id":"i1","type":"command_execution","text":"ls"}}"#,
            r#"{"type":"item.completed","item":{"id":"i2","type":"agent_message","text":"Done."}}"#,
            r#"{"type":"turn.completed","usage":{}}"#,
        ]);
        assert_eq!(
            (codex.session.as_str(), codex.said.as_str(), codex.wrong.as_str()),
            ("0199", "Done.", "")
        );
        // As OpenCode 2.4.1 printed it.
        let open = hear(&[
            r#"{"type":"step_start","timestamp":1,"sessionID":"ses_1","part":{"type":"step-start"}}"#,
            r#"{"type":"error","timestamp":2,"sessionID":"ses_1","error":{"type":"provider.transport","message":"ECONNREFUSED"}}"#,
        ]);
        assert_eq!((open.session.as_str(), open.wrong.as_str()), ("ses_1", "ECONNREFUSED"));
        assert_eq!(hear(&["not json", "{}"]), Told::default());
    }

    #[test]
    fn picks_the_session_that_is_meant() {
        let list = || {
            vec![
                worker("web", Stand::Stopped, Kept::Claude),
                worker("money-manager", Stand::Done, Kept::Ours),
                worker("web: fix the login", Stand::Working, Kept::Claude),
            ]
        };
        let name = |which: &str, loose| find(&list(), which, loose).unwrap().map(|w| w.name);
        assert_eq!(name("money manager", false).as_deref(), Some("money-manager"));
        assert_eq!(name("id-web", false).as_deref(), Some("web"));
        assert_eq!(name("fix the login", false).as_deref(), Some("web: fix the login"));
        assert_eq!(name("login", true).as_deref(), Some("web: fix the login"));
        for other in ["login", "a new incognito", "my therapy", "zoom", ""] {
            assert_eq!(name(other, false), None, "{other}: the words meant something else");
        }
        let two = [
            worker("web", Stand::Working, Kept::Claude),
            worker("web", Stand::NeedsYou, Kept::Ours),
        ];
        assert!(find(&two, "web", false).unwrap_err().starts_with("Which one"));
        let mine = [
            worker("web", Stand::Working, Kept::Window),
            worker("web", Stand::Done, Kept::Ours),
        ];
        assert_eq!(find(&mine, "web", false).unwrap().unwrap().kept, Kept::Ours);
    }

    #[test]
    fn asks_about_what_will_really_run() {
        let (root, settings) = projects("asks");
        let deed = Deed::Start {
            who: "codex".into(),
            folder: folder(&settings.projects, "web").unwrap(),
            task: "add tests".into(),
            terminal: true,
        };
        let (about, question) = deed.question().unwrap();
        assert_eq!(about, "start codex");
        for part in [root.join("apps").join("web").to_str().unwrap(), "terminal", "add tests"] {
            assert!(question.contains(part), "{part} in {question}");
        }
        let (about, question) = Deed::Tell(worker("web", Stand::Done, Kept::Ours), "go on".into())
            .question()
            .unwrap();
        assert_eq!(about, "tell id-web", "other words do not get around a no");
        assert!(question.contains("\"web\"") && question.contains("go on") && question.contains("/p/web"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn sums_up_in_a_few_words() {
        let mut list: Vec<_> = (0..5)
            .map(|i| worker(&format!("old{i}"), Stand::Done, Kept::Ours))
            .collect();
        list.push(worker("gone", Stand::Stopped, Kept::Claude));
        list.push(worker("web", Stand::NeedsYou, Kept::Claude));
        assert_eq!(sum_up(&list), "Needs you: web.\nDone: old0, old1 and 3 more.");
        assert_eq!(sum_up(&[]), "Nothing is running.");
    }

    #[test]
    fn tells_only_what_is_new() {
        let mut w = Watch::default();
        let web = |s| [worker("web", s, Kept::Claude)];
        assert!(w.news(&web(Stand::Done)).is_empty(), "nothing on the first look");
        assert!(w.news(&web(Stand::Working)).is_empty());
        assert_eq!(w.news(&web(Stand::Done)), ["web is done"]);
        assert!(w.news(&web(Stand::Done)).is_empty(), "only once");
        assert_eq!(w.news(&web(Stand::NeedsYou)), ["web needs you"]);
        // A short turn in the user's own window is no news.
        let window = |s| [worker("web", s, Kept::Window)];
        w.news(&window(Stand::Working));
        assert!(w.news(&window(Stand::Idle)).is_empty());
    }

    #[test]
    fn looks_only_when_something_changed() {
        let s = Duration::from_secs;
        let mark = |t| vec![(PathBuf::from("a"), UNIX_EPOCH + s(t))];
        assert!(!is_due(&mark(1), &mark(1), s(10)));
        assert!(is_due(&mark(1), &mark(2), s(5)) && is_due(&mark(1), &[], s(5)));
        assert!(!is_due(&mark(1), &mark(2), s(1)), "a busy one writes all the time");
        assert!(is_due(&mark(1), &mark(1), s(60)));
    }

    #[test]
    fn a_task_is_never_an_option() {
        assert!(words("--dangerously-skip-permissions").is_err() && words("  -x").is_err());
        assert_eq!(words("fix\n it ").unwrap(), "fix it");
        assert_eq!(words("update").unwrap(), "update.", "not the command of that name");
        assert_eq!(words("update.").unwrap(), "update.", "again, for what repeats");
        assert!(
            words(&"a".repeat(LONGEST_TASK)).is_err(),
            "it would be too long the next time"
        );
        let codex = unseen("codex", &[], Some("0199"), "go on").unwrap().join(" ");
        assert_eq!(
            codex,
            "exec --json --skip-git-repo-check --sandbox workspace-write resume 0199 go on"
        );
        assert!(unseen("gemini", &[], None, "x").is_none());
        assert_eq!(
            with_task("opencode", &["run".into()], "tidy up"),
            ["--prompt", "tidy up"]
        );
        assert!(room("../x").is_err() && room("").is_err());
    }
    #[test]
    fn practice_starts_nothing_and_says_what_it_would() {
        let (root, settings) = projects("dry");
        for (said, later) in [
            ("when the web session is done, tell the api session to test", true),
            ("in 2 hours, tell the web session to run the tests", true),
            ("tell the web session to run the tests", false),
            ("scroll down", false),
        ] {
            assert_eq!(is_for_later(said, &settings), later, "{said}");
        }
        let deed = || Deed::Start {
            who: "nobody".into(),
            folder: root.clone(),
            task: "add tests".into(),
            terminal: false,
        };
        let refused = deed().act(&settings, Consent::Guide, &|| true).unwrap_err();
        assert!(refused.contains("Only show me"), "{refused}");
        // Chosen while the session was looked up.
        let refused = deed()
            .act_unless(&settings, Consent::NoAsk, &|| true, &|| true)
            .unwrap_err();
        assert!(refused.contains("Only show me"), "{refused}");
        let said = deed().act(&settings, Consent::DryRun, &|| true).unwrap();
        assert!(said.starts_with("DRY RUN") && said.contains("add tests"), "{said}");
    }

    #[test]
    fn opencode_keeps_the_options_of_the_settings() {
        let args = ["run", "--model", "a/run"].map(String::from);
        let unseen = unseen("opencode", &args, None, "fix it").unwrap();
        assert_eq!(unseen[..4], ["--standalone", "run", "--format", "json"]);
        assert_eq!(unseen[4..], ["--model", "a/run", "fix it"]);
        assert_eq!(with_task("opencode", &args, "fix it"), ["--prompt", "fix it"]);
    }
}
