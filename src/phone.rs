//! A message on the user's phone when they are away and something needs them. It goes
//! through ntfy (ntfy.sh, or the user's own server). Off until there is an address, and
//! as that address is also the password, it is kept like a key.

use std::time::{Duration, Instant};

use crate::agent::check_url;
use crate::{config, keys};

const SERVER: &str = "https://ntfy.sh";
/// A question counts as no soon, so it goes out sooner.
const ASKS: Duration = Duration::from_secs(20);
const TELLS: Duration = Duration::from_secs(120);
/// What is done sooner than this, the user has seen.
const SHORT: Duration = Duration::from_secs(5);

// Only sentences of ours go out. What was asked, answered or shown never does.
pub const DONE: &str = "Your request is done.";
pub const STOPPED: &str = "Your request was stopped before it was done.";
pub const ASKED: &str = "The AI has a question for you.";
const QUESTION: &str = "A question waits for you at the computer. Without an answer it counts as no.";
const NEEDS_YOU: &str = "An AI session needs you.";
const NEWS: &str = "There is news from an AI session or a window you wait for.";

/// Each settings file has its own, so a test never writes to the user's phone.
fn place() -> Option<String> {
    Some(format!("SpaceLaunch phone in {}", config::path()?.display()))
}

pub fn address() -> Option<String> {
    keys::system::get(&place()?)
}

/// Why this is no address, or the address as it is used.
fn check(address: &str) -> Result<String, String> {
    let address = address.trim().trim_end_matches('/');
    // Its own words repeat the address, and that is a secret.
    check_url(address).map_err(|_| "That is no address like https://ntfy.sh/my-secret-words.")?;
    let topic = address.splitn(4, '/').nth(3).unwrap_or_default();
    let is_ok = |c: char| c.is_ascii_alphanumeric() || "-_".contains(c);
    match topic {
        "" => Err("The address has to end with a topic, like https://ntfy.sh/my-secret-words.".into()),
        t if t.len() > 64 || !t.chars().all(is_ok) => {
            Err("A topic has only letters, numbers, - and _, and at most 64 of them.".into())
        }
        t if t.len() < 12 => {
            Err("Who guesses the topic can read the messages. Use at least 12 letters or numbers.".into())
        }
        _ => Ok(address.into()),
    }
}

pub fn save(address: &str) -> Result<(), String> {
    keys::system::save(&place().ok_or("no settings folder")?, &check(address)?)
}

/// A new address that nobody can guess, and saves it.
pub fn create() -> Result<(), String> {
    // 32 of them, so every byte gives each the same chance. Without l, o, 0 and 1.
    const LETTERS: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|e| e.to_string())?;
    let parts: Vec<String> = random
        .chunks(4)
        .map(|part| part.iter().map(|b| LETTERS[*b as usize % 32] as char).collect())
        .collect();
    save(&format!("{SERVER}/{}", parts.join("-")))
}

pub fn remove() -> Result<(), String> {
    keys::system::remove(&place().ok_or("no settings folder")?)
}

pub fn send(text: &str) -> Result<(), String> {
    let to = address().ok_or("There is no address for your phone yet.")?;
    let is_local = check_url(&to).map_err(|_| "The address for your phone is not valid.")?;
    let mut config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .max_redirects(0)
        .http_status_as_error(false);
    if is_local {
        config = config.proxy(None);
    }
    let agent: ureq::Agent = config.build().into();
    // The address is a secret, so no error may repeat it.
    let answer = agent.post(&to).header("Title", "SpaceLaunch").send(text);
    match answer.map(|a| a.status().as_u16()) {
        Ok(200..=299) => Ok(()),
        Ok(429) => Err("The message server says that these are too many messages for now.".into()),
        Ok(n) => Err(format!("The message server did not take it (error {n}).")),
        Err(_) => Err("The message server cannot be reached.".into()),
    }
}

