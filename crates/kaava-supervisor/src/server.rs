//! The supervisor's WebSocket server: token-authenticated, loopback only.
//!
//! Control messages are JSON text frames ([`ClientMsg`] / [`ServerMsg`]); PTY output goes out as
//! binary frames in the [`kaava_ipc::frame`] format. Each connection has one writer task that owns
//! the socket, so `Attached`, the replay frame and live output always arrive in that order.
use std::{collections::HashMap, net::SocketAddr, sync::Arc, time::Duration};

use anyhow::{Result, anyhow, bail};
use futures_util::{Sink, SinkExt, StreamExt};
use kaava_ipc::{ClientMsg, ServerMsg, SessionId, encode_output};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{
        Notify,
        mpsc::{UnboundedReceiver, UnboundedSender, error::TryRecvError, unbounded_channel},
    },
    task::JoinHandle,
};
use tokio_tungstenite::{accept_async, tungstenite::Message};

use crate::{
    programs,
    session::{Event, SessionManager},
};

/// Upper bound for one merged output frame (keeps a single frame from monopolising the socket).
pub const MAX_FRAME_BYTES: usize = 256 * 1024;
/// Most queued items the writer takes in one go before it sends.
const MAX_BATCH: usize = 4096;
/// A client must complete the WebSocket handshake and its `hello` within this time.
const HELLO_TIMEOUT: Duration = Duration::from_secs(10);

/// What a connection's writer task sends, in order.
#[derive(Debug)]
pub enum Outgoing {
    /// Live PTY output, shared with the session's other subscribers (no copy until framing).
    Output(SessionId, Arc<[u8]>),
    /// A control message.
    Msg(ServerMsg),
    /// An already-built message (the replay frame).
    Frame(Message),
}

fn text(m: &ServerMsg) -> Message {
    Message::Text(serde_json::to_string(m).expect("ServerMsg serializes").into())
}

/// A fresh connection token: 256 random bits (two v4 UUIDs, 122 random bits each, as 64 hex
/// characters). Written only to the user's endpoint file; never logged.
pub fn new_token() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

/// The server must never be reachable from another machine.
pub fn check_loopback(addr: SocketAddr) -> Result<()> {
    if addr.ip().is_loopback() { Ok(()) } else { bail!("refusing to serve on non-loopback address {addr}") }
}

/// Accepts clients until `shutdown` is notified (by the caller, or a client's `shutdown`), then
/// ends all sessions and returns. `listener` must be bound to a loopback address.
pub async fn serve(listener: TcpListener, token: Arc<str>, manager: Arc<SessionManager>, shutdown: Arc<Notify>) -> Result<()> {
    check_loopback(listener.local_addr()?)?;
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let stream = match accepted {
                    Ok((stream, _)) => stream,
                    // Per-connection failures (e.g. a client that reset before we accepted) must
                    // not stop the supervisor.
                    Err(e) => {
                        eprintln!("accept failed: {e}");
                        continue;
                    }
                };
                let _ = stream.set_nodelay(true); // keystroke echoes go out at once
                let (token, manager, shutdown) = (token.clone(), manager.clone(), shutdown.clone());
                tokio::spawn(async move {
                    if let Err(e) = handle_conn(stream, token, manager, shutdown).await {
                        eprintln!("connection error: {e:#}");
                    }
                });
            }
            _ = shutdown.notified() => {
                // Blocks for up to the close grace period: not on a runtime worker.
                let m = Arc::clone(&manager);
                tokio::task::spawn_blocking(move || m.kill_all()).await?;
                return Ok(());
            }
        }
    }
}

