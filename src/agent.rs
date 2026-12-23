//! `spacelaunch run`: gives a model the tools directly, over the chat API that
//! Ollama, llama.cpp, LM Studio, DeepSeek, xAI and OpenAI all speak. The model
//! gets these tools and nothing else: no shell and no files.

use std::io::{BufRead, Write};
use std::time::Duration;

use serde_json::{Value, json};

use crate::mcp::{INSTRUCTIONS, Session, call, tools};
use crate::skills::computer_use;

/// How the orb says which app the user is in.
pub const FRONT: &str = "App in front: ";
const MAX_STEPS: usize = 40;
/// Old screens are cut to this, so a small context window lasts.
const OLD_RESULT: usize = 300;

#[derive(Clone)]
pub struct Model {
    pub url: String,
    pub name: String,
    pub key: Option<String>,
}

/// Screens go to this address, so plain http is only for this computer.
fn check_url(url: &str) -> Result<bool, String> {
    let uri: ureq::http::Uri = url.parse().map_err(|_| format!("{url:?} is not a web address"))?;
    let host = uri.host().unwrap_or_default();
    let local = matches!(host, "127.0.0.1" | "localhost" | "[::1]");
    match uri.scheme_str() {
        Some("https") => Ok(local),
        Some("http") if local => Ok(true),
        _ => Err("use https, or http on this computer only: screenshots are sent there".into()),
    }
}

/// One request to the model; returns its message.
pub fn chat(model: &Model) -> Result<impl FnMut(&Value) -> Result<Value, String>, String> {
    let local = check_url(&model.url)?;
    // A local model can take minutes for its first answer.
    let mut config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(600)))
        .max_redirects(0)
        .http_status_as_error(false);
    if local {
        config = config.proxy(None);
    }
    let agent: ureq::Agent = config.build().into();
    let url = format!("{}/chat/completions", model.url.trim_end_matches('/'));
    let auth = model.key.as_ref().map(|k| format!("Bearer {}", k.trim()));
    let name = model.name.clone();
    Ok(move |messages: &Value| {
        let functions: Vec<Value> = tools()
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| {
                json!({ "type": "function", "function": {
                "name": t["name"], "description": t["description"], "parameters": t["inputSchema"] } })
            })
            .collect();
        let mut body = json!({ "model": name, "messages": messages, "tools": functions });
        if local {
            // Thinking out loud makes a click take many times longer.
            body["chat_template_kwargs"] = json!({ "enable_thinking": false });
        }
        let mut request = agent.post(&url).header("content-type", "application/json");
        if let Some(auth) = &auth {
            request = request.header("authorization", auth);
        }
        let mut reply = request
            .send(body.to_string())
            .map_err(|e| format!("cannot reach the model at {url}: {e}"))?;
        let text = reply
            .body_mut()
            .read_to_string()
            .map_err(|e| format!("the model's answer was cut off: {e}"))?;
        if !reply.status().is_success() {
            let short: String = text.chars().take(400).collect();
            return Err(format!("the model server said {}: {short}", reply.status()));
        }
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("the model server did not send JSON: {e}"))?;
        // A cut-off answer can hold half an action.
        if v["choices"][0]["finish_reason"] == "length" {
            return Err("the model ran out of room; give it a larger context".into());
        }
        match &v["choices"][0]["message"] {
            Value::Null => Err("the model server sent no message".into()),
            m => Ok(m.clone()),
        }
    })
}

/// Drop old screenshots and shorten old control lists.
fn forget(messages: &mut Vec<Value>) {
    messages.retain(|m| !(m["role"] == "user" && m["content"].is_array()));
    for m in messages.iter_mut().filter(|m| m["role"] == "tool") {
        let old = m["content"].as_str().unwrap_or_default();
        if old.chars().count() > OLD_RESULT {
            m["content"] = json!(format!(
                "{}… (old screen, left out)",
                old.chars().take(OLD_RESULT).collect::<String>()
            ));
        }
    }
}

