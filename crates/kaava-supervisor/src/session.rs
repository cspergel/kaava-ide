use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, AtomicU64, Ordering},
        mpsc,
    },
};

use anyhow::{Result, anyhow};
use kaava_ipc::{Program, SessionId, SessionInfo};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::{
    pty::{self, PtyHandles, SpawnSpec},
    scrollback::Scrollback,
};

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Output(SessionId, Arc<[u8]>),
    /// The last event of a session: its subscribers' channels close right after it.
    Exited(SessionId, Option<u32>),
}

pub struct Attachment {
    pub info: SessionInfo,
    pub snapshot: Vec<u8>,
    /// Live events after the snapshot. Ends (`recv()` returns `None`) after `Exited`; for a session
    /// that had already exited when attached (`info.alive == false`), it ends at once.
    pub events: UnboundedReceiver<Event>,
    pub subscriber: u64,
}

/// Where a session's process stands.
enum Pty {
    /// `pty::spawn` has not returned yet; a kill requested meanwhile is carried out once it does.
    Starting { kill_requested: bool },
    Running(Arc<PtyHandles>),
    /// Exited; the handles are released.
    Released,
}

struct Session {
    info: SessionInfo,
    scrollback: Scrollback,
    subscribers: HashMap<u64, UnboundedSender<Event>>,
    pty: Pty,
    /// Feeds the session's writer thread (see [`SessionManager::send_input`]); `Some` only while
    /// the session is running.
    input: Option<mpsc::Sender<Vec<u8>>>,
}

impl Session {
    fn new(info: SessionInfo, scrollback_cap: usize) -> Self {
        Self {
            info,
            scrollback: Scrollback::new(scrollback_cap),
            subscribers: HashMap::new(),
            pty: Pty::Starting { kill_requested: false },
            input: None,
        }
    }

    fn broadcast(&mut self, ev: Event) {
        self.subscribers.retain(|_, tx| tx.send(ev.clone()).is_ok());
    }
}

type Sessions = Arc<Mutex<HashMap<SessionId, Session>>>;

/// The reader thread's output callback.
fn record_output(sessions: &Sessions, id: SessionId, bytes: &[u8]) {
    if let Some(s) = sessions.lock().unwrap().get_mut(&id)
        // If the waiter's drain wait timed out, the reader can still deliver bytes after `Exited`;
        // nothing may follow `Exited`, in the stream or in the scrollback a reattach replays.
        && s.info.alive
    {
        s.scrollback.push(bytes);
        s.broadcast(Event::Output(id, Arc::from(bytes)));
    }
}

/// The waiter thread's exit callback (runs once, after the output has drained).
fn record_exit(sessions: &Sessions, id: SessionId, code: Option<u32>) {
    let released = {
        let mut map = sessions.lock().unwrap();
        map.get_mut(&id).map(|s| {
            s.info.alive = false;
            s.info.exit_code = code;
            s.broadcast(Event::Exited(id, code));
            // Dropping the senders ends every subscriber's channel: `Exited` is the last event.
            s.subscribers.clear();
            // Ends the writer thread once it has finished (or failed) what is already queued.
            s.input = None;
            std::mem::replace(&mut s.pty, Pty::Released)
        })
    };
    // See `PtyHandles`: never drop the handles with `sessions` held.
    drop(released);
}

/// Starts the thread that writes a session's queued input, in order. It ends when the session's
/// sender is dropped (at exit, or with the manager), after what is already queued. `None` if no
/// thread could be started; the session then refuses input rather than blocking a caller.
fn start_writer(id: SessionId, handles: Arc<PtyHandles>) -> Option<mpsc::Sender<Vec<u8>>> {
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let spawned = std::thread::Builder::new().name(format!("pty-writer-{id}")).spawn(move || {
        for data in rx {
            // A failed write means the console is closing; `Exited` reports the outcome, and the
            // rest of the queue fails just as fast.
            let _ = handles.write(&data);
        }
        // `handles` is dropped here, with no lock held (see `PtyHandles`).
    });
    spawned.ok().map(|_| tx)
}

