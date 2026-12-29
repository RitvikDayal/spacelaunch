//! The AI behind the orb: one program that stays open in the background, so it
//! remembers the talk so far and keeps the app the user shared.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::agent::{FRONT, SAID};
use crate::platform::Family;

/// Unused this long, it closes: the talk is over, and so is the sharing.
const FORGET: Duration = Duration::from_secs(600);
const LONGEST_ERROR: u64 = 64 * 1024;

pub struct Brain {
    pub name: String,
    /// Tells its answers from those of one that was stopped.
    pub id: u64,
    pub busy: bool,
    /// It takes in what is said while it works, and says when.
    pub steers: bool,
    /// It also gets the parts of a request that is still being spoken.
    pub hears_parts: bool,
    asked: u32,
    /// Its service does not answer at the moment.
    away: Arc<AtomicBool>,
    /// It did not a moment ago, so the first try that fails counts.
    presumed: Arc<AtomicBool>,
    child: Child,
    /// It and the program it starts, which does the clicking.
    family: Option<Family>,
    input: ChildStdin,
    used: Instant,
}

/// What a brain says, and which one.
pub type Answer = (u64, Said);

pub enum Said {
    /// The answer, while it still saves what it learned.
    Early(String),
    /// Its service did not answer; it tries again: which try, of how many.
    Away(u64, u64),
    /// The answer or why there is none, and how many messages it had taken in.
    Last(Result<String, String>, u32),
}

impl Brain {
    /// `program` reads a user message per line and prints a result per
    /// request, the way Claude Code's stream-json does.
    pub fn start(
        name: &str,
        id: u64,
        mut program: Command,
        answers: Sender<Answer>,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Brain, String> {
        super::without_window(&mut program);
        program.env(super::BY_ORB, "1");
        program
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = program.spawn().map_err(|e| format!("{name} did not start: {e}"))?;
        let family = match Family::of(&child) {
            Ok(f) => Some(f),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{name} could not be started safely: {e}"));
            }
        };
        let (Some(input), Some(out), Some(err)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
            return Err("no pipes".into());
        };
        let away = Arc::new(AtomicBool::new(false));
        let reads_away = away.clone();
        let presumed = Arc::new(AtomicBool::new(false));
        let is_presumed = presumed.clone();
        let errors = std::thread::spawn(move || {
            let mut kept = Vec::new();
            let mut err = err;
            // What came before a read error still helps; the rest only has to flow.
            let _ = (&mut err).take(LONGEST_ERROR).read_to_end(&mut kept);
            let _ = std::io::copy(&mut err, &mut std::io::sink());
            String::from_utf8_lossy(&kept).into_owned()
        });
        std::thread::spawn(move || {
            let (mut taken, mut before) = (0, Default::default());
            let is_away = reads_away;
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                taken += u32::from(is_taken(&line));
                crate::limits::keep(&line);
                if let Some((n, of)) = tries_again(&line) {
                    // The first time is often only a moment.
                    is_away.store(n > 1 || is_presumed.load(Relaxed), Relaxed);
                    let _ = answers.send((id, Said::Away(n, of)));
                    wake();
                } else if line.starts_with(r#"{"type":"assistant""#) {
                    is_away.store(false, Relaxed);
                    is_presumed.store(false, Relaxed);
                }
                if let Some(answer) = result(&line) {
                    let _ = answers.send((id, Said::Last(answer, taken)));
                    wake();
                } else if let Some(answer) = early(&line, &mut before) {
                    let _ = answers.send((id, Said::Early(answer)));
                    wake();
                }
            }
            let errors = errors.join().unwrap_or_default();
            let last = errors
                .lines()
                .rfind(|l| !l.trim().is_empty())
                .unwrap_or("The AI closed.");
            let why = last.trim_start_matches("spacelaunch: ").to_string();
            let _ = answers.send((id, Said::Last(Err(why), u32::MAX)));
            wake();
        });
        Ok(Brain {
            name: name.into(),
            id,
            busy: false,
            steers: false,
            hears_parts: false,
            asked: 0,
            away,
            presumed,
            child,
            family,
            input,
            used: Instant::now(),
        })
    }

    pub fn ask(&mut self, message: &str) -> Result<(), String> {
        let line = json!({ "type": "user", "message": { "role": "user", "content": message } });
        writeln!(self.input, "{line}")
            .and_then(|()| self.input.flush())
            .map_err(|_| "the AI closed; ask again")?;
        self.asked += 1;
        (self.busy, self.used) = (true, Instant::now());
        Ok(())
    }

    /// Still busy when something was said that this answer does not cover.
    pub fn answered(&mut self, taken: u32) {
        (self.busy, self.used) = (self.steers && taken < self.asked, Instant::now());
    }

    /// Its service did not answer a moment ago. Only its silence says nothing:
    /// it can be thinking.
    pub fn presume_away(&self) {
        self.presumed.store(true, Relaxed);
    }

    pub fn is_away(&self) -> bool {
        self.busy && self.away.load(Relaxed)
    }

    pub fn is_stale(&self) -> bool {
        !self.busy && self.used.elapsed() > FORGET
    }
}

