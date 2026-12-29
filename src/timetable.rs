//! What the user wants done again and again: "every weekday at 9, start claude in
//! web to run the tests". It is kept in the settings, so it outlasts the orb.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config;

/// Its place in the settings.
pub const KEY: &str = "repeat";

const DAYS: [&str; 7] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];
const MOST: usize = 20;

/// Days of the week, Monday first, and minutes since midnight.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct Times {
    days: [bool; 7],
    minute: u16,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub when: Times,
    /// The AI to start, and where.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub who: String,
    #[serde(default, skip_serializing_if = "is_none")]
    pub folder: PathBuf,
    /// Or the app to do it in, by the steps learned for it and without an AI.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// The title of its window then.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    pub task: String,
    #[serde(default)]
    pub terminal: bool,
}

fn is_none(folder: &std::path::Path) -> bool {
    folder.as_os_str().is_empty()
}

/// The window that is still the one with this title. In a browser "Inbox (3)" is "Inbox (12)".
pub fn same_window<'a>(all: &'a [(isize, String)], title: &str, is_browser: bool) -> Option<&'a (isize, String)> {
    let bare = |t: &str| COUNT.replace_all(t, "").trim().to_lowercase();
    let same = all.iter().find(|(_, t)| t == title);
    same.or_else(|| all.iter().find(|(_, t)| is_browser && bare(t) == bare(title)))
}

/// The clock on the wall, where the user is.
pub struct Now {
    pub day: String,
    /// 0 is Monday.
    pub weekday: usize,
    pub minute: u16,
}

/// The days, the part of the day, the time, and what to do then.
static EVERY: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"^(?:every|each) (monday (?:to|through) friday|(?:(?:mon|tues|wednes|thurs|fri|satur|sun)days?(?:,? and |, | )?)+|day|weekday|weekend|morning|evening|afternoon|night)",
        r"( morning| afternoon| evening| night)?,?(?: at (noon|midnight|(?:\d{1,2}|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve)",
        r"(?:[:.-]\d{2}|[ -](?:ten|fifteen|twenty|thirty|forty[ -]five|forty|fifty))?",
        r"(?:\s?(?:[ap]\.?m\b\.?|o['\u{2019}]?clock))?)(?: (?:in the |at )(morning|afternoon|evening|night))?)?",
        // The speech model sometimes joins the time to the next word: "at nine-start".
        r"[,:.\u{2026}]*(?:(?:\s+|-)(?:then )?(\S.*))?$"
    ))
});
/// What the speech model writes for "every weekday at nine" with some voices.
static MISHEARD: LazyLock<Regex> = LazyLock::new(|| re(r"^every week they (?:add|at) (.+)$"));
static ORDER: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"^(?:start|launch|run|open|stop|close|ask|tell|use|have|get|let|refresh|update|check|send|make|write|play|show)\b",
    )
});
/// "9-10" is a range, "9-30" a time.
static RANGE: LazyLock<Regex> = LazyLock::new(|| re(r"^[a-z0-9]+-(?:0\d|1[0-46-9]|2[0-4]|ten|twenty)"));
/// How many are unread.
static COUNT: LazyLock<Regex> = LazyLock::new(|| re(r"\s*\(\d[\d.,]*\+?\)"));
static CLOCK: LazyLock<Regex> = LazyLock::new(|| {
    re(r"^([a-z]+|\d{1,2})(?:[:. -](\d{2}|(?:ten|fif|twen|thir|for)\S*(?: five)?))?(?:\s?([ap])\.?m\.?|\s?o\S*clock)?$")
});

fn re(pattern: &str) -> Regex {
    Regex::new(&format!("(?i){pattern}")).expect("a pattern of ours")
}

