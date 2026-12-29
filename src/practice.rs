//! Learning by doing, whichever AI does it. The steps of a request that worked
//! are kept; when the same ones work a second time they become a task the app's
//! file teaches, and from then on it runs without an AI.

use std::path::PathBuf;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::config;
use crate::hand::{BROWSERS, MAX_LINES, checked, needs_no_look, typed};
use crate::instant::{self, Plan};
use crate::link::write_private;
use crate::sites;
use crate::skills::{Memory, is_about};

/// Steps that worked once; the oldest go first.
const KEPT: usize = 200;
const LONGEST_TASK: usize = 100;
const BLANK: &str = "<words>";

/// These words mean something else each time.
static DEPENDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:it|this|that|these|those|here|there|ones?|again|same|more|instead|today|now)\b|\b(?:first|last) \w",
    )
    .unwrap()
});
static BLANKS: LazyLock<Regex> = LazyLock::new(|| Regex::new("<[^<>]*>").unwrap());
/// What was saved is wrong. "No problem" and "undo the sort" are not about that.
static SAVED_WRONG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:(?:no|nope|wrong)(?:[,.!]|$)|(?:no |nope )?(?:not (?:that|this|what)|(?:that|this)(?: is| was|'s) (?:not|wrong))\b)").unwrap()
});
static WRONG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:no|nope|wrong|undo|not (?:that|this|what))\b").unwrap());

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Once {
    app: String,
    task: String,
    steps: String,
}

/// A request an AI works on.
pub struct Doing {
    /// All of it, as it was said.
    all: String,
    said: String,
    app: String,
    title: String,
    /// What was saved for it before. It did not work, or an AI would not be asked.
    had: Option<Plan>,
    /// The user asked to remember it, so once is enough.
    taught: bool,
    steps: Vec<String>,
    /// More than one app, or more than one request: nothing to learn from.
    mixed: bool,
}

impl Doing {
    pub fn new(said: &str, app: &str, title: &str) -> Doing {
        let mut doing = Doing {
            all: String::new(),
            said: String::new(),
            app: app.into(),
            title: title.into(),
            had: None,
            taught: false,
            steps: vec![],
            mixed: false,
        };
        doing.goes_on(said, app);
        doing
    }

    /// The user went on speaking.
    pub fn goes_on(&mut self, more: &str, app: &str) {
        self.all = format!("{} {more}", self.all).trim().into();
        let task = instant::taught(&self.all);
        self.taught = task.is_some();
        self.said = instant::plain(task.unwrap_or(&self.all));
        self.mixed |= app != self.app;
    }

    pub fn mix(&mut self) {
        self.mixed = true;
    }

    /// These lines worked in this app.
    pub fn did(&mut self, app: &str, lines: Vec<String>) {
        self.mixed |= !app.eq_ignore_ascii_case(&self.app);
        self.steps.extend(lines);
    }
}

/// Stands for steps in a private window. It is no line, so nothing is learned from it.
pub const NOT_KEPT: &str = "not kept";

