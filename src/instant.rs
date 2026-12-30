//! Requests that need no AI: plain commands, and tasks it learned as lines.
//! Anything it is not sure about goes to the AI.

use std::io::{BufRead, Write};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{Value, json};
use spacelaunch_lines::keys::normalize_key;

use crate::agent::said_in;
use crate::hand::{Hand, MAX_LINES, SAID_NO, STOPPED, Shown, named, needs_no_look};
use crate::link;
use crate::mcp::{Session, is_installed, open_exactly, visit};
use crate::platform;
use crate::sites::{self, Place};
use crate::skills::{ABOUT, READY};

/// "again" means the last scroll for this long.
const AGAIN: Duration = Duration::from_secs(15);
/// How long a page may take to list its controls after the first look.
const LISTED: Duration = Duration::from_millis(1200);
const LONGEST_NAME: usize = 60;
pub const NOT_DONE: &str = "I did not do it.";
const ONLY_IN: &str = "Only in the window: ";

#[derive(Debug, PartialEq)]
pub enum Plan {
    /// Parts of the app's height; up is negative.
    Scroll(f32),
    /// The last scroll again, times this.
    Again(f32),
    /// The first of these names that exactly one control has.
    Press(Vec<String>),
    Open(String),
    /// A search on a site.
    Visit(Place),
    Lines(Vec<String>),
    /// These words, where the cursor is.
    Type(String),
    /// Take back this text, or one stroke when it is empty. Only the orb knows
    /// what it was, and sends it in place of what was learned.
    Undo(String),
}

fn re(s: &str) -> Regex {
    Regex::new(&format!("(?i){s}")).unwrap()
}

static POLITE: LazyLock<Regex> =
    LazyLock::new(|| re(r"^(?:(?:please|and|then|now|okay|ok|hey|spacelaunch|can you|could you)[\s,]+)+"));
static PLEASE: LazyLock<Regex> = LazyLock::new(|| re(r"[\s,]+(?:please|instead)$"));
static SCROLL: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"^(?:scroll|page) (up|down)(?: (?:by )?(?:(a (?:little )?bit|a little|slightly)|(a lot)|(half) a page|(a|one|two|three|four|five|[1-9]) (?:full )?(?:pages?|times)))?$",
    )
});
static AGAIN_MORE: LazyLock<Regex> =
    LazyLock::new(|| re(r"^(?:(a (?:little|bit) more)|again|once more|more|keep (?:going|scrolling))$"));
static PRESS: LazyLock<Regex> = LazyLock::new(|| re(r"^(click|press|tap)(?: on)?(?: the)? (.+)$"));
static POINTING: LazyLock<Regex> = LazyLock::new(|| re(r"^(?:it|this|that|these|those|here|there|ones?)\b"));
static OPEN: LazyLock<Regex> =
    LazyLock::new(|| re(r"^(?:open|launch|start|go to|take me to|show me)(?: the)? (.+?)(?: app| page)?$"));
static UNDO: LazyLock<Regex> = LazyLock::new(|| re(r"^(?:undo(?: (?:that|this|it))?|take (?:that|it) back)$"));
static DICTATE: LazyLock<Regex> = LazyLock::new(|| re(r"^(?:please[\s,]+)?dictate[\s,:.]+(\S.*)$"));
static YES: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"^(?:(?:yes|yeah|yep|yup|sure|okay|ok|allow|allow it|do it|do that|go ahead|send it)(?:[\s,.!]+(?:please\W*)?|$))+$",
    )
});
static STOP: LazyLock<Regex> = LazyLock::new(|| re(r"^stop(?:[,.!]? stop)*\?*$"));
static NO: LazyLock<Regex> = LazyLock::new(|| re(r"^(?:no|nope|don't|do not|cancel|stop|never)\b"));
/// The same button is called differently from app to app.
static BUTTONS: LazyLock<[(Regex, &[&str]); 5]> = LazyLock::new(|| {
    [
        (re("^(?:go )?back$"), &["Back"]),
        (re("^go forward$"), &["Forward"]),
        (
            re("^(?:reload|refresh)(?: (?:the|this) page)?$"),
            &["Refresh", "Reload", "Reload this page"],
        ),
        (re("^(?:open )?(?:a )?new tab$"), &["New Tab", "Open a new tab"]),
        (
            re("^skip (?:the |this |these )?(?:ads?|advert|commercial)$"),
            &["Skip Ad", "Skip Ads", "Skip"],
        ),
    ]
});
pub static SEARCH: LazyLock<Regex> = LazyLock::new(|| re(r"^(?:search(?: for)?|look (?:for|up)|find)\b"));
/// "find out who", "search again": not words to search for.
static NOT_WORDS: LazyLock<Regex> = LazyLock::new(|| re(r"^(?:at|out|again|me|who|what|where|when|why|how|whether)\b"));
/// "search for a title": what comes before the last words stays the same.
static TASK: LazyLock<Regex> =
    LazyLock::new(|| re(r"^(.+?) (?:(?:a|an|some|the) \w+(?: \w+)?|something|someone|<[^<>]+>)$"));