async fn handle_conn(stream: TcpStream, token: Arc<str>, manager: Arc<SessionManager>, shutdown: Arc<Notify>) -> Result<()> {
    let hello = async {
        let ws = accept_async(stream).await?;
        let (sink, mut source) = ws.split();
        // The first frame must be a text `hello` with the exact token; anything else is refused
        // before any other message is looked at.
        let authed = match source.next().await {
            Some(Ok(Message::Text(t))) => {
                matches!(serde_json::from_str::<ClientMsg>(t.as_str()), Ok(ClientMsg::Hello { token: got }) if *got == *token)
            }
            _ => false,
        };
        anyhow::Ok((sink, source, authed))
    };
    let Ok(handshake) = tokio::time::timeout(HELLO_TIMEOUT, hello).await else {
        return Ok(()); // silent client: drop it
    };
    let (mut sink, mut source, authed) = handshake?;
    if !authed {
        let _ = sink.send(text(&ServerMsg::Error { message: "unauthorized".into() })).await;
        let _ = sink.close().await;
        return Ok(());
    }
    sink.send(text(&ServerMsg::Welcome { supervisor_version: env!("CARGO_PKG_VERSION").into() })).await?;

    // Single writer task: every outgoing frame goes through `out`, which preserves ordering
    // between the Attached message, the replay frame, and live output.
    let (out, out_rx) = unbounded_channel::<Outgoing>();
    let writer = tokio::spawn(write_loop(out_rx, sink));

    let mut attached: HashMap<SessionId, (u64, JoinHandle<()>)> = HashMap::new();
    while let Some(frame) = source.next().await {
        let t = match frame {
            Ok(Message::Text(t)) => t,
            Ok(Message::Close(_)) | Err(_) => break,
            Ok(_) => continue,
        };
        let result = match serde_json::from_str::<ClientMsg>(t.as_str()) {
            Ok(m) => handle_msg(m, &manager, &out, &mut attached, &shutdown),
            Err(e) => Err(anyhow!("bad message: {e}")),
        };
        if let Err(e) = result {
            let _ = out.send(Outgoing::Msg(ServerMsg::Error { message: format!("{e:#}") }));
        }
    }

    for (id, (sub, task)) in attached {
        manager.detach(id, sub);
        task.abort();
    }
    drop(out);
    let _ = writer.await;
    Ok(())
}

fn handle_msg(
    msg: ClientMsg,
    manager: &Arc<SessionManager>,
    out: &UnboundedSender<Outgoing>,
    attached: &mut HashMap<SessionId, (u64, JoinHandle<()>)>,
    shutdown: &Notify,
) -> Result<()> {
    match msg {
        ClientMsg::Hello { .. } => bail!("already authenticated"),
        ClientMsg::Spawn { program, cwd, cols, rows } => {
            // Building the environment and starting the process block for a while; run them off
            // the runtime and keep reading this client's messages (its keystrokes) meanwhile.
            let (manager, out) = (Arc::clone(manager), out.clone());
            tokio::spawn(async move {
                let spawned = tokio::task::spawn_blocking(move || {
                    let spec = programs::spawn_spec(program, cwd, cols, rows).map_err(|e| anyhow!(e))?;
                    manager.spawn(program, spec)
                })
                .await;
                let reply = match spawned {
                    Ok(Ok(session)) => ServerMsg::Spawned { session },
                    Ok(Err(e)) => ServerMsg::Error { message: format!("{e:#}") },
                    Err(e) => ServerMsg::Error { message: format!("spawn failed: {e}") },
                };
                let _ = out.send(Outgoing::Msg(reply));
            });
        }
        ClientMsg::List => out.send(Outgoing::Msg(ServerMsg::Sessions { sessions: manager.list() }))?,
        ClientMsg::Attach { session_id } => {
            // A finished forwarder means that session's stream ended (it exited): attaching again
            // replays it, so only a live attachment counts as a duplicate.
            if attached.get(&session_id).is_some_and(|(_, task)| !task.is_finished()) {
                bail!("already attached to session {session_id}");
            }
            let a = manager.attach(session_id)?;
            out.send(Outgoing::Msg(ServerMsg::Attached { session: a.info.clone() }))?;
            if !a.snapshot.is_empty() {
                out.send(Outgoing::Frame(Message::Binary(encode_output(session_id, &a.snapshot).into())))?;
            }
            if !a.info.alive {
                // Its own `Exited` went out before this attach, and its stream is already closed.
                out.send(Outgoing::Msg(ServerMsg::Exited { session_id, exit_code: a.info.exit_code }))?;
            }
            let task = tokio::spawn(forward(a.events, out.clone()));
            if let Some((old_sub, _)) = attached.insert(session_id, (a.subscriber, task)) {
                manager.detach(session_id, old_sub);
            }
        }
        ClientMsg::Detach { session_id } => {
            if let Some((sub, task)) = attached.remove(&session_id) {
                manager.detach(session_id, sub);
                task.abort();
            }
        }
        ClientMsg::Input { session_id, data } => manager.send_input(session_id, data.into_bytes())?,
        ClientMsg::Resize { session_id, cols, rows } => manager.resize(session_id, cols, rows)?,
        ClientMsg::Kill { session_id } => manager.kill(session_id)?,
        ClientMsg::Shutdown => shutdown.notify_one(),
    }
    Ok(())
}

