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
const LONGEST: usize = 300;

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
    check_url(address)?;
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
    let is_local = check_url(&to)?;
    let mut config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .max_redirects(0)
        .http_status_as_error(false);
    if is_local {
        config = config.proxy(None);
    }
    let agent: ureq::Agent = config.build().into();
    let text: String = text.chars().take(LONGEST).collect();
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
    worked: bool,
    waits: Vec<(String, Instant, Duration)>,
}

impl Watch {
    pub fn news(&mut self, text: &str) {
        self.waits.push((text.into(), Instant::now(), TELLS));
    }

    /// Look at what the orb does. `asks`: since when a question waits. `end`: how the
    /// work would be said to have ended.
    pub fn see(&mut self, asks: Option<Instant>, works: bool, end: &str) {
        if let Some(since) = asks.filter(|a| self.asked != Some(*a)) {
            let text = "A question waits for you at the computer. Without an answer it counts as no.";
            self.waits.push((text.into(), since, ASKS));
        }
        if self.asked.is_some() && asks.is_none() {
            self.waits.retain(|(.., wait)| *wait != ASKS);
        }
        self.asked = asks;
        if std::mem::replace(&mut self.worked, works) && !works {
            self.news(end);
        }
    }

    /// What is to be sent now. `idle`: how long nobody has used the computer.
    pub fn due(&mut self, idle: Duration) -> Option<String> {
        // The work can end with a mouse or key of its own, a moment after it is over.
        self.waits
            .retain(|(_, since, _)| idle + Duration::from_secs(3) >= since.elapsed());
        let is_due = |(_, since, wait): &(String, Instant, Duration)| since.elapsed() >= *wait;
        if !self.waits.iter().any(is_due) {
            return None;
        }
        let texts: Vec<String> = std::mem::take(&mut self.waits)
            .into_iter()
            .map(|(text, ..)| text)
            .collect();
        Some(texts.join("\n"))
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

    #[test]
    fn only_someone_who_is_away_gets_a_message() {
        let away = Duration::from_secs(600);
        let mut w = Watch::default();
        w.waits.push(("done".into(), ago(121), TELLS));
        assert_eq!(w.due(Duration::from_secs(5)), None, "used since then");
        assert_eq!(w.due(away), None, "and not later either");

        w.waits.push(("done".into(), ago(60), TELLS));
        assert_eq!(w.due(away), None, "too soon");
        w.waits.push(("web needs you".into(), ago(121), TELLS));
        assert_eq!(w.due(away).as_deref(), Some("done\nweb needs you"));
        assert_eq!(w.due(away), None, "only once");
    }

    #[test]
    fn a_question_and_the_end_of_work_are_told_once() {
        let away = Duration::from_secs(600);
        let mut w = Watch::default();
        let asked = ago(25);
        w.see(Some(asked), true, "");
        w.see(Some(asked), true, "");
        assert!(w.due(away).unwrap().starts_with("A question waits"));
        assert_eq!(w.due(away), None);

        w.see(Some(ago(10)), true, "");
        w.see(None, true, "");
        assert!(w.waits.is_empty(), "it was answered");
        w.see(None, false, "Your request is done.");
        w.see(None, false, "Your request is done.");
        assert_eq!(w.waits.len(), 1);
    }
}
