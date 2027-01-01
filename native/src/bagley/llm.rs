// The big model, if there is one: LM Studio on this PC, and only a model that is in memory
// already (asking for another would make it load gigabytes in the middle of something). It is
// asked what Bagley's own small model did not understand.
use super::say::Lang;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Text(String),
    /// one of the things Brain::tool can do, and with what
    Tool(String, Value),
}

/// HTTP/1.0, so the answer comes in one piece and ends with the connection.
fn call(path: &str, body: Option<&Value>, secs: u64) -> Option<Value> {
    let mut s = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], 1234)), Duration::from_millis(400)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(secs))).ok()?;
    s.set_write_timeout(Some(Duration::from_secs(5))).ok()?;
    let b = body.map(|b| b.to_string()).unwrap_or_default();
    let head = format!("{} {path} HTTP/1.0\r\nHost: localhost:1234\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", if body.is_some() { "POST" } else { "GET" }, b.len());
    s.write_all(head.as_bytes()).ok()?;
    s.write_all(b.as_bytes()).ok()?;
    let mut out = vec![];
    s.take(4 << 20).read_to_end(&mut out).ok()?;
    parse(&out)
}
fn parse(out: &[u8]) -> Option<Value> {
    let at = out.windows(4).position(|w| w == b"\r\n\r\n")?;
    let ok = std::str::from_utf8(&out[..at]).ok()?.lines().next()?.split(' ').nth(1)? == "200";
    if ok { serde_json::from_slice(&out[at + 4..]).ok() } else { None }
}

/// The model that is loaded.
fn loaded(v: &Value) -> Option<String> {
    v["data"].as_array()?.iter().find(|m| m["state"] == "loaded" && matches!(m["type"].as_str(), Some("llm" | "vlm"))).and_then(|m| m["id"].as_str()).map(|s| s.to_string())
}

fn tools() -> Value {
    let f = |name: &str, what: &str, props: Value, need: &[&str]| json!({ "type": "function", "function": { "name": name, "description": what, "parameters": { "type": "object", "properties": props, "required": need } } });
    let s = json!({ "type": "string" });
    let n = json!({ "type": "number" });
    json!([
        f("open_app", "Open a program", json!({ "name": s }), &["name"]),
        f("close_app", "Close a program", json!({ "name": s }), &["name"]),
        f("set_volume", "Set the volume", json!({ "percent": n }), &["percent"]),
        f("set_brightness", "Set the brightness of the screen", json!({ "percent": n }), &["percent"]),
        f("dark_mode", "Dark mode on or off", json!({ "on": { "type": "boolean" } }), &["on"]),
        f("music", "Control the music", json!({ "action": { "type": "string", "enum": ["play", "pause", "next", "previous"] } }), &["action"]),
        f("set_timer", "Start a timer", json!({ "minutes": n, "label": s }), &["minutes"]),
        f("weather", "The weather here or in a place", json!({ "place": s }), &[]),
        f("web_search", "Search the web in the browser", json!({ "query": s }), &["query"]),
        f("youtube", "Search YouTube", json!({ "query": s }), &["query"]),
        f("add_note", "Add a line to the note on the desktop", json!({ "text": s }), &["text"]),
    ])
}

/// What it says to a question; None: there is no model, or it took too long. Slow: not for the
/// thread that draws.
pub fn ask(text: &str, l: Lang) -> Option<Reply> {
    let model = loaded(&call("/api/v0/models", None, 3)?)?;
    let how = format!(
        "You are Bagley, the assistant built into a desktop. Dry British wit, never rude. Answer in {} in at most three short sentences, plain text, no Markdown, no emoji. Use a tool only when the user asks for exactly that action; otherwise just answer. If you do not know, say so.",
        l.of("Croatian", "English")
    );
    let r = call(
        "/v1/chat/completions",
        Some(&json!({ "model": model, "temperature": 0.5, "max_tokens": 700, "stream": false, "tools": tools(),
            "messages": [{ "role": "system", "content": how }, { "role": "user", "content": text }] })),
        45,
    )?;
    reply(&r)
}
fn reply(r: &Value) -> Option<Reply> {
    let m = &r["choices"][0]["message"];
    if let Some(f) = m["tool_calls"].as_array().and_then(|t| t.first()).map(|t| &t["function"]) {
        let args = f["arguments"].as_str().and_then(|s| serde_json::from_str(s).ok()).unwrap_or(Value::Null);
        return Some(Reply::Tool(f["name"].as_str()?.to_string(), args));
    }
    let t = plain(m["content"].as_str()?);
    if t.is_empty() { None } else { Some(Reply::Text(t)) }
}

/// Without what it thought, and without Markdown.
fn plain(s: &str) -> String {
    let s = match s.rfind("</think>") {
        Some(i) => &s[i + 8..],
        None if s.contains("<think>") => "", // it ran out of words while it thought
        None => s,
    };
    let s: String = s.chars().filter(|c| !matches!(c, '*' | '`' | '#')).collect();
    let mut out = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((i, _)) = out.char_indices().nth(600) {
        let end = out[..i].rfind(['.', '!', '?']).map_or(i, |e| e + 1);
        out.truncate(end);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_comes_back() {
        let m = json!({ "data": [{ "id": "emb", "type": "embeddings", "state": "loaded" }, { "id": "big", "type": "llm", "state": "not-loaded" }] });
        assert_eq!(loaded(&m), None); // never one that would have to be loaded
        let m = json!({ "data": [{ "id": "big", "type": "llm", "state": "not-loaded" }, { "id": "here", "type": "vlm", "state": "loaded" }] });
        assert_eq!(loaded(&m).as_deref(), Some("here"));
        let say = |s: &str| reply(&json!({ "choices": [{ "message": { "content": s } }] }));
        assert_eq!(say("<think>hm</think>\n**Pariz**, naravno."), Some(Reply::Text("Pariz, naravno.".into())));
        assert_eq!(say("<think>still at it"), None);
        assert_eq!(say(""), None);
        assert_eq!(reply(&json!({})), None);
        let t = reply(&json!({ "choices": [{ "message": { "content": "", "tool_calls": [{ "function": { "name": "set_volume", "arguments": "{\"percent\":30}" } }] } }] }));
        assert_eq!(t, Some(Reply::Tool("set_volume".into(), json!({ "percent": 30 }))));
        let long = plain(&"Rečenica ide dalje. ".repeat(60));
        assert!(long.chars().count() <= 600 && long.ends_with('.'));
    }
    #[test]
    fn the_answer_of_the_server() {
        assert_eq!(parse(b"HTTP/1.1 200 OK\r\nA: b\r\n\r\n{\"a\":1}"), Some(json!({ "a": 1 })));
        assert_eq!(parse(b"HTTP/1.1 500 No\r\n\r\n{\"a\":1}"), None);
        assert_eq!(parse(b"nonsense"), None);
    }
}