impl Drop for Brain {
    fn drop(&mut self) {
        self.family = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Whether this line says that a message was taken in.
fn is_taken(line: &str) -> bool {
    // Screens come back in lines like these too, and are long.
    line.len() < 100_000
        && serde_json::from_str::<Value>(line).is_ok_and(|m| m["type"] == "user" && m["isReplay"] == true)
}

/// Claude Code tries for minutes without a word to the user.
fn tries_again(line: &str) -> Option<(u64, u64)> {
    if !line.starts_with(r#"{"type":"system","subtype":"api_retry""#) {
        return None;
    }
    let m: Value = serde_json::from_str(line).ok()?;
    Some((m["attempt"].as_u64()?, m["max_retries"].as_u64()?))
}

/// What the AI said right before it saved what it learned: nothing else is left
/// to do then. Only once that worked, as it may say that it is saved. `before`
/// keeps its words from one line to the next, with the calls that save.
fn early(line: &str, before: &mut (String, Vec<String>)) -> Option<String> {
    if !line.starts_with(r#"{"type":"assistant""#) && !line.starts_with(r#"{"type":"user""#) {
        return None;
    }
    let m: Value = serde_json::from_str(line).ok()?;
    let mut answer = None;
    for part in m["message"]["content"].as_array()? {
        match part["type"].as_str()? {
            "text" if m["type"] == "assistant" => *before = (part["text"].as_str()?.trim().into(), vec![]),
            "tool_use" => match part["name"].as_str()?.ends_with("learn") {
                true => before.1.push(part["id"].as_str()?.into()),
                false => *before = Default::default(),
            },
            "tool_result" if before.1.iter().any(|id| part["tool_use_id"] == id.as_str()) => {
                before.1.retain(|id| part["tool_use_id"] != id.as_str());
                if part["is_error"] == true {
                    before.0.clear();
                }
                if before.1.is_empty() && !before.0.is_empty() {
                    answer = Some(std::mem::take(&mut before.0));
                }
            }
            _ => {}
        }
    }
    answer
}

/// Whether an AI failed because its service is down or its quota used up, so
/// that another one could do better. Not for a wrong key or a bad request.
pub fn is_down(why: &str) -> bool {
    const SIGNS: &str = r"(?i)\b(429|50[0234]|529)\b|(usage|rate|session|weekly|spending) limit|hit your limit|too many requests|quota|overloaded|timed? ?out|connection (refused|reset|failed)|unable to connect|cannot reach|econn";
    regex::Regex::new(SIGNS).is_ok_and(|r| r.is_match(why))
}

/// The answer in one line of output, when it holds one.
fn result(line: &str) -> Option<Result<String, String>> {
    let m: Value = serde_json::from_str(line).ok()?;
    if m["type"] != "result" {
        return None;
    }
    let said = m["result"].as_str().unwrap_or_default().trim();
    if m["is_error"] == true || m["subtype"] != "success" {
        let why = m["errors"][0]
            .as_str()
            .or(m["subtype"].as_str())
            .unwrap_or("It failed.");
        return Some(Err(if said.is_empty() { why } else { said }.into()));
    }
    Some(Ok(said.into()))
}

/// Goes with a part of a request.
pub const STILL_SPEAKING: &str = "\nThe user is still speaking: more can follow, and it can take this back. Do now what is clear and easy to undo. Leave sending, buying, deleting, closing and saving until they are done. If nothing is clear yet, answer only: ok\n";
/// Goes with the last part, or alone when the parts were all of it.
pub const DONE_SPEAKING: &str = "\nThe user is done speaking. Do the rest now, also what you left until here, unless they took it back. If nothing is left to do, only say again what you did.\n";

/// What the AI hears: the words, what the user is looking at, and what was
/// learned about it, so it can act without a look first.
pub fn message(request: &str, front: Option<&str>, learned: &str) -> String {
    match front {
        Some(app) => format!("{FRONT}{app}\n{SAID}{request}\n{learned}"),
        None => format!("{SAID}{request}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_comes_once_what_was_learned_is_saved() {
        let say = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"It is 408. "}]}}"#;
        let tool = |t: &str| {
            format!(r#"{{"type":"assistant","message":{{"content":[{{"type":"tool_use","id":"t1","name":"{t}"}}]}}}}"#)
        };
        let done = |id: &str, error: bool| {
            format!(
                r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","tool_use_id":"{id}","is_error":{error},"content":"x"}}]}}}}"#
            )
        };
        let run = |lines: &[&str]| {
            let mut before = Default::default();
            lines.iter().filter_map(|l| early(l, &mut before)).collect::<Vec<_>>()
        };
        let (learn, act) = (&*tool("mcp__spacelaunch__learn"), &*tool("mcp__spacelaunch__act"));
        let (saved, refused, other) = (&*done("t1", false), &*done("t1", true), &*done("t0", false));
        assert!(run(&[say, learn]).is_empty(), "not saved yet");
        assert!(run(&[say, learn, other]).is_empty(), "another result");
        assert_eq!(run(&[say, learn, saved]), ["It is 408."]);
        assert!(
            run(&[say, learn, refused, learn, saved]).is_empty(),
            "it may have said that it is saved"
        );
        let (two, saved_two) = (&*learn.replace("t1", "t2"), &*done("t2", false));
        assert!(
            run(&[say, learn, two, refused, saved_two]).is_empty(),
            "not all is saved"
        );
        assert_eq!(run(&[say, learn, two, saved, saved_two]).len(), 1);
        assert!(run(&[say, act, saved, learn, saved]).is_empty(), "it went on working");
    }