/// The task and its steps in general words: what was typed becomes a blank.
/// None when doing the same again would not do what the user asks for.
/// `taught`: the user asked to remember it, so the blank may be in the middle.
fn pattern(said: &str, steps: &[String], taught: bool) -> Option<(String, String)> {
    let mut lines: Vec<&String> = vec![];
    for l in steps {
        // Only the last try at a field counts.
        let field = |l: &str| l.starts_with("fill ").then(|| l.split('"').nth(1).map(String::from));
        if field(l).is_some() && lines.last().is_some_and(|last| field(last) == field(l)) {
            lines.pop();
        }
        lines.push(l);
    }
    while lines.last().is_some_and(|l| l.starts_with("wait")) {
        lines.pop();
    }
    if lines.is_empty() || lines.len() > MAX_LINES || !lines.iter().all(|l| needs_no_look(l)) {
        return None;
    }
    let mut texts = lines.iter().filter_map(|l| typed(l));
    let (task, steps) = match texts.next() {
        None => (
            said.to_string(),
            lines.iter().map(|l| l.to_string()).collect::<Vec<_>>(),
        ),
        Some(words) => {
            let same = |t: &str| t.to_lowercase() == words.to_lowercase();
            if words.trim().is_empty() || !texts.all(|t| same(&t)) {
                return None;
            }
            // Where the user said them, as whole words. The start of the request is the task.
            let is_edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
            let (start, end) = said.char_indices().rev().find_map(|(at, _)| {
                let end = at + words.len();
                let fits = said.get(at..end).is_some_and(same);
                let whole = is_edge(said[..at].chars().next_back()) && is_edge(said.get(end..)?.chars().next());
                (at > 0 && fits && whole).then_some((at, end))
            })?;
            let result = format!("press {}", serde_json::to_string(&words).ok()?);
            let blank = |l: &&String| match typed(l) {
                // The text is last; a field can be called the same.
                Some(t) => match l.rfind(&t) {
                    Some(at) => format!("{}{BLANK}{}", &l[..at], &l[at + t.len()..]),
                    None => l.to_string(),
                },
                None if checked(l).is_some_and(|t| same(&t)) => format!("check \"{BLANK}\""),
                // A result that is called just what was looked for.
                None if l.eq_ignore_ascii_case(&result) => format!("press \"{BLANK}\""),
                None => l.to_string(),
            };
            let steps: Vec<String> = lines.iter().map(blank).collect();
            // A result with more to its name is not there next time.
            if steps.iter().any(|l| l.to_lowercase().contains(&words.to_lowercase())) {
                return None;
            }
            // Said twice, it would stay in the name of the task.
            if bare(&said[..start]).contains(&bare(&words)) || bare(&said[end..]).contains(&bare(&words)) {
                return None;
            }
            let is_search = instant::SEARCH.is_match(said);
            if !taught && !is_search && !said[end..].trim().is_empty() {
                return None;
            }
            (format!("{}{BLANK}{}", &said[..start], &said[end..]), steps)
        }
    };
    if DEPENDS.is_match(&task) || task.chars().count() > LONGEST_TASK {
        return None;
    }
    let steps = steps.join("\n");
    // It must give back just what was done.
    let again = instant::lines_for(said, &task, &steps)?;
    let same = again.len() == lines.len()
        && again
            .iter()
            .zip(lines)
            .all(|(a, b)| a.to_lowercase() == b.to_lowercase());
    same.then_some((task, steps))
}

/// What the saved steps would do for this request.
fn saved(said: &str, learned: &str) -> Option<Plan> {
    instant::plan(said, learned).filter(|p| matches!(p, Plan::Lines(_)))
}

/// Whether the saved lines were all run and end where the work ended.
fn is_to_the_end(saved: &[String], did: &[String]) -> bool {
    let last = |l: &[String]| l.iter().rfind(|l| !l.starts_with("wait")).map(|l| l.to_lowercase());
    last(saved) == last(did) && saved.iter().all(|s| did.iter().any(|d| d.eq_ignore_ascii_case(s)))
}

/// Only the words: an AI adds a full stop or a capital.
fn bare(s: &str) -> String {
    let words = s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    format!(" {} ", words.collect::<Vec<_>>().join(" ").to_lowercase())
}

/// Whether an AI saved it in general words: not one thing the user pointed at, and
/// nothing they said in the name of the task and typed as it was.
fn is_fit(task: &str, said: &str, plan: Option<Plan>) -> bool {
    let Some(Plan::Lines(lines)) = plan else { return false };
    let texts: Vec<String> = lines.iter().filter_map(|l| typed(l)).map(|t| bare(&t)).collect();
    let any_in = |s: &str| texts.iter().any(|t| !t.trim().is_empty() && bare(s).contains(t));
    !any_in(&BLANKS.replace_all(task, " ")) && (!DEPENDS.is_match(said) || any_in(said))
}

/// The steps without the waits, which an AI chooses differently each time.
fn moves(steps: &str) -> Vec<&str> {
    steps.lines().filter(|l| !l.starts_with("wait")).collect()
}

