//! What the user wants done again and again: "every weekday at 9, start claude in
//! web to run the tests". It is kept in the settings, so it outlasts the orb.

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
    pub who: String,
    pub folder: PathBuf,
    pub task: String,
    #[serde(default)]
    pub terminal: bool,
    /// The last day that is settled, as `year-month-day`.
    #[serde(default)]
    done: String,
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
        r"^(?:every|each) ((?:(?:mon|tues|wednes|thurs|fri|satur|sun)days?(?:,? and |, | )?)+|day|weekday|weekend|morning|evening|afternoon|night)",
        r"( morning| afternoon| evening| night)?(?: at (noon|midnight|\S+(?: (?:a\.?m\b\.?|p\.?m\b\.?|o'?clock))?))?",
        r"[,:.\u{2026}]*(?:\s+(?:then )?(\S.*))?$"
    ))
});
static CLOCK: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"^(\d{1,2}|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve)(?:[:.](\d{2}))?\s?(a\.?m\.?|p\.?m\.?|o'?clock)?[,:.]*$",
    )
});

fn re(pattern: &str) -> Regex {
    Regex::new(&format!("(?i){pattern}")).expect("a pattern of ours")
}

/// When, and the words after it. None in the first: the time is missing or not clear.
pub fn heard(said: &str) -> Option<(Option<Times>, &str)> {
    let c = EVERY.captures(said)?;
    let part = c.get(2).map_or(&c[1], |p| p.as_str()).trim().to_lowercase();
    let minute = c.get(3).and_then(|at| minute(at.as_str(), &part));
    let named = c[1].to_lowercase();
    let mut days = [true; 7];
    match named.as_str() {
        "weekday" => days[5..].fill(false),
        "weekend" => days[..5].fill(false),
        "day" | "morning" | "afternoon" | "evening" | "night" => {}
        some => days = DAYS.map(|d| some.contains(d)),
    }
    let rest = c.get(4).map_or("", |r| r.as_str());
    Some((minute.map(|minute| Times { days, minute }), rest))
}

/// "9", "nine", "9:30", "9.30 pm", "noon". An "evening at 9" is at 21:00.
fn minute(said: &str, part: &str) -> Option<u16> {
    match said.to_lowercase().trim_end_matches([',', '.', ':']) {
        "noon" => return Some(12 * 60),
        "midnight" => return Some(0),
        _ => {}
    }
    let c = CLOCK.captures(said)?;
    let words = "one two three four five six seven eight nine ten eleven twelve";
    let hour = c[1].parse().ok().or_else(|| {
        let at = words.split(' ').position(|w| c[1].eq_ignore_ascii_case(w))?;
        u16::try_from(at + 1).ok()
    })?;
    let minutes: u16 = c.get(2).map_or(Some(0), |m| m.as_str().parse().ok())?;
    let half = c.get(3).map(|h| h.as_str().to_lowercase());
    let hour = match half.as_deref().and_then(|h| h.chars().next()) {
        Some('a' | 'p') if !(1..=12).contains(&hour) => return None,
        Some('a') => hour % 12,
        Some('p') => hour % 12 + 12,
        _ if matches!(part, "afternoon" | "evening" | "night") && (1..12).contains(&hour) => {
            // "Every night at 2" is after midnight.
            hour + if part == "night" && hour < 6 { 0 } else { 12 }
        }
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
        let times = heard(&said).and_then(|(times, _)| times);
        times.ok_or(format!("{said:?} is no time like \"every weekday at 9:00\""))
    }
}

/// The entries in the settings.
pub fn read(v: &Value) -> Result<Vec<Entry>, String> {
    match v {
        Value::Null => Ok(vec![]),
        v => serde_json::from_value(v.clone()).map_err(|e| format!("{KEY:?}: {e}")),
    }
}

fn write(all: &[Entry]) -> Result<(), String> {
    let all = serde_json::to_value(all).map_err(|e| e.to_string())?;
    config::change(|v| v[KEY] = all)
}

pub fn add(times: Times, who: &str, folder: PathBuf, task: &str, terminal: bool) -> Result<(), String> {
    let mut all = config::load()?.repeat;
    if all.len() >= MOST {
        return Err(format!(
            "{MOST} things repeat already. Say \"forget what repeats\" first."
        ));
    }
    let now = crate::platform::clock();
    // Today's time can be over; then it starts another day.
    let done = if now.minute >= times.minute {
        now.day
    } else {
        String::new()
    };
    all.push(Entry {
        when: times,
        who: who.into(),
        folder,
        task: task.into(),
        terminal,
        done,
    });
    write(&all)
}

/// How many there were.
pub fn clear() -> Result<usize, String> {
    let n = config::load()?.repeat.len();
    if n > 0 {
        write(&[])?;
    }
    Ok(n)
}

/// The next one whose time has come today. It counts as done before it begins, so
/// it never runs twice.
pub fn take_due(all: &[Entry], now: &Now) -> Result<Option<Entry>, String> {
    let mut all = all.to_vec();
    let Some(entry) = first_due(&mut all, now) else {
        return Ok(None);
    };
    write(&all)?;
    Ok(Some(entry))
}

fn first_due(all: &mut [Entry], now: &Now) -> Option<Entry> {
    let is_due = |e: &&mut Entry| e.when.days[now.weekday] && e.when.minute <= now.minute && e.done != now.day;
    let entry = all.iter_mut().filter(is_due).min_by_key(|e| e.when.minute)?;
    entry.done.clone_from(&now.day);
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
        ] {
            let said = format!("{said} {start}");
            let (times, rest) = heard(&said).unwrap_or_else(|| panic!("{said}"));
            assert_eq!(times.map(|t| t.to_string()).as_deref(), Some(want), "{said}: {rest}");
            assert_eq!(rest, start, "{said}");
            let kept = Times::try_from(want.to_string()).unwrap();
            assert_eq!(Some(kept), times, "it reads what it wrote");
        }
        for unclear in [
            "every morning",
            "every day at 25",
            "every day at 13 pm",
            "every day at 9:75",
        ] {
            let said = format!("{unclear}, {start}");
            assert_eq!(heard(&said).map(|(t, _)| t), Some(None), "{said}");
        }
        for other in ["everyone at 9 start", "every file in the folder", "at 9 every day"] {
            assert_eq!(heard(other), None, "{other}");
        }
    }

    #[test]
    fn each_day_once_and_late_rather_than_never() {
        let at = |day: &str, weekday, hour: u16| Now {
            day: day.into(),
            weekday,
            minute: hour * 60,
        };
        let times = heard("every weekday at 9").unwrap().0.unwrap();
        let mut all = [Entry {
            when: times,
            who: "claude".into(),
            folder: "web".into(),
            task: "t".into(),
            terminal: false,
            done: String::new(),
        }];
        assert_eq!(first_due(&mut all, &at("2026-12-28", 0, 8)), None);
        // The computer slept until 11.
        assert!(first_due(&mut all, &at("2026-12-28", 0, 11)).is_some());
        assert_eq!(first_due(&mut all, &at("2026-12-28", 0, 12)), None, "once a day");
        assert_eq!(first_due(&mut all, &at("2026-12-29", 1, 8)), None, "not yesterday's");
        assert!(first_due(&mut all, &at("2026-12-29", 1, 9)).is_some());
        assert_eq!(first_due(&mut all, &at("2027-01-02", 5, 10)), None, "a Saturday");
    }
}
