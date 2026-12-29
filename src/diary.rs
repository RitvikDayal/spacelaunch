//! What was asked and done today, for the user to read. The steps come from the
//! hand itself and not from what an AI says it did. Only of today, only here.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::mpsc::{Sender, channel};

use serde::{Deserialize, Serialize};

use crate::{config, hand, link, platform};

/// More than a day of work has; both keep the file and the page small.
const MOST: usize = 300;
const MOST_STEPS: usize = 100;
/// Steps further apart than this get a time of their own.
const TOGETHER: u16 = 5;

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

/// What is known of today. What is from another day is deleted.
pub fn read() -> Diary {
    let Some(file) = file() else { return Diary::default() };
    let _one = config::lock(&file);
    read_in(&file)
}

fn read_in(file: &Path) -> Diary {
    let day = platform::clock().day;
    let Ok(text) = std::fs::read_to_string(file) else {
        return Diary::default();
    };
    match serde_json::from_str::<Diary>(&text) {
        Ok(d) if d.day == day => d,
        _ => {
            let _ = std::fs::remove_file(file);
            Diary::default()
        }
    }
}

pub fn clear() -> Result<(), String> {
    let file = file().ok_or("no settings folder")?;
    let _one = config::lock(&file)?;
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

type Note = (u16, Option<isize>, What);

/// One after the other, as asking a browser whether its window is private takes a
/// while and the steps must not overtake what was asked.
static NOTES: LazyLock<Sender<Note>> = LazyLock::new(|| {
    let (tx, rx) = channel::<Note>();
    std::thread::spawn(move || {
        for (minute, window, what) in rx {
            if window.is_none_or(platform::may_note) {
                write(minute, what);
            }
        }
    });
    tx
});

/// `window`: where the user was when they asked. Nothing is kept of a private one.
pub fn note(window: Option<isize>, what: What) {
    let _ = NOTES.send((platform::clock().minute, window, what));
}

fn write(minute: u16, what: What) {
    let Some(file) = file() else { return };
    let _one = config::lock(&file);
    let mut diary = read_in(&file);
    diary.day = platform::clock().day;
    diary.add(minute, what);
    if let Ok(text) = serde_json::to_string(&diary) {
        // Work goes on without it.
        let _ = link::write_private(&file, &text);
    }
}

impl Diary {
    fn add(&mut self, minute: u16, what: What) {
        let what = match what {
            What::Did(app, steps, by_ai) => What::Did(app, steps.iter().map(|s| hand::shown_as(s)).collect(), by_ai),
            asked => asked,
        };
        match (self.all.last_mut(), what) {
            // Its first words were done while the user still spoke.
            (Some((at, What::Asked(first))), What::Asked(all))
                if minute.abs_diff(*at) < 2 && all.len() > first.len() && all.starts_with(&*first) =>
            {
                *first = all;
            }
            // An AI works in many small calls.
            (Some((at, What::Did(app, steps, by_ai))), What::Did(a, new, b))
                if *app == a && *by_ai == b && minute.abs_diff(*at) < TOGETHER =>
            {
                steps.extend(new);
                let more = steps.len().saturating_sub(MOST_STEPS);
                steps.drain(..more);
            }
            (_, what) => self.all.push((minute, what)),
        }
        let more = self.all.len().saturating_sub(MOST);
        self.all.drain(..more);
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
    fn never_keeps_what_was_typed() {
        for line in [
            r#"type "s3cret""#,
            r#"type: "s3cret""#,
            r#"Type "s3cret""#,
            r#"write "s3cret""#,
            r#"type"s3cret""#,
            "type\t\"s3cret\"",
            r#"Type #12 "s3cret""#,
            r#"fill #12 "s3cret""#,
            r#"type "Search" "s3cret""#,
            r#"fill "Name" "s3cret""#,
            "type s3cret",
            "type 's3cret'",
            r#"type "s3cret"#,
            r#"paste "s3cret""#,
            r#"check "s3cret""#,
            "s3cret",
        ] {
            let shown = hand::shown_as(line);
            assert!(!shown.contains("s3cret"), "{line} is shown as {shown}");
        }
        assert_eq!(hand::shown_as(r#"fill "Name" "Asha""#), r#"fill "Name""#);
        assert_eq!(hand::shown_as(r#"press "Sign in""#), r#"press "Sign in""#);
        assert_eq!(hand::shown_as("press ctrl+s"), "press ctrl+s");
        assert_eq!(hand::shown_as("open"), "open");
        for one_by_one in ["press s", "press shift+S", r#"press "4""#] {
            assert_eq!(hand::shown_as(one_by_one), "another step");
        }
        for (place, shown) in [
            ("scroll 10 20 0 605", "scroll"),
            ("Click 10 20", "click"),
            ("hover 1 2", "another step"),
        ] {
            assert_eq!(hand::shown_as(place), shown);
        }
    }

    #[test]
    fn keeps_steps_together_and_apart() {
        let mut d = Diary::default();
        let steps = |d: &Diary| match &d.all[d.all.len() - 1].1 {
            What::Did(_, steps, _) => steps.len(),
            What::Asked(_) => 0,
        };
        d.add(540, What::Asked("open notepad".into()));
        d.add(540, What::Asked("open notepad. then write a letter".into()));
        assert_eq!(d.all, [(540, What::Asked("open notepad. then write a letter".into()))]);
        d.add(600, What::Asked("open notepad. then write a letter to Anna".into()));
        assert_eq!(d.all.len(), 2, "an hour later is another request");
        d.all.pop();
        d.add(540, did("notepad", r#"press "File""#));
        d.add(541, did("notepad", r#"press "Save""#));
        assert_eq!((d.all.len(), steps(&d)), (2, 2));
        d.add(900, did("notepad", r#"press "File""#));
        assert_eq!((d.all.len(), steps(&d)), (3, 1), "hours later is something else");
        for _ in 0..MOST_STEPS + 9 {
            d.add(900, did("notepad", r#"press "File""#));
        }
        assert_eq!(steps(&d), MOST_STEPS);
    }

    #[test]
    fn deletes_what_is_from_another_day() {
        let file = std::env::temp_dir().join(format!("spacelaunch-diary-{}", std::process::id()));
        let mut d = Diary {
            day: platform::clock().day,
            all: vec![],
        };
        d.add(1, What::Asked("today".into()));
        std::fs::write(&file, serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(read_in(&file), d);
        d.day = "2020-01-01".into();
        std::fs::write(&file, serde_json::to_string(&d).unwrap()).unwrap();
        assert!(read_in(&file).all.is_empty());
        assert!(!file.exists());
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