static BLANK: LazyLock<Regex> = LazyLock::new(|| re("<[^<>]+>"));
/// More than a name: another step, another app, or something said before.
static MORE_THAN_A_NAME: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"[,;:?\n]|\b(?:and|then|but|or|after|before|until|it|this|that|these|those|ones?|same|my|our|his|her|their|",
        r"first|second|third|last|next|previous|others?|another|something|anything|everything|nothing|everyone|everybody|all|both|none|him|them|on|in|using|with|from|if|not)\b"
    ))
});

/// Whether it is one blank and nothing else.
pub fn is_blank(text: &str) -> bool {
    BLANK.find(text).is_some_and(|m| m.as_str() == text)
}

/// "..., and remember how to do this": the user teaches it. Only after an "and" or a
/// pause, because "help Mom remember this" is something else.
static TEACH: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"(?:^|([.!?]\s*|,?\s(?:and|then)\s+)|[,;]\s*(please\s)?)",
        r"(?:(?:and|then|also|please|now|can you|could you|i want you to|make sure(?: that)? you|make sure to)\s+)*",
        r"(?:remember|learn|memori[sz]e)\s+",
        r"(?:(how to do (?:this|that|it))|how(?: (?:you did|i did) (?:this|that|it))?|this|that|it|(?:this|these|the|those) (?:task|steps?))",
        r"(?:,?\s+(?:for )?(?:next time|later|the future|now|please|thanks|thank you|okay))*[.!?]*$"
    ))
});
/// What follows can be what the user wants written or found.
static WITH_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    re(r"^(?:ask|dictate|email|find|look up|message|play|post|reply|say|search|send|tell|text|type|write)\b")
});

static APP_NOTE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"^(?:note for this (?P<a>app|site|website)[:,]? (?P<note>.+)|(?:in|on) this (?P<b>app|site|website),? (?P<rule>(?:always|never) .+))$",
    )
});
/// Something to do now, or no rule at all.
static NO_NOTE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"^never ?mind\b|[.!?;] |\bthis one\b|\bnow$|(?:,|\band\b|\bthen\b) (?:now |then |also )*(?:make|do|create|write|open|sort|find|show|tell|give|send|add|change|start|go|delete|copy|reply|put|email|scroll)\b|(?:\bthen|, and) (?:now |also )*(?:close|quit|play|press|click|print|save|search|move|rename|remove)\b",
    )
});
static NOTE_BEGINS: LazyLock<Regex> =
    LazyLock::new(|| re(r"^(?:note for this (?:app|site|website)|(?:in|on) this (?:app|site|website)\b)"));

/// What the user wants every AI to know, and whether it is about the site they are on
/// and not the app.
pub fn note_for_app(request: &str) -> Option<(String, bool)> {
    // Not `plain`: "never say please" ends like a polite request.
    let said = POLITE.replace(request.trim().trim_end_matches(['.', '!']), "");
    let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
    let c = APP_NOTE.captures(&said)?;
    let note = c.name("note").or(c.name("rule"))?.as_str();
    let about = c.name("a").or(c.name("b"))?.as_str();
    (!NO_NOTE.is_match(note)).then(|| (note.into(), !about.eq_ignore_ascii_case("app")))
}

/// It is whole only once all is said.
pub fn may_begin_note(said: &str) -> bool {
    NOTE_BEGINS.is_match(&plain(said))
}

/// The request without "and remember how to do this", when it ends so.
pub fn taught(said: &str) -> Option<&str> {
    let said = said.trim();
    let c = TEACH.captures(said)?;
    let task = said[..c.get(0)?.start()].trim_end();
    let is_sure = c.get(1).is_some() && c.get(3).is_some();
    // "WhatsApp Sam, please remember this" is for Sam.
    let is_message = c.get(2).is_some() || WITH_WORDS.is_match(&plain(task));
    (is_sure || !is_message).then_some(task)
}

/// "The Last of Us": its small words are part of a name.
fn is_title(words: &str) -> bool {
    let small = [
        "a", "an", "the", "of", "and", "in", "on", "to", "for", "at", "from", "with", "or",
    ];
    let is_big = |w: &str| w.starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit());
    let all: Vec<&str> = words.split_whitespace().collect();
    all.len() > 1
        && is_big(all[0])
        && is_big(all[all.len() - 1])
        && all.iter().all(|w| is_big(w) || small.contains(w))
        && !words.contains([',', '.', ';', ':', '?', '!'])
}
static WHERE: LazyLock<Regex> = LazyLock::new(|| re(r"\b(?:in|on|with|from|at) (?:(?:a|an|the) )?"));
static MORE_IS_SAID: LazyLock<Regex> = LazyLock::new(|| re(r"[.!?]\s|\bremember (?:how|this|that|it)\b"));
static SHORT_FOR: LazyLock<Regex> = LazyLock::new(|| re(r"\b(mr|mrs|ms|dr|st|jr|vs)\."));

/// Whether these are words to type, such as a title, and nothing else is asked.
fn is_only_words(words: &str) -> bool {
    let is_place = |at: &str| sites::find(at).is_some() || is_installed(at);
    let is_name = || is_title(words) && !WHERE.find_iter(words).any(|m| is_place(&words[m.end()..]));
    !words.is_empty()
        && words.chars().count() <= 100
        && !NOT_WORDS.is_match(words)
        && !MORE_IS_SAID.is_match(&SHORT_FOR.replace_all(words, "$1"))
        && (!MORE_THAN_A_NAME.is_match(words) || is_name())
}

