//! What was asked and done today, for the user to read. The steps come from the
//! hand itself and not from what an AI says it did. Only of today, only here.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{config, link, platform};

/// More than a day of work has; it keeps the file and the page small.
const MOST: usize = 500;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum What {
    /// The words of the user.
    Asked(String),
    /// The app, its steps, and whether an AI chose them.
    Did(String, Vec<String>, bool),
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Diary {
    day: String,
    /// Minutes since midnight.
    pub all: Vec<(u16, What)>,
}

fn file() -> Option<PathBuf> {
    Some(config::beside(&config::path()?, "today"))
}

/// What is known of today.
pub fn read() -> Diary {
    let kept = file().and_then(|f| std::fs::read_to_string(f).ok());
    let kept: Diary = kept.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    kept.of(platform::clock().day)
}

pub fn clear() -> Result<(), String> {
    match file().map(std::fs::remove_file) {
        Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// Only the orb writes, so nothing gets lost between reading and writing.
pub fn note(what: What) {
    let mut diary = read();
    diary.add(platform::clock().minute, what);
    if let Some(file) = file()
        && let Ok(text) = serde_json::to_string(&diary)
    {
        // Work goes on without it.
        let _ = link::write_private(&file, &text);
    }
}

impl Diary {
    /// Yesterday is forgotten.
    fn of(self, day: String) -> Diary {
        match self.day == day {
            true => self,
            false => Diary { day, all: vec![] },
        }
    }

    fn add(&mut self, minute: u16, what: What) {
        let what = match what {
            What::Did(app, steps, by_ai) => What::Did(app, steps.iter().map(|s| hidden(s)).collect(), by_ai),
            asked => asked,
        };
        // An AI works in many small calls.
        match (self.all.last_mut(), what) {
            (Some((_, What::Did(app, steps, by_ai))), What::Did(a, new, b)) if *app == a && *by_ai == b => {
                steps.extend(new);
            }
            (_, what) => self.all.push((minute, what)),
        }
        let more = self.all.len().saturating_sub(MOST);
        self.all.drain(..more);
    }
}

/// The step for the user to read, without what was typed: that can be a letter, or a
/// password in a plain field.
fn hidden(step: &str) -> String {
    let (verb, rest) = step.split_once(' ').unwrap_or((step, ""));
    let mut values = serde_json::Deserializer::from_str(rest).into_iter::<String>();
    let first = values.next().and_then(Result::ok);
    let second = values.next().and_then(Result::ok);
    let letters = |t: &str| format!("{} characters", t.chars().count());
    match (verb, first, second) {
        ("type", Some(text), None) => format!("type {}", letters(&text)),
        ("type" | "fill", Some(name), Some(text)) => format!("{verb} {name:?} with {}", letters(&text)),
        ("type" | "fill" | "paste", ..) => verb.into(),
        // Only a place in the window.
        ("click" | "double" | "scroll" | "move" | "drag" | "draw", None, _) => verb.into(),
        _ => step.into(),
    }
}

/// "What did you do today?"
pub fn is_asked(said: &str) -> bool {
    let said = crate::instant::plain(said).to_lowercase();
    let said = said.trim_end_matches('?').trim();
    [
        "what did you do today",
        "what have you done today",
        "show me what you did today",
        "show what you did today",
    ]
    .contains(&said)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn did(app: &str, step: &str) -> What {
        What::Did(app.into(), vec![step.into()], true)
    }

    #[test]
    fn keeps_what_was_done_and_not_what_was_typed() {
        let mut d = Diary::default().of("2026-12-29".into());
        d.add(540, What::Asked("log me in".into()));
        d.add(541, did("chrome", r#"fill "Name" "Asha Rao""#));
        d.add(541, did("chrome", r#"type "s3cret""#));
        d.add(542, did("chrome", r#"type "Search" "my \"own\" words""#));
        d.add(542, did("chrome", r#"press "Sign in""#));
        d.add(543, did("notepad", r#"type "broken"#));
        d.add(543, did("notepad", "scroll 10 20 0 605"));
        let steps = |i: usize| match &d.all[i].1 {
            What::Did(_, steps, _) => steps.clone(),
            other => panic!("{other:?}"),
        };
        let want = [
            r#"fill "Name" with 8 characters"#,
            "type 6 characters",
            r#"type "Search" with 14 characters"#,
            r#"press "Sign in""#,
        ];
        assert_eq!(steps(1), want);
        assert_eq!(steps(2), ["type", "scroll"], "not understood, so not shown");
        assert_eq!((d.all.len(), d.all[1].0), (3, 541));
        assert_eq!(d.clone().of("2026-12-29".into()), d);
        assert!(d.of("2026-12-30".into()).all.is_empty());
    }

    #[test]
    fn stays_small() {
        let mut d = Diary::default();
        for n in 0..MOST + 5 {
            d.add(n as u16, What::Asked(n.to_string()));
        }
        assert_eq!((d.all.len(), d.all[0].0), (MOST, 5));
    }

    #[test]
    fn knows_the_question() {
        assert!(is_asked("What did you do today?"));
        assert!(!is_asked("what did the team do today"));
    }
}
