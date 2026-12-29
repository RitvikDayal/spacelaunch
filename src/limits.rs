//! How much of the plan is left, from what the AIs' own apps last said about it.
//! It asks nobody, so it costs nothing.

use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config;
use crate::crew;

/// Codex says it after each answer, near the end of a session's file.
const TAIL: u64 = 256 * 1024;
/// A session that was opened and never used says nothing.
const FILES: usize = 5;

/// One limit: this much of these minutes is used until then.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Limit {
    minutes: u64,
    percent: f64,
    resets: u64,
}

/// The limits, and when they were true.
#[derive(Debug, Deserialize, PartialEq, Serialize)]
struct Seen {
    at: u64,
    limits: Vec<Limit>,
}

static ASKS: LazyLock<Regex> = LazyLock::new(|| {
    // Any other word is about something else: "my disk quota", "the sales quota".
    let ai = r"(?:(?:claude(?: code)?|codex|chatgpt|ai|usage) )?";
    let words = format!(
        concat!(
            r"(?i)^(?:how much (?:of )?(?:my |the )?{ai}(?:quota|usage|plan)",
            r"(?: do i(?: still)? have(?: left)?|(?: is)?(?: still)? left)(?: (?:for|of|in) (?:claude(?: code)?|codex|chatgpt))?",
            r"|how much (?:claude(?: code)?|codex|chatgpt) (?:do i(?: still)? have|is)(?: still)? left",
            r"|(?:what(?:['\u{{2019}}]s| is| are)|show(?: me)?|check) (?:my |the )?{ai}(?:quota|usage limits?)",
            r"|which ai (?:still )?has (?:the most |any )?(?:quota|usage)(?: still)? left)(?: now)?\??$",
        ),
        ai = ai
    );
    Regex::new(&words).expect("a pattern of ours")
});

