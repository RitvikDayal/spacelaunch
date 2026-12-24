//! OpenAI's Responses API, said in the words of chat completions, which the rest
//! of the program and every other server speaks. OpenAI's newest models take tools
//! only here.

use serde_json::{Value, json};

/// Whether this server is asked this way.
pub fn speaks(url: &str) -> bool {
    url.starts_with("https://api.openai.com/")
}

/// The request for these chat messages and tools.
pub fn body(model: &str, messages: &Value, functions: &[Value], reason: bool) -> Value {
    let tools: Vec<Value> = functions
        .iter()
        .map(|f| {
            let f = &f["function"];
            json!({ "type": "function", "name": f["name"], "description": f["description"],
                "parameters": f["parameters"], "strict": false })
        })
        .collect();
    let input: Vec<Value> = messages.as_array().into_iter().flatten().flat_map(items).collect();
    // Screens are private, so OpenAI is asked not to keep them.
    let mut body = json!({ "model": model, "input": input, "tools": tools, "stream": true, "store": false });
    if reason {
        // The least that all of its reasoning models take together with tools.
        body["reasoning"] = json!({ "effort": "low" });
    }
    body
}

fn items(m: &Value) -> Vec<Value> {
    if m["role"] == "tool" {
        return vec![json!({ "type": "function_call_output", "call_id": m["tool_call_id"], "output": m["content"] })];
    }
    let mut out = vec![];
    match &m["content"] {
        Value::String(s) if !s.is_empty() => out.push(json!({ "role": m["role"], "content": s })),
        Value::Array(parts) => {
            let parts: Vec<Value> = parts
                .iter()
                .map(|p| match p["type"].as_str() {
                    Some("image_url") => json!({ "type": "input_image", "image_url": p["image_url"]["url"] }),
                    _ => json!({ "type": "input_text", "text": p["text"] }),
                })
                .collect();
            out.push(json!({ "role": m["role"], "content": parts }));
        }
        _ => {}
    }
    // shortcut: its reasoning is not sent back, so it thinks anew each step; matters above low effort.
    for c in m["tool_calls"].as_array().into_iter().flatten() {
        out.push(
            json!({ "type": "function_call", "call_id": c["id"], "name": c["function"]["name"],
            "arguments": c["function"]["arguments"] }),
        );
    }
    out
}

/// An event of its stream as a piece of a chat completion. None: nothing we use.
pub fn piece(event: &Value) -> Option<Result<Value, String>> {
    let call = |c: Value| Some(Ok(json!({ "delta": { "tool_calls": [c] } })));
    match event["type"].as_str()? {
        "response.output_text.delta" => Some(Ok(json!({ "delta": { "content": event["delta"] } }))),
        "response.output_item.added" if event["item"]["type"] == "function_call" => {
            let item = &event["item"];
            call(json!({ "id": item["call_id"], "function": { "name": item["name"] } }))
        }
        "response.function_call_arguments.delta" => call(json!({ "function": { "arguments": event["delta"] } })),
        "response.completed" => Some(Ok(json!({ "finish_reason": "stop" }))),
        "response.incomplete" => Some(Ok(json!({ "finish_reason": "length" }))),
        "response.failed" | "error" => {
            let why = event["response"]["error"]["message"]
                .as_str()
                .or(event["message"].as_str());
            let short: String = why.unwrap_or("no reason given").chars().take(400).collect();
            Some(Err(format!("the model server said: {short}")))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_becomes_a_request() {
        let messages = json!([
            { "role": "system", "content": "s" },
            { "role": "user", "content": [{ "type": "text", "text": "now" }, { "type": "image_url", "image_url": { "url": "data:x" } }] },
            { "role": "assistant", "content": "", "tool_calls": [{ "id": "c1", "function": { "name": "act", "arguments": "{}" } }] },
            { "role": "tool", "tool_call_id": "c1", "content": "ok" },
        ]);
        let tools =
            [json!({ "type": "function", "function": { "name": "act", "description": "d", "parameters": {} } })];
        let b = body("m", &messages, &tools, true);
        assert_eq!(
            b["input"],
            json!([
                { "role": "system", "content": "s" },
                { "role": "user", "content": [{ "type": "input_text", "text": "now" }, { "type": "input_image", "image_url": "data:x" }] },
                { "type": "function_call", "call_id": "c1", "name": "act", "arguments": "{}" },
                { "type": "function_call_output", "call_id": "c1", "output": "ok" },
            ])
        );
        assert_eq!((&b["store"], &b["reasoning"]["effort"]), (&json!(false), &json!("low")));
        assert_eq!(b["tools"][0]["name"], "act");
        assert!(body("m", &messages, &tools, false)["reasoning"].is_null());
    }

    #[test]
    fn its_stream_reads_like_a_chat() {
        let events = [
            json!({ "type": "response.created" }),
            json!({ "type": "response.output_text.delta", "delta": "Done" }),
            json!({ "type": "response.output_item.added", "item": { "type": "reasoning" } }),
            json!({ "type": "response.output_item.added", "item": { "type": "function_call", "call_id": "a", "name": "act", "arguments": "" } }),
            json!({ "type": "response.function_call_arguments.delta", "delta": "{\"app\":" }),
            json!({ "type": "response.function_call_arguments.delta", "delta": "\"x\"}" }),
            json!({ "type": "response.output_item.added", "item": { "type": "function_call", "call_id": "b", "name": "look" } }),
            json!({ "type": "response.function_call_arguments.delta", "delta": "{}" }),
            json!({ "type": "response.completed" }),
        ];
        let text: String = events
            .iter()
            .map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()))
            .collect();
        let mut reply = crate::reply::Reply::stream(std::io::Cursor::new(text));
        assert_eq!(reply.call(0).unwrap().as_deref(), Some("act"));
        let m = reply.message().unwrap();
        assert_eq!(m["content"], "Done");
        assert_eq!(m["tool_calls"][0]["function"]["arguments"], "{\"app\":\"x\"}");
        assert_eq!(
            (&m["tool_calls"][1]["id"], &m["tool_calls"][1]["function"]["arguments"]),
            (&json!("b"), &json!("{}"))
        );
    }

    #[test]
    fn a_failure_is_told_and_a_cut_is_no_answer() {
        let failed = json!({ "type": "response.failed", "response": { "error": { "message": "too busy" } } });
        assert!(piece(&failed).unwrap().unwrap_err().contains("too busy"));
        let cut = "data: {\"type\":\"response.incomplete\"}\n\n";
        assert!(crate::reply::Reply::stream(cut.as_bytes()).message().is_err());
        assert!(speaks("https://api.openai.com/v1") && !speaks("https://api.openai.com.evil.example/v1"));
    }
}