/// When, and the words after it. None in the first: the time is missing or not clear.
pub fn heard(said: &str) -> Option<(Option<Times>, &str)> {
    if let Some(c) = MISHEARD.captures(said) {
        let meant = format!("every weekday at {}", &c[1]);
        let (times, rest) = heard(&meant)?;
        // "Every week they add nine new products" is about something else.
        let is_order = rest.is_empty() || ORDER.is_match(rest);
        return times
            .filter(|_| is_order)
            .map(|t| (Some(t), &said[said.len() - rest.len()..]));
    }
    let c = EVERY.captures(said)?;
    let part = c
        .get(4)
        .or(c.get(2))
        .map_or(&c[1], |p| p.as_str())
        .trim()
        .to_lowercase();
    let named = c[1].to_lowercase();
    let is_any_day = ["day", "evening", "night"].contains(&named.as_str());
    let minute = c
        .get(3)
        .and_then(|at| minute(at.as_str(), &part))
        // "Monday night at 1" is on Tuesday.
        .filter(|m| is_any_day || *m >= 6 * 60 || !["evening", "night"].contains(&part.as_str()));
    let mut days = [true; 7];
    match named.as_str() {
        "weekday" => days[5..].fill(false),
        "weekend" => days[..5].fill(false),
        "day" | "morning" | "afternoon" | "evening" | "night" => {}
        some if some.contains(" to ") || some.contains(" through ") => days[5..].fill(false),
        some => days = DAYS.map(|d| some.contains(d)),
    }
    let rest = c.get(5).map_or("", |r| r.as_str());
    Some((minute.map(|minute| Times { days, minute }), rest))
}

/// "9", "nine thirty", "9.30 pm", "noon". An "evening at 9" is at 21:00.
fn minute(said: &str, part: &str) -> Option<u16> {
    let said = said.to_lowercase();
    match said.as_str() {
        "noon" => return Some(12 * 60),
        "midnight" => return Some(0),
        range if RANGE.is_match(range) => return None,
        _ => {}
    }
    let c = CLOCK.captures(&said)?;
    let number = |word: &str| {
        const WORDS: [(&str, u16); 19] = [
            ("one", 1),
            ("two", 2),
            ("three", 3),
            ("four", 4),
            ("five", 5),
            ("six", 6),
            ("seven", 7),
            ("eight", 8),
            ("nine", 9),
            ("ten", 10),
            ("eleven", 11),
            ("twelve", 12),
            ("fifteen", 15),
            ("twenty", 20),
            ("thirty", 30),
            ("forty", 40),
            ("forty five", 45),
            ("forty-five", 45),
            ("fifty", 50),
        ];
        let named = WORDS.iter().find(|(w, _)| *w == word).map(|(_, n)| *n);
        named.or_else(|| word.parse().ok())
    };
    let hour = number(&c[1])?;
    let minutes = c.get(2).map_or(Some(0), |m| number(m.as_str()))?;
    let hour = match (c.get(3).map(|h| h.as_str()), part) {
        (Some(_), _) if !(1..=12).contains(&hour) => return None,
        (Some("a"), _) => hour % 12,
        (Some(_), _) => hour % 12 + 12,
        // Midnight, and "every night at 2" is after it.
        (_, "evening" | "night" | "morning") if hour == 12 => 0,
        (_, "evening") if hour < 4 => return None,
        (_, "night") if hour < 6 => hour,
        (_, "afternoon" | "evening" | "night") if (1..12).contains(&hour) => hour + 12,
        _ => hour,
    };
    (hour < 24 && minutes < 60).then_some(hour * 60 + minutes)
}

impl std::fmt::Display for Times {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let named = || {
            let some = DAYS.iter().zip(self.days).filter(|(_, on)| *on);
            let some = some.map(|(d, _)| d[..1].to_uppercase() + &d[1..]);
            some.collect::<Vec<_>>().join(" and ")
        };
        let days = match self.days {
            [true, true, true, true, true, true, true] => "day".into(),
            [true, true, true, true, true, false, false] => "weekday".into(),
            _ => named(),
        };
        write!(f, "Every {days} at {}:{:02}", self.minute / 60, self.minute % 60)
    }
}

impl From<Times> for String {
    fn from(t: Times) -> String {
        t.to_string()
    }
}

impl TryFrom<String> for Times {
    type Error = String;

    fn try_from(said: String) -> Result<Times, String> {
        // "except Monday" must not be lost.
        let times = heard(&said).filter(|(_, rest)| rest.is_empty());
        times
            .and_then(|(times, _)| times)
            .ok_or(format!("{said:?} is no time like \"every weekday at 9:00\""))
    }
}