/// Clear and harmless enough to do while the user is still speaking.
pub fn is_clear(said: &str) -> bool {
    matches!(plan(said, ""), Some(Plan::Scroll(_) | Plan::Open(_)))
}

/// What words mean that were said near the orb, not to it for certain.
#[derive(Debug, PartialEq)]
pub enum Overheard {
    StopListening,
    /// End the work that is going on.
    Stop,
    No,
    Request,
}

/// `asked`: a question is up. A yes to it takes a click, because an "okay" can
/// be meant for someone else.
pub fn overheard(said: &str, asked: bool) -> Option<Overheard> {
    if plain(said).eq_ignore_ascii_case("stop listening") {
        return Some(Overheard::StopListening);
    }
    // Only when it is all that was said: "stop the music" is a request.
    if STOP.is_match(&plain(said)) {
        return Some(Overheard::Stop);
    }
    if asked {
        return (yes_or_no(said) == Some(false)).then_some(Overheard::No);
    }
    // One word is more often a "so" to someone else than a request.
    let is_request = said.split_whitespace().nth(1).is_some() || is_clear(said);
    is_request.then_some(Overheard::Request)
}

/// The answer to a question, when these words are clearly one.
pub fn yes_or_no(said: &str) -> Option<bool> {
    let said = said.trim();
    if NO.is_match(said) {
        return Some(false);
    }
    // A yes with anything more, such as "yes, but later", is not one.
    YES.is_match(said).then_some(true)
}

/// Whether it is only a no: "No, tomorrow" goes on.
pub fn is_plain_no(said: &str) -> bool {
    static PLAIN: LazyLock<Regex> = LazyLock::new(|| {
        re(concat!(
            r"^(?:no|nope|don't|do not|cancel|stop|never(?: mind)?)",
            r"(?:[,.!]* (?:no|nope|thanks|thank you|please|do not|do|it|that|stop|cancel|don't|never mind))*[.!]*$"
        ))
    });
    static GO_ON: LazyLock<Regex> = LazyLock::new(|| re(r"\b(?:don't|do not|never) (?:stop|cancel)\b"));
    let said = said.replace('\u{2019}', "'");
    let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
    PLAIN.is_match(&said) && !GO_ON.is_match(&said)
}

/// The request without what is only politeness.
pub fn plain(request: &str) -> String {
    let said = request.trim().trim_end_matches(['.', '!']).trim();
    let said = POLITE.replace(said, "");
    let words = PLEASE.replace(&said, "");
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What to do without asking an AI; None when it takes one.
pub fn plan(request: &str, learned: &str) -> Option<Plan> {
    // The words to type stay as they were said.
    if let Some(c) = DICTATE.captures(request.trim()) {
        return Some(Plan::Type(c[1].into()));
    }
    // The AI has to save it.
    if taught(request).is_some() {
        return None;
    }
    // Its words stay as they were said, too.
    if let Some(place) = sites::mail(request) {
        return Some(Plan::Visit(place));
    }
    let said = plain(request);
    if UNDO.is_match(&said) {
        return Some(Plan::Undo(learned.into()));
    }
    if let Some(c) = SCROLL.captures(&said) {
        let times = c.get(5).map(|n| {
            let n = n.as_str().to_lowercase();
            let words = ["a", "one", "two", "three", "four", "five"];
            words
                .iter()
                .position(|w| *w == n)
                .map_or_else(|| n.parse().unwrap_or(1.0), |i| i.max(1) as f32)
        });
        // A little less than a page, so the last lines stay in sight.
        let pages = match (c.get(2), c.get(3), c.get(4), times) {
            (Some(_), ..) => 0.25,
            (_, Some(_), ..) => 2.0,
            (_, _, Some(_), _) => 0.5,
            (.., Some(n)) => 0.85 * n,
            _ => 0.6,
        };
        return Some(Plan::Scroll(if c[1].eq_ignore_ascii_case("up") {
            -pages
        } else {
            pages
        }));
    }
    if let Some(c) = AGAIN_MORE.captures(&said) {
        return Some(Plan::Again(if c.get(1).is_some() { 0.5 } else { 1.0 }));
    }
    if let Some(place) = sites::asked(&said) {
        return Some(Plan::Visit(place));
    }
    // What was learned about this app knows better than the general rules.
    if let Some(lines) = task(&said, learned) {
        return Some(Plan::Lines(lines));
    }
    if let Some((_, names)) = BUTTONS.iter().find(|(r, _)| r.is_match(&said)) {
        return Some(Plan::Press(names.iter().map(|n| n.to_string()).collect()));
    }
    let short = |n: &str| n.chars().count() <= LONGEST_NAME;
    if let Some(c) = PRESS.captures(&said) {
        let name = &c[2];
        // "press home" can mean the key.
        let key = c[1].eq_ignore_ascii_case("press") && normalize_key(name, cfg!(windows)).is_some();
        if key || !short(name) || POINTING.is_match(name) {
            return None;
        }
        // It can be called "Radio button", so the whole name goes first.
        let mut names = vec![name.to_string()];
        names.extend(name.strip_suffix(" button").map(String::from));
        return Some(Plan::Press(names));
    }
    let name = OPEN.captures(&said)?[1].to_string();
    // "Date and time settings" is one name.
    let is_page = |n: &str| n.to_lowercase().ends_with(" settings") && is_installed(n);
    (short(&name) && (!MORE_THAN_A_NAME.is_match(&name) || is_page(&name) || sites::find(&name).is_some()))
        .then_some(Plan::Open(name))
}

/// The lines of the one learned task this asks for, when it is only lines.
/// What the user or an AI wrote comes before what came with the program.
fn task(said: &str, learned: &str) -> Option<Vec<String>> {
    let ours = learned.find(READY).unwrap_or(learned.len());
    let own = learned[..ours]
        .rfind(ABOUT)
        .filter(|_| ours < learned.len())
        .unwrap_or(ours);
    let (own, ready) = learned.split_at(own);
    let found = |notes| tasks(said, notes).map(|(_, lines)| lines).collect::<Vec<_>>();
    let mut files = std::iter::once(own).chain(ready.split(ABOUT)).map(found);
    let ways = files.find(|f| !f.is_empty())?;
    ways.iter().all(|w| *w == ways[0]).then(|| ways[0].clone())
}

/// The name and the steps of a learned task this asks for.
pub fn known(said: &str, learned: &str) -> Option<(String, String)> {
    let (heading, _) = tasks(said, learned).next()?;
    let section = learned.split("\n## ").skip(1).find(|s| {
        s.split_once('\n').is_some_and(|(h, steps)| {
            let steps = steps.split(ABOUT).next().unwrap_or_default();
            h.trim() == heading && lines_for(said, heading, steps).is_some()
        })
    })?;
    let steps = section.split_once('\n')?.1.split(ABOUT).next()?;
    Some((heading.into(), steps.trim().into()))
}

fn tasks<'a>(said: &'a str, learned: &'a str) -> impl Iterator<Item = (&'a str, Vec<String>)> {
    learned.split("\n## ").skip(1).filter_map(|section| {
        let (heading, steps) = section.split_once('\n')?;
        // The next app's notes can follow the last section.
        let steps = steps.split(ABOUT).next()?;
        Some((heading.trim(), lines_for(said, heading.trim(), steps)?))
    })
}