/// Moves one attached session's events to the connection's writer. Ends when the session's stream
/// does (after `Exited`, or when the session is removed) or the connection goes away.
async fn forward(mut events: UnboundedReceiver<Event>, out: UnboundedSender<Outgoing>) {
    while let Some(ev) = events.recv().await {
        let item = match ev {
            Event::Output(id, bytes) => Outgoing::Output(id, bytes),
            Event::Exited(session_id, exit_code) => Outgoing::Msg(ServerMsg::Exited { session_id, exit_code }),
        };
        if out.send(item).is_err() {
            return;
        }
    }
}

/// Owns the socket. Sends each item as soon as it arrives; whatever queued up while the previous
/// send was in progress (a slow client, a flood of output) is taken at once and merged into as few
/// frames as possible. An idle connection's lone keystroke echo is never held back.
pub async fn write_loop<S>(mut rx: UnboundedReceiver<Outgoing>, mut sink: S)
where
    S: Sink<Message> + Unpin,
{
    let mut batch = Vec::new();
    while let Some(first) = rx.recv().await {
        batch.push(first);
        let mut open = true;
        while batch.len() < MAX_BATCH {
            match rx.try_recv() {
                Ok(item) => batch.push(item),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    open = false;
                    break;
                }
            }
        }
        for m in frames(batch.drain(..), MAX_FRAME_BYTES) {
            if sink.feed(m).await.is_err() {
                return;
            }
        }
        if sink.flush().await.is_err() || !open {
            break;
        }
    }
    let _ = sink.close().await;
}

