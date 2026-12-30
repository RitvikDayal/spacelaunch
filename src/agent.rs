//! `spacelaunch run`: gives a model the tools directly, over the chat API that
//! Ollama, llama.cpp, LM Studio, DeepSeek, xAI and OpenAI all speak. The model
//! gets these tools and nothing else: no shell and no files.

use std::cell::Cell;
use std::io::{BufRead, BufReader, Write};
use std::sync::LazyLock;
use std::sync::mpsc::channel;
use std::time::Duration;

use regex::Regex;
use serde_json::{Value, json};

use crate::hand::{LEFT_OUT, ONLY_SHOWS, SAID_NO, STOPPED};
use crate::mcp::{INSTRUCTIONS, Session, act_as_written, call, tools};
use crate::reply::{Reply, Written};
use crate::responses;
use crate::skills::computer_use;

/// How the orb says which app the user is in.
pub const FRONT: &str = "App in front: ";
pub const SAID: &str = "The user said: ";
const LEARN_IT: &str = "The user just told you how this is done. If it worked, call `learn` once: the app, the task in the words of their first request, and the lines to send again. Then answer: ok";
const MAX_STEPS: usize = 40;
/// After this many tries in a row that failed, the user is asked instead.
const MAX_FAILED: usize = 4;
/// So often in a row it may be told that nothing changes; the first time is after three steps.
const MAX_STILL: usize = 4;
/// Old screens are cut to this, so a small context window lasts.
const OLD_RESULT: usize = 300;

#[derive(Clone)]
pub struct Model {
    pub url: String,
    pub name: String,
    pub key: Option<String>,
    /// Let a local model think first: slower, and some cannot do without.
    pub think: bool,
    /// See `Hand::thousandths`.
    pub thousandths: bool,
}

/// The server alone: the rest of an address can hold a key.
pub fn server_of(url: &str) -> String {
    let uri: Option<ureq::http::Uri> = url.parse().ok();
    let host = uri.as_ref().and_then(|u| u.host());
    let port = uri.as_ref().and_then(|u| u.port_u16());
    host.map_or("its address".into(), |h| {
        format!("{h}{}", port.map_or(String::new(), |p| format!(":{p}")))
    })
}

/// Screens go to this address, so plain http is only for this computer.
pub fn check_url(url: &str) -> Result<bool, String> {
    let uri: ureq::http::Uri = url.parse().map_err(|_| "that is not a web address")?;
    let host = uri.host().unwrap_or_default();
    let local = matches!(host, "127.0.0.1" | "localhost" | "[::1]");
    match uri.scheme_str() {
        Some("https") => Ok(local),
        Some("http") if local => Ok(true),
        _ => {
            Err("use https, or http on this computer only: what is on your screen or what you say is sent there".into())
        }
    }
}

/// False for models that by their name only speak, listen, draw or compare.
pub fn can_chat(name: &str) -> bool {
    const OTHER: [&str; 10] = [
        "live",
        "realtime",
        "audio",
        "transcribe",
        "tts",
        "whisper",
        "image",
        "embedding",
        "moderation",
        "sora",
    ];
    !name.split(['-', '/', '_']).any(|part| OTHER.contains(&part)) && !name.contains("dall-e")
}

/// What a server said about a failed request. Some repeat part of the key.
/// Some servers repeat the key in what they say.
pub fn why_refused(status: u16, text: &str, key: Option<&str>) -> String {
    let key = key.map(str::trim).filter(|k| !k.is_empty());
    let text = &key.map_or(text.to_string(), |k| text.replace(k, "[your key]"));
    let about_key = text.to_lowercase().contains("api key") || text.contains("api_key");
    if matches!(status, 401 | 403) || status == 400 && about_key {
        return "The key was not accepted. Check it on the provider's page, then save it again in Settings.".into();
    }
    if text.contains("reasoning_effort") || text.contains("not a chat model") {
        return "This model does not work with SpaceLaunch. Pick another one in Settings.".into();
    }
    let short: String = text.chars().take(400).collect();
    format!("the model server said {status}: {short}")
}

/// The messages with every picture taken out, for models that only read.
fn without_pictures(messages: &Value) -> Value {
    let mut all = messages.clone();
    for m in all.as_array_mut().into_iter().flatten() {
        if let Some(parts) = m["content"].as_array_mut() {
            parts.retain(|p| p["type"] != "image_url");
        }
    }
    all
}

/// The models a server offers, newest first. Also tells whether the key works.
pub fn models(url: &str, key: Option<&str>) -> Result<Vec<String>, String> {
    let local = check_url(url)?;
    let mut config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(if local { 3 } else { 20 })))
        .max_redirects(0)
        .http_status_as_error(false);
    if local {
        config = config.proxy(None);
    }
    let agent: ureq::Agent = config.build().into();
    let get = |what: &str| {
        let mut request = agent.get(format!("{}/{what}", url.trim_end_matches('/')));
        if let Some(k) = key {
            request = match url.starts_with("https://api.anthropic.com/") {
                // Its list does not follow the others, only its chat does.
                true => request
                    .header("x-api-key", k.trim())
                    .header("anthropic-version", "2023-06-01"),
                false => request.header("authorization", format!("Bearer {}", k.trim())),
            };
        }
        let mut reply = request.call().map_err(|e| match local {
            true => "Not running. Start it, then look again.".to_string(),
            false => format!("Could not reach the server: {e}"),
        })?;
        let text = reply.body_mut().read_to_string().map_err(|e| e.to_string())?;
        match reply.status().is_success() {
            true => Ok(text),
            false => Err(why_refused(reply.status().as_u16(), &text, key)),
        }
    };
    if url.starts_with("https://openrouter.ai/") {
        // It lists its models to anyone, so that does not test the key.
        get("key")?;
    }
    let text = get("models")?;
    let v: Value = serde_json::from_str(&text).map_err(|_| "The server did not send a list of models.")?;
    let mut found: Vec<(i64, String)> = v["data"]
        .as_array()
        .ok_or("The server did not send a list of models.")?
        .iter()
        // Some servers say what each model takes, and without tools it cannot act.
        .filter(|m| {
            m["supported_parameters"]
                .as_array()
                .is_none_or(|p| p.contains(&json!("tools")))
        })
        .filter_map(|m| Some((m["created"].as_i64().unwrap_or(0), m["id"].as_str()?.to_string())))
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    Ok(found.into_iter().map(|(_, id)| id).collect())
}

const RETRY: Duration = Duration::from_secs(1);