/// What the user gets on the phone, unless they are at the computer.
#[derive(Default)]
pub struct Watch {
    asked: Option<Instant>,
    began: Option<Instant>,
    question: Option<Instant>,
    end: Option<(&'static str, Instant)>,
    news: Option<(&'static str, Instant)>,
}

impl Watch {
    /// The orb has news to tell. Its words stay here.
    pub fn news(&mut self, told: &str) {
        let (before, since) = self.news.unwrap_or((NEWS, Instant::now()));
        let mut after = told.split(" needs you").skip(1);
        let needs = before == NEEDS_YOU || after.any(|rest| !rest.starts_with('r'));
        // From the first on, or many of them would put it off for ever.
        self.news = Some((if needs { NEEDS_YOU } else { NEWS }, since));
    }

    /// Look at what the orb does. `asks`: since when a question waits. `end`: how the
    /// work would be said to have ended.
    pub fn see(&mut self, asks: Option<Instant>, works: bool, end: &'static str) {
        if asks != self.asked {
            (self.asked, self.question) = (asks, asks);
        }
        if works {
            self.end = None;
            self.began.get_or_insert_with(Instant::now);
        } else if self.began.take().is_some_and(|b| end != DONE || b.elapsed() >= SHORT) {
            self.end = Some((end, Instant::now()));
        }
    }

    /// The work was only to start something or to line it up.
    pub fn only_began(&mut self) {
        self.began = None;
    }

    /// What is to be sent now. `idle`: how long nobody has used the computer.
    pub fn due(&mut self, idle: Duration) -> Option<String> {
        // The work can end with a mouse or key of its own, a moment after it is over.
        // shortcut: real mouse and keys of SpaceLaunch count as the user, so news that
        // comes just before those is lost; tell them apart when someone misses one.
        let is_away = |since: Instant| idle + Duration::from_secs(3) >= since.elapsed();
        self.question = self.question.filter(|s| is_away(*s));
        self.end = self.end.filter(|(_, s)| is_away(*s));
        self.news = self.news.filter(|(_, s)| is_away(*s));
        let texts = [
            self.question.take_if(|s| s.elapsed() >= ASKS).map(|_| QUESTION),
            self.end.take_if(|(_, s)| s.elapsed() >= TELLS).map(|(text, _)| text),
            self.news.take_if(|(_, s)| s.elapsed() >= TELLS).map(|(text, _)| text),
        ];
        let texts: Vec<&str> = texts.into_iter().flatten().collect();
        (!texts.is_empty()).then(|| texts.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ago(seconds: u64) -> Instant {
        Instant::now() - Duration::from_secs(seconds)
    }

    #[test]
    fn an_address_is_safe_and_hard_to_guess() {
        assert_eq!(
            check(" https://ntfy.sh/a1b2-c3d4-e5f6/ ").unwrap(),
            "https://ntfy.sh/a1b2-c3d4-e5f6"
        );
        for bad in [
            "https://ntfy.sh",
            "https://ntfy.sh/",
            "https://ntfy.sh/short",
            "http://ntfy.sh/a1b2-c3d4-e5f6",
            "https://ntfy.sh/a1b2-c3d4-e5f6/json",
            "https://ntfy.sh/a1b2-c3d4-e5f6?x=1",
            "a1b2-c3d4-e5f6",
        ] {
            assert!(check(bad).is_err(), "{bad}");
        }
    }

    const AWAY: Duration = Duration::from_secs(600);

    #[test]
    fn an_error_never_repeats_the_address() {
        for bad in [
            "ntfy.sh/hidden-1234567",
            "http://a.example/hidden-1234567",
            "https://a.example/hidden-1234567/x",
            "https://a.example/hidden",
        ] {
            assert!(!check(bad).unwrap_err().contains("hidden"), "{bad}");
        }
    }

    #[test]
    fn only_someone_who_is_away_gets_a_message() {
        let mut w = Watch {
            end: Some(("done", ago(121))),
            ..Default::default()
        };
        assert_eq!(w.due(Duration::from_secs(117)), None, "used since then");
        assert_eq!(w.due(AWAY), None, "and not later either");

        w.end = Some(("done", ago(60)));
        assert_eq!(w.due(AWAY), None, "too soon");
        w.end = Some(("done", ago(121)));
        // The last key was the orb's own, just after the end.
        assert_eq!(w.due(Duration::from_secs(119)).as_deref(), Some("done"));
        assert_eq!(w.due(AWAY), None, "only once");
    }

    #[test]
    fn work_that_goes_on_or_was_short_has_no_end() {
        let mut w = Watch::default();
        w.see(None, true, "");
        w.see(None, false, DONE);
        assert_eq!(w.end, None, "short");
        w.see(None, true, "");
        w.see(None, false, ASKED);
        assert_eq!(w.end.unwrap().0, ASKED, "a quick question still waits");

        w.began = Some(ago(60));
        w.see(None, false, DONE);
        assert_eq!(w.end.unwrap().0, DONE);
        w.see(None, true, "");
        assert_eq!(w.end, None, "it works again");

        w.began = Some(ago(60));
        w.only_began();
        w.see(None, false, DONE);
        assert_eq!(w.end, None, "it was only lined up");
    }

    #[test]
    fn a_question_is_told_once_and_not_after_its_answer() {
        let mut w = Watch::default();
        let asked = ago(25);
        w.see(Some(asked), true, "");
        w.see(Some(asked), true, "");
        assert_eq!(w.due(AWAY).as_deref(), Some(QUESTION));
        w.see(Some(asked), true, "");
        assert_eq!(w.due(AWAY), None);

        w.see(Some(ago(30)), true, "");
        w.see(None, true, "");
        assert_eq!(w.due(AWAY), None, "it was answered");
    }

    #[test]
    fn the_words_of_news_stay_here() {
        let mut w = Watch::default();
        w.news("web: fix the login is done. It said: the password is 1234");
        assert_eq!(w.news.unwrap().0, NEWS);
        w.news("It said: this needs your key");
        assert_eq!(w.news.unwrap().0, NEWS);
        let first = ago(60);
        w.news = Some((NEWS, first));
        w.news("web needs you: may I read secrets.txt?");
        assert_eq!(w.news, Some((NEEDS_YOU, first)), "more news does not put it off");
        w.news("api is done");
        assert_eq!(w.news.unwrap().0, NEEDS_YOU);
    }
}