/// Let the model work until it answers without using a tool.
pub fn run(
    messages: &mut Vec<Value>,
    images: bool,
    mut chat: impl FnMut(&Value) -> Result<Value, String>,
    mut tool: impl FnMut(&str, &Value) -> Result<Vec<Value>, String>,
) -> Result<String, String> {
    for _ in 0..MAX_STEPS {
        let message = chat(&json!(messages))?;
        let calls = message["tool_calls"].as_array().cloned().unwrap_or_default();
        if calls.is_empty() {
            let said = message["content"].as_str().unwrap_or_default().trim().to_string();
            messages.push(json!({ "role": "assistant", "content": said }));
            return Ok(said);
        }
        forget(messages);
        let mut said = json!({ "role": "assistant", "content": message["content"], "tool_calls": calls });
        // DeepSeek refuses the next request without it.
        if let Some(r) = message.get("reasoning_content") {
            said["reasoning_content"] = r.clone();
        }
        messages.push(said);
        let mut screen = None;
        for c in &calls {
            let name = c["function"]["name"].as_str().unwrap_or_default();
            let raw = &c["function"]["arguments"];
            // Most servers send the arguments as text, some as an object.
            let args = raw.as_str().map_or_else(
                || Ok(raw.clone()),
                |s| serde_json::from_str(if s.is_empty() { "{}" } else { s }),
            );
            let result = match args {
                Ok(args) => {
                    eprintln!("> {name} {args}");
                    tool(name, &args)
                }
                Err(e) => Err(format!("the arguments are not JSON: {e}")),
            };
            let parts = result.unwrap_or_else(|e| vec![json!({ "type": "text", "text": format!("error: {e}") })]);
            let text: Vec<&str> = parts.iter().filter_map(|p| p["text"].as_str()).collect();
            messages.push(json!({ "role": "tool", "tool_call_id": c["id"], "content": text.join("\n") }));
            if let Some(p) = parts.iter().find(|p| p["type"] == "image") {
                screen = p["data"].as_str().map(String::from);
            }
        }
        if let Some(data) = screen.filter(|_| images) {
            messages.push(json!({ "role": "user", "content": [
                { "type": "text", "text": "The app now:" },
                { "type": "image_url", "image_url": { "url": format!("data:image/jpeg;base64,{data}") } } ] }));
        }
    }
    Err(format!("stopped after {MAX_STEPS} steps"))
}

pub fn start(task: &str, images: bool, model: &Model, mut session: Session) -> Result<String, String> {
    let mut messages = vec![
        json!({ "role": "system", "content": INSTRUCTIONS }),
        json!({ "role": "user", "content": task }),
    ];
    run(&mut messages, images, chat(model)?, |name, args| {
        call(&mut session, images, name, args)
    })
}

/// Keep the system message and the last requests, whole ones only: servers
/// refuse a tool result without its call.
fn keep_recent(messages: &mut Vec<Value>) {
    const REQUESTS: usize = 8;
    let asked = |m: &Value| m["role"] == "user" && m["content"].is_string();
    let starts: Vec<usize> = (0..messages.len()).filter(|i| asked(&messages[*i])).collect();
    if let Some(over) = starts.len().checked_sub(REQUESTS) {
        messages.drain(1..starts[over]);
    }
}

/// The app to attach before the model is asked: the one in front, unless the
/// request starts by naming another. Saves a turn, and small models forget to.
fn front_app(message: &str) -> Option<&str> {
    let mut lines = message.lines();
    let app = lines.next()?.strip_prefix(FRONT)?;
    let said = lines.next()?.strip_prefix("The user said: ")?;
    let first = said.split_whitespace().next()?.to_lowercase();
    (!["open", "launch", "use", "ask", "switch"].contains(&first.as_str())).then_some(app)
}