/// "How much quota is left?"
pub fn is_asked(said: &str) -> bool {
    ASKS.is_match(&crate::instant::plain(said))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn file() -> Option<PathBuf> {
    Some(config::beside(&config::path()?, "limits"))
}

/// Keep what Claude Code says about its limits; it does so with every request.
pub fn keep(line: &str) {
    if let Some(limits) = claude(line)
        && let Some(file) = file()
        && let Ok(text) = serde_json::to_string(&Seen { at: now(), limits })
    {
        // Lost, it comes again with the next request.
        let _ = crate::link::write_private(&file, &text);
    }
}

fn claude(line: &str) -> Option<Vec<Limit>> {
    if !line.starts_with(r#"{"type":"rate_limit_event""#) {
        return None;
    }
    let m: Value = serde_json::from_str(line).ok()?;
    let windows = &m["rate_limit_info"]["unifiedWindows"];
    let one = |name: &str, minutes| {
        let w = &windows[name];
        Some(Limit {
            minutes,
            // 0.55 is a little more than that as a number.
            percent: (w["utilization"].as_f64()? * 1000.0).round() / 10.0,
            resets: w["resetsAt"].as_u64()?,
        })
    };
    let all: Vec<_> = [one("five_hour", 5 * 60), one("seven_day", 7 * 24 * 60)]
        .into_iter()
        .flatten()
        .collect();
    (!all.is_empty()).then_some(all)
}

/// What a line of a Codex session says, with its own time: the text sorts by it.
fn codex(line: &str) -> Option<(String, Vec<Limit>)> {
    let m: Value = serde_json::from_str(line).ok()?;
    let limits = &m["payload"]["rate_limits"];
    // Some models have a limit of their own.
    if limits["limit_id"].as_str().is_some_and(|id| id != "codex") {
        return None;
    }
    let one = |name: &str| {
        let w = &limits[name];
        Some(Limit {
            minutes: w["window_minutes"].as_u64()?,
            percent: w["used_percent"].as_f64()?,
            resets: w["resets_at"].as_u64()?,
        })
    };
    let all: Vec<_> = [one("primary"), one("secondary")].into_iter().flatten().collect();
    (!all.is_empty()).then_some((m["timestamp"].as_str()?.into(), all))
}

fn sessions() -> Option<PathBuf> {
    let home = std::env::var_os("CODEX_HOME").map(PathBuf::from);
    Some(
        home.or_else(|| Some(std::env::home_dir()?.join(".codex")))?
            .join("sessions"),
    )
}

/// What was said last in the newest Codex sessions, one folder a day.
/// shortcut: an old session that goes on after five newer ones is missed; sort
/// by the time of the last change when someone works like that.
fn codex_seen(sessions: PathBuf) -> Option<Seen> {
    let mut newest = vec![sessions];
    for _ in 0..4 {
        let inside = newest.iter().flat_map(|d| {
            let mut all: Vec<_> = std::fs::read_dir(d)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .collect();
            all.sort();
            all.into_iter().rev().take(FILES)
        });
        newest = inside.take(FILES).collect();
    }
    let last = |path: &PathBuf| {
        let mut f = std::fs::File::open(path).ok()?;
        let from = f.metadata().ok()?.len().saturating_sub(TAIL);
        f.seek(SeekFrom::Start(from)).ok()?;
        let mut end = Vec::new();
        f.take(TAIL).read_to_end(&mut end).ok()?;
        let text = String::from_utf8_lossy(&end);
        text.lines()
            .rev()
            .filter(|l| l.contains("\"rate_limits\""))
            .find_map(codex)
    };
    let (at, limits) = newest.iter().filter_map(last).max_by(|a, b| a.0.cmp(&b.0))?;
    Some(Seen {
        at: seconds(&at)?,
        limits,
    })
}

/// "2026-12-27T08:26:03.172Z" in seconds since 1970.
fn seconds(at: &str) -> Option<u64> {
    let n = |r: std::ops::Range<usize>| at.get(r)?.parse::<u64>().ok();
    let (year, month, day) = (n(0..4)?, n(5..7)?, n(8..10)?);
    if year < 1970 || !(1..=12).contains(&month) || day == 0 {
        return None;
    }
    // The year begins in March, so the odd day comes last.
    let (y, m) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + day - 1;
    Some((days - 719_468) * 86_400 + n(11..13)? * 3600 + n(14..16)? * 60 + n(17..19)?)
}

/// The answer to "how much quota is left?"
pub fn answer() -> String {
    let claude = file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str::<Seen>(&t).ok());
    let now = now();
    let all = [("Claude", claude), ("Codex", sessions().and_then(codex_seen))];
    let known: Vec<_> = all
        .iter()
        .filter_map(|(name, s)| told(name, s.as_ref()?, now))
        .collect();
    match known.is_empty() {
        true => "I do not know. Claude says it when it answers me, and Codex when it answers anywhere on this computer, so ask one of them something first. Other AIs do not tell me.".into(),
        false => known.join("\n"),
    }
}

/// "3 days"; the hours are of no interest then.
fn length(minutes: u64) -> String {
    match minutes / (24 * 60) {
        0 | 1 => crew::length(minutes),
        days => format!("{days} days"),
    }
}