/// One request to the model; returns its answer, which may still be coming.
/// `images` turns false when the model refuses pictures, so it may not click by
/// coordinates it never saw.
pub fn chat<'a>(
    model: &Model,
    images: &'a Cell<bool>,
    sessions: bool,
) -> Result<impl FnMut(&Value) -> Result<Reply, String> + use<'a>, String> {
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
    let ours = responses::speaks(&model.url);
    let way = if ours { "responses" } else { "chat/completions" };
    let url = format!("{}/{way}", model.url.trim_end_matches('/'));
    let auth = model.key.as_ref().map(|k| format!("Bearer {}", k.trim()));
    let (name, think) = (model.name.clone(), model.think);
    // Some models only take tools when told not to reason, others do not know the word.
    let mut no_effort = false;
    // Some want a word on their thinking in every answer, also where they gave none.
    let mut wants_thoughts = false;
    Ok(move |messages: &Value| {
        let mut messages = std::borrow::Cow::Borrowed(messages);
        let functions: Vec<Value> = tools(sessions)
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| {
                json!({ "type": "function", "function": {
                "name": t["name"], "description": t["description"], "parameters": t["inputSchema"] } })
            })
            .collect();
        let mut body = json!({ "model": name, "tools": functions, "stream": true });
        if local {
            // Thinking out loud makes a click take many times longer.
            body["chat_template_kwargs"] = json!({ "enable_thinking": think });
        }
        loop {
            if !images.get() {
                messages = std::borrow::Cow::Owned(without_pictures(&messages));
            }
            if ours {
                body = responses::body(&name, &messages, &functions, !no_effort);
            } else {
                body["messages"] = messages.clone().into_owned();
                if no_effort {
                    body["reasoning_effort"] = json!("none");
                }
                let sent = body["messages"].as_array_mut().filter(|_| wants_thoughts);
                for m in sent.into_iter().flatten().filter(|m| m["role"] == "assistant") {
                    if m["reasoning_content"].is_null() {
                        m["reasoning_content"] = json!("");
                    }
                }
            }
            let send = || {
                let mut request = agent.post(&url).header("content-type", "application/json");
                if let Some(auth) = &auth {
                    request = request.header("authorization", auth);
                }
                request.send(body.to_string())
            };
            let mut reply = send();
            // Nothing has run on this answer yet, so asking once more is safe.
            let blip = match &reply {
                Ok(r) => matches!(r.status().as_u16(), 429 | 500 | 502 | 503 | 529),
                Err(ureq::Error::Timeout(_)) => false,
                Err(_) => true,
            };
            if blip {
                std::thread::sleep(RETRY);
                reply = send();
            }
            let mut reply = reply.map_err(|e| {
                let hint = if local {
                    ". Is the model's program running on this computer?"
                } else {
                    ""
                };
                format!("cannot reach the model at {}: {e}{hint}", server_of(&url))
            })?;
            let streams = reply
                .headers()
                .get("content-type")
                .and_then(|t| t.to_str().ok())
                .is_some_and(|t| t.starts_with("text/event-stream"));
            if reply.status().is_success() && streams {
                return Ok(Reply::stream(BufReader::new(reply.into_body().into_reader())));
            }
            let text = reply
                .body_mut()
                .read_to_string()
                .map_err(|e| format!("the model's answer was cut off: {e}"))?;
            if !reply.status().is_success() {
                let status = reply.status().as_u16();
                if status == 400
                    && !no_effort
                    && (text.contains("reasoning_effort") || text.contains("reasoning.effort"))
                {
                    no_effort = true;
                    continue;
                }
                if status == 400 && !wants_thoughts && text.contains("reasoning_content") {
                    wants_thoughts = true;
                    continue;
                }
                let about_pictures = text.contains("image") || text.contains("vision") || text.contains("multimodal");
                if matches!(status, 400 | 404 | 415 | 422) && images.get() && about_pictures {
                    images.set(false);
                    continue;
                }
                return Err(why_refused(
                    status,
                    &text,
                    auth.as_deref().and_then(|a| a.strip_prefix("Bearer ")),
                ));
            }
            let v: Value =
                serde_json::from_str(&text).map_err(|e| format!("the model server did not send JSON: {e}"))?;
            let first = &v["choices"][0];
            return match &first["message"] {
                Value::Null => Err("the model server sent no message".into()),
                m => Ok(Reply::whole(m.clone(), &first["finish_reason"])),
            };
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

/// What a model does with a tool.
pub enum Use<'a> {
    Tool(&'a str, &'a Value),
    /// `act` in this app, with the lines the model is still writing.
    Lines(&'a Value, &'a mut dyn Iterator<Item = String>),
}

fn use_it(session: &mut Session, images: bool, what: Use) -> Result<Vec<Value>, String> {
    let mut done = match what {
        Use::Tool(name, args) => call(session, images, name, args),
        Use::Lines(app, lines) => act_as_written(session, images, app, lines),
    };
    if session.take_no()
        && let Ok(parts) = &mut done
    {
        parts.push(json!({ "type": NO }));
    }
    done
}

/// Let the model work until it answers without using a tool.
pub fn run(
    messages: &mut Vec<Value>,
    images: bool,
    chat: impl FnMut(&mut Vec<Value>) -> Result<Reply, String>,
    mut tool: impl FnMut(Use) -> Result<Vec<Value>, String>,
) -> Result<String, String> {
    let mut acted = false;
    let answer = work(messages, images, chat, |what| {
        acted |= match what {
            Use::Lines(..) | Use::Tool("act", _) => true,
            Use::Tool("sessions", args) => !matches!(args["do"].as_str(), Some("list" | "read")),
            _ => false,
        };
        tool(what)
    });
    // Asking for the same again could do it twice.
    answer.map_err(|e| match acted {
        true => format!("{e}. Some steps were already done, so check the app before you ask again"),
        false => e,
    })
}

/// The instructions, with what the user allows now.
fn told(instructions: &str, session: &Session) -> String {
    match session.only_shows() {
        true => format!("{instructions}\n\nNow {ONLY_SHOWS}."),
        false => instructions.into(),
    }
}

/// What goes with a screenshot. It is a message of its own, which some models
/// take for a new request, so it says what they are still doing.
fn now(messages: &[Value], acted: bool) -> String {
    let start = requests(messages).pop().unwrap_or(messages.len());
    let texts = messages[start..]
        .iter()
        .filter(|m| m["role"] == "user" && m["content"] != SENT_BACK);
    let asked: Vec<_> = texts
        .filter_map(|m| m["content"].as_str())
        .map(|a| said_in(a).map_or(a, |(_, said, _)| said))
        .map(|said| format!("{said:?}"))
        .collect();
    format!(
        "The app now. The request was: {}. {}",
        asked.join(", then "),
        match acted {
            _ if messages
                .first()
                .and_then(|m| m["content"].as_str())
                .is_some_and(|s| s.contains(ONLY_SHOWS)) =>
                "If you have pointed at the next step, answer now with what to do there. If not, show it with `point`.",
            true =>
                "If it is not done yet, send the next lines with `act`, other ones if the last failed. If it is done, say so.",
            false => "Nothing has been done yet, only looked at. If it needs doing, send the lines with `act`.",
        }
    )
}

/// Why a tool did not do all it was told.
fn failure(result: &Result<Vec<Value>, String>) -> Option<String> {
    let parts = match result {
        Ok(parts) => parts,
        Err(e) => return Some(e.clone()),
    };
    let lines = parts.iter().filter_map(|p| p["text"].as_str()).flat_map(str::lines);
    let mut why = lines.filter_map(|l| l.strip_prefix("FAILED: ").or_else(|| l.strip_prefix("UNCONFIRMED: ")));
    why.next().map(String::from)
}

/// In the user's place, so without the reason: that can hold words from the app.
const SENT_BACK: &str = "Your last step failed; see its result above. Look at the app and finish what I asked for, unless it is done after all or cannot be done. I have not seen your answer, so give me all of it again.";

/// Goes with a result when the user said no to a part of it, and never to the model.
const NO: &str = "no";

/// Whether the user did not allow it.
fn take_no(result: &mut Result<Vec<Value>, String>) -> bool {
    match result {
        Ok(parts) => {
            let all = parts.len();
            parts.retain(|p| p["type"] != NO);
            parts.len() < all
        }
        // An error with an app's own words begins with ours.
        Err(e) => e.starts_with(SAID_NO),
    }
}

/// Whether the lines of an `act` were not all done, or would not be. After a "No" too.
pub(crate) fn is_unfinished(result: &Result<Vec<Value>, String>) -> bool {
    let left = |l: &str| {
        l == LEFT_OUT
            || ["FAILED: ", "would fail: ", "NOT RUN: "]
                .iter()
                .any(|s| l.starts_with(s))
    };
    match result {
        Ok(parts) => {
            let mut lines = parts.iter().filter_map(|p| p["text"].as_str()).flat_map(str::lines);
            lines.any(left)
        }
        Err(e) => !e.contains(ONLY_SHOWS),
    }
}

/// Whether several steps in a row changed nothing by now. None: it only waited, checked or failed.
fn is_still(result: &Result<Vec<Value>, String>) -> Option<bool> {
    let texts = || result.iter().flatten().filter_map(|p| p["text"].as_str());
    if texts().any(|t| t == crate::mcp::NO_EFFECT) {
        return Some(true);
    }
    let acts = |l: &str| {
        l.strip_prefix("ok: ")
            .is_some_and(|l| !l.starts_with("wait") && !l.starts_with("check"))
    };
    texts().flat_map(str::lines).any(acts).then_some(false)
}

/// Whether an answer asks something or says that it did not work, so it claims nothing.
/// shortcut: in English only; in other languages it costs one more turn.
fn admits(said: &str) -> bool {
    static NO: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)[?\u{ff1f}]|n['\u{2019}]t\b|\b(no|not|cannot|unable|failed|missing|cancell?ed|stopped)\b")
            .expect("a pattern of ours")
    });
    // How answers end that claim success.
    static POLITE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)((is there|do you need|can i (do|help with)) )?\banything else\b[^.!?]*[.!?]?|\blet me know\b[^.!?]*[.!?]?|\bno (problem|worrie|error|issue)s?\b")
            .expect("a pattern of ours")
    });
    NO.is_match(&POLITE.replace_all(said, ""))
}

