//! The AI behind the orb: one program that stays open in the background, so it
//! remembers the talk so far and keeps the app the user shared.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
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
    child: Child,
    /// It and the program it starts, which does the clicking.
    family: Option<Family>,
    input: ChildStdin,
    used: Instant,
}

/// An answer, or why there is none, and from which brain.
pub type Answer = (u64, Result<String, String>);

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
        let errors = std::thread::spawn(move || {
            let mut kept = Vec::new();
            let mut err = err;
            // What came before a read error still helps; the rest only has to flow.
            let _ = (&mut err).take(LONGEST_ERROR).read_to_end(&mut kept);
            let _ = std::io::copy(&mut err, &mut std::io::sink());
            String::from_utf8_lossy(&kept).into_owned()
        });
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(answer) = result(&line) {
                    let _ = answers.send((id, answer));
                    wake();
                }
            }
            let errors = errors.join().unwrap_or_default();
            let last = errors
                .lines()
                .rfind(|l| !l.trim().is_empty())
                .unwrap_or("The AI closed.");
            let _ = answers.send((id, Err(last.trim_start_matches("spacelaunch: ").into())));
            wake();
        });
        Ok(Brain {
            name: name.into(),
            id,
            busy: false,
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
        (self.busy, self.used) = (true, Instant::now());
        Ok(())
    }

    pub fn answered(&mut self) {
        (self.busy, self.used) = (false, Instant::now());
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
        let until = Instant::now() + Duration::from_secs(20);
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
}