/// None: all of it began again since, and how much was used after that is not known.
fn told(name: &str, seen: &Seen, now: u64) -> Option<String> {
    let of = |l: &Limit| match l.minutes {
        10080 => "the week".into(),
        m => length(m),
    };
    if seen.limits.iter().all(|l| l.resets <= now) {
        return None;
    }
    let limits: Vec<_> = seen
        .limits
        .iter()
        .map(|l| match l.resets.saturating_sub(now) {
            0 => format!(
                "the {} began again since then, so that is not known",
                of(l).trim_start_matches("the ")
            ),
            s => format!(
                "{:.0}% of {}, full again in {}",
                (100.0 - l.percent).clamp(0.0, 100.0).floor(),
                of(l),
                length(s.div_ceil(60))
            ),
        })
        .collect();
    let age = now.saturating_sub(seen.at) / 60;
    let as_of = match age {
        0 | 1 => String::new(),
        _ => format!(" (as of {} ago)", length(age)),
    };
    Some(format!("{name} has left: {}{as_of}.", limits.join("; ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_question() {
        for yes in [
            "How much quota is left?",
            "how much of my plan is left",
            "How much Claude do I have left?",
            "how much Claude Code quota is left",
            "how much quota do I have",
            "how much quota is left for Codex",
            "which AI has quota left?",
            "What's my Claude usage limit?",
            "show me the usage limits",
        ] {
            assert!(is_asked(yes), "{yes}");
        }
        for no in [
            "how much is left",
            "what is my limit",
            "what is my disk quota",
            "how much data plan is left",
            "show me the sales quota",
            "show me the usage page",
            "what is the quota in cell B2",
        ] {
            assert!(!is_asked(no), "{no}");
        }
    }

    #[test]
    fn says_only_what_is_known() {
        let line = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","unifiedWindows":{"five_hour":{"utilization":0.55,"resetsAt":7200},"seven_day":{"utilization":0.231,"resetsAt":400000}}}}"#;
        let limits = claude(line).unwrap();
        let seen = Seen { at: 0, limits };
        let at = |now| told("Claude", &seen, now);
        let want = "Claude has left: 45% of 5 hours, full again in 1 hour and 59 minutes; 76% of the week, full again in 4 days.";
        assert_eq!(at(60).unwrap(), want);
        let want = "Claude has left: the 5 hours began again since then, so that is not known; 76% of the week, full again in 4 days (as of 2 hours ago).";
        assert_eq!(at(7200).unwrap(), want);
        assert_eq!(at(400_000), None, "all of it can be used up again");
        assert_eq!(claude(r#"{"type":"assistant"}"#), None);
    }

    #[test]
    fn finds_what_codex_said_last() {
        assert_eq!(seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(seconds("2026-12-27T08:26:03.172Z"), Some(1_798_359_963));
        assert_eq!(seconds("2028-03-01T00:00:00Z"), Some(1_835_481_600));
        assert_eq!(seconds("soon"), None);

        let home = std::env::temp_dir().join(format!("spacelaunch-limits-{}", std::process::id()));
        let day = |d: &str| home.join("2026").join("12").join(d);
        let line = |at: &str, id: &str, used: f64| {
            format!(
                r#"{{"timestamp":"2026-12-{at}Z","type":"event_msg","payload":{{"type":"token_count","rate_limits":{{"limit_id":"{id}","primary":{{"used_percent":{used:?},"window_minutes":10080,"resets_at":9}},"secondary":null}}}}}}"#
            )
        };
        let without = r#"{"timestamp":"2026-12-29T10:00:00Z","payload":{"rate_limits":null}}"#;
        std::fs::create_dir_all(day("27")).unwrap();
        std::fs::create_dir_all(day("28")).unwrap();
        // Begun earlier, and used last. Its end begins in the middle of a line.
        let long = format!(
            "{}\n{}\n{}\n{without}\n",
            "x".repeat(TAIL as usize),
            line("29T09:00:00", "codex", 40.0),
            line("29T09:30:00", "other", 0.0)
        );
        std::fs::write(day("27").join("a.jsonl"), long).unwrap();
        std::fs::write(day("28").join("b.jsonl"), line("28T09:00:00", "codex", 10.0)).unwrap();
        let seen = codex_seen(home.clone()).unwrap();
        assert_eq!(
            (seen.limits[0].percent, Some(seen.at)),
            (40.0, seconds("2026-12-29T09:00:00Z"))
        );
        std::fs::remove_file(day("27").join("a.jsonl")).unwrap();
        assert_eq!(codex_seen(home.clone()).unwrap().limits[0].percent, 10.0);
        std::fs::remove_file(day("28").join("b.jsonl")).unwrap();
        assert_eq!(codex_seen(home.clone()), None);
        for d in [
            day("27"),
            day("28"),
            home.join("2026").join("12"),
            home.join("2026"),
            home,
        ] {
            std::fs::remove_dir(d).unwrap();
        }
    }
}