/// `spacelaunch talk`: the AI behind the orb, for a model without a program of
/// its own. Speaks the part of Claude Code's stream-json the orb uses.
pub fn talk(
    input: impl BufRead,
    mut output: impl Write,
    images: bool,
    model: &Model,
    mut session: Session,
) -> Result<(), String> {
    let mut chat = chat(model)?;
    let mut messages = vec![json!({ "role": "system", "content": computer_use() })];
    for line in input.lines() {
        let line = line.map_err(|e| e.to_string())?;
        let m: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        let before = messages.len();
        messages.push(json!({ "role": "user", "content": m["message"]["content"] }));
        let mut first = front_app(m["message"]["content"].as_str().unwrap_or_default());
        let mut ask = |messages: &Value| match first.take() {
            Some(app) => Ok(
                json!({ "content": null, "tool_calls": [{ "id": "front", "type": "function",
                "function": { "name": "attach", "arguments": json!({ "app": app }).to_string() } }] }),
            ),
            None => chat(messages),
        };
        let answer = run(&mut messages, images, &mut ask, |name, args| {
            call(&mut session, images, name, args)
        });
        if answer.is_err() {
            // Half a turn would make every later request fail too.
            messages.truncate(before);
        }
        keep_recent(&mut messages);
        let failed = answer.is_err();
        let said = answer.unwrap_or_else(|e| e);
        let result = json!({ "type": "result", "subtype": "success", "is_error": failed, "result": said });
        writeln!(output, "{result}")
            .and_then(|()| output.flush())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_http_is_only_for_this_computer() {
        for ok in [
            "http://127.0.0.1:11434/v1",
            "http://localhost:8080/v1",
            "https://api.deepseek.com",
        ] {
            assert!(check_url(ok).is_ok(), "{ok}");
        }
        for bad in [
            "http://192.168.1.5:11434/v1",
            "http://127.0.0.1.evil.example/v1",
            "http://127.0.0.1@evil.example/v1",
            "ftp://x",
            "x",
        ] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_app_in_front_is_shared_first() {
        let m = |said: &str| format!("{FRONT}msedge\nThe user said: {said}\n");
        assert_eq!(front_app(&m("search for x")), Some("msedge"));
        assert_eq!(front_app(&m("Use Calculator to add 2 and 3")), None);
        assert_eq!(front_app(&m("Open Prime Video")), None);
        assert_eq!(front_app("The user said: search for x"), None);
    }

    #[test]
    fn a_long_talk_keeps_whole_requests() {
        let mut m = vec![json!({ "role": "system", "content": "s" })];
        for i in 0..20 {
            m.push(json!({ "role": "user", "content": format!("q{i}") }));
            m.push(json!({ "role": "assistant", "tool_calls": [] }));
            m.push(json!({ "role": "tool", "content": "r" }));
            m.push(json!({ "role": "assistant", "content": "a" }));
            keep_recent(&mut m);
        }
        assert_eq!(
            (m.len(), &m[0]["content"], &m[1]["content"]),
            (33, &json!("s"), &json!("q12"))
        );
    }

    #[test]
    fn runs_tools_and_keeps_only_the_newest_screen() {
        let mut turn = 0;
        let mut sent = Vec::new();
        let chat = |m: &Value| {
            sent.push(m.clone());
            turn += 1;
            Ok(match turn {
                1 => {
                    json!({ "tool_calls": [{ "id": "a", "function": { "name": "attach", "arguments": "{\"app\":\"x\"}" } }] })
                }
                2 => {
                    json!({ "tool_calls": [{ "id": "b", "function": { "name": "act", "arguments": { "lines": ["wait 1"] } } }] })
                }
                3 => json!({ "tool_calls": [{ "id": "c", "function": { "name": "act", "arguments": "{oops" } }] }),
                _ => json!({ "content": " done " }),
            })
        };
        let mut used = Vec::new();
        let tool = |name: &str, args: &Value| {
            used.push((name.to_string(), args.clone()));
            Ok(vec![
                json!({ "type": "text", "text": "y".repeat(900) }),
                json!({ "type": "image", "data": "QQ==" }),
            ])
        };
        let mut talk = vec![json!({ "role": "user", "content": "t" })];
        assert_eq!(run(&mut talk, true, chat, tool).unwrap(), "done");
        assert_eq!(talk.last().unwrap()["content"], "done", "the next request follows on");
        assert_eq!(
            used,
            [
                ("attach".into(), json!({ "app": "x" })),
                ("act".into(), json!({ "lines": ["wait 1"] }))
            ]
        );
        let third = sent[2].to_string();
        assert_eq!(third.matches("image_url\":{").count(), 1, "one screenshot");
        assert_eq!(third.matches(&"y".repeat(900)).count(), 1, "one full control list");
        assert!(sent[3].to_string().contains("not JSON"));
    }
}
