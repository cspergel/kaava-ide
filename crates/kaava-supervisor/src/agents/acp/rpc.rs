//! Newline-delimited JSON-RPC 2.0 over an agent's pipes (ACP's stdio transport; the ACP research
//! §1.1): one message per line, no embedded newline, UTF-8.
//!
//! - [`LineReader`] reads whole lines from the agent's stdout, a torn line kept until its end comes,
//!   each line capped at [`LINE_CAP`] bytes (AX6: a longer one fails the session, named).
//! - [`parse`] makes a line one [`Incoming`]: a request (a method and an id), a notification (a
//!   method, no id) or a response (an id, a result or an error). Anything else is not ACP.
//! - [`Peer`] writes Kaava's side: requests with ids that are never reused, notifications (never
//!   answered), and answers to the agent's requests; it keeps what each outstanding request of
//!   Kaava's was for, so a response is matched to it once (a response to an id Kaava never sent, or
//!   answered already, is ignored and counted). Batches are never sent.
//!
//! Nothing here logs a message's params: only methods and sizes.

use std::{
    collections::HashMap,
    io::{BufRead, Write},
    sync::Mutex,
};

use serde_json::{Value, json};

/// The longest line read from an agent (AX6), in bytes, its newline not counted.
pub const LINE_CAP: usize = 8 << 20;

/// JSON-RPC's "method not found": every method Kaava does not handle (`fs/*`, `terminal/*`,
/// `elicitation/create`, anything unknown), since Kaava advertises none of them (AX3).
pub const METHOD_NOT_FOUND: i64 = -32601;
/// JSON-RPC's "invalid params".
pub const INVALID_PARAMS: i64 = -32602;
/// ACP's "request cancelled" (`$/cancel_request`).
pub const REQUEST_CANCELLED: i64 = -32800;

/// A JSON-RPC error object.
#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

/// One message from the agent.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    /// A request Kaava must answer (once): `id` as the agent sent it (a number or a string).
    Request { id: Value, method: String, params: Value },
    /// A notification: never answered.
    Notification { method: String, params: Value },
    /// The answer to one of Kaava's requests.
    Response { id: Value, result: Result<Value, RpcError> },
}

/// Why a line (or the stream) is not ACP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// A line longer than [`LINE_CAP`].
    TooLong,
    /// Not UTF-8, or not JSON.
    NotJson,
    /// JSON, but no JSON-RPC 2.0 message (a batch, no method and no id, a wrong `jsonrpc`).
    NotRpc,
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ReadError::TooLong => "a line longer than 8 MiB",
            ReadError::NotJson => "a line that isn't JSON",
            ReadError::NotRpc => "a line that isn't a JSON-RPC message",
        })
    }
}

/// What [`LineReader::next_line`] read.
#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    /// A whole line, its `\n` (and a `\r` before it) dropped.
    Whole(Vec<u8>),
    /// The stream ended with this much of a line not ended (a torn line).
    Torn(usize),
    /// The stream ended.
    End,
    /// A line passed [`LINE_CAP`]: the rest of the stream is not read.
    TooLong,
}

/// Whole lines from a byte stream, a partial line kept until its end comes.
pub struct LineReader<R> {
    inner: R,
    buf: Vec<u8>,
    cap: usize,
}

impl<R: BufRead> LineReader<R> {
    pub fn new(inner: R) -> Self {
        Self::with_cap(inner, LINE_CAP)
    }

    /// With a cap of its own (tests).
    pub fn with_cap(inner: R, cap: usize) -> Self {
        Self { inner, buf: Vec::new(), cap }
    }

    /// The next line. Blocks in the stream's read (no timer, no poll: an idle agent costs nothing).
    pub fn next_line(&mut self) -> std::io::Result<Line> {
        loop {
            let chunk = match self.inner.fill_buf() {
                Ok(c) => c,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => &[][..],
                Err(e) => return Err(e),
            };
            if chunk.is_empty() {
                return Ok(if self.buf.is_empty() { Line::End } else { Line::Torn(std::mem::take(&mut self.buf).len()) });
            }
            match memchr::memchr(b'\n', chunk) {
                Some(i) => {
                    if self.buf.len() + i > self.cap {
                        return Ok(Line::TooLong);
                    }
                    self.buf.extend_from_slice(&chunk[..i]);
                    self.inner.consume(i + 1);
                    let mut line = std::mem::take(&mut self.buf);
                    if line.last() == Some(&b'\r') {
                        line.pop();
                    }
                    return Ok(Line::Whole(line));
                }
                None => {
                    let n = chunk.len();
                    if self.buf.len() + n > self.cap {
                        return Ok(Line::TooLong);
                    }
                    self.buf.extend_from_slice(chunk);
                    self.inner.consume(n);
                }
            }
        }
    }
}

