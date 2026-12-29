//! A model's answer while it is still being written, so that each line of an
//! `act` runs as soon as it is there.

use crate::responses;
use std::fmt;
use std::io::{self, BufRead, Read};

use serde::de::{DeserializeSeed, Error, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value, json};

#[derive(Debug, Default)]
struct Call {
    id: String,
    name: String,
    arguments: String,
}

#[derive(Default)]
pub struct Reply {
    /// What is still to come, each piece like the API's `choices[0]`.
    pieces: Option<Box<dyn Iterator<Item = Result<Value, String>>>>,
    content: String,
    reasoning: Option<String>,
    calls: Vec<Call>,
    finished: bool,
}

/// What came of a tool call's arguments.
pub enum Written<R> {
    /// Its lines ran as they came. True: the rest could not be read.
    Ran(R, bool),
    /// They have to be used as a whole.
    Whole(Value),
}

impl Reply {
    /// An answer that came in one piece.
    pub fn whole(message: Value, finish_reason: &Value) -> Reply {
        let piece = json!({ "delta": message, "finish_reason": finish_reason.as_str().unwrap_or("stop") });
        Reply {
            pieces: Some(Box::new(std::iter::once(Ok(piece)))),
            ..Default::default()
        }
    }

    /// The server's event stream.
    pub fn stream(from: impl BufRead + 'static) -> Reply {
        let pieces = from.lines().filter_map(|line| {
            let line = match line {
                Ok(l) => l,
                Err(e) => return Some(Err(format!("the model's answer was cut off: {e}"))),
            };
            let data = line.strip_prefix("data:")?.trim();
            if data == "[DONE]" {
                return None;
            }
            let v: Value = match serde_json::from_str(data) {
                Ok(v) => v,
                Err(e) => return Some(Err(format!("the model server did not send JSON: {e}"))),
            };
            if !v["error"].is_null() {
                let short: String = v["error"].to_string().chars().take(400).collect();
                return Some(Err(format!("the model server said: {short}")));
            }
            if v["type"].is_string() {
                return responses::piece(&v);
            }
            // Some pieces only count tokens.
            v["choices"].get(0).cloned().map(Ok)
        });
        Reply {
            pieces: Some(Box::new(pieces)),
            ..Default::default()
        }
    }

    /// Take in the next piece. False: that was all.
    fn pull(&mut self) -> Result<bool, String> {
        let Some(pieces) = &mut self.pieces else {
            return Ok(false);
        };
        let Some(piece) = pieces.next() else {
            self.pieces = None;
            return if self.finished {
                Ok(false)
            } else {
                Err("the model's answer was cut off".into())
            };
        };
        let piece = piece?;
        let delta = &piece["delta"];
        self.content += delta["content"].as_str().unwrap_or_default();
        if let Some(r) = delta["reasoning_content"].as_str() {
            self.reasoning.get_or_insert_default().push_str(r);
        }
        for c in delta["tool_calls"].as_array().into_iter().flatten() {
            self.add(c)?;
        }
        match piece["finish_reason"].as_str() {
            // A cut-off answer can hold half an action.
            Some("length") => return Err("the model ran out of room; give it a larger context".into()),
            Some(_) => self.finished = true,
            None => {}
        }
        Ok(true)
    }

    fn add(&mut self, piece: &Value) -> Result<(), String> {
        let (id, name) = (piece["id"].as_str(), piece["function"]["name"].as_str());
        let id = id.filter(|i| !i.is_empty());
        // Servers count calls in different ways, but only a new one has a new id.
        let new = match self.calls.last() {
            None => true,
            Some(last) => id.is_some_and(|i| i != last.id),
        };
        let at = piece["index"].as_u64().map(|i| i as usize);
        if new {
            self.calls.push(Call {
                id: id.unwrap_or("call").into(),
                name: name.unwrap_or_default().into(),
                arguments: String::new(),
            });
        } else if at.is_some_and(|i| i >= self.calls.len()) {
            return Err("the model server sent a tool call without an id".into());
        }
        if let Some(call) = self.calls.last_mut() {
            match &piece["function"]["arguments"] {
                Value::String(s) => call.arguments += s,
                Value::Null => {}
                // Some servers send them as an object.
                whole => call.arguments = whole.to_string(),
            }
        }
        Ok(())
    }

    /// The name of a tool call, waiting for it. None: there is no such call.
    pub fn call(&mut self, i: usize) -> Result<Option<String>, String> {
        while self.calls.len() <= i {
            if !self.pull()? {
                return Ok(None);
            }
        }
        Ok(Some(self.calls[i].name.clone()))
    }