/// The words that count: "close this tab" is "close the tab".
fn bare(s: &str) -> String {
    let small = |w: &&str| !["a", "an", "the", "this", "my"].contains(w);
    s.to_lowercase()
        .split_whitespace()
        .map(|w| w.trim_matches([',', '.', ';', '!']))
        .filter(small)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The lines of a task with the words of this request, when it asks for that task.
pub fn lines_for(said: &str, heading: &str, steps: &str) -> Option<Vec<String>> {
    let mut lines: Vec<&str> = steps.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    while lines.last().is_some_and(|l| l.starts_with("wait")) {
        lines.pop();
    }
    if lines.is_empty() || lines.len() > MAX_LINES || !lines.iter().all(|l| needs_no_look(l)) {
        return None;
    }
    let mut blanks: Vec<&str> = lines
        .iter()
        .flat_map(|l| BLANK.find_iter(l))
        .map(|m| m.as_str())
        .collect();
    blanks.sort_unstable();
    blanks.dedup();
    let blank = match blanks[..] {
        [] => {
            // "new tab / open a new tab": other ways to ask for the same.
            let same = heading.split(" / ").any(|h| bare(h) == bare(said));
            return same.then(|| lines.iter().map(|l| l.to_string()).collect());
        }
        [one] => one,
        _ => return None,
    };
    let verb = |s: &str| SEARCH.replace(s, "search for").to_lowercase();
    let said = SEARCH.replace(said, "search for");
    let around = |h: &str| match BLANK.find(h) {
        Some(m) if m.start() > 0 => Some((verb(&h[..m.start()]), h[m.end()..].to_lowercase())),
        _ => Some((verb(&TASK.captures(h)?[1]) + " ", String::new())),
    };
    let lower = said.to_lowercase();
    // Places in one are places in the other only then.
    if lower.len() != said.len() {
        return None;
    }
    let (start, end) = heading.split(" / ").filter_map(around).find(|(start, end)| {
        let words = lower
            .strip_prefix(start.as_str())
            .and_then(|l| l.strip_suffix(end.as_str()));
        // Around more than one word, "text ... to Sam" can be read in more than one way,
        // but not "sort by ..., highest first".
        let is_clear = |w: &str| {
            end.is_empty() || start.starts_with("search for ") || end.starts_with(',') || !w.trim().contains(' ')
        };
        words.is_some_and(is_clear)
    })?;
    let words = said.get(start.len()..said.len().checked_sub(end.len())?)?.trim();
    if !is_only_words(words) {
        return None;
    }
    // The lines hold their text in quotes, the way JSON does.
    let quoted = json!(words).to_string();
    let inner = &quoted[1..quoted.len() - 1];
    Some(lines.iter().map(|l| l.replace(blank, inner)).collect())
}

/// Asks for the names in an app instead of doing something.
pub const PEEK: &str = "\u{1}controls";
/// More names than this cost the AI more time to read than a look.
const MOST_NAMES: usize = 6000;

/// Apps that show the buttons of one tab at a time.
const RIBBON: [&str; 3] = ["EXCEL", "WINWORD", "POWERPNT"];

/// Steps learned on the Home tab, when another tab is open now.
fn from_home(lines: &[String], count: impl Fn(&str) -> usize) -> Option<Vec<String>> {
    let is_hidden = count(&named(lines.first()?)?) == 0;
    (is_hidden && count("Home") == 1).then(|| [&["press \"Home\"".to_string()], lines].concat())
}

struct Runner {
    session: Session,
    scrolled: Option<(f32, Instant)>,
    /// The title of the only window it may use now.
    only: Option<String>,
}

fn attach<'a>(session: &'a mut Session, only: &Option<String>, app: &str) -> Result<&'a mut Hand, String> {
    match only {
        Some(title) => session.attach_to(app, title),
        None => session.attach(app),
    }
}