fn work(
    messages: &mut Vec<Value>,
    images: bool,
    mut chat: impl FnMut(&mut Vec<Value>) -> Result<Reply, String>,
    mut tool: impl FnMut(Use) -> Result<Vec<Value>, String>,
) -> Result<String, String> {
    let mut last = (Value::Null, 0);
    let (mut why, mut failed) = (None::<String>, 0);
    let mut acted = false;
    let mut unsaved = 0;
    let (mut unfinished, mut sent_back, mut still) = (false, false, 0);
    for step in 1..=MAX_STEPS {
        let before = messages.len();
        let mut reply = chat(messages)?;
        if messages.len() > before {
            // The user said more, so what failed or was done twice counts anew.
            (last, why, failed) = ((Value::Null, 0), None, 0);
            (unfinished, still) = (false, 0);
        }
        let mut results = Vec::new();
        let (mut only_learned, mut only_lessons) = (true, true);
        while let Some(name) = reply.call(results.len())? {
            let i = results.len();
            // Whether it is the same call a third time shows only at its end.
            let written = if name == "act" && last.1 < 2 {
                reply.act(i, |app, lines| tool(Use::Lines(app, lines)))?
            } else {
                reply.whole_arguments(i)?.map(Written::Whole)
            };
            let args = reply.whole_arguments(i)?.unwrap_or_default();
            eprintln!("> {name} {args}");
            let this = json!([name, args]);
            last = if last.0 == this { (this, last.1 + 1) } else { (this, 1) };
            results.push(match written {
                Ok(Written::Ran(done, false)) => done,
                Ok(Written::Ran(done, true)) => done.map(|mut parts| {
                    parts.push(json!({ "type": "text", "text": "error: the lines after these could not be read" }));
                    parts
                }),
                Ok(Written::Whole(_)) if last.1 > 2 => Err(
                    "you already did exactly this twice. Do something else, or tell the user what is in the way".into(),
                ),
                // The user waits for the answer while it rewords what it learned.
                Ok(Written::Whole(_)) if name == "learn" && unsaved > 1 => {
                    Err("enough tries to save this. Answer the user".into())
                }
                Ok(Written::Whole(args)) => tool(Use::Tool(&name, &args)),
                Err(e) => Err(e),
            });
            let refused = results.last_mut().is_some_and(take_no);
            if let Some(result) = results.last() {
                // Neither the calls after it nor another turn.
                if let Err(e) = result
                    && e.starts_with(STOPPED)
                {
                    return Err(STOPPED.into());
                }
                acted |= name == "act" && result.is_ok();
                if name == "act" {
                    unfinished = !refused && is_unfinished(result);
                    still = match is_still(result) {
                        // The user took part.
                        _ if refused => 0,
                        Some(true) => still + 1,
                        Some(false) => 0,
                        None => still,
                    };
                } else if name == "open" && result.is_ok() {
                    unfinished = false;
                }
                only_lessons &= name == "learn";
                only_learned &= name == "learn" && result.is_ok();
                let repeated = last.1 > 2;
                match failure(result) {
                    // It says nothing about the task itself.
                    _ if name == "learn" => unsaved += usize::from(result.is_err()),
                    Some(e) if !repeated => (why, failed) = (Some(e), failed + 1),
                    Some(_) => failed += 1,
                    None => (why, failed) = (None, 0),
                }
            }
        }
        let message = reply.message()?;
        let goes_back = |said: &str| unfinished && !sent_back && step < MAX_STEPS && !admits(said);
        if results.is_empty() {
            let said = message["content"].as_str().unwrap_or_default().to_string();
            let again = goes_back(&said);
            // Some services refuse an empty one that others follow.
            if !again || !said.is_empty() {
                messages.push(message);
            }
            if again {
                sent_back = true;
                messages.push(json!({ "role": "user", "content": SENT_BACK }));
                continue;
            }
            return Ok(said);
        }
        // It answered and saved what it learned in one go, so asking again would add nothing.
        let said = message["content"].as_str().unwrap_or_default().trim().to_string();
        let done = only_learned && !said.is_empty();
        // Enough tries to save it.
        let quits = only_lessons && (unsaved > 1 && !said.is_empty() || unsaved > MAX_FAILED);
        let again = (done || quits && !said.is_empty()) && goes_back(&said);
        forget(messages);
        messages.push(message);
        let mut screen = None;
        for (i, result) in results.into_iter().enumerate() {
            let parts = result.unwrap_or_else(|e| vec![json!({ "type": "text", "text": format!("error: {e}") })]);
            let text: Vec<&str> = parts.iter().filter_map(|p| p["text"].as_str()).collect();
            messages.push(json!({ "role": "tool", "tool_call_id": reply.id(i), "content": text.join("\n") }));
            if let Some(p) = parts.iter().find(|p| p["type"] == "image") {
                screen = p["data"].as_str().map(String::from);
            }
        }
        if again {
            sent_back = true;
            messages.push(json!({ "role": "user", "content": SENT_BACK }));
            continue;
        }
        if done {
            // So the next request does not look like more of this one.
            messages.push(json!({ "role": "assistant", "content": said }));
            return Ok(said);
        }
        if let Some(data) = screen.filter(|_| images) {
            messages.push(json!({ "role": "user", "content": [
                { "type": "text", "text": now(messages, acted) },
                { "type": "image_url", "image_url": { "url": format!("data:image/jpeg;base64,{data}") } } ] }));
        }
        if quits {
            let sorry = "I could not save the steps for next time. Please check that what you asked for is done.";
            let said = if said.is_empty() { sorry.into() } else { said };
            messages.push(json!({ "role": "assistant", "content": said }));
            return Ok(said);
        }
        if still >= MAX_STILL {
            // They can have worked: a saved file or the volume is not in the picture.
            // What was sent but not seen to arrive did not fail.
            let why = why.filter(|_| unfinished);
            let why = why.map_or(String::new(), |w| format!(", and the last one did not work: {w}"));
            // Not a question that a plain "no" answers: that ends a list of tasks.
            let said = format!(
                "My last steps changed nothing that I can see{why}. So I stopped. What do you see, or how do you do this?"
            );
            messages.push(json!({ "role": "assistant", "content": said }));
            return Ok(said);
        }
        if failed >= MAX_FAILED {
            let why = why.map_or(String::new(), |w| format!(": {w}"));
            let said = format!("I tried {failed} times and it did not work{why}. How do you do this?");
            messages.push(json!({ "role": "assistant", "content": said }));
            return Ok(said);
        }
    }
    Err(format!("stopped after {MAX_STEPS} steps"))
}