    fn arguments(&mut self, i: usize) -> Arguments<'_> {
        Arguments {
            reply: self,
            call: i,
            at: 0,
            broken: None,
        }
    }

    /// A call's arguments, once they are all there.
    pub fn whole_arguments(&mut self, i: usize) -> Result<Result<Value, String>, String> {
        let mut from = self.arguments(i);
        let mut text = String::new();
        let read = from.read_to_string(&mut text);
        if let Some(e) = from.broken {
            return Err(e);
        }
        read.map_err(|e| e.to_string())?;
        let text = if text.trim().is_empty() { "{}" } else { &text };
        Ok(serde_json::from_str(text).map_err(|e| format!("the arguments are not JSON: {e}")))
    }

    /// Give the lines of an `act` to `run` while they are written. The app has
    /// to come first, or the lines could run in the wrong one.
    pub fn act<R>(
        &mut self,
        i: usize,
        run: impl FnOnce(&Value, &mut dyn Iterator<Item = String>) -> R,
    ) -> Result<Result<Written<R>, String>, String> {
        let mut from = self.arguments(i);
        let mut ran = None;
        let seed = Act {
            run: Some(run),
            ran: &mut ran,
        };
        let read = seed.deserialize(&mut serde_json::Deserializer::from_reader(&mut from));
        if let Some(e) = from.broken {
            return Err(e);
        }
        Ok(match (ran, read) {
            (Some(r), read) => Ok(Written::Ran(r, read.is_err())),
            (None, Ok(args)) => Ok(Written::Whole(args)),
            (None, Err(e)) => Err(format!("the arguments are not JSON: {e}")),
        })
    }

    /// The whole answer, as the next request has to repeat it.
    pub fn message(&mut self) -> Result<Value, String> {
        while self.pull()? {}
        let mut m = json!({ "role": "assistant", "content": self.content.trim() });
        // DeepSeek refuses the next request without it, also after a plain answer.
        if let Some(r) = &self.reasoning {
            m["reasoning_content"] = json!(r);
        }
        if self.calls.is_empty() {
            return Ok(m);
        }
        let call = |c: &Call| {
            // Servers refuse a history with broken arguments in it.
            let ok = serde_json::from_str::<Map<String, Value>>(&c.arguments).is_ok();
            let arguments = if ok { c.arguments.as_str() } else { "{}" };
            json!({ "id": c.id, "type": "function", "function": { "name": c.name, "arguments": arguments } })
        };
        m["tool_calls"] = self.calls.iter().map(call).collect();
        Ok(m)
    }

    pub fn id(&self, i: usize) -> &str {
        self.calls.get(i).map_or("", |c| &c.id)
    }
}

/// Reads one call's arguments, waiting for the model to write them.
struct Arguments<'r> {
    reply: &'r mut Reply,
    call: usize,
    at: usize,
    /// Why the answer ended early.
    broken: Option<String>,
}

impl Read for Arguments<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let ready = &self.reply.calls[self.call].arguments.as_bytes()[self.at..];
            if !ready.is_empty() {
                let n = ready.len().min(buf.len());
                buf[..n].copy_from_slice(&ready[..n]);
                self.at += n;
                return Ok(n);
            }
            // The next call began, so this one is complete.
            if self.reply.calls.len() > self.call + 1 {
                return Ok(0);
            }
            match self.reply.pull() {
                Ok(true) => {}
                Ok(false) => return Ok(0),
                Err(e) => {
                    self.broken = Some(e.clone());
                    return Err(io::Error::other(e));
                }
            }
        }
    }
}

/// `{"app": …, "lines": […]}`; any other order is only read.
struct Act<'o, F, R> {
    run: Option<F>,
    ran: &'o mut Option<R>,
}

impl<'de, F, R> DeserializeSeed<'de> for Act<'_, F, R>
where
    F: FnOnce(&Value, &mut dyn Iterator<Item = String>) -> R,
{
    type Value = Value;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        d.deserialize_map(self)
    }
}

impl<'de, F, R> Visitor<'de> for Act<'_, F, R>
where
    F: FnOnce(&Value, &mut dyn Iterator<Item = String>) -> R,
{
    type Value = Value;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("an object")
    }
    fn visit_map<A: MapAccess<'de>>(mut self, mut map: A) -> Result<Value, A::Error> {
        let mut args = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            let app = args.get("app").filter(|_| key == "lines").cloned();
            match (app, self.run.take()) {
                (Some(app), Some(run)) => map.next_value_seed(Lines {
                    app,
                    run,
                    ran: self.ran,
                })?,
                (_, run) => {
                    self.run = run;
                    let value = map.next_value()?;
                    args.insert(key, value);
                }
            }
        }
        Ok(args.into())
    }
}

const UNREADABLE: &str = "unreadable line";

struct Lines<'o, F, R> {
    app: Value,
    run: F,
    ran: &'o mut Option<R>,
}

impl<'de, F, R> DeserializeSeed<'de> for Lines<'_, F, R>
where
    F: FnOnce(&Value, &mut dyn Iterator<Item = String>) -> R,
{
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_seq(self)
    }
}

