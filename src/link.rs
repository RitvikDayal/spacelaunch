//! How a session tells the orb what it is doing, and asks through it. The orb
//! listens on loopback; a file only this user can read says where, with two
//! secrets: one to be heard, one that proves an answer came from the orb.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config;
use crate::platform::{self, ASK_SECONDS};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Idle,
    Listening,
    Thinking,
    Acting,
    Asking,
    Done,
    Stopped,
}

const SENT: [(State, &str); 4] = [
    (State::Thinking, "thinking"),
    (State::Acting, "acting"),
    (State::Asking, "asking"),
    (State::Stopped, "stopped"),
];

/// How something on the screen is marked for the user.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    Circle,
    Box,
    Underline,
    Arrow,
}

/// A mark on the screen, in pixels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub shape: Shape,
    /// Left, top, right, bottom of what it marks.
    pub on: [f32; 4],
    /// Where an arrow starts, when that is another thing.
    pub from: Option<[f32; 4]>,
    pub text: String,
}

/// More of them at once would only confuse.
pub const MOST_MARKS: usize = 8;

pub struct News {
    pub state: State,
    pub text: String,
    /// Where on the screen it works, in pixels.
    pub at: Option<[f32; 2]>,
    /// It points at something there for the user: how far that reaches, in pixels.
    pub ring: Option<f32>,
    /// More that it marks for the user.
    pub marks: Vec<Mark>,
    /// Lines that worked, in the app `text` names.
    pub did: Vec<String>,
    /// They can have been done in a private window: nothing is kept of them.
    pub private: bool,
    /// Set for a question: where the answer goes.
    pub reply: Option<Sender<bool>>,
    /// From the part that needs no AI.
    pub no_ai: bool,
    /// From the orb's own AI, not from another app's.
    pub by_orb: bool,
    /// Whether its last step was not done, and when it said so, as `now_ms`.
    pub undone: Option<(bool, u64)>,
}

const MAX_MESSAGE: u64 = 16 * 1024;
const QUICK: Duration = Duration::from_millis(300);

/// Set by tests that use a pretend app, which the user's orb must not show.
pub static MUTE: AtomicBool = AtomicBool::new(false);
/// This process is the part that needs no AI.
pub static NO_AI: AtomicBool = AtomicBool::new(false);
/// The orb started this process or the AI that did, so it works on what the orb was asked.
pub static BY_ORB: AtomicBool = AtomicBool::new(false);

fn file() -> Option<PathBuf> {
    Some(config::path()?.with_file_name("orb"))
}

/// Connect to the orb and send one message; gives the connection and the
/// word its answer must start with.
fn send(mut message: Value) -> Option<(TcpStream, String)> {
    if cfg!(test) || MUTE.load(Relaxed) {
        return None;
    }
    message["no_ai"] = NO_AI.load(Relaxed).into();
    message["by_orb"] = BY_ORB.load(Relaxed).into();
    let text = std::fs::read_to_string(file()?).ok()?;
    let mut parts = text.split_whitespace();
    let (port, key, proof) = (parts.next()?.parse::<u16>().ok()?, parts.next()?, parts.next()?);
    let mut s = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), QUICK).ok()?;
    s.set_write_timeout(Some(QUICK)).ok()?;
    writeln!(s, "{key} {message}").ok()?;
    Some((s, proof.into()))
}

/// Show this on the orb, when it is open.
pub fn tell(state: State, text: &str, at: Option<[f32; 2]>) {
    let name = SENT.iter().find(|(s, _)| *s == state).map(|(_, n)| *n);
    let _ = send(json!({ "state": name, "text": text, "at": at }));
}

/// Point at something on the screen, and leave the pointer there.
pub fn point(text: &str, at: [f32; 2], ring: f32, marks: &[Mark]) {
    let _ = send(json!({ "state": "acting", "text": text, "at": at, "ring": ring, "marks": marks }));
}

/// These lines worked in this app; the orb learns from them.
/// `private`: it is told, but nothing of it is kept.
pub fn did(app: &str, lines: &[String], private: bool) {
    // Lines that do not fit have to count as something it cannot learn.
    let fits = lines.iter().map(String::len).sum::<usize>() < MAX_MESSAGE as usize / 4;
    let lines = if fits { json!(lines) } else { json!(["too long"]) };
    let _ = send(json!({ "state": "thinking", "text": app, "did": lines, "private": private }));
}