/// What has worked once, in a file of its own beside the settings.
pub struct Practice {
    file: Option<PathBuf>,
    /// The last one kept, in case the user says that it was wrong.
    last: Option<Once>,
    /// The app and the request an AI did just before, for "remember how you did that".
    before: Option<(String, String)>,
    /// The app, its title, and the name and the steps of the task that was saved last.
    made: Option<(String, String, (String, String))>,
}

impl Practice {
    pub fn open() -> Practice {
        Practice {
            file: config::path().map(|p| p.with_file_name("practice.json")),
            last: None,
            before: None,
            made: None,
        }
    }

    /// One that cannot be read holds nothing worth more than doing it once more.
    fn read(&self) -> Vec<Once> {
        let text = self.file.as_ref().and_then(|f| std::fs::read_to_string(f).ok());
        text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn write(&self, all: &[Once]) {
        let from = all.len().saturating_sub(KEPT);
        if let (Some(f), Ok(text)) = (&self.file, serde_json::to_string_pretty(&all[from..])) {
            // Not kept: it learns it another time.
            let _ = write_private(f, &text);
        }
    }

    /// The steps that worked for this request before, for the AI, and how to save new ones.
    pub fn hint(&mut self, memory: &Memory, doing: &mut Doing) -> String {
        let before = self.before.take().filter(|(app, _)| *app == doing.app);
        if doing.said.is_empty() {
            doing.said = before.map(|b| b.1).unwrap_or_default();
            doing.mixed = true;
        }
        doing.had = saved(&doing.said, &memory.recall(&doing.app, &doing.title));
        let name = name(memory, &doing.app, &doing.title);
        let mut all = self.read().into_iter().filter(|o| Some(&o.app) == name.as_ref());
        let lines = all.find_map(|o| instant::lines_for(&doing.said, &o.task, &o.steps));
        let mut hint = lines.map_or(String::new(), |l| {
            format!("\nThese steps worked for this request last time:\n{}\n", l.join("\n"))
        });
        // "Delete this row" is another row next time.
        if doing.taught && !doing.said.is_empty() && !DEPENDS.is_match(&doing.said) {
            hint += &format!(
                "\nThe user wants this to run without you next time. Use controls by name or keys, not coordinates. When it works, `learn` \
                 only the steps that were needed, under exactly this task name, or the user's words will not find it: {}\n\
                 What the user named can be elsewhere next time, such as a column. Reach it by that word, for example with \
                 the app's search, not by its place, such as cell C2, unless the user named the place. \
                 After a search in a table, `check` that word before you go on: a search also stops at a longer name.\n\
                 If you typed something the user said, put {BLANK} in its place, in the name and in the steps.\n",
                doing.said
            );
        }
        hint
    }

    /// Something was done without an AI, or stopped: "how you did that" is not the one before it.
    pub fn is_over(&mut self) {
        self.before = None;
    }

    /// The user takes back what was done last.
    pub fn is_wrong(&mut self, memory: &Memory, said: &str) {
        let (last, made) = (self.last.take(), self.made.take());
        if let Some(last) = last.filter(|_| WRONG.is_match(said.trim())) {
            let mut all = self.read();
            all.retain(|o| *o != last);
            self.write(&all);
        }
        if let Some((app, title, (task, steps))) =
            made.filter(|_| SAVED_WRONG.is_match(said.trim()) && !said.to_lowercase().contains("thank"))
        {
            memory.forget(&app, &title, &task, &steps);
        }
    }

    /// The request is done. What to tell the user about the next time.
    pub fn done(&mut self, memory: &Memory, doing: Doing) -> Option<&'static str> {
        (self.last, self.made) = (None, None);
        let could_not = || {
            doing
                .taught
                .then_some("I could not save this as steps that run without an AI.")
        };
        if doing.said.is_empty() {
            return could_not();
        }
        self.before = Some((doing.app.clone(), doing.said.clone()));
        let learned = || memory.recall(&doing.app, &doing.title);
        let task = || instant::known(&doing.said, &learned());
        let now = || saved(&doing.said, &learned());
        // The AI can have saved it already, with the steps it did not need left out.
        let mut is_new = now().is_some() && now() != doing.had;
        let now_before = now();
        if is_new && let Some((task, steps)) = task().filter(|t| !is_fit(&t.0, &doing.said, now())) {
            memory.forget(&doing.app, &doing.title, &task, &steps);
            // With a blank for what the user said, it is. All that was done goes first: the AI can have left out too much.
            let needs_ai = pattern(&doing.said, &doing.steps, true).is_none();
            let general = match now_before {
                Some(Plan::Lines(l))
                    if doing.taught && !doing.mixed && (needs_ai || is_to_the_end(&l, &doing.steps)) =>
                {
                    pattern(&doing.said, &l, true)
                }
                _ => None,
            };
            let app = name(memory, &doing.app, &doing.title);
            is_new = general
                .zip(app)
                .is_some_and(|((task, steps), app)| memory.learn(&app, &task, &steps).is_ok());
        }
        let kept = !is_new && !doing.mixed && self.keep(memory, &doing, task().map(|t| t.0));
        // A file can be too long for a new task to be read back.
        if (is_new || kept || doing.taught) && now().is_some() {
            if is_new || kept {
                self.made = task().map(|t| (doing.app.clone(), doing.title.clone(), t));
            }
            return Some("Next time this needs no AI.");
        }
        could_not()
    }