pub struct SessionManager {
    sessions: Sessions,
    next_id: AtomicU32,
    next_subscriber: AtomicU64,
    scrollback_cap: usize,
}

impl SessionManager {
    pub fn new(scrollback_cap: usize) -> Self {
        Self {
            sessions: Arc::default(),
            next_id: AtomicU32::new(1),
            next_subscriber: AtomicU64::new(1),
            scrollback_cap,
        }
    }

    pub fn spawn(&self, program: Program, spec: SpawnSpec) -> Result<SessionInfo> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let label = match program {
            Program::Claude => "Claude Code",
            Program::Shell => "Shell",
        };
        let info = SessionInfo { session_id: id, title: format!("S{id:02} · {label}"), program, alive: true, exit_code: None };
        // Registered before the PTY starts so the very first output byte has somewhere to go.
        self.sessions.lock().unwrap().insert(id, Session::new(info.clone(), self.scrollback_cap));

        let on_output = {
            let sessions = Arc::clone(&self.sessions);
            move |bytes: &[u8]| record_output(&sessions, id, bytes)
        };
        let on_exit = {
            let sessions = Arc::clone(&self.sessions);
            move |code: Option<u32>| record_exit(&sessions, id, code)
        };

        match pty::spawn(&spec, on_output, on_exit) {
            Ok(handles) => {
                let handles = Arc::new(handles);
                let input = start_writer(id, Arc::clone(&handles));
                let kill_requested = {
                    let mut map = self.sessions.lock().unwrap();
                    match map.get_mut(&id) {
                        Some(s) => match s.pty {
                            Pty::Starting { kill_requested } => {
                                s.pty = Pty::Running(Arc::clone(&handles));
                                s.input = input;
                                kill_requested
                            }
                            // Already exited (`record_exit` ran first): nothing to store or kill.
                            Pty::Running(_) | Pty::Released => false,
                        },
                        None => false,
                    }
                };
                if kill_requested {
                    // The session exists and is being ended either way, so this is still a
                    // successful spawn.
                    let _ = handles.kill();
                }
                Ok(info)
            }
            Err(e) => {
                self.sessions.lock().unwrap().remove(&id);
                Err(e)
            }
        }
    }

    /// Snapshot and subscription are taken under one lock: nothing lost, nothing duplicated.
    pub fn attach(&self, id: SessionId) -> Result<Attachment> {
        let mut map = self.sessions.lock().unwrap();
        let s = map.get_mut(&id).ok_or_else(|| anyhow!("no session {id}"))?;
        let (tx, rx) = unbounded_channel();
        let subscriber = self.next_subscriber.fetch_add(1, Ordering::SeqCst);
        // An exited session sends nothing more, so its subscriber's channel ends straight away.
        if s.info.alive {
            s.subscribers.insert(subscriber, tx);
        }
        Ok(Attachment { info: s.info.clone(), snapshot: s.scrollback.snapshot(), events: rx, subscriber })
    }

    pub fn detach(&self, id: SessionId, subscriber: u64) {
        if let Some(s) = self.sessions.lock().unwrap().get_mut(&id) {
            s.subscribers.remove(&subscriber);
        }
    }

    fn handles(&self, id: SessionId) -> Result<Arc<PtyHandles>> {
        let map = self.sessions.lock().unwrap();
        let s = map.get(&id).ok_or_else(|| anyhow!("no session {id}"))?;
        match &s.pty {
            Pty::Running(h) => Ok(Arc::clone(h)),
            Pty::Starting { .. } => Err(anyhow!("session {id} is still starting")),
            Pty::Released => Err(anyhow!("session {id} has exited")),
        }
    }

    /// Writes to the session's console and returns when ConPTY has taken all of `data`, which for
    /// a large write can be seconds (it takes input at about 1 MB/s). Async callers use
    /// [`Self::send_input`].
    pub fn write(&self, id: SessionId, data: &[u8]) -> Result<()> {
        self.handles(id)?.write(data)
    }

    /// Queues `data` for the session's writer thread and returns at once. Input is written in the
    /// order it was queued, and an idle writer starts on it immediately (nothing is batched or
    /// delayed). Errors are those known up front (no such session, still starting, exited); a
    /// write that fails later means the console is gone, and `Exited` follows.
    pub fn send_input(&self, id: SessionId, data: Vec<u8>) -> Result<()> {
        let map = self.sessions.lock().unwrap();
        let s = map.get(&id).ok_or_else(|| anyhow!("no session {id}"))?;
        match (&s.pty, &s.input) {
            (Pty::Running(_), Some(input)) => input.send(data).map_err(|_| anyhow!("session {id} is not accepting input")),
            (Pty::Running(_), None) => Err(anyhow!("session {id} is not accepting input")),
            (Pty::Starting { .. }, _) => Err(anyhow!("session {id} is still starting")),
            (Pty::Released, _) => Err(anyhow!("session {id} has exited")),
        }
    }

    pub fn resize(&self, id: SessionId, cols: u16, rows: u16) -> Result<()> {
        self.handles(id)?.resize(cols, rows)
    }

    /// Ends a live session as closing a Windows Terminal tab does, and returns at once (see
    /// [`PtyHandles::kill`]); `Exited` follows when it is over. Removes an exited session.
    pub fn kill(&self, id: SessionId) -> Result<()> {
        let handles = {
            let mut map = self.sessions.lock().unwrap();
            let s = map.get_mut(&id).ok_or_else(|| anyhow!("no session {id}"))?;
            match &mut s.pty {
                Pty::Starting { kill_requested } => {
                    *kill_requested = true; // `spawn` kills it as soon as the handles exist
                    return Ok(());
                }
                Pty::Running(h) => Arc::clone(h),
                Pty::Released => {
                    map.remove(&id);
                    return Ok(());
                }
            }
        };
        handles.kill()
    }

    /// Ends every session at once (supervisor stop): blocks for at most about
    /// [`pty::CLOSE_GRACE`], however many sessions there are (see [`pty::kill_all`]).
    pub fn kill_all(&self) {
        let running: Vec<Arc<PtyHandles>> = {
            let mut map = self.sessions.lock().unwrap();
            map.values_mut()
                .filter_map(|s| match &mut s.pty {
                    Pty::Starting { kill_requested } => {
                        *kill_requested = true;
                        None
                    }
                    Pty::Running(h) => Some(Arc::clone(h)),
                    Pty::Released => None,
                })
                .collect()
        };
        pty::kill_all(&running.iter().map(|h| &**h).collect::<Vec<_>>());
    }

    pub fn list(&self) -> Vec<SessionInfo> {
        let mut v: Vec<_> = self.sessions.lock().unwrap().values().map(|s| s.info.clone()).collect();
        v.sort_by_key(|s| s.session_id);
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc::error::TryRecvError;

    /// The drain wait after exit is bounded, so the reader can deliver bytes after `Exited`. They
    /// must reach neither subscribers nor the scrollback that a reattach replays.
    #[test]
    fn output_delivered_after_exit_is_dropped() {
        let sessions: Sessions = Arc::default();
        let info = SessionInfo { session_id: 1, title: "S01".into(), program: Program::Shell, alive: true, exit_code: None };
        let (tx, mut rx) = unbounded_channel();
        let mut s = Session::new(info, 1024);
        s.subscribers.insert(1, tx);
        sessions.lock().unwrap().insert(1, s);

        record_output(&sessions, 1, b"before");
        record_exit(&sessions, 1, Some(0));
        record_output(&sessions, 1, b"late");

        assert_eq!(sessions.lock().unwrap()[&1].scrollback.snapshot(), b"before");
        assert_eq!(rx.try_recv().unwrap(), Event::Output(1, Arc::from(&b"before"[..])));
        assert_eq!(rx.try_recv().unwrap(), Event::Exited(1, Some(0)));
        assert_eq!(rx.try_recv(), Err(TryRecvError::Disconnected));
    }
}