/// Time since the start of the computer: the same for every process, and nobody can set it back.
pub fn now_ms() -> u64 {
    #[cfg(windows)]
    // SAFETY: it only reads a counter.
    return unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    #[cfg(unix)]
    {
        let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: it fills in the struct, which is ours.
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
        t.tv_sec as u64 * 1000 + t.tv_nsec as u64 / 1_000_000
    }
}

/// Whether a status is about the task that began then, and not one before it that was
/// held up. One from after `now` is from before the clock was set back.
pub fn is_about(sent: u64, began: u64, now: u64) -> bool {
    (began..=now).contains(&sent)
}

/// Whether the last step was not done, for the orb that gave the task.
pub fn undone(is: bool) {
    if BY_ORB.load(Relaxed) {
        // Heard before the AI's answer, which can be right behind it.
        if let Some((s, _)) = send(json!({ "state": "thinking", "undone": is, "sent": now_ms() })) {
            answer(s, QUICK);
        }
    }
}

/// Ask on the orb, or in a system dialog when no orb is open.
pub fn ask(question: &str) -> bool {
    let Some((s, proof)) = send(json!({ "state": "asking", "text": question })) else {
        return platform::ask(question);
    };
    // No answer in time is a no, also when the orb closes meanwhile.
    answer(s, Duration::from_secs(ASK_SECONDS)) == format!("{proof} yes")
}

fn secret() -> Result<String, String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|e| e.to_string())?;
    Ok(b.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn write_private(path: &PathBuf, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(path)?.write_all(text.as_bytes())
}

/// The first line of the answer, or nothing when none comes in time.
fn answer(s: TcpStream, wait: Duration) -> String {
    let _ = s.set_read_timeout(Some(wait));
    let mut line = String::new();
    let _ = BufReader::new(s.take(200)).read_line(&mut line);
    line.trim_end().into()
}

/// Whether an orb is already open. Another program can have its old port, so
/// only the proof counts.
pub fn is_open() -> bool {
    send(json!({ "state": "hello" })).is_some_and(|(s, proof)| answer(s, QUICK) == proof)
}

/// The orb closes: sessions need not look for it any more.
pub fn close() {
    if let Some(f) = file() {
        let _ = std::fs::remove_file(f);
    }
}

/// Hear from sessions until the program ends.
pub fn listen(news: impl Fn(News) + Send + Clone + 'static) -> Result<(), String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let (key, proof) = (secret()?, secret()?);
    let path = file().ok_or("no settings folder")?;
    write_private(&path, &format!("{port} {key} {proof}")).map_err(|e| format!("{}: {e}", path.display()))?;
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let (news, key, proof) = (news.clone(), key.clone(), proof.clone());
            std::thread::spawn(move || hear(s, &key, &proof, news));
        }
    });
    Ok(())
}

