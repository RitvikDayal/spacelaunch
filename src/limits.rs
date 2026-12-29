//! How much of the plan is left, from what the AIs' own apps last said about it.
//! It asks nobody, so it costs nothing.

use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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
    let words = concat!(
        r"(?i)^(?:how much (?:of )?(?:my |the )?(?:\w+ )?(?:quota|usage|plan)(?: (?:do i have|is|have i))?(?: still)? left",
        r"|how much (?:claude|codex|chatgpt) (?:do i have|is) left",
        r"|(?:what(?:['\u{2019}]s| is| are)|show(?: me)?|check) (?:my |the )?(?:\w+ )?(?:quota|usage limits?)",
        r"|which ai (?:still )?has (?:the most |any )?(?:quota|usage)(?: still)? left)(?: now)?\??$",
    );
    Regex::new(words).expect("a pattern of ours")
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
            percent: w["utilization"].as_f64()? * 100.0,
            resets: w["resetsAt"].as_u64()?,
        })
    };
    let all: Vec<_> = [one("five_hour", 5 * 60), one("seven_day", 7 * 24 * 60)]
        .into_iter()
        .flatten()
        .collect();
    (!all.is_empty()).then_some(all)
}

fn codex(line: &str) -> Option<Vec<Limit>> {
    let m: Value = serde_json::from_str(line).ok()?;
    let limits = &m["payload"]["rate_limits"];
    let one = |name: &str| {
        let w = &limits[name];
        Some(Limit {
            minutes: w["window_minutes"].as_u64()?,
            percent: w["used_percent"].as_f64()?,
            resets: w["resets_at"].as_u64()?,
        })
    };
    let all: Vec<_> = [one("primary"), one("secondary")].into_iter().flatten().collect();
    (!all.is_empty()).then_some(all)
}

/// What the newest Codex sessions say.
fn codex_seen() -> Option<Seen> {
    let home = std::env::var_os("CODEX_HOME").map(PathBuf::from);
    let home = home.or_else(|| Some(std::env::home_dir()?.join(".codex")))?;
    // Year, month, day, and names that begin with the time: the last is the newest.
    let mut newest = vec![home.join("sessions")];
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
    newest.iter().find_map(|path| {
        let mut f = std::fs::File::open(path).ok()?;
        let about = f.metadata().ok()?;
        f.seek(SeekFrom::Start(about.len().saturating_sub(TAIL))).ok()?;
        let mut end = Vec::new();
        f.take(TAIL).read_to_end(&mut end).ok()?;
        let text = String::from_utf8_lossy(&end);
        let limits = text
            .lines()
            .rev()
            .filter(|l| l.contains("\"rate_limits\""))
            .find_map(codex)?;
        let at = about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs();
        Some(Seen { at, limits })
    })
}

/// The answer to "how much quota is left?"
pub fn answer() -> String {
    let claude = file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str::<Seen>(&t).ok());
    let now = now();
    let all = [("Claude", claude), ("Codex", codex_seen())];
    let known: Vec<_> = all
        .iter()
        .filter_map(|(name, s)| Some(told(name, s.as_ref()?, now)))
        .collect();
    match known.is_empty() {
        true => "I do not know yet. Claude Code and Codex say it when they answer, so ask one of them something first. Other AIs do not tell me.".into(),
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

fn told(name: &str, seen: &Seen, now: u64) -> String {
    let limits: Vec<_> = seen
        .limits
        .iter()
        .map(|l| {
            let of = match l.minutes {
                10080 => "the week".into(),
                m => length(m),
            };
            match l.resets.checked_sub(now).filter(|s| *s > 0) {
                // Since then the count began again.
                None => format!("all of {of}"),
                Some(s) => format!(
                    "{:.0}% of {of}, full again in {}",
                    (100.0 - l.percent).clamp(0.0, 100.0).floor(),
                    length(s.div_ceil(60))
                ),
            }
        })
        .collect();
    let age = Duration::from_secs(now.saturating_sub(seen.at)).as_secs() / 60;
    let as_of = if age < 2 {
        String::new()
    } else {
        format!(" (as of {} ago)", length(age))
    };
    format!("{name} has left: {}{as_of}.", limits.join("; "))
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
            "which AI has quota left?",
            "What's my Claude usage limit?",
            "show me the usage limits",
        ] {
            assert!(is_asked(yes), "{yes}");
        }
        for no in [
            "how much is left",
            "what is my limit",
            "how much time is left",
            "show me the usage page",
            "which AI should I use",
            "what is the quota in cell B2",
        ] {
            assert!(!is_asked(no), "{no}");
        }
    }

    #[test]
    fn reads_what_both_say() {
        let line = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","unifiedWindows":{"five_hour":{"utilization":0.031,"resetsAt":7200},"seven_day":{"utilization":0.23,"resetsAt":400000}}}}"#;
        let seen = Seen {
            at: 0,
            limits: claude(line).unwrap(),
        };
        assert_eq!(
            told("Claude", &seen, 60),
            "Claude has left: 96% of 5 hours, full again in 1 hour and 59 minutes; 77% of the week, full again in 4 days."
        );
        assert_eq!(
            told("Claude", &seen, 7200),
            "Claude has left: all of 5 hours; 77% of the week, full again in 4 days (as of 2 hours ago)."
        );
        assert_eq!(claude(r#"{"type":"assistant"}"#), None);
        let line = r#"{"timestamp":"2026-12-27T08:26:03Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":12.0,"window_minutes":10080,"resets_at":90000},"secondary":null}}}"#;
        let want = Limit {
            minutes: 10080,
            percent: 12.0,
            resets: 90000,
        };
        assert_eq!(codex(line), Some(vec![want]));
        assert_eq!(codex(r#"{"payload":{"rate_limits":null}}"#), None);
    }
}
