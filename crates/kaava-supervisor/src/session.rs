use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, AtomicU64, Ordering},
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
    Exited(SessionId, Option<u32>),
}

pub struct Attachment {
    pub info: SessionInfo,
    pub snapshot: Vec<u8>,
    pub events: UnboundedReceiver<Event>,
    pub subscriber: u64,
}

struct Session {
    info: SessionInfo,
    scrollback: Scrollback,
    subscribers: HashMap<u64, UnboundedSender<Event>>,
    handles: Option<Arc<PtyHandles>>,
}

impl Session {
    fn broadcast(&mut self, ev: Event) {
        self.subscribers.retain(|_, tx| tx.send(ev.clone()).is_ok());
    }
}

type Sessions = Arc<Mutex<HashMap<SessionId, Session>>>;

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
        self.sessions.lock().unwrap().insert(
            id,
            Session {
                info: info.clone(),
                scrollback: Scrollback::new(self.scrollback_cap),
                subscribers: HashMap::new(),
                handles: None,
            },
        );

        let on_output = {
            let sessions = Arc::clone(&self.sessions);
            move |bytes: &[u8]| {
                if let Some(s) = sessions.lock().unwrap().get_mut(&id) {
                    s.scrollback.push(bytes);
                    s.broadcast(Event::Output(id, Arc::from(bytes)));
                }
            }
        };
        let on_exit = {
            let sessions = Arc::clone(&self.sessions);
            move |code: Option<u32>| {
                let released = {
                    let mut map = sessions.lock().unwrap();
                    map.get_mut(&id).and_then(|s| {
                        s.info.alive = false;
                        s.info.exit_code = code;
                        s.broadcast(Event::Exited(id, code));
                        s.handles.take()
                    })
                };
                drop(released); // outside the lock
            }
        };

        match pty::spawn(&spec, on_output, on_exit) {
            Ok(handles) => {
                if let Some(s) = self.sessions.lock().unwrap().get_mut(&id)
                    && s.info.alive
                {
                    s.handles = Some(Arc::new(handles));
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
        s.subscribers.insert(subscriber, tx);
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
        s.handles.clone().ok_or_else(|| anyhow!("session {id} has exited"))
    }

    pub fn write(&self, id: SessionId, data: &[u8]) -> Result<()> {
        self.handles(id)?.write(data)
    }

    pub fn resize(&self, id: SessionId, cols: u16, rows: u16) -> Result<()> {
        self.handles(id)?.resize(cols, rows)
    }

    /// Kills a live session; removes an exited one.
    pub fn kill(&self, id: SessionId) -> Result<()> {
        let handles = {
            let mut map = self.sessions.lock().unwrap();
            let s = map.get(&id).ok_or_else(|| anyhow!("no session {id}"))?;
            if !s.info.alive {
                map.remove(&id);
                return Ok(());
            }
            s.handles.clone()
        };
        match handles {
            Some(h) => h.kill(),
            None => Ok(()), // exiting right now; the exit event is on its way
        }
    }

    pub fn kill_all(&self) {
        let all: Vec<_> = self.sessions.lock().unwrap().values().filter_map(|s| s.handles.clone()).collect();
        for h in all {
            let _ = h.kill();
        }
    }

    pub fn list(&self) -> Vec<SessionInfo> {
        let mut v: Vec<_> = self.sessions.lock().unwrap().values().map(|s| s.info.clone()).collect();
        v.sort_by_key(|s| s.session_id);
        v
    }
}