pub fn start(task: &str, images: bool, model: &Model, mut session: Session) -> Result<String, String> {
    session.thousandths = model.thousandths;
    session.begin();
    let mut messages = vec![
        json!({ "role": "system", "content": told(INSTRUCTIONS, &session) }),
        json!({ "role": "user", "content": task }),
    ];
    let images = Cell::new(images);
    run(
        &mut messages,
        images.get(),
        asks(chat(model, &images, session.sessions)?),
        |what| use_it(&mut session, images.get(), what),
    )
}

/// Where each request starts. Screenshots are user messages too, but not text, and
/// what the user added meanwhile comes after a result, a screenshot or a request.
fn requests(messages: &[Value]) -> Vec<usize> {
    let asked = |m: &Value| m["role"] == "user" && m["content"].is_string() && m["content"] != SENT_BACK;
    let is_new = |i: usize| {
        i == 0
            || ["system", "assistant"]
                .map(Value::from)
                .contains(&messages[i - 1]["role"])
    };
    (0..messages.len())
        .filter(|i| asked(&messages[*i]) && is_new(*i))
        .collect()
}

fn asks(mut chat: impl FnMut(&Value) -> Result<Reply, String>) -> impl FnMut(&mut Vec<Value>) -> Result<Reply, String> {
    move |messages| chat(&json!(messages))
}

/// The user's words in a line of the orb's.
fn said_on(line: &str) -> Result<String, String> {
    let m: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
    Ok(m["message"]["content"].as_str().unwrap_or_default().into())
}

/// Give the model what the user said, and tell the orb so.
fn take_in(messages: &mut Vec<Value>, output: &mut impl Write, said: &str) -> Result<(), String> {
    messages.push(json!({ "role": "user", "content": said }));
    writeln!(output, "{}", json!({ "type": "user", "isReplay": true }))
        .and_then(|()| output.flush())
        .map_err(|e| e.to_string())
}

/// Forget the last request and all that came of it.
fn drop_last(messages: &mut Vec<Value>) {
    if let Some(start) = requests(messages).pop() {
        messages.truncate(start);
    }
}

/// Keep the system message and the last requests, whole ones only: servers
/// refuse a tool result without its call.
fn keep_recent(messages: &mut Vec<Value>) {
    const REQUESTS: usize = 8;
    let starts = requests(messages);
    if let Some(over) = starts.len().checked_sub(REQUESTS) {
        messages.drain(1..starts[over]);
    }
}

/// The app in front, what the user said, and what was learned, from a message of the orb's.
pub fn said_in(message: &str) -> Option<(&str, &str, &str)> {
    let (app, rest) = message.strip_prefix(FRONT)?.split_once('\n')?;
    let (said, learned) = rest.strip_prefix(SAID)?.split_once('\n')?;
    Some((app, said, learned))
}

/// The app to attach before the model is asked: the one in front, unless the
/// request starts by naming another. Saves a turn, and small models forget to.
fn front_app(message: &str) -> Option<&str> {
    let (app, said, _) = said_in(message)?;
    let first = said.split_whitespace().next()?.to_lowercase();
    (!["open", "launch", "use", "ask", "switch"].contains(&first.as_str())).then_some(app)
}

