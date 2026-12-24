//! Learning by doing, whichever AI does it. The steps of a request that worked
//! are kept; when the same ones work a second time they become a task the app's
//! file teaches, and from then on it runs without an AI.

use std::path::PathBuf;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::config;
use crate::hand::{BROWSERS, MAX_LINES, needs_no_look, typed};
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
/// "..., and remember how to do this": the user teaches it.
static TEACH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)(?:^|[\s,.;]+)(?:(?:and|then|please|also|now)\s+)*(?:remember|learn|memori[sz]e)\s+",
        r"(?:how(?: (?:to do|you did|I did) (?:this|that|it))?|this|that|it|(?:this|these|the|those) (?:task|steps?))",
        r"(?: for (?:next time|later|the future))?[.!]*$"
    ))
    .unwrap()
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
        let task = TEACH.replace(said.trim(), "");
        Doing {
            taught: task.len() < said.trim().len(),
            said: instant::plain(&task),
            app: app.into(),
            title: title.into(),
            had: None,
            steps: vec![],
            mixed: false,
        }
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

/// The task and its steps in general words: what was typed becomes a blank.
/// None when doing the same again would not do what the user asks for.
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
            let same = |t: &str| t.eq_ignore_ascii_case(&words);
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
                Some(t) => l.replace(&t, BLANK),
                // A result that is called just what was looked for.
                None if l.eq_ignore_ascii_case(&result) => format!("press \"{BLANK}\""),
                None => l.to_string(),
            };
            let steps: Vec<String> = lines.iter().map(blank).collect();
            // A result with more to its name is not there next time.
            if steps.iter().any(|l| l.to_lowercase().contains(&words.to_lowercase())) {
                return None;
            }
            (format!("{}{BLANK}{}", &said[..start], &said[end..]), steps)
        }
    };
    if (!taught && DEPENDS.is_match(&task)) || task.chars().count() > LONGEST_TASK {
        return None;
    }
    let steps = steps.join("\n");
    // It must give back just what was done.
    let again = instant::lines_for(said, &task, &steps)?;
    let same = again.len() == lines.len() && again.iter().zip(lines).all(|(a, b)| a.eq_ignore_ascii_case(b));
    same.then_some((task, steps))
}

/// What the saved steps would do for this request.
fn saved(said: &str, learned: &str) -> Option<Plan> {
    instant::plan(said, learned).filter(|p| matches!(p, Plan::Lines(_)))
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
    /// The request before this one, for "remember how you did that".
    before: String,
}

impl Practice {
    pub fn open() -> Practice {
        Practice {
            file: config::path().map(|p| p.with_file_name("practice.json")),
            last: None,
            before: String::new(),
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
    pub fn hint(&self, memory: &Memory, doing: &mut Doing) -> String {
        if doing.said.is_empty() {
            doing.said = self.before.clone();
            doing.mixed = true;
        }
        doing.had = saved(&doing.said, &memory.recall(&doing.app, &doing.title));
        let name = name(memory, &doing.app, &doing.title);
        let mut all = self.read().into_iter().filter(|o| Some(&o.app) == name.as_ref());
        let lines = all.find_map(|o| instant::lines_for(&doing.said, &o.task, &o.steps));
        let mut hint = lines.map_or(String::new(), |l| {
            format!("\nThese steps worked for this request last time:\n{}\n", l.join("\n"))
        });
        if doing.taught && !doing.said.is_empty() {
            hint += &format!(
                "\nThe user wants this to run without you next time. Use controls by name or keys, not coordinates. When it works, `learn` \
                 only the steps that were needed, under exactly this task name, or the user's words will not find it: {}\n\
                 If you typed something the user said, put {BLANK} in its place, in the name and in the steps.\n",
                doing.said
            );
        }
        hint
    }

    /// The user takes back what was done last.
    pub fn is_wrong(&mut self, said: &str) {
        if let Some(last) = self.last.take().filter(|_| WRONG.is_match(said.trim())) {
            let mut all = self.read();
            all.retain(|o| *o != last);
            self.write(&all);
        }
    }

    /// The request is done. What to tell the user about the next time.
    pub fn done(&mut self, memory: &Memory, doing: Doing) -> Option<&'static str> {
        self.last = None;
        self.before.clone_from(&doing.said);
        let learned = memory.recall(&doing.app, &doing.title);
        // The AI can have saved it already, with the steps it did not need left out.
        let now = saved(&doing.said, &learned);
        let new = now.is_some() && now != doing.had;
        let known = instant::known(&doing.said, &learned);
        if new || (!doing.mixed && self.keep(memory, &doing, known)) {
            return Some("Next time this needs no AI.");
        }
        doing
            .taught
            .then_some("I could not save this as steps that run without an AI.")
    }

    /// True: it is a task now.
    fn keep(&mut self, memory: &Memory, doing: &Doing, known: Option<String>) -> bool {
        let Some((task, steps)) = pattern(&doing.said, &doing.steps, doing.taught) else {
            return false;
        };
        let Some(app) = name(memory, &doing.app, &doing.title) else {
            return false;
        };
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
        let memory = Memory {
            skills: Some(dir.join("skills")),
            notes: None,
        };
        let mut p = Practice {
            file: Some(dir.join("practice.json")),
            last: None,
            before: String::new(),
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
        p.is_wrong("No, not there");
        assert!(!ask(&mut p, "search for tides", &tides), "taken back");
        p.is_wrong("great");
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
        let did = ["press \"Sam\"", "type \"Message\" \"hello\""];
        let (task, lines) = pattern("text hello to Sam", &steps(&did), false).unwrap();
        assert_eq!(task, "text <words> to Sam");
        assert_eq!(lines, "press \"Sam\"\ntype \"Message\" \"<words>\"");
        let did = ["fill \"Find\" \"dark waters\"", "press \"Dark Waters\""];
        let (_, lines) = pattern("play Dark Waters", &steps(&did), false).unwrap();
        assert!(lines.ends_with("press \"<words>\""), "{lines}");
        assert_eq!(pattern("scat the cat", &steps(&["type \"T\" \"scat\""]), false), None);
    }

    #[test]
    fn taught_once_runs_in_the_users_own_words() {
        let dir = std::env::temp_dir().join(format!("spacelaunch-taught-{}", std::process::id()));
        let memory = Memory {
            skills: Some(dir.join("skills")),
            notes: None,
        };
        let mut p = Practice {
            file: Some(dir.join("practice.json")),
            last: None,
            before: String::new(),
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

        for said in [
            "write a note and save it",
            "remember the milk",
            "how did you learn that song",
        ] {
            assert!(!Doing::new(said, "a", "").taught, "{said}");
        }
    }
}