    #[test]
    fn knows_when_the_service_does_not_answer() {
        let line = r#"{"type":"system","subtype":"api_retry","attempt":7,"max_retries":10,"retry_delay_ms":32966,"error_status":null,"error":"unknown"}"#;
        assert_eq!(tries_again(line), Some((7, 10)));
        assert_eq!(tries_again(r#"{"type":"system","subtype":"init"}"#), None);
    }

    #[test]
    fn a_silent_ai_is_not_away_and_the_first_failed_try_counts_after_an_outage() {
        let retry = r#"{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10}"#;
        for was_away in [false, true] {
            let program = if cfg!(windows) {
                let mut c = Command::new("powershell");
                c.args(["-NoProfile", "-Command"]);
                c.arg(format!(
                    "$null = [Console]::In.ReadLine(); '{retry}'; $null = [Console]::In.ReadLine()"
                ));
                c
            } else {
                let mut c = Command::new("sh");
                c.args(["-c", &format!("read x; echo '{retry}'; read x")]);
                c
            };
            let (to, said) = std::sync::mpsc::channel();
            let mut brain = Brain::start("test", 1, program, to, || ()).unwrap();
            if was_away {
                brain.presume_away();
            }
            brain.busy = true;
            assert!(!brain.is_away(), "it can be thinking");
            brain.ask("scroll").unwrap();
            let first = said.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
            assert!(matches!(first.1, Said::Away(1, 10)));
            assert_eq!(brain.is_away(), was_away);
        }
    }

    #[test]
    fn knows_a_message_that_was_taken_in() {
        assert!(is_taken(r#"{"type":"user","isReplay":true,"message":{"content":"x"}}"#));
        // The result of a tool is a user message too.
        assert!(!is_taken(r#"{"type":"user","message":{"content":[]}}"#));
        assert!(!is_taken(r#"{"type":"result","isReplay":true}"#));
    }

    #[test]
    fn reads_answers_and_failures() {
        let ok = r#"{"type":"result","subtype":"success","is_error":false,"result":" done "}"#;
        assert_eq!(result(ok), Some(Ok("done".into())));
        let limit = r#"{"type":"result","subtype":"success","is_error":true,"result":"limit reached"}"#;
        assert_eq!(result(limit), Some(Err("limit reached".into())));
        let bad = r#"{"type":"result","subtype":"error_during_execution","is_error":true}"#;
        assert_eq!(result(bad), Some(Err("error_during_execution".into())));
        assert_eq!(result(r#"{"type":"assistant"}"#), None);
        assert_eq!(result("not json"), None);
    }

    /// Claude starts a second program that does the clicking; Stop must end both.
    #[test]
    fn dropping_it_ends_what_it_started_too() {
        let file = std::env::temp_dir().join(format!("spacelaunch-family-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let path = file.display();
        let mut c = if cfg!(windows) {
            let mut c = Command::new("powershell");
            let inner = format!("while(1){{Add-Content '{path}' x; Start-Sleep -Milliseconds 50}}");
            c.args([
                "-NoProfile",
                "-Command",
                &format!("powershell -NoProfile -Command \"{inner}\""),
            ]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args([
                "-c",
                &format!("sh -c 'while :; do echo x >> \"{path}\"; sleep 0.05; done'; true"),
            ]);
            c
        };
        c.stdin(Stdio::piped());
        let brain = Brain::start("test", 1, c, std::sync::mpsc::channel().0, || ()).unwrap();
        let size = || std::fs::metadata(&file).map_or(0, |m| m.len());
        let until = Instant::now() + Duration::from_secs(90);
        while size() == 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(size() > 0, "it never ran");
        drop(brain);
        std::thread::sleep(Duration::from_millis(300));
        let after = size();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(size(), after, "still running");
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn knows_an_outage_from_a_mistake() {
        for why in [
            "the model server said 429: slow down",
            "API Error: 529 overloaded_error",
            "You've hit your usage limit, resets 3pm",
            "codex: ECONNREFUSED: Unable to connect",
            "cannot reach the model at http://127.0.0.1:1/v1: refused",
        ] {
            assert!(is_down(why), "{why}");
        }
        for why in [
            "the model server said 400: no such model",
            "Sign in to codex first: open it once in a terminal",
            "stopped after 40 steps",
            "I closed codex: it used a tool of its own, ls.",
        ] {
            assert!(!is_down(why), "{why}");
        }
    }
}