/// One line as a JSON-RPC message (see the module docs). A blank line is `None` (skipped).
pub fn parse(line: &[u8]) -> Result<Option<Incoming>, ReadError> {
    if line.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    let v: Value = serde_json::from_slice(line).map_err(|_| ReadError::NotJson)?;
    let Value::Object(mut o) = v else { return Err(ReadError::NotRpc) };
    if o.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(ReadError::NotRpc);
    }
    let id = o.remove("id").filter(|i| i.is_number() || i.is_string());
    let method = o.get("method").and_then(Value::as_str).map(str::to_owned);
    let params = o.remove("params").unwrap_or(Value::Null);
    Ok(Some(match (method, id) {
        (Some(method), Some(id)) => Incoming::Request { id, method, params },
        (Some(method), None) => Incoming::Notification { method, params },
        (None, Some(id)) => {
            let result = match (o.remove("result"), o.remove("error")) {
                (_, Some(e)) => Err(RpcError {
                    code: e.get("code").and_then(Value::as_i64).unwrap_or(0),
                    message: e.get("message").and_then(Value::as_str).unwrap_or("").to_owned(),
                    data: e.get("data").cloned(),
                }),
                (Some(r), None) => Ok(r),
                (None, None) => return Err(ReadError::NotRpc),
            };
            Incoming::Response { id, result }
        }
        (None, None) => return Err(ReadError::NotRpc),
    }))
}

/// Kaava's side of the connection: the agent's stdin, and what each request of Kaava's that is
/// still unanswered was for (`P`).
pub struct Peer<P> {
    out: Mutex<Option<Box<dyn Write + Send>>>,
    state: Mutex<PeerState<P>>,
}

struct PeerState<P> {
    next_id: i64,
    pending: HashMap<i64, P>,
    /// Responses to an id Kaava never sent, or answered already.
    stray: u32,
}

impl<P> Peer<P> {
    pub fn new(out: Box<dyn Write + Send>) -> Self {
        Self { out: Mutex::new(Some(out)), state: Mutex::new(PeerState { next_id: 0, pending: HashMap::new(), stray: 0 }) }
    }

    fn write(&self, msg: &Value) -> bool {
        let mut line = serde_json::to_vec(msg).unwrap_or_default();
        line.push(b'\n');
        let mut out = self.out.lock().unwrap_or_else(|e| e.into_inner());
        let Some(w) = out.as_mut() else { return false };
        let ok = w.write_all(&line).and_then(|()| w.flush()).is_ok();
        if !ok {
            *out = None;
        }
        ok
    }

