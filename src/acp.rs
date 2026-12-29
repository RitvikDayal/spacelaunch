//! Other AI apps behind the orb, over the Agent Client Protocol (version 1):
//! JSON-RPC, one message per line. The AI app keeps its own sign-in and plan.
//! It gets SpaceLaunch's tools and must not use its own: what is on a screen
//! could talk it into running a command.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::config;
use crate::platform::Family;
use crate::skills::computer_use;

/// Kinds of tools that change files or run commands.
const ITS_OWN: [&str; 4] = ["execute", "edit", "delete", "move"];
const SIGN_IN_FIRST: i64 = -32000;

/// What a tool call said it is.
#[derive(Clone, Default)]
struct Tool {
    title: String,
    kind: String,
    /// The app itself marked it as a call to our server, as Codex does. It
    /// calls these "execute" too.
    marked: bool,
}

struct App<R, W> {
    name: String,
    from: R,
    to: W,
    calls: i64,
    /// The words of its last message since its last tool: at the end, the answer.
    said: String,
    message: Value,
    tools: HashMap<String, Tool>,
    /// It used a tool of its own without asking, so it has to go.
    strayed: bool,
}

/// Answer requests from `input` with this AI app, the way Claude Code's
/// stream-json does.
pub fn talk(
    input: impl BufRead,
    mut output: impl Write,
    name: &str,
    run: &[String],
    instructions: &str,
) -> Result<(), String> {
    let (program, args) = run.split_first().ok_or("no command")?;
    let found = config::find_program(program).ok_or_else(|| format!("{program} is not installed"))?;
    // An empty folder: nothing of the user's to read or change by accident.
    let room = config::path().ok_or("no settings folder")?.with_file_name("room");
    std::fs::create_dir_all(&room).map_err(|e| format!("{}: {e}", room.display()))?;
    let mut c = Command::new(&found);
    c.args(args)
        .current_dir(&room)
        .env("NoDefaultCurrentDirectoryInExePath", "1")
        .env(crate::orb::BY_ORB, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    c.envs(only_ours(&found).iter().copied());
    let mut child = c.spawn().map_err(|e| format!("{name} did not start: {e}"))?;
    // It and all it starts end with this.
    let family = Family::of(&child).inspect_err(|_| drop(child.kill()))?;
    let (Some(to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("no pipes".into());
    };
    let mut app = App::new(name, BufReader::new(from), to);
    let done = app.start(&room.to_string_lossy()).and_then(|session| {
        let mut guide = computer_use(instructions) + "\n\n";
        for line in input.lines() {
            let line = line.map_err(|e| e.to_string())?;
            let m: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
            let request = m["message"]["content"].as_str().unwrap_or_default();
            let answer = app.ask(&session, &(std::mem::take(&mut guide) + request));
            if app.strayed {
                return answer.map(|_| ());
            }
            let failed = answer.is_err();
            let said = answer.unwrap_or_else(|e| e);
            let result = json!({ "type": "result", "subtype": "success", "is_error": failed, "result": said });
            writeln!(output, "{result}")
                .and_then(|()| output.flush())
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    });
    drop(family);
    let _ = child.kill();
    let _ = child.wait();
    done
}

/// What makes an AI app that would not ask leave out its own tools.
fn only_ours(program: &Path) -> &'static [(&'static str, &'static str)] {
    match program.file_stem().and_then(|n| n.to_str()) {
        Some("opencode") => &[(
            "OPENCODE_CONFIG_CONTENT",
            r#"{"permission":{"*":"deny","spacelaunch*":"allow"}}"#,
        )],
        Some("codex-acp") => &[
            ("INITIAL_AGENT_MODE", "read-only"),
            (
                "CODEX_CONFIG",
                r#"{"model_reasoning_effort":"low","web_search":"disabled","features":{"shell_tool":false,"unified_exec":false,"apps":false,"browser_use":false,"browser_use_external":false,"computer_use":false,"multi_agent":false,"image_generation":false,"plugins":false,"hooks":false}}"#,
            ),
        ],
        _ => &[],
    }
}

impl<R: BufRead, W: Write> App<R, W> {
    fn new(name: &str, from: R, to: W) -> Self {
        App {
            name: name.into(),
            from,
            to,
            calls: 0,
            said: String::new(),
            message: Value::Null,
            tools: HashMap::new(),
            strayed: false,
        }
    }

    /// Greet it, and open a session that has SpaceLaunch's tools.
    fn start(&mut self, room: &str) -> Result<String, String> {
        let us = json!({ "name": "spacelaunch", "version": env!("CARGO_PKG_VERSION") });
        let hello = json!({ "protocolVersion": 1, "clientCapabilities": {}, "clientInfo": us });
        let version = self.call("initialize", hello)?["protocolVersion"].clone();
        if version != 1 {
            return Err(format!("{} speaks version {version} of the protocol, not 1", self.name));
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let settings = std::env::var("SPACELAUNCH_CONFIG").ok();
        let mut env = vec![json!({ "name": crate::orb::BY_ORB, "value": "1" })];
        env.extend(settings.map(|v| json!({ "name": "SPACELAUNCH_CONFIG", "value": v })));
        let tools = json!([{ "name": "spacelaunch", "command": exe, "args": [], "env": env }]);
        let session = self.call("session/new", json!({ "cwd": room, "mcpServers": tools }))?;
        let id = session["sessionId"].as_str().ok_or("it opened no session")?;
        Ok(id.into())
    }

    fn ask(&mut self, session: &str, request: &str) -> Result<String, String> {
        self.said.clear();
        self.tools.clear();
        let prompt = json!([{ "type": "text", "text": request }]);
        let end = self.call("session/prompt", json!({ "sessionId": session, "prompt": prompt }))?;
        match end["stopReason"].as_str() {
            Some("end_turn") => Ok(self.said.trim().into()),
            Some("refusal") => Err(format!("{} refused.", self.name)),
            why => Err(format!(
                "{} stopped early: {}",
                self.name,
                why.unwrap_or("no reason given")
            )),
        }
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        writeln!(self.to, "{message}")
            .and_then(|()| self.to.flush())
            .map_err(|_| format!("{} closed", self.name))
    }

    /// Ask for something, and serve the app until the answer comes.
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.calls += 1;
        let id = self.calls;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        let mut line = String::new();
        loop {
            line.clear();
            if self.from.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
                return Err(format!("{} closed", self.name));
            }
            // Some apps print other things there too.
            let Ok(mut m) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            match (m["method"].as_str(), m.get("id").is_some()) {
                (Some("session/update"), _) => self.update(&m["params"])?,
                (Some("session/request_permission"), true) => {
                    let outcome = self.may(&m["params"]);
                    self.send(&json!({ "jsonrpc": "2.0", "id": m["id"], "result": { "outcome": outcome } }))?;
                }
                (Some(_), true) => {
                    let error = json!({ "code": -32601, "message": "not available" });
                    self.send(&json!({ "jsonrpc": "2.0", "id": m["id"], "error": error }))?;
                }
                (Some(_), false) => {}
                (None, _) if m["id"] != id => {}
                (None, _) if m["error"].is_null() => return Ok(m["result"].take()),
                (None, _) if m["error"]["code"] == SIGN_IN_FIRST => {
                    return Err(format!("Sign in to {} first: open it once in a terminal", self.name));
                }
                (None, _) => {
                    let why = m["error"]["message"].as_str().unwrap_or("it failed");
                    return Err(format!("{}: {why}", self.name));
                }
            }
        }
    }

    fn update(&mut self, params: &Value) -> Result<(), String> {
        let u = &params["update"];
        match u["sessionUpdate"].as_str() {
            Some("agent_message_chunk") => {
                // Codex says what it is about to do in a message of its own.
                if u["messageId"] != self.message {
                    self.said.clear();
                    self.message = u["messageId"].clone();
                }
                self.said += u["content"]["text"].as_str().unwrap_or_default();
            }
            Some("tool_call") => {
                self.said.clear();
                self.check(u)?;
            }
            Some("tool_call_update") => self.check(u)?,
            _ => {}
        }
        Ok(())
    }

    /// Err when it runs a tool of its own. To wait for a yes is fine: `may` says no.
    fn check(&mut self, call: &Value) -> Result<(), String> {
        let tool = self.remember(call);
        let runs = ["in_progress", "completed"].iter().any(|s| call["status"] == *s);
        if !runs || tool.marked || !ITS_OWN.contains(&tool.kind.as_str()) {
            return Ok(());
        }
        self.strayed = true;
        Err(format!(
            "I closed {}: it used a tool of its own, {}. Only SpaceLaunch's tools are allowed here.",
            self.name, tool.title
        ))
    }

    /// What is known of a tool call. An update names only what changed.
    fn remember(&mut self, call: &Value) -> Tool {
        let id = call["toolCallId"].as_str().unwrap_or_default();
        let known = self.tools.entry(id.into()).or_default();
        for (new, old) in [(&call["title"], &mut known.title), (&call["kind"], &mut known.kind)] {
            if let Some(new) = new.as_str() {
                *old = new.into();
            }
        }
        // The mark comes from the app; the model writes only a tool's arguments.
        known.marked |= call["_meta"]["is_mcp_tool_call"] == true && call["rawInput"]["server"] == "spacelaunch";
        known.clone()
    }

    /// Yes to SpaceLaunch's tools, which ask the user themselves; no to all others.
    fn may(&mut self, params: &Value) -> Value {
        let tool = self.remember(&params["toolCall"]);
        // A command could have our name in its title, so the kind counts first.
        let named = ["", "other"].contains(&tool.kind.as_str()) && tool.title.to_lowercase().contains("spacelaunch");
        let ours = tool.marked || named;
        let wanted = if ours { "allow_once" } else { "reject_once" };
        let options = params["options"].as_array().into_iter().flatten();
        match options.into_iter().find(|o| o["kind"] == wanted) {
            Some(o) => json!({ "outcome": "selected", "optionId": o["optionId"] }),
            None => json!({ "outcome": "cancelled" }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(lines: &[Value]) -> App<std::io::Cursor<Vec<u8>>, Vec<u8>> {
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        App::new("Test", std::io::Cursor::new(text.into_bytes()), vec![])
    }
    fn sent(a: &App<std::io::Cursor<Vec<u8>>, Vec<u8>>) -> Vec<Value> {
        let text = String::from_utf8(a.to.clone()).unwrap();
        text.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }
    fn update(u: Value) -> Value {
        json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s", "update": u } })
    }
    fn says(text: &str) -> Value {
        update(json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } }))
    }
    fn wants(title: &str, kind: &str) -> Value {
        json!({ "jsonrpc": "2.0", "id": 9, "method": "session/request_permission", "params": {
            "sessionId": "s", "toolCall": { "toolCallId": "t", "title": title, "kind": kind },
            "options": [{ "optionId": "y", "kind": "allow_once" }, { "optionId": "a", "kind": "allow_always" },
                        { "optionId": "n", "kind": "reject_once" }] } })
    }
    fn end(why: &str) -> Value {
        json!({ "jsonrpc": "2.0", "id": 1, "result": { "stopReason": why } })
    }

    #[test]
    fn the_answer_is_what_it_said_after_its_last_tool() {
        let tool = update(json!({ "sessionUpdate": "tool_call", "toolCallId": "t", "title": "spacelaunch_look" }));
        let mut a = app(&[
            says("Let me look."),
            tool,
            says("It is "),
            says("408."),
            end("end_turn"),
        ]);
        assert_eq!(a.ask("s", "what is it?"), Ok("It is 408.".into()));
        let part = |id: &str, t: &str| {
            update(json!({ "sessionUpdate": "agent_message_chunk", "messageId": id, "content": { "text": t } }))
        };
        let mut a = app(&[
            part("1", "I will check."),
            part("2", "It is "),
            part("2", "409."),
            end("end_turn"),
        ]);
        assert_eq!(a.ask("s", "and now?"), Ok("It is 409.".into()));
        assert_eq!(
            app(&[says("x"), end("max_tokens")]).ask("s", "x").unwrap_err(),
            "Test stopped early: max_tokens"
        );
        assert_eq!(app(&[]).ask("s", "x").unwrap_err(), "Test closed");
    }

    #[test]
    fn only_our_tools_get_a_yes() {
        for (title, kind, option) in [
            ("look (spacelaunch MCP Server)", "other", "y"),
            ("spacelaunch_act", "", "y"),
            ("rm -rf spacelaunch", "execute", "n"),
            ("fetch https://x/spacelaunch", "fetch", "n"),
            ("delete_everything", "other", "n"),
        ] {
            let mut a = app(&[wants(title, kind), end("end_turn")]);
            a.ask("s", "x").unwrap();
            assert_eq!(sent(&a)[1]["result"]["outcome"]["optionId"], option, "{title}");
        }
    }

    #[test]
    fn a_command_it_runs_without_asking_ends_it() {
        let call = |s: &str| {
            update(
                json!({ "sessionUpdate": "tool_call", "toolCallId": "t", "title": "dir", "kind": "execute", "status": s }),
            )
        };
        let more = |s: &str| update(json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t", "status": s }));
        for lines in [
            [call("pending"), more("in_progress")],
            [call("in_progress"), end("end_turn")],
        ] {
            let mut a = app(&lines);
            assert!(a.ask("s", "x").unwrap_err().contains("a tool of its own, dir") && a.strayed);
        }
        // Refused, so it never ran.
        let mut a = app(&[
            call("pending"),
            wants("dir", "execute"),
            more("failed"),
            says("I cannot."),
            end("end_turn"),
        ]);
        assert_eq!(a.ask("s", "x"), Ok("I cannot.".into()));
    }

    #[test]
    fn knows_our_tools_when_codex_calls_them_commands() {
        let call = |meta: bool, server: &str| {
            update(
                json!({ "sessionUpdate": "tool_call", "toolCallId": "t", "title": "spacelaunch: apps", "kind": "execute",
                "status": "in_progress", "rawInput": { "server": server, "tool": "apps" }, "_meta": { "is_mcp_tool_call": meta } }),
            )
        };
        let mut a = app(&[
            call(true, "spacelaunch"),
            wants("spacelaunch: apps", "execute"),
            end("end_turn"),
        ]);
        a.ask("s", "x").unwrap();
        assert_eq!(sent(&a)[1]["result"]["outcome"]["optionId"], "y");
        assert!(app(&[call(false, "spacelaunch")]).ask("s", "x").is_err());
        assert!(app(&[call(true, "mail")]).ask("s", "x").is_err());
    }

    #[test]
    fn says_when_to_sign_in() {
        let no = json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": -32000, "message": "auth_required" } });
        assert!(app(&[no]).start("/x").unwrap_err().starts_with("Sign in to Test first"));
        let old = json!({ "jsonrpc": "2.0", "id": 1, "result": { "protocolVersion": 2 } });
        assert!(app(&[old]).start("/x").unwrap_err().contains("version 2"));
    }
}