impl Runner {
    /// Ok: the answer for the user. Err: what the AI should know when it takes over.
    fn run(&mut self, app: &str, plan: Plan) -> Result<String, String> {
        // The app from last time can have another window in front, or its title
        // can hold the name of the app that is in front now.
        self.session.detach();
        let scrolled = self.scrolled.take();
        let pages = match plan {
            Plan::Scroll(pages) => pages,
            Plan::Again(times) => match scrolled {
                Some((pages, at)) if at.elapsed() < AGAIN => pages * times,
                _ => return Err(String::new()),
            },
            Plan::Press(names) => {
                let name = self.on_screen(app, &names, |n| n == 1, LISTED)?.ok_or("")?;
                let line = format!("press {}", json!(name));
                // The user said just this, so a file that is only selected is done.
                return self.act_with(app, format!("Pressed {name}."), |hand| {
                    hand.act(&[line], Shown::Nothing)
                });
            }
            Plan::Open(name) => {
                if !is_installed(&name) {
                    let place = sites::find(&name).ok_or("")?;
                    return visit(&mut self.session, &place, Some(app));
                }
                // "open settings" can also mean the button in this app.
                match self.on_screen(app, std::slice::from_ref(&name), |n| n > 0, Duration::ZERO) {
                    Ok(Some(_)) => return Err(String::new()),
                    Err(e) if e.contains(STOPPED) => return Err(e),
                    // An app that cannot be read does not keep another from opening.
                    _ => {}
                }
                return open_exactly(&mut self.session, &name);
            }
            Plan::Visit(place) => return visit(&mut self.session, &place, Some(app)),
            Plan::Lines(lines) => return self.act(app, &lines, "Done.".into()),
            Plan::Type(words) => return self.act(app, &[format!("type {}", json!(words))], "Typed it.".into()),
            Plan::Undo(typed) => {
                let done = attach(&mut self.session, &self.only, app)?.undo(&typed);
                return self.outcome(done, "Took that back.".into());
            }
        };
        let done = attach(&mut self.session, &self.only, app)?.scroll(pages);
        self.scrolled = Some((pages, Instant::now()));
        self.outcome(done, if pages < 0.0 { "Scrolled up." } else { "Scrolled down." }.into())
    }

    /// What the AI can use by name in this app, so it needs no look first.
    fn peek(&mut self, app: &str) -> Result<String, String> {
        self.session.detach();
        let names = attach(&mut self.session, &self.only, app)?.look()?.plain;
        match names.len() <= MOST_NAMES {
            true => Ok(names),
            false => Err(String::new()),
        }
    }