    /// Sends request `method` with `params`, kept as `purpose` until its answer: its id, never one
    /// used before on this connection. `None`: the pipe is closed (nothing kept).
    pub fn request(&self, method: &str, params: Value, purpose: P) -> Option<i64> {
        let id = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let id = st.next_id;
            st.next_id += 1;
            st.pending.insert(id, purpose);
            id
        };
        if self.write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})) {
            Some(id)
        } else {
            self.state.lock().unwrap_or_else(|e| e.into_inner()).pending.remove(&id);
            None
        }
    }

    /// Sends notification `method`: no id, never answered.
    pub fn notify(&self, method: &str, params: Value) -> bool {
        self.write(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
    }

    /// Answers the agent's request `id` with `result`. Only for what Kaava answers itself; a
    /// permission request's outcome is built in `answer.rs` alone.
    pub(super) fn respond(&self, id: &Value, result: Value) -> bool {
        self.write(&json!({"jsonrpc": "2.0", "id": id, "result": result}))
    }

    /// Answers the agent's request `id` with an error.
    pub fn respond_error(&self, id: &Value, code: i64, message: &str) -> bool {
        self.write(&json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}))
    }

    /// What the response `id` answers: its purpose, once (`None`: an id Kaava never sent, or one
    /// answered already, counted).
    pub fn answered(&self, id: &Value) -> Option<P> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let found = id.as_i64().and_then(|i| st.pending.remove(&i));
        if found.is_none() {
            st.stray += 1;
        }
        found
    }

    /// Every request still unanswered, taken (the agent went away: each is failed by its owner).
    pub fn take_pending(&self) -> Vec<(i64, P)> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut v: Vec<_> = st.pending.drain().collect();
        v.sort_by_key(|(id, _)| *id);
        v
    }

    /// How many requests of Kaava's are unanswered.
    pub fn pending_count(&self) -> usize {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).pending.len()
    }

    /// Responses that matched nothing.
    pub fn stray(&self) -> u32 {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).stray
    }

    /// Closes the agent's stdin (a well-behaved agent then exits).
    pub fn close(&self) {
        self.out.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(input: &[u8], cap: usize) -> Vec<Line> {
        let mut r = LineReader::with_cap(std::io::BufReader::with_capacity(3, input), cap);
        let mut out = Vec::new();
        loop {
            let l = r.next_line().unwrap();
            let end = matches!(l, Line::End | Line::Torn(_) | Line::TooLong);
            out.push(l);
            if end {
                return out;
            }
        }
    }

    /// Lines that come in pieces are whole once their newline comes; CRLF is a line end; a last
    /// line with no newline is torn.
    #[test]
    fn partial_lines_are_joined_and_a_torn_last_line_is_named() {
        assert_eq!(lines(b"{\"a\":1}\n{\"b\"\r\n:2}\n", 64), [Line::Whole(b"{\"a\":1}".to_vec()), Line::Whole(b"{\"b\"".to_vec()), Line::Whole(b":2}".to_vec()), Line::End]);
        assert_eq!(lines(b"abc\nde", 64), [Line::Whole(b"abc".to_vec()), Line::Torn(2)]);
    }

    #[test]
    fn a_line_past_the_cap_stops_the_reading_and_one_at_it_is_whole() {
        assert_eq!(lines(b"12345678\nx\n", 8), [Line::Whole(b"12345678".to_vec()), Line::Whole(b"x".to_vec()), Line::End]);
        assert_eq!(lines(b"123456789\nx\n", 8), [Line::TooLong]);
        assert_eq!(lines(b"123456789", 8), [Line::TooLong], "with no newline at all");
    }

    #[test]
    fn requests_notifications_and_responses_are_told_apart() {
        let p = |s: &str| parse(s.as_bytes());
        assert_eq!(p(r#"{"jsonrpc":"2.0","id":3,"method":"session/request_permission","params":{"x":1}}"#).unwrap(), Some(Incoming::Request { id: json!(3), method: "session/request_permission".into(), params: json!({"x":1}) }));
        assert_eq!(p(r#"{"jsonrpc":"2.0","id":"a","method":"fs/read_text_file"}"#).unwrap(), Some(Incoming::Request { id: json!("a"), method: "fs/read_text_file".into(), params: Value::Null }));
        assert_eq!(p(r#"{"jsonrpc":"2.0","method":"session/update","params":{}}"#).unwrap(), Some(Incoming::Notification { method: "session/update".into(), params: json!({}) }));
        assert_eq!(p(r#"{"jsonrpc":"2.0","id":0,"result":{"ok":true}}"#).unwrap(), Some(Incoming::Response { id: json!(0), result: Ok(json!({"ok":true})) }));
        assert_eq!(p(r#"{"jsonrpc":"2.0","id":1,"result":null}"#).unwrap(), Some(Incoming::Response { id: json!(1), result: Ok(Value::Null) }));
        let Some(Incoming::Response { result: Err(e), .. }) = p(r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"Authentication required"}}"#).unwrap() else { panic!() };
        assert_eq!((e.code, e.message.as_str()), (-32000, "Authentication required"));
        assert_eq!(p("   ").unwrap(), None);
    }

    #[test]
    fn what_isnt_json_rpc_is_named() {
        for (line, why) in [("not json", ReadError::NotJson), ("{\"jsonrpc\":\"2.0\",", ReadError::NotJson), ("[{\"jsonrpc\":\"2.0\",\"method\":\"x\"}]", ReadError::NotRpc), ("{\"id\":1,\"result\":1}", ReadError::NotRpc), ("{\"jsonrpc\":\"1.0\",\"method\":\"x\"}", ReadError::NotRpc), ("{\"jsonrpc\":\"2.0\"}", ReadError::NotRpc), ("{\"jsonrpc\":\"2.0\",\"id\":1}", ReadError::NotRpc), ("42", ReadError::NotRpc)] {
            assert_eq!(parse(line.as_bytes()), Err(why), "{line}");
        }
        assert_eq!(parse(b"\xff\xfe"), Err(ReadError::NotJson));
    }

    #[derive(Clone, Default)]
    struct Buf(std::sync::Arc<Mutex<Vec<u8>>>);
    impl Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn sent(b: &Buf) -> Vec<Value> {
        String::from_utf8(b.0.lock().unwrap().clone()).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    /// Ids are never reused; a response is matched once; a notification has no id; a stray
    /// response is counted.
    #[test]
    fn ids_are_never_reused_and_each_response_matches_once() {
        let b = Buf::default();
        let peer: Peer<&str> = Peer::new(Box::new(b.clone()));
        let a = peer.request("initialize", json!({}), "init").unwrap();
        let c = peer.request("session/new", json!({"cwd": "C:\\x\ny"}), "new").unwrap();
        assert_ne!(a, c);
        assert!(peer.notify("session/cancel", json!({"sessionId": "s"})));
        assert_eq!(peer.answered(&json!(c)), Some("new"));
        assert_eq!(peer.answered(&json!(c)), None, "answered once");
        assert_eq!(peer.answered(&json!(99)), None);
        assert_eq!(peer.answered(&json!("0")), None, "a string is not Kaava's id");
        assert_eq!(peer.stray(), 3);
        let d = peer.request("session/prompt", json!({}), "prompt").unwrap();
        assert!(d > c, "a new id after an answered one");
        let out = sent(&b);
        assert_eq!(out.len(), 4, "one line each: no embedded newline");
        assert_eq!(out[2], json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": "s"}}));
        assert!(out.iter().all(|m| m["jsonrpc"] == "2.0" && !m.is_array()));
        assert_eq!(peer.take_pending(), vec![(a, "init"), (d, "prompt")]);
        peer.close();
        assert_eq!(peer.request("x", json!({}), "x"), None, "a closed pipe keeps nothing");
        assert_eq!(peer.pending_count(), 0);
    }
}
