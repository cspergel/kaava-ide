//! Peek end to end (the Spy plan, Task 6; FEATURE_PEEK): a client peeks a live shell, unattached,
//! over the real server. The picture is the engine's screen; it comes at once, then only on
//! output, at most `fps` a second under a flood; none after `peek_stop` or once the connection is
//! gone; a bad fps is an `error`. Every wait is bounded (`common::T`, or the windows below).
mod common;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, PeekScreen, ServerMsg, SessionId};
use kaava_supervisor::{server::serve, session::SessionManager};
use tokio::{net::TcpListener, sync::Notify};

const TOKEN: &str = "secret";
const FLOOD: &str = env!("CARGO_BIN_EXE_kaava-test-flood");

struct Server {
    port: u16,
    manager: Arc<SessionManager>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.manager.kill_all();
    }
}

async fn start() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let manager = Arc::new(SessionManager::new(1 << 20));
    tokio::spawn(serve(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new())));
    Server { port, manager }
}

fn text(s: &PeekScreen) -> String {
    s.lines.iter().map(|l| l.iter().map(|r| r.3.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n")
}

/// Peek frames of `id` for `window`, as they come (other frames dropped); the time of each.
async fn peeks_for(c: &mut Client, id: SessionId, window: Duration) -> Vec<(Instant, Box<PeekScreen>)> {
    let end = tokio::time::Instant::now() + window;
    let mut got = Vec::new();
    while let Ok(frame) = tokio::time::timeout_at(end, c.next()).await {
        match frame {
            Frame::Msg(ServerMsg::Peek { session_id, screen }) if session_id == id => got.push((Instant::now(), screen)),
            Frame::Msg(ServerMsg::Error { message }) => panic!("supervisor error: {message}"),
            Frame::Closed => panic!("closed"),
            _ => {}
        }
    }
    got
}

#[tokio::test]
async fn a_peek_shows_the_screen_paces_a_flood_and_stops() {
    let srv = start().await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let id = c.spawn_shell().await;

    // A bad fps is refused, and nothing is opened.
    c.send(&ClientMsg::PeekStart { session_id: id, fps: 5 }).await;
    assert!(c.expect_error().await.contains("fps"));
    assert_eq!(srv.manager.peeks(), (0, 0));

    c.send(&ClientMsg::PeekStart { session_id: id, fps: 4 }).await;
    c.expect(|m| matches!(m, ServerMsg::Peek { session_id, .. } if *session_id == id)).await;
    // The screen, unattached: a marker typed into the shell shows in a later frame.
    c.input(id, "Write-Output ('PEEK' + '-MARK')\r").await;
    let deadline = Instant::now() + common::T;
    loop {
        assert!(Instant::now() < deadline, "the marker never showed in a peek");
        let got = peeks_for(&mut c, id, Duration::from_millis(500)).await;
        if got.iter().any(|(_, s)| text(s).contains("PEEK-MARK")) {
            break;
        }
    }

    // A flood: 4 frames a second at most (and some: it is live).
    c.input(id, &format!("& '{FLOOD}' --kibps 2048\r")).await;
    peeks_for(&mut c, id, Duration::from_millis(500)).await;
    let got = peeks_for(&mut c, id, Duration::from_secs(2)).await;
    println!("{} peek frames in 2 s of a flood", got.len());
    assert!((2..=9).contains(&got.len()), "{} frames in 2 s at 4 fps", got.len());
    // Each at least about 250 ms after the last (the timer's tick, about 16 ms, allowed for).
    assert!(got.windows(2).all(|w| w[1].0 - w[0].0 >= Duration::from_millis(150)), "frames closer than 250 ms");
    // Gate A8's figure: every frame sent was timed under the lock (the first, peek_start's, too).
    let times = srv.manager.peek_lock_times();
    assert!(times.len() as u64 >= srv.manager.peek_frames() && !times.is_empty(), "{} times for {} frames", times.len(), srv.manager.peek_frames());
    assert!(times.iter().all(|&ns| ns > 0 && ns < 1_000_000_000), "{times:?}");
    let copies = srv.manager.peek_copy_times();
    assert_eq!(copies.len(), times.len(), "a copy time for each hold");
    assert!(copies.iter().zip(&times).all(|(c, h)| c <= h), "the copy is part of the hold");

    // Stopped: no frame after the one already on its way, though the flood goes on.
    c.send(&ClientMsg::PeekStop { session_id: id }).await;
    peeks_for(&mut c, id, Duration::from_millis(300)).await;
    assert_eq!(srv.manager.peeks(), (0, 0), "stopped: nothing open, nothing armed");
    assert!(srv.manager.peek_lock_times().is_empty(), "the last peek closed: its times reported and let go");
    let frames = srv.manager.peek_frames();
    assert!(peeks_for(&mut c, id, Duration::from_secs(1)).await.is_empty(), "a frame after peek_stop");
    assert_eq!(srv.manager.peek_frames(), frames);

    // A connection gone: its peeks go with it.
    c.send(&ClientMsg::PeekStart { session_id: id, fps: 2 }).await;
    c.expect(|m| matches!(m, ServerMsg::Peek { .. })).await;
    assert_eq!(srv.manager.peeks().0, 1);
    c.close().await;
    let deadline = Instant::now() + common::T;
    while srv.manager.peeks() != (0, 0) {
        assert!(Instant::now() < deadline, "the closed connection's peek is still open");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