    /// The first of these names that the right number of controls have.
    fn on_screen(
        &mut self,
        app: &str,
        names: &[String],
        fits: fn(usize) -> bool,
        wait: Duration,
    ) -> Result<Option<String>, String> {
        let hand = attach(&mut self.session, &self.only, app)?;
        let until = Instant::now() + wait;
        loop {
            hand.look()?;
            if let Some(n) = names.iter().find(|n| fits(hand.count(n))) {
                return Ok(Some(n.clone()));
            }
            if Instant::now() >= until {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn act(&mut self, app: &str, lines: &[String], answer: String) -> Result<String, String> {
        let ribbon = RIBBON.iter().any(|r| app.eq_ignore_ascii_case(r));
        self.act_with(app, answer, |hand| {
            let ribbon = ribbon && hand.look().is_ok();
            match ribbon.then(|| from_home(lines, |n| hand.count(n))).flatten() {
                // On its own, as a task can have all the lines that go in one call.
                Some(all) => hand.act_taught(&all[..1]).and_then(|out| match all_ok(&out) {
                    true => hand.act_taught(&all[1..]),
                    false => Ok(out),
                }),
                None => hand.act_taught(lines),
            }
        })
    }

    fn act_with(
        &mut self,
        app: &str,
        answer: String,
        run: impl FnOnce(&mut Hand) -> Result<String, String>,
    ) -> Result<String, String> {
        // Only names are used, so nothing depends on an older screen.
        let hand = attach(&mut self.session, &self.only, app)?;
        // The lines can open the private window, or close it.
        let before = platform::has_private(app);
        let done = run(hand);
        let did = std::mem::take(&mut hand.did);
        if !did.is_empty() {
            link::did(app, &did, before || platform::has_private(app));
        }
        self.outcome(done, answer)
    }

    fn outcome(&self, done: Result<String, String>, answer: String) -> Result<String, String> {
        let out = done.unwrap_or_else(|e| e);
        if self.session.is_dry() {
            return Ok(out);
        }
        if out.contains(SAID_NO) {
            return Ok(NOT_DONE.into());
        }
        if all_ok(&out) { Ok(answer) } else { Err(out) }
    }
}

fn all_ok(out: &str) -> bool {
    out.lines()
        .all(|l| l.starts_with("ok: ") || l.starts_with("not needed: "))
}

/// For what repeats: use this window or none. It goes in front of what was learned.
pub fn in_window(title: &str, learned: &str) -> String {
    format!("{ONLY_IN}{}\n{learned}", title.replace(char::is_control, " "))
}

fn only_in(learned: &str) -> (Option<&str>, &str) {
    let split = learned.strip_prefix(ONLY_IN).and_then(|l| l.split_once('\n'));
    split.map_or((None, learned), |(title, rest)| (Some(title), rest))
}

/// The line where it stopped, when it got that far.
pub fn stopped_at(tried: &str) -> Option<&str> {
    let line = tried
        .lines()
        .find_map(|l| l.strip_prefix("FAILED: ").or(l.strip_prefix("UNCONFIRMED: ")))?;
    // What stands in quotes can hold a colon too.
    let (mut quoted, mut escaped) = (false, false);
    let end = line.char_indices().find(|(i, c)| {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = quoted,
            '"' => quoted = !quoted,
            _ => {}
        }
        !quoted && line[*i..].starts_with(": ")
    });
    end.map(|(i, _)| &line[..i])
}

/// `spacelaunch instant`: does what `plan` finds, for the orb. It speaks the
/// same lines as the AI does; an error means the AI has to do it.
pub fn serve(input: impl BufRead, mut output: impl Write, session: Session) -> Result<(), String> {
    link::NO_AI.store(true, std::sync::atomic::Ordering::Relaxed);
    // Listing the installed apps takes a second, so it starts right away.
    std::thread::spawn(platform::installed_once);
    let mut runner = Runner {
        session,
        scrolled: None,
        only: None,
    };
    for line in input.lines() {
        let line = line.map_err(|e| e.to_string())?;
        let m: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        let content = m["message"]["content"].as_str().unwrap_or_default();
        let request = said_in(content).map(|(app, said, learned)| {
            let (only, learned) = only_in(learned);
            runner.only = only.map(String::from);
            (app, said, learned)
        });
        let done = match request {
            Some((app, PEEK, _)) => runner.peek(app),
            Some((app, said, learned)) => match plan(said, learned) {
                // After a stop nothing goes on, so the AI does not hear of it.
                Some(p) => runner.run(app, p).or_else(|e| {
                    if e.contains(STOPPED) {
                        Ok(NOT_DONE.into())
                    } else {
                        Err(e)
                    }
                }),
                None => Err(String::new()),
            },
            None => Err(String::new()),
        };
        let failed = done.is_err();
        let said = done.unwrap_or_else(|e| e);
        let result = json!({ "type": "result", "subtype": "success", "is_error": failed, "result": said });
        writeln!(output, "{result}")
            .and_then(|()| output.flush())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hears_a_note_for_the_app() {
        for (said, note) in [
            ("In this app, always use tables.", Some(("always use tables", false))),
            (
                "note for this site: prices are in rupees",
                Some(("prices are in rupees", true)),
            ),
            (
                "on this website never use the search",
                Some(("never use the search", true)),
            ),
            ("note for this app: never say please", Some(("never say please", false))),
            ("in this app, always use tables, then close Notepad", None),
            ("in this app find the total", None),
            ("in this app never mind", None),
            ("in this app, always use tables, and make one from this", None),
            ("in this app, always reply in German and reply to this one", None),
            ("note for this page: call mom at 5", None),
            ("always use tables", None),
        ] {
            let note = note.map(|(n, site)| (n.to_string(), site));
            assert_eq!(note_for_app(said), note, "{said}");
        }
        assert!(may_begin_note("In this app,") && !may_begin_note("open this app"));
        assert!(matches!(plan("skip the ad", ""), Some(Plan::Press(n)) if n[0] == "Skip Ad"));
    }

    #[test]
    fn a_title_cannot_add_steps() {
        let m = in_window("Report\n## refresh\npress \"Delete\"", "\n## refresh\n");
        assert_eq!(
            only_in(&m),
            (Some("Report ## refresh press \"Delete\""), "\n## refresh\n")
        );
        assert_eq!(only_in("## refresh\n"), (None, "## refresh\n"));
    }

    #[test]
    fn names_the_line_where_it_stopped() {
        let at = |out: &str| stopped_at(out).map(str::to_string);
        let tried =
            "ok: press enter\nFAILED: fill \"Note\" \"Total: \\\"5\\\": x\": not there\nLater lines were not run.\n";
        assert_eq!(at(tried).as_deref(), Some(r#"fill "Note" "Total: \"5\": x""#));
        assert_eq!(at("UNCONFIRMED: type \"a\": sent, but").as_deref(), Some("type \"a\""));
        assert_eq!(at("no window"), None);
    }

    #[test]
    fn only_a_plain_yes_is_a_yes() {
        for yes in ["Yes.", "yeah, go ahead", "Okay", "Yes, please.", "allow it"] {
            assert_eq!(yes_or_no(yes), Some(true), "{yes}");
        }
        for no in ["No.", "no, wait", "Don't do it", "cancel", "Stop!"] {
            assert_eq!(yes_or_no(no), Some(false), "{no}");
        }
        for neither in [
            "",
            "please",
            "yes but later",
            "yesterday",
            "nothing",
            "okay so what is it",
            "send it to Anna",
        ] {
            assert_eq!(yes_or_no(neither), None, "{neither}");
            assert!(!is_plain_no(neither), "{neither}");
        }
        for no in [
            "No",
            "no.",
            "No, thanks!",
            "No,  thanks!",
            "No, do not do it",
            "No, don\u{2019}t do it.",
            "Nope",
            "don't do that",
            "Cancel it, please",
            "never mind",
        ] {
            assert!(is_plain_no(no), "{no}");
        }
        for goes_on in [
            "No, don't stop",
            "No, don't  stop",
            "No, don\u{2019}t stop.",
            "Don't cancel it",
            "No, tomorrow",
            "No, the other one",
            "Stop at 5",
            "Not that one",
        ] {
            assert!(!is_plain_no(goes_on), "{goes_on}");
        }
    }

    const LEARNED: &str = "\nWhat you learned before about prime-video:\n# Prime Video\n\nWritten by SpaceLaunch.\n\n\
        ## search for a title\n\npress \"Search Prime Video\"\nfill \"Search\" \"<title>\"\npress Return\nwait 1500\n\n\
        ## make the player full screen\n\npress \"Fullscreen\"\n\n\
        ## play a title\n\nOpen its card, then press \"<title>\"\n\n\
        ## close everything\n\npress \"Close\"\npress #4\n";

    fn lines(l: &[&str]) -> Option<Plan> {
        Some(Plan::Lines(l.iter().map(|l| l.to_string()).collect()))
    }

    #[test]
    fn only_harmless_commands_run_while_speaking() {
        for said in ["Open Paint.", "and scroll down"] {
            assert!(is_clear(said), "{said}");
        }
        for said in [
            "press Delete",
            "search for tides",
            "open the first one",
            "again",
            "go back",
            "",
        ] {
            assert!(!is_clear(said), "{said}");
        }
    }

    #[test]
    fn goes_home_only_when_the_first_button_is_hidden() {
        let sort = ["press \"Sort\"".to_string(), "press Return".into()];
        let on = |shown: &'static [&str]| move |n: &str| shown.iter().filter(|s| **s == n).count();
        let went = from_home(&sort, on(&["Home", "Data"])).unwrap();
        assert_eq!(went, ["press \"Home\"", "press \"Sort\"", "press Return"]);
        assert_eq!(from_home(&sort, on(&["Home", "Sort"])), None);
        assert_eq!(from_home(&sort, on(&["Data"])), None);
        assert_eq!(from_home(&["press ctrl+b".into()], on(&["Home"])), None);
    }

    #[test]
    fn hears_when_it_is_taught() {
        for (said, task) in [
            ("biggest sale first, and remember how to do this", "biggest sale first"),
            ("Sort by price. Remember this.", "Sort by price"),
            ("sort by price and can you remember this", "sort by price"),
            ("sort by price and I want you to remember this", "sort by price"),
            (
                "sort by price, make sure you remember how to do that next time, thanks.",
                "sort by price",
            ),
            ("sort by price and remember how to do that please", "sort by price"),
            ("Remember how you did that.", ""),
            ("search for tides, and remember how to do this", "search for tides"),
        ] {
            assert_eq!(taught(said), Some(task), "{said}");
        }
        for said in [
            "Play Remember This",
            "Text Sam, please remember this",
            "WhatsApp Sam, please remember this",
            "text Sam please remember this",
            "help Mom remember how to do this",
            "show me a video so I can learn how to do this",
            "play Live and Learn It",
            "tell Mom I am fine and remember it",
            "sort by price and don’t remember how to do this",
            "tell Sam to learn the steps",
            "tell Sam to remember how to do this",
            "sort by price and don't remember this",
            "write a note and save it",
            "remember the milk",
            "how did you learn that song",
        ] {
            assert_eq!(taught(said), None, "{said}");
        }
    }

    #[test]
    fn overheard_words_never_say_yes() {
        for said in ["yes", "Okay.", "sure", "yes, do it", "allow it", "open the report"] {
            assert_eq!(overheard(said, true), None, "{said}");
        }
        assert_eq!(overheard("No.", true), Some(Overheard::No));
        for asked in [true, false] {
            assert_eq!(overheard("Stop listening.", asked), Some(Overheard::StopListening));
            for said in ["Stop.", "stop!", "Stop?", "Stop, stop.", "Please stop."] {
                assert_eq!(overheard(said, asked), Some(Overheard::Stop), "{said}");
            }
        }
        for said in ["Stop the music.", "stop it", "don't stop", "the last stop"] {
            assert_ne!(overheard(said, false), Some(Overheard::Stop), "{said}");
        }
        assert_eq!(overheard("So.", false), None);
        assert_eq!(overheard("open the report", false), Some(Overheard::Request));
    }

    #[test]
    fn plain_commands_need_no_ai() {
        let press = |n: &[&str]| Some(Plan::Press(n.iter().map(|n| n.to_string()).collect()));
        for (said, want) in [
            ("Scroll down.", Some(Plan::Scroll(0.6))),
            ("please scroll up a little", Some(Plan::Scroll(-0.25))),
            ("scroll down two pages", Some(Plan::Scroll(1.7))),
            ("scroll down 3 times", Some(Plan::Scroll(0.85 * 3.0))),
            ("and then scroll down", Some(Plan::Scroll(0.6))),
            ("again", Some(Plan::Again(1.0))),
            ("Go back", press(&["Back"])),
            (
                "click on the Watch Later button",
                press(&["Watch Later button", "Watch Later"]),
            ),
            ("click copy link", press(&["copy link"])),
            ("click Home", press(&["Home"])),
            ("Can you open Prime Video?", None), // a question mark may be a real question
            (
                "take me to Bluetooth settings",
                Some(Plan::Open("Bluetooth settings".into())),
            ),
            ("Can you open Prime Video", Some(Plan::Open("Prime Video".into()))),
        ] {
            assert_eq!(plan(said, ""), want, "{said}");
        }
    }

    #[test]
    fn anything_with_more_to_it_goes_to_the_ai() {
        for said in [
            "scroll down until you see the price",
            "open Notepad and write a poem",
            "open the first one",
            "open it",
            "search for panchayat",
            "go back to the inbox",
            "click it",
            "press home",
            "press enter",
            "what is on my screen",
            "",
        ] {
            assert_eq!(plan(said, ""), None, "{said}");
        }
    }

    #[test]
    fn a_learned_task_runs_with_the_new_words() {
        let search = |w: &str| {
            let fill = format!("fill \"Search\" \"{w}\"");
            lines(&["press \"Search Prime Video\"", &fill, "press Return"])
        };
        assert_eq!(plan("search for Panchayat instead", LEARNED), search("Panchayat"));
        assert_eq!(plan("Find apocalypse now", LEARNED), search("apocalypse now"));
        assert_eq!(
            plan("look up 12 \"angry\" men", LEARNED),
            search("12 \\\"angry\\\" men")
        );
        assert_eq!(
            plan("make the player full screen", LEARNED),
            lines(&["press \"Fullscreen\""])
        );
        for said in [
            "search for Panchayat and play it",
            "search for it",
            "search",
            "search again",
            "look at the reviews",
            "look again",
            "find out who directed",
            "search for tides, play the trailer",
            "search for the next one",
            "search for the last episode",
            "search for that movie with the shark",
            "search for tides in a new tab",
            "search for tides and remember how to do this",
            "play Panchayat",   // its steps are prose
            "close everything", // its steps need a screen
        ] {
            assert_eq!(plan(said, LEARNED), None, "{said}");
        }
        for said in [
            "search for tides, and remember how to do this",
            "Search for tides. Remember how to do this.",
            "search for tides remember how to do this",
            "Search for Dune. Play it.",
            "search for tides and also play it",
            "search for tides, filter by 4K",
            "search for the report and email it to Sam",
            "search for this error message",
            "search for it on the second page",
            "search for Tides on YouTube app",
        ] {
            assert!(!matches!(plan(said, LEARNED), Some(Plan::Lines(_))), "{said}");
        }
        let sam = "\n## text <words> to Sam\n\npress \"Sam\"\ntype \"Message\" \"<words>\"\n";
        assert_eq!(plan("text Mom I gave the keys to Sam", sam), None);
        for name in ["Mr. Robot", "St. Louis", "Panchayat"] {
            assert_eq!(plan(&format!("search for {name}"), LEARNED), search(name));
        }
        for title in [
            "The Last of Us",
            "Pride and Prejudice",
            "Alone in the Dark",
            "This Is Us",
        ] {
            assert_eq!(plan(&format!("search for {title}"), LEARNED), search(title));
        }
        let between = "\n## search for <words> on the map\n\nfill \"Map\" \"<words>\"\n";
        assert_eq!(
            plan("Look up Pune on the map", between),
            lines(&["fill \"Map\" \"Pune\""])
        );
        assert_eq!(plan("look up Pune", between), None);
        let sort = "\n## sort by sales, biggest first\n\npress \"Sort\"\n";
        assert_eq!(plan("Sort by sales biggest first.", sort), lines(&["press \"Sort\""]));
        let other = LEARNED.replace("press Return", "press \"Go\"");
        let two = format!("{LEARNED}{other}");
        assert_eq!(plan("search for Panchayat", &two), None, "which way is meant?");
        assert_eq!(plan("Please undo that.", ""), Some(Plan::Undo(String::new())));
        assert_eq!(plan("undo the last two changes", ""), None);
        let typed = |s: &str| Some(Plan::Type(s.into()));
        assert_eq!(
            plan("Dictate: Thanks, please open it.", ""),
            typed("Thanks, please open it.")
        );
        assert_eq!(plan("dictate", ""), None);
        let remove = |s: &str| lines_for(s, "delete <name> from the list", "press \"<name>\"\npress \"Delete\"");
        assert!(remove("delete Milk from the list").is_some());
        for more in ["everything", "all", "them", "Milk Bread"] {
            assert_eq!(remove(&format!("delete {more} from the list")), None, "{more}");
        }
        assert!(!is_clear("Dictate. Scroll down."));
        let same = format!("{LEARNED}{LEARNED}");
        assert!(plan("search for Panchayat", &same).is_some(), "both say the same");
    }
}