fn hear(mut s: TcpStream, key: &str, proof: &str, news: impl Fn(News)) -> Option<()> {
    s.set_read_timeout(Some(QUICK)).ok()?;
    let mut line = String::new();
    BufReader::new((&s).take(MAX_MESSAGE)).read_line(&mut line).ok()?;
    let message: Value = serde_json::from_str(line.strip_prefix(key)?).ok()?;
    if message["state"] == "hello" {
        return writeln!(s, "{proof}").ok();
    }
    let state = SENT.iter().find(|(_, n)| message["state"] == *n)?.0;
    let part = |i: usize| message["at"][i].as_f64().map(|v| v as f32);
    let mut marks: Vec<Mark> = serde_json::from_value(message["marks"].clone()).unwrap_or_default();
    // No screen is that large, and a window for it would be.
    marks.retain(|m| m.on.iter().chain(m.from.iter().flatten()).all(|v| v.abs() < 1e5));
    marks.truncate(MOST_MARKS);
    let (reply, answer) = channel();
    let undone = message["undone"].as_bool().zip(message["sent"].as_u64());
    news(News {
        state,
        text: message["text"].as_str().unwrap_or_default().into(),
        did: serde_json::from_value(message["did"].clone()).unwrap_or_default(),
        at: part(0).zip(part(1)).map(|(x, y)| [x, y]),
        ring: message["ring"].as_f64().map(|r| r as f32),
        marks,
        reply: (state == State::Asking).then_some(reply),
        no_ai: message["no_ai"] == true,
        by_orb: message["by_orb"] == true,
        undone,
        private: message["private"] == true,
    });
    if undone.is_some() {
        return writeln!(s, "{proof}").ok();
    }
    if state == State::Asking {
        let yes = answer.recv_timeout(Duration::from_secs(ASK_SECONDS)).unwrap_or(false);
        writeln!(s, "{proof} {}", if yes { "yes" } else { "no" }).ok()?;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_status_that_was_held_up_is_not_about_the_next_task() {
        assert!(super::is_about(100, 100, 100) && super::is_about(120, 100, 130));
        assert!(!super::is_about(99, 100, 130), "from before the task");
        assert!(!super::is_about(100, 50, 51), "the clock was set back");
    }

    use super::*;

    fn talk(sent: &str, yes: bool) -> (Option<News>, String) {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut c = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        writeln!(c, "{sent}").unwrap();
        let (tx, rx) = channel();
        hear(l.accept().unwrap().0, "key", "proof", move |mut n| {
            if let Some(r) = n.reply.take() {
                r.send(yes).unwrap();
            }
            tx.send(n).unwrap();
        });
        let mut answer = String::new();
        c.read_to_string(&mut answer).unwrap();
        (rx.try_recv().ok(), answer)
    }

    #[test]
    fn hears_only_who_knows_the_key() {
        let (n, answer) = talk(r#"key {"state":"acting","text":"hi","at":[5,-7.5]}"#, true);
        let n = n.unwrap();
        assert_eq!(
            (n.state, n.text.as_str(), n.at),
            (State::Acting, "hi", Some([5.0, -7.5]))
        );
        assert_eq!((answer.as_str(), n.ring, n.no_ai), ("", None, false));
        assert!(talk(r#"key {"state":"acting","no_ai":true}"#, true).0.unwrap().no_ai);
        let (ours, heard) = talk(r#"key {"state":"thinking","by_orb":true,"undone":true,"sent":5}"#, true);
        assert!(ours.is_some_and(|n| n.by_orb && n.undone == Some((true, 5))));
        assert_eq!(heard, "proof\n", "it waits for that");
        assert!(!n.by_orb && n.undone.is_none());
        let (n, _) = talk(r#"key {"state":"acting","text":"here","at":[5,7],"ring":30}"#, true);
        assert_eq!(n.unwrap().ring, Some(30.0));
        let mark = Mark {
            shape: Shape::Arrow,
            on: [1.0, 2.0, 3.0, 4.0],
            from: None,
            text: "first".into(),
        };
        let sent = json!({ "state": "acting", "text": "here", "marks": [mark] });
        assert_eq!(
            talk(&format!("key {sent}"), true).0.unwrap().marks,
            std::slice::from_ref(&mark)
        );
        let sent = json!({ "state": "acting", "marks": vec![mark; 20] }).to_string();
        assert_eq!(talk(&format!("key {sent}"), true).0.unwrap().marks.len(), MOST_MARKS);
        let sent = sent.replace("4.0", "1e300");
        assert!(talk(&format!("key {sent}"), true).0.unwrap().marks.is_empty());
        for bad in [
            r#"kex {"state":"acting"}"#,
            r#"key {"state":"done"}"#,
            "key",
            "key {}",
            "",
        ] {
            assert!(talk(bad, true).0.is_none(), "{bad}");
        }
    }

    #[test]
    fn answers_a_question() {
        assert_eq!(talk(r#"key {"state":"hello"}"#, true).1, "proof\n");
        assert_eq!(talk(r#"key {"state":"asking","text":"?"}"#, true).1, "proof yes\n");
        assert_eq!(talk(r#"key {"state":"asking","text":"?"}"#, false).1, "proof no\n");
    }
}