impl<'de, F, R> Visitor<'de> for Lines<'_, F, R>
where
    F: FnOnce(&Value, &mut dyn Iterator<Item = String>) -> R,
{
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a list of lines")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        let mut bad = None;
        let mut lines = std::iter::from_fn(|| {
            if bad.is_some() {
                return None;
            }
            seq.next_element().unwrap_or_else(|e| {
                bad = Some(e.to_string());
                // No line, so it fails there and counts as not done.
                Some(UNREADABLE.into())
            })
        })
        .fuse();
        *self.ran = Some((self.run)(&self.app, &mut lines));
        if let Some(e) = bad {
            return Err(A::Error::custom(e));
        }
        // It can stop before the last line.
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    fn piece(id: Option<&str>, arguments: &str) -> String {
        let call = json!({ "index": 0, "id": id, "function": { "name": id.map(|_| "act"), "arguments": arguments } });
        format!(
            "data: {}\n\n",
            json!({ "choices": [{ "delta": { "tool_calls": [call] } }] })
        )
    }
    const END: &str = "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\ndata: [DONE]\n";

    /// Gives one event per read and writes down when.
    struct Slow(Vec<String>, Rc<RefCell<Vec<String>>>);
    impl Read for Slow {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.0.is_empty() {
                return Ok(0);
            }
            let next = self.0.remove(0);
            self.1.borrow_mut().push("piece".into());
            buf[..next.len()].copy_from_slice(next.as_bytes());
            Ok(next.len())
        }
    }

    #[test]
    fn a_line_runs_before_the_next_one_is_written() {
        let log: Rc<RefCell<Vec<String>>> = Rc::default();
        let events = [
            piece(Some("a"), r#"{"app": "x", "lin"#),
            piece(None, r#"es": ["press \"Sea"#),
            piece(None, r#"rch\"","#),
            piece(None, r#" "press Return"]}"#),
            END.into(),
        ];
        let slow = Slow(events.to_vec(), log.clone());
        let mut r = Reply::stream(io::BufReader::new(slow));
        assert_eq!(r.call(0).unwrap().as_deref(), Some("act"));
        let done = r.act(0, |app, lines| {
            assert_eq!(app, "x");
            lines.for_each(|l| log.borrow_mut().push(l));
        });
        assert!(matches!(done, Ok(Ok(Written::Ran((), false)))));
        assert_eq!(r.call(1).unwrap(), None);
        let p = "piece";
        assert_eq!(*log.borrow(), [p, p, p, r#"press "Search""#, p, "press Return", p]);
        let args = &r.message().unwrap()["tool_calls"][0]["function"]["arguments"];
        assert!(args.as_str().unwrap().contains("press Return"), "{args}");
    }

    #[test]
    fn half_a_line_never_runs() {
        for end in [
            "",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n",
        ] {
            let text = piece(Some("a"), r#"{"app":"x","lines":["press \"A\"","press \"Del"#) + end;
            let mut r = Reply::stream(io::Cursor::new(text));
            r.call(0).unwrap();
            let mut ran = Vec::new();
            assert!(r.act(0, |_, lines| ran.extend(lines)).is_err(), "{end:?}");
            assert_eq!(ran, [r#"press "A""#, UNREADABLE]);
        }
    }

    #[test]
    fn lines_wait_when_the_app_is_not_known_yet() {
        let mut r = Reply::stream(io::Cursor::new(
            piece(Some("a"), r#"{"lines":["press \"A\""],"app":"y"}"#) + END,
        ));
        r.call(0).unwrap();
        let Ok(Ok(Written::Whole(args))) = r.act(0, |_, _| panic!("it ran")) else {
            panic!("not whole")
        };
        assert_eq!(args["app"], "y");
    }

    #[test]
    fn tells_calls_apart_however_the_server_counts() {
        // Every one has index 0, as some servers send them.
        let text = piece(Some("a"), r#"{"app":"x","lines":[]}"#) + &piece(Some("b"), "{}") + END;
        let mut r = Reply::stream(io::Cursor::new(text));
        r.call(0).unwrap();
        assert!(matches!(r.act(0, |_, l| l.count()), Ok(Ok(Written::Ran(0, false)))));
        assert!(r.call(1).unwrap().is_some());
        assert_eq!(r.whole_arguments(1).unwrap().unwrap(), json!({}));
        assert_eq!(r.call(2).unwrap(), None);
        assert_eq!((r.id(0), r.id(1)), ("a", "b"));
    }

    #[test]
    fn a_line_that_is_not_text_ends_it() {
        let mut r = Reply::stream(io::Cursor::new(
            piece(Some("a"), r#"{"app":"x","lines":["wait 1",7,"press \"A\""]}"#) + END,
        ));
        r.call(0).unwrap();
        assert!(matches!(r.act(0, |_, l| l.count()), Ok(Ok(Written::Ran(2, true)))));
    }
}