/// The entries in the settings.
pub fn read(v: &Value) -> Result<Vec<Entry>, String> {
    let all: Vec<Entry> = match v {
        Value::Null => vec![],
        v => serde_json::from_value(v.clone()).map_err(|e| format!("{KEY:?}: {e}"))?,
    };
    if all.iter().any(|e| e.task.trim().is_empty()) {
        return Err(format!("{KEY:?}: every entry needs a \"task\""));
    }
    let is_session = |e: &Entry| !e.who.is_empty() && !is_none(&e.folder);
    match all.iter().all(|e| match &e.app {
        Some(app) => !app.trim().is_empty() && e.who.is_empty() && is_none(&e.folder),
        None => is_session(e),
    }) {
        true => Ok(all),
        false => Err(format!(
            "{KEY:?}: every entry needs a \"who\" and a \"folder\", or an \"app\""
        )),
    }
}

/// The last day each entry is settled for, as `year-month-day`. It has a file of its
/// own: the AI behind the orb starts anew when the settings change.
type Done = HashMap<String, String>;

impl Entry {
    /// The quotes keep the parts apart.
    fn name(&self) -> String {
        let when = self.when.to_string();
        if let Some(app) = &self.app {
            return format!("{:?}", (when, app, &self.title, &self.task));
        }
        format!("{:?}", (when, &self.who, &self.folder, &self.task, self.terminal))
    }
}

fn done_file() -> Result<PathBuf, String> {
    let settings = config::path().ok_or("no settings folder")?;
    Ok(config::beside(&settings, "repeated"))
}