/// Turns queued items into WebSocket messages, in order. Consecutive output of one session is
/// merged into a single frame of at most `max_bytes` payload; each byte is copied once, into its
/// frame. Output never merges across sessions or across a control message.
pub fn frames(items: impl IntoIterator<Item = Outgoing>, max_bytes: usize) -> Vec<Message> {
    let mut out = Vec::new();
    let mut items = items.into_iter().peekable();
    let mut run: Vec<Arc<[u8]>> = Vec::new();
    while let Some(item) = items.next() {
        match item {
            Outgoing::Output(id, first) => {
                let mut len = first.len();
                run.push(first);
                while let Some(Outgoing::Output(next_id, next)) = items.peek() {
                    if *next_id != id || len + next.len() > max_bytes {
                        break;
                    }
                    len += next.len();
                    let Some(Outgoing::Output(_, next)) = items.next() else { unreachable!() };
                    run.push(next);
                }
                let frame = if let [only] = run.as_slice() {
                    encode_output(id, only)
                } else {
                    let mut frame = Vec::with_capacity(4 + len);
                    frame.extend_from_slice(&id.to_le_bytes());
                    for chunk in &run {
                        frame.extend_from_slice(chunk);
                    }
                    frame
                };
                run.clear();
                out.push(Message::Binary(frame.into()));
            }
            Outgoing::Msg(m) => out.push(text(&m)),
            Outgoing::Frame(m) => out.push(m),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaava_ipc::decode_output;

    fn o(id: u32, s: &str) -> Outgoing {
        Outgoing::Output(id, Arc::from(s.as_bytes()))
    }

    /// Frames as (session, payload) for output, or the JSON text for control messages.
    fn shown(ms: Vec<Message>) -> Vec<String> {
        ms.into_iter()
            .map(|m| match m {
                Message::Binary(b) => {
                    let (id, data) = decode_output(&b).unwrap();
                    format!("{id}:{}", String::from_utf8_lossy(data))
                }
                Message::Text(t) => t.as_str().to_string(),
                other => format!("{other:?}"),
            })
            .collect()
    }

    fn exited(id: u32) -> Outgoing {
        Outgoing::Msg(ServerMsg::Exited { session_id: id, exit_code: Some(0) })
    }

    #[test]
    fn merges_consecutive_output_and_keeps_exit_after_it() {
        let got = shown(frames(vec![o(1, "ab"), o(1, "c"), exited(1), o(1, "z")], 1024));
        assert_eq!(got, vec!["1:abc".to_string(), r#"{"type":"exited","session_id":1,"exit_code":0}"#.into(), "1:z".into()]);
    }

    #[test]
    fn respects_the_frame_size_limit_at_the_boundary() {
        assert_eq!(shown(frames(vec![o(1, "abc"), o(1, "de")], 5)), vec!["1:abcde"]);
        assert_eq!(shown(frames(vec![o(1, "abc"), o(1, "de")], 4)), vec!["1:abc", "1:de"]);
        // A chunk bigger than the limit on its own still goes out whole.
        assert_eq!(shown(frames(vec![o(1, "abcdef"), o(1, "g")], 4)), vec!["1:abcdef", "1:g"]);
    }

    #[test]
    fn never_merges_across_sessions() {
        assert_eq!(shown(frames(vec![o(1, "a"), o(2, "b"), o(1, "c")], 1024)), vec!["1:a", "2:b", "1:c"]);
    }

    #[test]
    fn prebuilt_frames_pass_through_in_order() {
        let replay = Message::Binary(encode_output(1, b"history").into());
        assert_eq!(
            shown(frames(vec![Outgoing::Frame(replay), o(1, "live")], 1024)),
            vec!["1:history", "1:live"],
            "the replay frame must not swallow or reorder live output"
        );
    }

    #[test]
    fn tokens_are_long_hex_and_unique() {
        let (a, b) = (new_token(), new_token());
        assert_eq!(a.len(), 64, "{a}");
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()), "{a}");
        assert_ne!(a, b);
        assert_ne!(a[..32], a[32..], "the two halves must be independent");
    }

    #[test]
    fn only_loopback_addresses_are_served() {
        assert!(check_loopback("127.0.0.1:1".parse().unwrap()).is_ok());
        assert!(check_loopback("[::1]:1".parse().unwrap()).is_ok());
        assert!(check_loopback("0.0.0.0:1".parse().unwrap()).is_err());
        assert!(check_loopback("192.168.1.5:1".parse().unwrap()).is_err());
        assert!(check_loopback("[::]:1".parse().unwrap()).is_err());
    }

    /// A sink that hands every message to a channel; it can be held up to simulate a slow socket.
    fn channel_sink(
        gate: Arc<tokio::sync::Semaphore>,
    ) -> (impl Sink<Message, Error = ()> + Unpin, UnboundedReceiver<Message>) {
        let (tx, rx) = unbounded_channel::<Message>();
        let sink = futures_util::sink::unfold((tx, gate), |(tx, gate), m: Message| async move {
            gate.acquire().await.unwrap().forget();
            tx.send(m).map_err(|_| ())?;
            Ok::<_, ()>((tx, gate))
        });
        (Box::pin(sink), rx)
    }

    #[tokio::test]
    async fn a_lone_chunk_is_sent_at_once_without_waiting_for_more() {
        let gate = Arc::new(tokio::sync::Semaphore::new(1000));
        let (sink, mut sent) = channel_sink(gate);
        let (tx, rx) = unbounded_channel();
        tokio::spawn(write_loop(rx, sink));
        tx.send(o(1, "k")).unwrap(); // the sender stays open: more could come, but none is queued
        let m = tokio::time::timeout(Duration::from_millis(500), sent.recv()).await.expect("lone chunk held back");
        assert_eq!(shown(vec![m.unwrap()]), vec!["1:k"]);
        tx.send(o(1, "e")).unwrap();
        let m = tokio::time::timeout(Duration::from_millis(500), sent.recv()).await.expect("second chunk held back");
        assert_eq!(shown(vec![m.unwrap()]), vec!["1:e"], "an idle connection must not merge chunks over time");
    }

    #[tokio::test]
    async fn output_queued_behind_a_slow_send_is_merged_into_one_frame() {
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let (sink, mut sent) = channel_sink(Arc::clone(&gate));
        let (tx, rx) = unbounded_channel();
        tokio::spawn(write_loop(rx, sink));
        tx.send(o(1, "first")).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await; // the writer is now stuck sending it
        for i in 0..100 {
            tx.send(o(1, &format!("{i},"))).unwrap();
        }
        tx.send(exited(1)).unwrap();
        drop(tx);
        gate.add_permits(1000);
        let mut got = Vec::new();
        while let Some(m) = sent.recv().await {
            got.push(m);
        }
        let want: String = (0..100).map(|i| format!("{i},")).collect();
        assert_eq!(
            shown(got),
            vec!["1:first".to_string(), format!("1:{want}"), r#"{"type":"exited","session_id":1,"exit_code":0}"#.into()]
        );
    }
}