    /// True: it is a task now.
    fn keep(&mut self, memory: &Memory, doing: &Doing, known: Option<String>) -> bool {
        let Some((task, steps)) = pattern(&doing.said, &doing.steps, doing.taught) else {
            return false;
        };
        let Some(app) = name(memory, &doing.app, &doing.title) else {
            return false;
        };
        // Other steps under a name that does not fit them would never run.
        if known
            .as_ref()
            .is_some_and(|k| instant::lines_for(&doing.said, k, &steps).is_none())
        {
            return false;
        }
        let once = Once {
            app,
            task: known.unwrap_or(task),
            steps,
        };
        let mut all = self.read();
        let is_same = |o: &Once| (&o.app, &o.task) == (&once.app, &once.task);
        let twice = all.iter().any(|o| is_same(o) && moves(&o.steps) == moves(&once.steps));
        all.retain(|o| !is_same(o));
        let saved = (twice || doing.taught) && memory.learn(&once.app, &once.task, &once.steps).is_ok();
        if !saved {
            all.push(once.clone());
            self.last = Some(once);
        }
        self.write(&all);
        saved
    }
}

/// What to file it under. In a browser that is the site, when it is known or has a
/// file: its steps would be wrong on any other.
fn name(memory: &Memory, app: &str, title: &str) -> Option<String> {
    let known = memory.apps().into_iter().find(|n| is_about(n, app, title));
    known.or_else(|| match BROWSERS.contains(&app.to_lowercase().as_str()) {
        true => sites::shown(title).map(String::from),
        false => Some(app.to_lowercase()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(l: &[&str]) -> Vec<String> {
        l.iter().map(|l| l.to_string()).collect()
    }

    #[test]
    fn a_check_of_what_was_said_becomes_a_blank_too() {
        let steps = [
            "press \"Find\"",
            "type \"état\"",
            "press Enter",
            "check \"État\"",
            "press Down",
        ]
        .map(String::from);
        let (task, lines) = pattern("sort the table by état, highest to lowest", &steps, true).unwrap();
        assert_eq!(task, "sort the table by <words>, highest to lowest");
        assert!(lines.contains("check \"<words>\""), "{lines}");
    }

    #[test]
    fn what_was_said_and_typed_becomes_a_blank() {
        let did = steps(&[
            "press \"Search\"",
            "fill \"Find\" \"tid\"",
            "fill \"Find\" \"Tides\"",
            "press Return",
            "wait 900",
        ]);
        let (task, lines) = pattern("search for tides", &did, false).unwrap();
        assert_eq!(task, "search for <words>");
        assert_eq!(lines, "press \"Search\"\nfill \"Find\" \"<words>\"\npress Return");
        assert_eq!(
            pattern("mute the call", &steps(&["press \"Mute\""]), false).unwrap().0,
            "mute the call"
        );
    }

    #[test]
    fn what_would_be_wrong_next_time_is_not_a_pattern() {
        for (said, did) in [
            ("play this", vec!["press \"Play\""]),
            ("write a poem", vec!["type \"Text\" \"Roses are red\""]),
            ("draw a line", vec!["draw 1 1 5 5"]),
            ("press the red thing", vec!["click 40 50"]),
            (
                "search for tides",
                vec!["fill \"Find\" \"tides\"", "press \"tides 2026\""],
            ),
            ("wait a bit", vec!["wait 500"]),
        ] {
            assert_eq!(pattern(said, &steps(&did), false), None, "{said}");
        }
    }

    #[test]
    fn the_second_time_makes_it_a_task_that_needs_no_ai() {
        let dir = std::env::temp_dir().join(format!("spacelaunch-practice-{}", std::process::id()));
        // An older run can have had the same process number.
        let _ = std::fs::remove_dir_all(&dir);
        let memory = Memory {
            skills: Some(dir.join("skills")),
            notes: None,
        };
        let mut p = Practice {
            file: Some(dir.join("practice.json")),
            last: None,
            before: None,
            made: None,
        };
        let ask = |p: &mut Practice, said: &str, lines: &[&str]| {
            let mut d = Doing::new(said, "Player", "");
            p.hint(&memory, &mut d);
            d.did("player", steps(lines));
            p.done(&memory, d).is_some()
        };
        let runs = |said: &str| instant::plan(said, &memory.recall("Player", "")).is_some();
        let find = |w: &str| [format!("fill \"Find\" \"{w}\""), "press Return".into()];
        let (tides, waves) = (find("tides"), find("waves"));
        let (tides, waves) = (
            tides.each_ref().map(String::as_str),
            waves.each_ref().map(String::as_str),
        );

        assert!(!ask(&mut p, "search for tides", &tides) && !runs("search for sand"));
        assert!(
            p.hint(&memory, &mut Doing::new("search for sand", "player", ""))
                .contains("\"sand\"")
        );
        p.is_wrong(&memory, "No, not there");
        assert!(!ask(&mut p, "search for tides", &tides), "taken back");
        p.is_wrong(&memory, "great");
        assert!(ask(&mut p, "search for waves", &waves) && runs("search for sand"));

        // The app changed: the new way takes the place of the old after two times.
        let new = ["press \"Lens\"", "fill \"Query\" \"tides\""];
        assert!(!ask(&mut p, "search for tides", &new));
        assert!(ask(&mut p, "search for tides", &new));
        let text = memory.recall("player", "");
        assert!(text.contains("Lens") && !text.contains("Find"), "{text}");

        // Two apps, and a site without a file: nothing to file it under.
        let mut d = Doing::new("mute the call", "player", "");
        d.did("other", steps(&["press \"Mute\""]));
        assert!(p.done(&memory, d).is_none());
        assert_eq!(name(&memory, "msedge", "Some page"), None);
        assert_eq!(
            name(&memory, "msedge", "A - YouTube - Edge").as_deref(),
            Some("youtube")
        );
        assert_eq!(name(&memory, "msedge", "Tides - Player").as_deref(), Some("player"));
    }

    #[test]
    fn the_words_can_be_anywhere_and_be_the_result() {
        let did = ["fill \"Map\" \"Pune\"", "press Return"];
        let (task, lines) = pattern("look up Pune on the map", &steps(&did), false).unwrap();
        assert_eq!(task, "look up <words> on the map");
        assert_eq!(lines, "fill \"Map\" \"<words>\"\npress Return");
        let did = ["press \"Sam\"", "type \"Message\" \"hello\""];
        assert_eq!(
            pattern("text hello to Sam", &steps(&did), false),
            None,
            "to whom next time?"
        );
        let did = ["fill \"Find\" \"dark waters\"", "press \"Dark Waters\""];
        let (_, lines) = pattern("play Dark Waters", &steps(&did), false).unwrap();
        assert!(lines.ends_with("press \"<words>\""), "{lines}");
        assert_eq!(pattern("scat the cat", &steps(&["type \"T\" \"scat\""]), false), None);
        assert_eq!(
            pattern("mute the call", &steps(&[NOT_KEPT, "press \"Mute\""]), true),
            None
        );
    }

    #[test]
    fn taught_once_runs_in_the_users_own_words() {
        let dir = std::env::temp_dir().join(format!("spacelaunch-taught-{}", std::process::id()));
        // An older run can have had the same process number.
        let _ = std::fs::remove_dir_all(&dir);
        let memory = Memory {
            skills: Some(dir.join("skills")),
            notes: None,
        };
        let mut p = Practice {
            file: Some(dir.join("practice.json")),
            last: None,
            before: None,
            made: None,
        };
        let runs = |said: &str| instant::plan(said, &memory.recall("EXCEL", "")).is_some();
        let sort = [
            "press \"Sort & Filter\"",
            "wait 500",
            "press \"Sort Largest to Smallest\"",
        ];

        let mut d = Doing::new("biggest sale first, and remember how to do this", "EXCEL", "");
        assert!(
            p.hint(&memory, &mut d)
                .contains("task name, or the user's words will not find it: biggest sale first\n")
        );
        // The AI made up a name of its own.
        memory.learn("Excel", "sort by a column", &sort.join("\n")).unwrap();
        d.did("EXCEL", steps(&sort));
        assert_eq!(p.done(&memory, d), Some("Next time this needs no AI."));
        assert!(runs("Biggest sale first."));

        let mut d = Doing::new("press the red cell and remember it", "EXCEL", "");
        d.did("EXCEL", steps(&["click 40 50"]));
        assert!(p.done(&memory, d).unwrap().starts_with("I could not"));

        // Asked for afterwards, the AI saves what the request before was.
        let mut d = Doing::new("smallest sale first", "EXCEL", "");
        d.did("EXCEL", steps(&["click 40 50"]));
        assert_eq!(p.done(&memory, d), None);
        let mut d = Doing::new("Remember how you did that.", "EXCEL", "");
        assert!(p.hint(&memory, &mut d).contains("smallest sale first"));
        memory
            .learn("Excel", "smallest sale first", "press \"Sort Smallest to Largest\"")
            .unwrap();
        assert!(p.done(&memory, d).is_some() && runs("smallest sale first"));
    }

    #[test]
    fn a_task_saved_in_part_keeps_all_that_was_done() {
        let dir = std::env::temp_dir().join(format!("spacelaunch-part-{}", std::process::id()));
        // An older run can have had the same process number.
        let _ = std::fs::remove_dir_all(&dir);
        let memory = Memory {
            skills: Some(dir.join("skills")),
            notes: None,
        };
        let mut p = Practice {
            file: Some(dir.join("practice.json")),
            last: None,
            before: None,
            made: None,
        };
        let did = ["fill \"Search\" \"Tides\"", "press \"Details\""];
        let mut d = Doing::new(
            "search for Tides and open details, and remember how to do this",
            "Player",
            "",
        );
        p.hint(&memory, &mut d);
        memory
            .learn("Player", "search for Tides and open details", did[0])
            .unwrap();
        d.did("Player", steps(&did));
        p.done(&memory, d);
        let plan = instant::plan("search for Waves and open details", &memory.recall("Player", ""));
        let Some(Plan::Lines(lines)) = plan else {
            panic!("not saved")
        };
        assert_eq!(lines, ["fill \"Search\" \"Waves\"", "press \"Details\""]);

        // The AI added it twice by mistake, and left that out when it saved the task.
        let right = ["press \"New item\"", "type \"Item\" \"Milk\"", "press \"Add\""];
        let mut d = Doing::new("add Milk to the list and remember how to do this", "Player", "");
        p.hint(&memory, &mut d);
        memory
            .learn("Player", "add Milk to the list", &right.join("\n"))
            .unwrap();
        d.did("Player", steps(&[right, right].concat()));
        p.done(&memory, d);
        let plan = instant::plan("add Eggs to the list", &memory.recall("Player", ""));
        let Some(Plan::Lines(lines)) = plan else {
            panic!("not saved")
        };
        assert_eq!(lines.len(), 3, "{lines:?}");
    }

    #[test]
    fn a_field_called_like_the_words_keeps_its_name() {
        let did = steps(&["fill \"Find\" \"Find\""]);
        assert_eq!(pattern("sort by Find, highest first", &did, true), None);
    }

    #[test]
    fn never_saves_what_would_be_wrong() {
        let dir = std::env::temp_dir().join(format!("spacelaunch-wrong-{}", std::process::id()));
        // An older run can have had the same process number.
        let _ = std::fs::remove_dir_all(&dir);
        let memory = Memory {
            skills: Some(dir.join("skills")),
            notes: None,
        };
        let mut p = Practice {
            file: Some(dir.join("practice.json")),
            last: None,
            before: None,
            made: None,
        };
        let runs = |said: &str| instant::plan(said, &memory.recall("Mail", "")).is_some();
        let could_not = Some("I could not save this as steps that run without an AI.");

        // One row the user pointed at.
        let mut d = Doing::new("delete this row and remember how to do this", "Mail", "");
        assert_eq!(p.hint(&memory, &mut d), "");
        memory
            .learn("Mail", "delete a row", "press \"Row 5\"\npress Delete")
            .unwrap();
        d.did("Mail", steps(&["press \"Row 5\"", "press Delete"]));
        assert_eq!(p.done(&memory, d), could_not);
        assert!(!runs("delete the row"));

        // What the user typed, in the name of the task: it is kept as a blank.
        let mut d = Doing::new("text 1234 to Bob and remember how to do this", "Mail", "");
        p.hint(&memory, &mut d);
        memory
            .learn("Mail", "text 1234 to Bob", "press \"Bob\"\ntype \"Message\" \"1234\"")
            .unwrap();
        d.did("Mail", steps(&["press \"Bob\"", "type \"Message\" \"1234\""]));
        assert_eq!(p.done(&memory, d), Some("Next time this needs no AI."));
        assert!(!memory.recall("Mail", "").contains("1234"));

        // A column the user named, and the AI typed as it was: another one works too.
        let mut d = Doing::new(
            "sort the table by revenue, highest to lowest and remember how to do this",
            "Mail",
            "",
        );
        p.hint(&memory, &mut d);
        let used = "press \"Find\"\ntype \"Revenue\"\npress enter\npress \"Sort Z to A\"";
        let name = "sort the table by revenue, highest to lowest";
        memory.learn("Mail", name, used).unwrap();
        // On the way there it looked around.
        d.did("Mail", steps(&["click 4 5"]));
        d.did("Mail", used.lines().map(String::from).collect());
        assert_eq!(p.done(&memory, d), Some("Next time this needs no AI."));
        assert!(runs(name));
        assert!(runs("sort the table by units, highest to lowest"));
        assert!(!memory.recall("Mail", "").to_lowercase().contains("revenue"));

        assert!(runs("sort the table by unit price, highest to lowest"));

        // Half of a task that went on in another app.
        let mut d = Doing::new("copy total to the sheet and remember how to do this", "Mail", "");
        p.hint(&memory, &mut d);
        memory
            .learn("Mail", "copy total to the sheet", "type \"total\"")
            .unwrap();
        d.did("Mail", steps(&["type \"total\""]));
        d.did("Excel", steps(&["press \"Copy\""]));
        assert_eq!(p.done(&memory, d), could_not);
        assert!(!memory.recall("Mail", "").contains("to the sheet"));

        // Private words said twice, and one task that is there already.
        let did = steps(&["fill \"Find\" \"1234\"", "press \"Replace\""]);
        assert_eq!(pattern("replace 1234 with 1234 in the note", &did, true), None);
        assert_eq!(pattern("replace 1234 with 1234", &did, true), None);
        let literal = "press \"Ann\"\ntype \"Message\" \"5678\"";
        memory.learn("Mail", "text 5678 to Ann", literal).unwrap();
        let mut d = Doing::new("text 5678 to Ann and remember how to do this", "Mail", "");
        p.hint(&memory, &mut d);
        d.did("Mail", literal.lines().map(String::from).collect());
        p.done(&memory, d);
        assert!(runs("text 5678 to Ann"), "teaching it again must not break it");

        // "This" in a title is only a word to type.
        let mut d = Doing::new("search for This Is Us and remember how to do this", "Mail", "");
        p.hint(&memory, &mut d);
        memory
            .learn("Mail", "search for a mail", "fill \"Search\" \"<mail>\"")
            .unwrap();
        d.did("Mail", steps(&["fill \"Search\" \"This Is Us\""]));
        assert_eq!(p.done(&memory, d), Some("Next time this needs no AI."));

        // The same with the AI's own punctuation; and a word that is only part of another.
        let mut d = Doing::new("text my PIN is 1234 to Bob and remember how to do this", "Mail", "");
        p.hint(&memory, &mut d);
        memory
            .learn(
                "Mail",
                "text my PIN is 1234 to Bob",
                "type \"Message\" \"My PIN is 1234.\"",
            )
            .unwrap();
        d.mix();
        assert_eq!(p.done(&memory, d), could_not);
        assert!(!memory.recall("Mail", "").contains("1234"));
        assert!(is_fit(
            "search for <words>",
            "search for Sea",
            Some(Plan::Lines(steps(&["fill \"S\" \"Sea\""])))
        ));

        // The user's own way stays, and nothing to name is said too.
        memory.learn("Mail", "mute the tab", "press \"Mute\"").unwrap();
        let mut d = Doing::new("mute the tab and remember this", "Mail", "");
        p.hint(&memory, &mut d);
        d.did("Mail", steps(&["click 4 5"]));
        assert!(p.done(&memory, d).is_some());
        p.is_wrong(&memory, "No, the other one");
        assert!(runs("mute the tab"));
        memory.forget("Mail", "", "mute the tab", "press \"Other\"");
        assert!(runs("mute the tab"));
        p.is_over();
        let mut d = Doing::new("remember how you did that", "Mail", "");
        p.hint(&memory, &mut d);
        assert_eq!(p.done(&memory, d), could_not);

        // The request before was another one, or was done without an AI.
        let mut d = Doing::new("show my drafts", "Mail", "");
        p.hint(&memory, &mut d);
        assert_eq!(p.done(&memory, d), None);
        p.is_over();
        assert_eq!(
            p.hint(&memory, &mut Doing::new("remember how you did that", "Mail", "")),
            ""
        );

        // Said with a pause: both parts are one request.
        let mut d = Doing::new("delete all my drafts", "Mail", "");
        p.hint(&memory, &mut d);
        d.goes_on("and remember how to do this", "Mail");
        assert!(p.hint(&memory, &mut d).contains("not find it: delete all my drafts\n"));
        d.did("Mail", steps(&["press \"Delete all\""]));
        assert_eq!(p.done(&memory, d), Some("Next time this needs no AI."));
        assert!(runs("delete all my drafts"));

        let mut d = Doing::new("show the calendar and remember this", "Mail", "");
        p.hint(&memory, &mut d);
        d.did("Mail", steps(&["press \"Tasks\""]));
        assert!(p.done(&memory, d).is_some() && runs("show the calendar"));
        let shown = p.made.clone();
        for fine in [
            "No problem, thanks",
            "No, thanks",
            "undo that",
            "undo the sort",
            "No more of that, open mail",
        ] {
            p.is_wrong(&memory, fine);
            assert!(runs("show the calendar"), "{fine}");
            p.made.clone_from(&shown);
        }
        p.is_wrong(&memory, "No, that was wrong");
        assert!(!runs("show the calendar") && runs("delete all my drafts"));

        // Too long a file is not read to its end.
        let mut long = String::from("## x\n\n");
        long.extend(std::iter::repeat_n("a line of notes\n", 900));
        std::fs::write(dir.join("skills/mail.md"), long).unwrap();
        let mut d = Doing::new("mute the call and remember this", "Mail", "");
        p.hint(&memory, &mut d);
        d.did("Mail", steps(&["press \"Mute\""]));
        assert_eq!(p.done(&memory, d), could_not);
    }
}