fn read_done() -> Result<Done, String> {
    let file = done_file()?;
    match std::fs::read_to_string(&file) {
        Ok(text) => serde_json::from_str(&text)
            .map_err(|e| format!("{}: {e}. \"Forget what repeats\" lets you begin again.", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Done::new()),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

fn write_done(done: &Done) -> Result<(), String> {
    let file = done_file()?;
    let text = serde_json::to_string_pretty(done).map_err(|e| e.to_string())?;
    let new = config::beside(&file, "new");
    crate::link::write_private(&new, &text)
        .and_then(|()| std::fs::rename(&new, &file))
        .map_err(|e| format!("{}: {e}", file.display()))
}

pub fn add(new: Entry) -> Result<(), String> {
    let _one = config::lock(&done_file()?)?;
    let all = config::load()?.repeat;
    if all.contains(&new) {
        return Err("That repeats already.".into());
    }
    if all.len() >= MOST {
        return Err(format!(
            "{MOST} things repeat already. Say \"forget what repeats\" first."
        ));
    }
    let (now, mut done) = (crate::platform::clock(), read_done()?);
    // Today's time can be over; then it starts another day.
    match now.minute >= new.when.minute {
        true => done.insert(new.name(), now.day),
        false => done.remove(&new.name()),
    };
    write_done(&done)?;
    let new = serde_json::to_value(new).map_err(|e| e.to_string())?;
    config::change(|v| match v[KEY].as_array_mut() {
        Some(all) => all.push(new),
        None => v[KEY] = Value::Array(vec![new]),
    })
}

/// This one repeats no more.
pub fn remove(e: &Entry) -> Result<(), String> {
    let _one = config::lock(&done_file()?)?;
    config::change(|v| {
        if let Some(all) = v[KEY].as_array_mut() {
            all.retain(|v| !serde_json::from_value::<Entry>(v.clone()).is_ok_and(|one| one == *e));
        }
    })
}

/// How many there were.
pub fn clear() -> Result<usize, String> {
    let _one = config::lock(&done_file()?)?;
    let n = config::load()?.repeat.len();
    if n > 0 {
        config::change(|v| {
            v.as_object_mut().map(|v| v.remove(KEY));
        })?;
    }
    // Also the way out when it is damaged.
    match std::fs::remove_file(done_file()?) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(n),
    }
}

/// The next one whose time has come today. It counts as done before it begins, so
/// it never runs twice. Sessions only while a folder is allowed.
pub fn take_due(now: &Now) -> Result<Option<Entry>, String> {
    let may = |c: &config::Config, e: &Entry| e.app.is_some() || !c.projects.is_empty();
    let settings = config::load()?;
    if !settings.repeat.iter().any(|e| may(&settings, e)) {
        return Ok(None);
    }
    let _one = config::lock(&done_file()?)?;
    let settings = config::load()?;
    let all = &settings.repeat;
    let mut done = read_done()?;
    let Some(entry) = first_due(all, |e| may(&settings, e), &mut done, now) else {
        return Ok(None);
    };
    done.retain(|name, _| all.iter().any(|e| e.name() == *name));
    write_done(&done)?;
    Ok(Some(entry))
}

fn first_due(all: &[Entry], may: impl Fn(&Entry) -> bool, done: &mut Done, now: &Now) -> Option<Entry> {
    let is_due =
        |e: &&Entry| e.when.days[now.weekday] && e.when.minute <= now.minute && done.get(&e.name()) != Some(&now.day);
    let entry = all
        .iter()
        .filter(|e| may(e))
        .filter(is_due)
        .min_by_key(|e| e.when.minute)?;
    done.insert(entry.name(), now.day.clone());
    Some(entry.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hears_days_and_times() {
        let start = "start claude in web to run the tests";
        for (said, want) in [
            ("every morning at 9", "Every day at 9:00"),
            ("Every weekday at nine o'clock,", "Every weekday at 9:00"),
            ("every day at 9:30 p.m.", "Every day at 21:30"),
            ("every evening at 8", "Every day at 20:00"),
            ("each night at 2 am", "Every day at 2:00"),
            ("every night at 11.15", "Every day at 23:15"),
            (
                "every Monday and Thursday at 12 am",
                "Every Monday and Thursday at 0:00",
            ),
            ("every friday afternoon at 4, then", "Every Friday at 16:00"),
            ("every weekend at noon", "Every Saturday and Sunday at 12:00"),
            ("every weekday at nine thirty", "Every weekday at 9:30"),
            ("every weekday, at seven forty-five pm,", "Every weekday at 19:45"),
            ("every Monday to Friday at 9 in the morning,", "Every weekday at 9:00"),
            ("every day at 6 in the evening", "Every day at 18:00"),
            ("every night at 12", "Every day at 0:00"),
            ("every day at nine forty five pm", "Every day at 21:45"),
            ("every day at 12 in the morning", "Every day at 0:00"),
            ("every Friday night at 11", "Every Friday at 23:00"),
            ("every evening at 12", "Every day at 0:00"),
            ("every afternoon at 12", "Every day at 12:00"),
            ("every day at 9\u{2026}", "Every day at 9:00"),
        ] {
            let said = format!("{said} {start}");
            let (times, rest) = heard(&said).unwrap_or_else(|| panic!("{said}"));
            assert_eq!(times.map(|t| t.to_string()).as_deref(), Some(want), "{said}: {rest}");
            assert_eq!(rest, start, "{said}");
            let kept = Times::try_from(want.to_string()).unwrap();
            assert_eq!(Some(kept), times, "it reads what it wrote");
            assert!(Times::try_from(format!("{want} except Monday")).is_err());
        }
        for unclear in [
            "every morning",
            "every day at 25",
            "every day at 13 pm",
            "every evening at 1",
            "every Monday night at 12",
            "every Friday night at 2",
            "every day at 9:75",
            "every day at 9-17",
            "every weekday at nine-ten",
            "every weekday at 9-10am",
        ] {
            let said = format!("{unclear}, {start}");
            assert!(heard(&said).is_none_or(|(t, _)| t.is_none()), "{said}");
        }
        // As the speech model wrote it, from a computer voice.
        let (times, rest) = heard("Every weekday at nine-start Claude in web to run the tests.").unwrap();
        assert_eq!(times.map(|t| t.to_string()).as_deref(), Some("Every weekday at 9:00"));
        assert_eq!(rest, "start Claude in web to run the tests.");
        for (at, time) in [
            ("nine-thirty", "9:30"),
            ("9-30", "9:30"),
            ("nine-fifteen,", "9:15"),
            ("7-45 pm", "19:45"),
            ("9.30", "9:30"),
        ] {
            for day in ["weekday at", "week they add"] {
                let said = format!("Every {day} {at} start Claude in web.");
                let (times, rest) = heard(&said).unwrap();
                assert_eq!(times.unwrap().to_string(), format!("Every weekday at {time}"), "{said}");
                assert_eq!(rest, "start Claude in web.", "{said}");
            }
        }
        let (times, rest) = heard("every day add 10 rows to the sheet").unwrap();
        assert!(times.is_none() && rest == "add 10 rows to the sheet", "{rest}");
        let (times, _) = heard("every Friday add two hours to my timesheet").unwrap();
        assert!(times.is_none());
        assert_eq!(
            heard("every week they add nine new products, make a chart of that"),
            None
        );
        for other in ["everyone at 9 start", "every file in the folder", "at 9 every day"] {
            assert_eq!(heard(other), None, "{other}");
        }
    }

    #[test]
    fn an_entry_is_for_a_session_or_for_an_app() {
        let read = |e: &str| read(&serde_json::from_str(&format!("[{{\"when\":\"every day at 9\",{e}}}]")).unwrap());
        let app = read(r#""app":"explorer","task":"refresh my report""#).unwrap();
        assert_eq!(app[0].app.as_deref(), Some("explorer"));
        let kept = serde_json::to_value(&app).unwrap();
        assert_eq!(super::read(&kept).unwrap(), app, "it reads what it wrote");
        assert!(read(r#""who":"claude","folder":"web","task":"t""#).is_ok());
        for bad in [
            r#""task":"t""#,
            r#""who":"claude","task":"t""#,
            r#""who":"claude","folder":"web","app":"explorer","task":"t""#,
            r#""app":" ","task":"t""#,
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn repeats_in_the_window_it_was_said_in() {
        let same = |titles: &[&str], title: &str, is_browser| {
            let all: Vec<_> = (1..).zip(titles.iter().map(|t| t.to_string())).collect();
            same_window(&all, title, is_browser).map(|(n, _)| *n)
        };
        let two = ["News - Google Chrome", "Inbox (12) - Google Chrome"];
        assert_eq!(same(&two, "Inbox (3) - Google Chrome", true), Some(2));
        assert_eq!(same(&two, "Inbox - Google Chrome", true), Some(2));
        assert_eq!(same(&two, "Orders - Google Chrome", true), None);
        assert_eq!(
            same(&["Home (1)", "Home (2)"], "Home (2)", true),
            Some(2),
            "just that one first"
        );
        assert_eq!(
            same(&["Report (1).xlsx"], "Report (2).xlsx", false),
            None,
            "another file"
        );
        assert_eq!(same(&["Invoices.xlsx"], "Report.xlsx", false), None, "its only window");
    }

    #[test]
    fn each_day_once_and_late_rather_than_never() {
        let at = |day: &str, weekday, hour: u16| Now {
            day: day.into(),
            weekday,
            minute: hour * 60,
        };
        let times = heard("every weekday at 9").unwrap().0.unwrap();
        let all = [Entry {
            when: times,
            who: "claude".into(),
            folder: "web".into(),
            app: None,
            title: String::new(),
            task: "t".into(),
            terminal: false,
        }];
        let mut done = Done::new();
        let mut due = |now: Now| first_due(&all, |_| true, &mut done, &now).is_some();
        assert!(!due(at("2026-12-28", 0, 8)));
        assert!(due(at("2026-12-28", 0, 11)), "the computer slept until then");
        assert!(!due(at("2026-12-28", 0, 12)), "once a day");
        assert!(!due(at("2026-12-29", 1, 8)), "not yesterday's");
        assert!(due(at("2026-12-29", 1, 9)));
        assert!(!due(at("2027-01-02", 5, 10)), "a Saturday");
        assert!(first_due(&all, |e| e.app.is_some(), &mut Done::new(), &at("2026-12-29", 1, 9)).is_none());
    }
}