/// `spacelaunch talk`: the AI behind the orb, for a model without a program of
/// its own. Speaks the part of Claude Code's stream-json the orb uses.
pub fn talk(
    input: impl BufRead + Send + 'static,
    mut output: impl Write,
    images: bool,
    model: &Model,
    instructions: &str,
    mut session: Session,
) -> Result<(), String> {
    session.thousandths = model.thousandths;
    let images = Cell::new(images);
    let mut chat = chat(model, &images, session.sessions)?;
    let mut messages = vec![json!({ "role": "system", "content": told(&computer_use(instructions), &session) })];
    let mut asked = false;
    let (tx, said) = channel();
    std::thread::spawn(move || {
        for line in input.lines() {
            let text = line.map_err(|e| e.to_string()).and_then(|l| said_on(&l));
            if tx.send(text).is_err() {
                return;
            }
        }
    });
    while let Ok(text) = said.recv() {
        let text = text?;
        take_in(&mut messages, &mut output, &text)?;
        let mut first = front_app(&text);
        let mut ask = |messages: &mut Vec<Value>| match first.take() {
            Some(app) => Ok(Reply::whole(
                json!({ "tool_calls": [{ "id": "front", "function": { "name": "attach", "arguments": { "app": app } } }] }),
                &Value::Null,
            )),
            None => {
                // What the user added while it worked.
                while let Ok(text) = said.try_recv() {
                    take_in(messages, &mut output, &text?)?;
                }
                chat(&json!(messages))
            }
        };
        session.go_on();
        // The user can have changed what it may do.
        messages[0]["content"] = told(&computer_use(instructions), &session).into();
        let (mut acted, mut learned) = (false, false);
        let answer = run(&mut messages, images.get(), &mut ask, |what| {
            let acts = matches!(what, Use::Lines(..) | Use::Tool("act", _));
            learned |= matches!(what, Use::Tool("learn", _));
            let done = use_it(&mut session, images.get(), what);
            acted |= acts && done.is_ok();
            done
        });
        if answer.is_err() {
            // Half a turn would make every later request fail too.
            drop_last(&mut messages);
        }
        keep_recent(&mut messages);
        let failed = answer.is_err();
        let said = answer.unwrap_or_else(|e| e);
        let result = json!({ "type": "result", "subtype": "success", "is_error": failed, "result": said });
        writeln!(output, "{result}")
            .and_then(|()| output.flush())
            .map_err(|e| e.to_string())?;
        // Small models forget to remember what the user just showed them.
        // The user has the answer already, so this does not keep them waiting.
        if asked && acted && !learned && !failed {
            messages.push(json!({ "role": "user", "content": LEARN_IT }));
            let _ = run(&mut messages, images.get(), asks(&mut chat), |what| match what {
                Use::Tool("learn", args) => call(&mut session, images.get(), "learn", args),
                _ => Err("only `learn` now".into()),
            });
            drop_last(&mut messages);
        }
        asked = said.contains('?');
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn says(message: Value) -> Result<Reply, String> {
        Ok(Reply::whole(message, &Value::Null))
    }

    #[test]
    fn a_polite_ending_admits_nothing() {
        for said in [
            "Done! Let me know if you need anything else.",
            "Done. Anything else?",
            "Done, no problem.",
            "Done. No errors.",
            "It is saved. Do you need anything else?",
        ] {
            assert!(!admits(said), "{said}");
        }
        for said in [
            "I could not save it. Let me know how to go on.",
            "Which file?",
            "It didn't work. Anything else?",
        ] {
            assert!(admits(said), "{said}");
        }
    }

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
    fn what_a_model_refuses_is_left_out_from_then_on() {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", server.local_addr().unwrap());
        let seen = std::thread::spawn(move || {
            let refused = r#"{"error":{"message":"tools conflict with the default 'reasoning_effort'"}}"#;
            let fine = r#"{"choices":[{"message":{"content":"hi"}}]}"#;
            let blind = r#"{"error":{"message":"this model does not support image input"}}"#;
            let thoughtless = r#"{"error":{"message":"The `reasoning_content` must be passed back"}}"#;
            let mut asked = vec![];
            for (status, body) in [
                ("400 Bad Request", refused),
                ("404 Not Found", blind),
                ("400 Bad Request", thoughtless),
                ("200 OK", fine),
                ("200 OK", fine),
            ] {
                let mut s = server.accept().unwrap().0;
                let (mut got, mut piece) = (vec![], [0; 4096]);
                let text = loop {
                    let n = s.read(&mut piece).unwrap();
                    got.extend_from_slice(&piece[..n]);
                    let text = String::from_utf8_lossy(&got).into_owned();
                    if text.contains("\r\n\r\n") && text.ends_with('}') && text.contains("\"tools\"") {
                        break text;
                    }
                };
                asked.push((
                    text.contains(r#""reasoning_effort":"none""#),
                    text.contains("image_url"),
                    text.contains(r#""reasoning_content":"""#),
                ));
                write!(s, "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
            asked
        });
        let model = Model {
            url,
            name: "x".into(),
            key: None,
            think: false,
            thousandths: false,
        };
        let pictures = Cell::new(true);
        let mut ask = chat(&model, &pictures, false).unwrap();
        for _ in 0..2 {
            let picture = json!([
                { "role": "user", "content": [{ "type": "image_url" }] },
                { "role": "assistant", "content": "seen" },
            ]);
            assert_eq!(ask(&picture).unwrap().message().unwrap()["content"], "hi");
        }
        assert_eq!(
            seen.join().unwrap(),
            [
                (false, true, false),
                (true, true, false),
                (true, false, false),
                (true, false, true),
                (true, false, true)
            ]
        );
        assert!(!pictures.get(), "it may not click on what it cannot see");
    }

    #[test]
    fn only_models_that_chat_are_offered() {
        for yes in ["gpt-6-luna", "gemini-4-flash", "deepseek-flash", "qwen3:8b", "olive-7b"] {
            assert!(can_chat(yes), "{yes}");
        }
        for no in [
            "gpt-live-1.2",
            "gpt-image-2",
            "gpt-4o-mini-tts",
            "text-embedding-3-small",
            "dall-e-3",
        ] {
            assert!(!can_chat(no), "{no}");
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
    fn a_failed_request_is_forgotten_whole() {
        let ask = |t: &str| json!({ "role": "user", "content": t });
        let screen = || vec![json!({ "type": "image", "mimeType": "image/jpeg", "data": "" })];
        let look = || json!({ "tool_calls": [{ "id": "1", "function": { "name": "look", "arguments": "{}" } }] });
        let mut m = vec![json!({ "role": "system", "content": "s" }), ask("one")];
        let mut turns = vec![says(json!({ "content": "done" })), says(look())];
        run(&mut m, true, |_| turns.pop().unwrap(), |_| Ok(screen())).unwrap();
        m.push(ask("two"));
        let mut turns = vec![Err("network".into()), says(look())];
        let e = run(&mut m, true, |_| turns.pop().unwrap(), |_| Ok(screen())).unwrap_err();
        assert_eq!(e, "network", "a look changes nothing");
        drop_last(&mut m);
        assert_eq!(m.last().unwrap()["content"], "done", "{m:?}");
    }

    #[test]
    fn a_short_failure_is_tried_once_more() {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", server.local_addr().unwrap());
        let model = |url: &str| Model {
            url: url.into(),
            name: "m".into(),
            key: None,
            think: false,
            thousandths: false,
        };
        let serving = std::thread::spawn(move || {
            let answer = r#"{"choices":[{"message":{"content":"hi"}}]}"#;
            for (status, body) in [("503 Busy", "busy"), ("200 OK", answer)] {
                let (mut c, _) = server.accept().unwrap();
                // Closing with part of it unread would reset the connection.
                let (mut asked, mut part) = (vec![], [0; 4096]);
                while !asked.ends_with(b"}") {
                    let n = c.read(&mut part).unwrap();
                    asked.extend_from_slice(&part[..n]);
                }
                let size = body.len();
                let head = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {size}\r\nconnection: close\r\n\r\n"
                );
                c.write_all((head + body).as_bytes()).unwrap();
            }
        });
        let mut reply = chat(&model(&url), &Cell::new(true), false).unwrap()(&json!([])).unwrap();
        assert_eq!(reply.message().unwrap()["content"], "hi");
        serving.join().unwrap();
        // The server is gone now.
        let Err(e) = chat(&model(&url), &Cell::new(true), false).unwrap()(&json!([])) else {
            panic!("no server, yet an answer")
        };
        assert!(e.contains("Is the model's program running"), "{e}");
    }

    /// Hands over the second line once the model was asked, and says when it was read.
    struct Speaker {
        lines: Vec<String>,
        asked: std::sync::mpsc::Receiver<()>,
        heard: std::sync::mpsc::Sender<()>,
    }

    impl std::io::Read for Speaker {
        fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
            if self.lines.len() == 1 {
                self.asked.recv().unwrap();
            }
            let Some(line) = self.lines.pop() else {
                self.heard.send(()).unwrap();
                return Ok(0);
            };
            to[..line.len()].copy_from_slice(line.as_bytes());
            Ok(line.len())
        }
    }

    #[test]
    fn an_error_never_shows_the_key() {
        let said = why_refused(429, "slow down, Bearer made-up-key-1", Some(" made-up-key-1\n"));
        assert_eq!(said, "the model server said 429: slow down, Bearer [your key]");
        assert_eq!(why_refused(500, "oh", Some("")), "the model server said 500: oh");
    }

    #[test]
    fn what_the_user_adds_reaches_a_model_at_work() {
        use std::io::Read;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let model = Model {
            url: format!("http://{}/v1", server.local_addr().unwrap()),
            name: "m".into(),
            key: None,
            think: false,
            thousandths: false,
        };
        let ((ask, asked), (hear, heard)) = (channel(), channel());
        let serving = std::thread::spawn(move || {
            let call = r#"{"choices":[{"message":{"content":null,"tool_calls":[{"id":"1","function":{"name":"nothing","arguments":"{}"}}]}}]}"#;
            let done = r#"{"choices":[{"message":{"content":"both done"}}]}"#;
            [call, done].map(|body| {
                let (mut c, _) = server.accept().unwrap();
                let (mut got, mut part) = (vec![], [0; 4096]);
                while serde_json::from_slice::<Value>(got.split(|b| *b == b'\n').next_back().unwrap()).is_err() {
                    let n = c.read(&mut part).unwrap();
                    got.extend_from_slice(&part[..n]);
                }
                if body == call {
                    ask.send(()).unwrap();
                    heard.recv().unwrap();
                }
                let size = body.len();
                let head = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close\r\ncontent-length:";
                write!(c, "{head} {size}\r\n\r\n{body}").unwrap();
                String::from_utf8(got).unwrap()
            })
        });
        let line = |said: &str| format!("{}\n", json!({ "type": "user", "message": { "content": said } }));
        let input = Speaker {
            lines: vec![line("and make it blue"), line("draw a house")],
            asked,
            heard: hear,
        };
        let mut out = vec![];
        talk(BufReader::new(input), &mut out, false, &model, "", Session::default()).unwrap();
        let [first, second] = serving.join().unwrap();
        assert!(!first.contains("blue") && second.contains("draw a house"));
        let (work, added) = (second.find("\"tool\"").unwrap(), second.find("make it blue").unwrap());
        assert!(work < added, "after the results, where every service takes it");
        let out = String::from_utf8(out).unwrap();
        assert_eq!(out.matches("isReplay").count(), 2, "{out}");
        assert_eq!(out.matches("both done").count(), 1, "one answer for both: {out}");
    }

    #[test]
    fn what_was_added_belongs_to_the_request_before() {
        let user = |said: &str| json!({ "role": "user", "content": said });
        let mut m = vec![
            json!({ "role": "system" }),
            user("one"),
            json!({ "role": "assistant", "content": "ok" }),
            user("draw a house"),
            json!({ "role": "assistant", "tool_calls": [] }),
            json!({ "role": "tool", "content": "drawn" }),
            user("make it blue"),
            user("and big"),
        ];
        assert_eq!(requests(&m), [1, 3]);
        assert!(now(&m, true).contains(r#""draw a house", then "make it blue", then "and big""#));
        drop_last(&mut m);
        assert_eq!(m.len(), 3, "a failed one goes as a whole");
    }

    #[test]
    fn what_the_user_adds_gives_new_tries() {
        let mut turn = 0;
        let mut chat = |m: &mut Vec<Value>| {
            turn += 1;
            if turn == MAX_FAILED {
                m.push(json!({ "role": "user", "content": "it is in the File menu" }));
            }
            match turn {
                t if t <= MAX_FAILED + 1 => says(
                    json!({ "tool_calls": [{ "id": "1", "function": { "name": "attach", "arguments": json!({ "app": t }).to_string() } }] }),
                ),
                _ => says(json!({ "content": "done" })),
            }
        };
        let mut m = vec![json!({ "role": "user", "content": "x" })];
        assert_eq!(run(&mut m, false, &mut chat, |_| Err("no".into())).unwrap(), "done");
    }

    #[test]
    fn an_answer_that_comes_with_what_was_learned_is_the_last() {
        let learn = |said: &str| {
            says(
                json!({ "content": said, "tool_calls": [{ "id": "1", "function": { "name": "learn", "arguments": "{}" } }] }),
            )
        };
        let mut turns = vec![says(json!({ "content": "later" })), learn(""), learn("It is 408.")];
        let mut m = vec![json!({ "role": "user", "content": "x" })];
        let mut ask = |m: &mut Vec<Value>| run(m, false, |_| turns.pop().unwrap(), |_| Ok(vec![])).unwrap();
        assert_eq!(ask(&mut m), "It is 408.");
        assert_eq!(m[m.len() - 2]["role"], "tool", "every call has its result");
        m.push(json!({ "role": "user", "content": "scroll down" }));
        assert_eq!(requests(&m), [0, m.len() - 1], "what follows is a request of its own");
        assert_eq!(ask(&mut m), "later", "without words it is asked again");
    }

    #[test]
    fn trying_to_save_what_it_learned_ends() {
        let learn = |n: usize| {
            let steps = json!({ "steps": format!("press {n}") }).to_string();
            says(json!({ "tool_calls": [{ "id": "1", "function": { "name": "learn", "arguments": steps } }] }))
        };
        let (mut turn, mut tried) = (0, 0);
        let mut ask = |lessons| {
            run(
                &mut vec![json!({ "role": "user", "content": "x" })],
                false,
                |_| {
                    turn += 1;
                    if turn <= lessons {
                        learn(turn)
                    } else {
                        says(json!({ "content": "It is 408." }))
                    }
                },
                |_| {
                    tried += 1;
                    Err("not saved".into())
                },
            )
        };
        assert_eq!(ask(4).unwrap(), "It is 408.");
        assert!(ask(usize::MAX).unwrap().contains("could not save"));
        assert_eq!(tried, 4, "twice for each request");

        // What it says beside them is its answer, and lessons that are saved have no limit.
        let call = |i: usize, name: &str| json!({ "id": i.to_string(), "function": { "name": name, "arguments": json!({ "n": i }).to_string() } });
        let told = |said: &str, calls: Vec<Value>| says(json!({ "content": said, "tool_calls": calls }));
        let user = || vec![json!({ "role": "user", "content": "x" })];
        let mut n = 0;
        let answer = run(
            &mut user(),
            false,
            |_| {
                n += 1;
                told("It is 408.", vec![call(n, "learn")])
            },
            |_| Err("not saved".into()),
        );
        assert_eq!((answer.unwrap().as_str(), n), ("It is 408.", 2));
        let mut saved = 0;
        let answer = run(
            &mut user(),
            false,
            |_| told("Done.", (1..=6).map(|i| call(i, "learn")).collect()),
            |_| {
                saved += 1;
                Ok(vec![])
            },
        );
        assert_eq!((answer.unwrap().as_str(), saved), ("Done.", 6));
        // Words beside a step are not the answer yet.
        let mut turns = vec![
            told("It plays.", vec![]),
            told("Now play.", vec![call(3, "look")]),
            told("", vec![call(1, "learn"), call(2, "learn")]),
        ];
        let answer = run(
            &mut user(),
            false,
            |_| turns.pop().unwrap(),
            |what| match what {
                Use::Tool("learn", _) => Err("not saved".into()),
                _ => Ok(vec![]),
            },
        );
        assert_eq!(answer.unwrap(), "It plays.");
        // Steps that fail are still a failure with a lesson after each.
        let mut n = 0;
        let answer = run(
            &mut user(),
            false,
            |_| {
                n += 1;
                told("", vec![call(2 * n, "look"), call(2 * n + 1, "learn")])
            },
            |what| match what {
                Use::Tool("learn", _) => Ok(vec![]),
                _ => Err("no such control".into()),
            },
        );
        assert!(answer.unwrap().contains("How do you do this?"));
    }

    #[test]
    fn pictures_can_be_left_out() {
        let m = json!([{ "role": "user", "content": [{ "type": "text", "text": "now" }, { "type": "image_url" }] }, { "role": "user", "content": "x" }]);
        let left = json!([{ "role": "user", "content": [{ "type": "text", "text": "now" }] }, { "role": "user", "content": "x" }]);
        assert_eq!(without_pictures(&m), left);
    }

    #[test]
    fn a_screenshot_comes_with_the_request() {
        let mut messages =
            vec![json!({ "role": "user", "content": "App in front: x\nThe user said: scroll to the end\n" })];
        let mut calls = 0;
        let answer = run(
            &mut messages,
            true,
            |_| {
                calls += 1;
                match calls {
                    1 => {
                        says(json!({ "tool_calls": [{ "id": "1", "function": { "name": "look", "arguments": {} } }] }))
                    }
                    _ => says(json!({ "content": "done" })),
                }
            },
            |_| Ok(vec![json!({ "type": "image", "data": "AA==" })]),
        );
        assert_eq!(answer.unwrap(), "done");
        let text = messages[3]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("\"scroll to the end\""), "{text}");
        assert!(text.contains("Nothing has been done yet"), "{text}");
    }

    #[test]
    fn an_address_is_shown_without_what_can_be_a_key() {
        for (url, server) in [
            ("https://gateway.example/key/SECRET/v1?k=SECRET", "gateway.example"),
            ("https://me:SECRET@gateway.example:8443/v1", "gateway.example:8443"),
            ("http://localhost:11434/v1", "localhost:11434"),
            ("SECRET with spaces", "its address"),
        ] {
            assert_eq!(server_of(url), server);
        }
        assert!(!check_url("SECRET with spaces").unwrap_err().contains("SECRET"));
    }

    #[test]
    fn after_a_few_failures_it_asks_the_user() {
        let mut n = 0;
        let mut messages = vec![];
        let answer = run(
            &mut messages,
            false,
            |_| {
                n += 1;
                let args = json!({ "app": "x", "lines": [format!("wait {n}")] });
                says(json!({ "tool_calls": [{ "id": "1", "function": { "name": "act", "arguments": args } }] }))
            },
            |_| {
                Ok(vec![
                    json!({ "type": "text", "text": "ok: a\nFAILED: press \"B\": it is gone" }),
                ])
            },
        );
        let answer = answer.unwrap();
        assert!(answer.contains("it is gone") && answer.ends_with('?'), "{answer}");
        assert_eq!(
            (n, messages.last().unwrap()["role"].as_str()),
            (MAX_FAILED, Some("assistant"))
        );
    }

    #[test]
    fn steps_that_change_nothing_end_in_a_question() {
        // What each `act` says, and whether the note is there.
        let run_with = |say: fn(usize) -> (&'static str, bool)| {
            let (mut n, mut done) = (0, 0);
            let answer = run(
                &mut vec![],
                false,
                |_| {
                    n += 1;
                    let args = json!({ "app": "x", "lines": [format!("press a{n}")] });
                    says(match n {
                        15 => json!({ "content": "It is done." }),
                        _ => json!({ "tool_calls": [{ "id": "1", "function": { "name": "act", "arguments": args } }] }),
                    })
                },
                |_| {
                    done += 1;
                    let (said, noted) = say(done);
                    let mut parts = vec![json!({ "type": "text", "text": said })];
                    if noted {
                        parts.push(json!({ "type": "text", "text": crate::mcp::NO_EFFECT }));
                    }
                    if said.contains("the user said no") {
                        parts.push(json!({ "type": NO }));
                    }
                    Ok(parts)
                },
            );
            (answer.unwrap(), n)
        };
        let (said, n) = run_with(|_| ("ok: press a", true));
        assert!(said.ends_with('?') && !said.contains("did not work"), "{said}");
        assert_eq!(n, MAX_STILL);
        let n = run_with(|i| ("ok: press a", i != 3)).1;
        assert_eq!(n, 3 + MAX_STILL, "it changed, so it counts anew");
        let n = run_with(|i| {
            if i % 2 == 0 {
                ("ok: wait 500", false)
            } else {
                ("ok: press a", true)
            }
        })
        .1;
        assert_eq!(n, 2 * MAX_STILL - 1, "waiting changes nothing");
        let said = run_with(|i| {
            if i == MAX_STILL {
                ("ok: a\nFAILED: press b: gone", true)
            } else {
                ("ok: a", true)
            }
        })
        .0;
        assert!(said.contains("did not work: press b: gone"), "{said}");
        let said = run_with(|_| ("ok: a\nUNCONFIRMED: type x: sent", true)).0;
        assert!(!said.contains("did not work"), "{said}");
        let said = run_with(|i| {
            if i == MAX_STILL {
                ("FAILED: the user said no", true)
            } else {
                ("ok: a", i < MAX_STILL)
            }
        })
        .0;
        assert_eq!(said, "It is done.", "a no is no reason to ask that");
    }

    #[test]
    fn other_tools_cannot_fail_forever() {
        let mut n = 0;
        let answer = run(
            &mut vec![],
            false,
            |_| {
                n += 1;
                says(json!({ "tool_calls": [{ "id": "1", "function": { "name": "look", "arguments": { "n": n } } }] }))
            },
            |_| Err("no".into()),
        );
        assert_eq!((answer.unwrap().contains("no"), n), (true, MAX_FAILED));
    }

    /// The answers in order, after one `act` with this result.
    fn after(result: &'static str, answers: &[&str]) -> (String, usize) {
        let mut n = 0;
        let mut messages = vec![json!({ "role": "user", "content": "write to Bob" })];
        let answer = run(
            &mut messages,
            false,
            |_| {
                n += 1;
                if n > 1 {
                    return says(json!({ "content": answers[n - 2] }));
                }
                let act = [("ok", "a"), ("no", "b")].map(|(id, line)| {
                    let args = json!({ "app": "x", "lines": [line] }).to_string();
                    json!({ "id": id, "function": { "name": "act", "arguments": args } })
                });
                says(json!({ "tool_calls": act }))
            },
            {
                let mut results = ["ok: a", result].into_iter();
                move |_| {
                    let text = results.next().unwrap();
                    let mut parts = vec![json!({ "type": "text", "text": text })];
                    if text.ends_with("ask them what they want") {
                        parts.push(json!({ "type": NO }));
                    }
                    Ok(parts)
                }
            },
        );
        assert_eq!(requests(&messages).len(), 1, "being sent back is no request");
        assert!(!now(&messages, true).contains("Your last step"));
        (answer.unwrap(), n - 1)
    }

    #[test]
    fn done_after_a_failed_step_goes_back_once() {
        assert_eq!(
            after("FAILED: b: gone", &["Done.", "Now it is done."]),
            ("Now it is done.".into(), 2)
        );
        for honest in [
            "I could not save it.",
            "I couldn\u{2019}t find it.",
            "There is no Save button here.",
            "Where do you click?",
        ] {
            assert_eq!(after("FAILED: b: gone", &[honest]), (honest.into(), 1));
        }
        // The user's no is final, and what cannot be confirmed may well be done.
        let no = "FAILED: b: the user said no. Do not retry it another way; ask them what they want";
        for fine in [no, "UNCONFIRMED: b: sent"] {
            assert_eq!(after(fine, &["It stays a draft."]), ("It stays a draft.".into(), 1));
        }
        // A button can be called like that.
        let button = "FAILED: b: no Alert: the user said no. Do not proceed";
        assert_eq!(after(button, &["Done.", "It is done."]), ("It is done.".into(), 2));
    }

    #[test]
    fn a_task_that_left_lines_out_ends_a_list() {
        let says = |t: &str| Ok(vec![json!({ "type": "text", "text": t })]);
        assert!(!is_unfinished(&says("ok: a\nUNCONFIRMED: b: sent\n")));
        for out in [
            "FAILED: a: gone",
            "ok: a\nNOT RUN: b: too long",
            "UNCONFIRMED: a: sent\nLater lines were not run.\n",
        ] {
            assert!(is_unfinished(&says(out)), "{out}");
        }
        assert!(is_unfinished(&Err("no app".into())));
        assert!(is_unfinished(&says("would fail: press \"B\": it is gone\n")));
    }

    #[test]
    fn a_no_to_something_else_does_not_hide_a_failed_step() {
        let call =
            |name: &str| json!({ "id": name, "function": { "name": name, "arguments": "{\"lines\":[\"press a\"]}" } });
        let mut n = 0;
        let answer = run(
            &mut vec![],
            false,
            |_| {
                n += 1;
                says(match n {
                    1 => json!({ "tool_calls": [call("act"), call("learn")] }),
                    2 => json!({ "content": "Done." }),
                    _ => json!({ "content": "It is open now." }),
                })
            },
            |what| match what {
                Use::Tool("learn", _) => Err(format!("{SAID_NO}. Go on without")),
                _ => Ok(vec![json!({ "type": "text", "text": "FAILED: press a: gone" })]),
            },
        );
        assert_eq!((answer.unwrap(), n), ("It is open now.".into(), 3));
    }

    #[test]
    fn done_with_a_lesson_that_cannot_be_saved_goes_back_too() {
        let call =
            |name: &str| json!({ "id": name, "function": { "name": name, "arguments": "{\"lines\":[\"press a\"]}" } });
        let mut n = 0;
        let answer = run(
            &mut vec![],
            false,
            |_| {
                n += 1;
                says(match n {
                    1 => json!({ "tool_calls": [call("act")] }),
                    2 => json!({ "tool_calls": [call("learn")] }),
                    3 => {
                        json!({ "content": "Done! Let me know if you need anything else.", "tool_calls": [call("learn")] })
                    }
                    _ => json!({ "content": "It is open now." }),
                })
            },
            |what| match what {
                Use::Tool("learn", _) => Err("steps must be text".into()),
                _ => Ok(vec![json!({ "type": "text", "text": "FAILED: press a: gone" })]),
            },
        );
        assert_eq!((answer.unwrap(), n), ("It is open now.".into(), 4));
    }

    #[test]
    fn done_after_a_first_error_goes_back_too() {
        let mut n = 0;
        let answer = run(
            &mut vec![],
            false,
            |_| {
                n += 1;
                let act = json!({ "id": "1", "function": { "name": "act", "arguments": "{\"lines\":[\"press a\"]}" } });
                says(match n {
                    1 => json!({ "tool_calls": [act] }),
                    2 => json!({ "content": "Done." }),
                    _ => json!({ "content": "It is open now." }),
                })
            },
            |_| Err("no app is attached".into()),
        );
        assert_eq!((answer.unwrap(), n), ("It is open now.".into(), 3));
    }

    #[test]
    fn failures_it_got_past_do_not_count() {
        let (mut n, mut tried) = (0, 0);
        let answer = run(
            &mut vec![],
            false,
            |_| {
                n += 1;
                let args = json!({ "app": "x", "lines": [format!("wait {n}")] });
                match n {
                    1..=12 => {
                        says(json!({ "tool_calls": [{ "id": "1", "function": { "name": "act", "arguments": args } }] }))
                    }
                    _ => says(json!({ "content": "done" })),
                }
            },
            |_| {
                tried += 1;
                let text = if tried % 2 == 0 { "ok: a" } else { "FAILED: a: no" };
                Ok(vec![json!({ "type": "text", "text": text })])
            },
        );
        assert_eq!(answer.unwrap(), "done");
    }

    #[test]
    fn a_failure_says_when_something_was_already_done() {
        let act = json!({ "tool_calls": [{ "id": "1", "function": { "name": "act", "arguments": { "app": "x", "lines": ["wait 1"] } } }] });
        let mut turns = vec![Err("network".into()), says(act)];
        let e = run(&mut vec![], false, |_| turns.pop().unwrap(), |_| Ok(vec![])).unwrap_err();
        assert!(e.contains("network") && e.contains("already done"), "{e}");
    }

    #[test]
    fn after_esc_twice_nothing_more_is_done() {
        let act = |id: &str| json!({ "id": id, "function": { "name": "act", "arguments": { "app": "x", "lines": ["wait 1"] } } });
        let mut asked = 0;
        let chat = |_: &mut Vec<Value>| {
            asked += 1;
            says(json!({ "tool_calls": [act("1"), act("2")] }))
        };
        let mut ran = 0;
        let e = run(&mut vec![], false, chat, |_| {
            ran += 1;
            Err(format!("{STOPPED}. Do not attach again"))
        });
        assert!(e.unwrap_err().starts_with(STOPPED));
        assert_eq!((asked, ran), (1, 1));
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
    fn the_same_step_does_not_run_three_times() {
        let mut turn = 0;
        let chat = |_: &mut Vec<Value>| {
            turn += 1;
            says(match turn {
                1..=4 => {
                    json!({ "tool_calls": [{ "id": "a", "function": { "name": "act", "arguments": { "app": "x", "lines": ["press #1"] } } }] })
                }
                _ => json!({ "content": "stuck" }),
            })
        };
        let mut ran = 0;
        let tool = |_: Use| {
            ran += 1;
            Ok(vec![])
        };
        let mut talk = vec![json!({ "role": "user", "content": "t" })];
        assert_eq!(run(&mut talk, false, chat, tool).unwrap(), "stuck");
        assert_eq!(ran, 2);
    }

    #[test]
    fn runs_tools_and_keeps_only_the_newest_screen() {
        let mut turn = 0;
        let mut sent = Vec::new();
        let chat = |m: &mut Vec<Value>| {
            sent.push(m.clone());
            turn += 1;
            says(match turn {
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
        let tool = |what: Use| {
            let Use::Tool(name, args) = what else {
                panic!("no app was named")
            };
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
        let third = json!(sent[2]).to_string();
        assert_eq!(third.matches("image_url\":{").count(), 1, "one screenshot");
        assert_eq!(third.matches(&"y".repeat(900)).count(), 1, "one full control list");
        assert!(json!(sent[3]).to_string().contains("not JSON"));
    }
}
