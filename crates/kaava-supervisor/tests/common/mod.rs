#![allow(dead_code)]
use std::{collections::HashMap, time::Duration};

use futures_util::{SinkExt, StreamExt};
use kaava_ipc::{ClientMsg, Program, ServerMsg, SessionId, decode_output};
use tokio::{net::TcpStream, time::timeout_at};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Message, client::IntoClientRequest, http::HeaderValue},
};

pub const T: Duration = Duration::from_secs(30);

/// This process's child processes that are still running, as (pid, exe name). Sessions' programs
/// and their console hosts are direct children of the process that owns the pseudoconsole.
pub fn live_children() -> Vec<(u32, String)> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE, WAIT_TIMEOUT},
        System::{
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
            Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        },
    };
    let me = std::process::id();
    let mut found = Vec::new();
    // SAFETY: plain Win32 calls on handles this function opens and closes itself.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        assert_ne!(snap, INVALID_HANDLE_VALUE, "process snapshot failed");
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut e) != 0;
        while more {
            if e.th32ParentProcessID == me {
                // Listed is not running: check the process has not exited.
                let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, e.th32ProcessID);
                if !h.is_null() {
                    if WaitForSingleObject(h, 0) == WAIT_TIMEOUT {
                        let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                        found.push((e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..len])));
                    }
                    CloseHandle(h);
                }
            }
            more = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    found
}

/// A running process, held open so its id cannot be reused while a test watches it.
#[derive(Debug)]
pub struct Proc {
    pub pid: u32,
    pub name: String,
    handle: std::os::windows::io::OwnedHandle,
}

impl Proc {
    /// Opens `pid` for waiting; `None` if it has already exited (or cannot be opened).
    pub fn open(pid: u32, name: &str) -> Option<Self> {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use windows_sys::Win32::{
            Foundation::WAIT_TIMEOUT,
            System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        };
        // SAFETY: the handle is checked, then owned by OwnedHandle (closed on drop).
        unsafe {
            let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if h.is_null() {
                return None;
            }
            let handle = OwnedHandle::from_raw_handle(h);
            (WaitForSingleObject(h, 0) == WAIT_TIMEOUT).then(|| Proc { pid, name: name.into(), handle })
        }
    }

    /// Whether it has exited within `limit`.
    pub fn exited_within(&self, limit: Duration) -> bool {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::{Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject};
        let ms = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: the handle is open for as long as self lives.
        unsafe { WaitForSingleObject(self.handle.as_raw_handle(), ms) == WAIT_OBJECT_0 }
    }
}

/// Every running process (pid, parent pid, exe name).
fn all_processes() -> Vec<(u32, u32, String)> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
    };
    let mut found = Vec::new();
    // SAFETY: plain Win32 calls on a snapshot handle this function opens and closes itself.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        assert_ne!(snap, INVALID_HANDLE_VALUE, "process snapshot failed");
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut e) != 0;
        while more {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            found.push((e.th32ProcessID, e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..len])));
            more = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    found
}

/// `root` and all of its running descendants, each held open. A descendant whose parent has
/// already exited is not found (Windows does not reparent), so take this while the tree is whole.
pub fn process_tree(root: u32) -> Vec<Proc> {
    let all = all_processes();
    let mut seen = std::collections::HashSet::from([root]);
    let mut frontier = vec![root];
    let mut tree = Vec::new();
    while let Some(parent) = frontier.pop() {
        if let Some((_, _, name)) = all.iter().find(|(pid, _, _)| *pid == parent)
            && let Some(p) = Proc::open(parent, name)
        {
            tree.push(p);
        }
        // Parent ids may be stale (a dead parent's id reused): `seen` keeps this finite.
        for (pid, _, _) in all.iter().filter(|(_, ppid, _)| *ppid == parent) {
            if seen.insert(*pid) {
                frontier.push(*pid);
            }
        }
    }
    tree
}

#[derive(Debug)]
pub enum Frame {
    Msg(ServerMsg),
    Output(SessionId, Vec<u8>),
    Closed,
}

pub struct Client {
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    output: HashMap<SessionId, String>,
    raw: HashMap<SessionId, Vec<u8>>,
    cursor: HashMap<SessionId, usize>,
}

impl Client {
    pub async fn connect_raw(port: u16) -> Self {
        Self::try_connect(port, None).await.expect("connect")
    }

    /// Connects as a browser page at `origin` would (`None`: no Origin header, as native clients).
    pub async fn try_connect(port: u16, origin: Option<&str>) -> Result<Self, tokio_tungstenite::tungstenite::Error> {
        let mut req = format!("ws://127.0.0.1:{port}").into_client_request()?;
        if let Some(origin) = origin {
            req.headers_mut().insert("Origin", HeaderValue::from_str(origin).unwrap());
        }
        let (ws, _) = connect_async(req).await?;
        Ok(Self { ws, output: HashMap::new(), raw: HashMap::new(), cursor: HashMap::new() })
    }

    pub async fn connect(port: u16, token: &str) -> Self {
        let mut c = Self::connect_raw(port).await;
        c.send(&ClientMsg::Hello { token: token.into() }).await;
        c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await;
        c
    }

    pub async fn send(&mut self, m: &ClientMsg) {
        self.ws.send(Message::Text(serde_json::to_string(m).unwrap().into())).await.unwrap();
    }

    /// Sends a frame as is (raw JSON from the shared fixture, malformed input, binary frames).
    pub async fn send_raw(&mut self, m: Message) {
        self.ws.send(m).await.unwrap();
    }

    pub async fn next(&mut self) -> Frame {
        match tokio::time::timeout(T, self.ws.next()).await.expect("timed out waiting for a frame") {
            Some(Ok(Message::Text(t))) => Frame::Msg(serde_json::from_str(t.as_str()).unwrap()),
            Some(Ok(Message::Binary(b))) => {
                let (id, data) = decode_output(&b).expect("valid output frame");
                Frame::Output(id, data.to_vec())
            }
            Some(Ok(Message::Close(_))) | None | Some(Err(_)) => Frame::Closed,
            Some(Ok(_)) => Box::pin(self.next()).await,
        }
    }

    /// Next server message matching `pred`; output frames seen meanwhile are buffered, not lost.
    pub async fn expect(&mut self, pred: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
        let deadline = tokio::time::Instant::now() + T;
        loop {
            let frame = timeout_at(deadline, self.next()).await.expect("timed out in expect");
            match frame {
                Frame::Msg(m) if pred(&m) => return m,
                Frame::Msg(m) => {
                    if let ServerMsg::Error { message } = &m {
                        panic!("unexpected error from supervisor: {message}");
                    }
                }
                Frame::Output(id, data) => self.record(id, &data),
                Frame::Closed => panic!("connection closed while waiting"),
            }
        }
    }

    /// The next server message, which must be an error; output frames meanwhile are buffered.
    pub async fn expect_error(&mut self) -> String {
        loop {
            match self.next().await {
                Frame::Msg(ServerMsg::Error { message }) => return message,
                Frame::Msg(m) => panic!("expected an error, got {m:?}"),
                Frame::Output(id, data) => self.record(id, &data),
                Frame::Closed => panic!("connection closed while waiting for an error"),
            }
        }
    }

    pub fn record(&mut self, id: SessionId, data: &[u8]) {
        self.output.entry(id).or_default().push_str(&String::from_utf8_lossy(data));
        self.raw.entry(id).or_default().extend_from_slice(data);
    }

    /// Every byte received so far for session `id`, exactly as sent.
    pub fn raw(&self, id: SessionId) -> &[u8] {
        self.raw.get(&id).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Everything received so far for session `id`.
    pub fn output(&self, id: SessionId) -> &str {
        self.output.get(&id).map(String::as_str).unwrap_or("")
    }

    /// Waits until `needle` appears in session `id`'s output after the previous match.
    pub async fn output_until(&mut self, id: SessionId, needle: &str) {
        let deadline = tokio::time::Instant::now() + T;
        loop {
            let seen = self.output.get(&id).map(String::as_str).unwrap_or("");
            let start = *self.cursor.get(&id).unwrap_or(&0);
            if let Some(pos) = seen[start..].find(needle) {
                self.cursor.insert(id, start + pos + needle.len());
                return;
            }
            match timeout_at(deadline, self.next()).await {
                Ok(Frame::Output(sid, data)) => self.record(sid, &data),
                Ok(Frame::Msg(ServerMsg::Error { message })) => panic!("supervisor error: {message}"),
                Ok(Frame::Msg(_)) => {}
                Ok(Frame::Closed) => panic!("closed before {needle:?}; output: {}", self.output(id)),
                Err(_) => panic!("timed out waiting for {needle:?}; output: {}", self.output(id)),
            }
        }
    }

    /// Spawns a shell session (not attached) and returns its id.
    pub async fn spawn_shell(&mut self) -> SessionId {
        self.send(&ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 100, rows: 30 }).await;
        let ServerMsg::Spawned { session } = self.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
        session.session_id
    }

    pub async fn attach(&mut self, id: SessionId) {
        self.send(&ClientMsg::Attach { session_id: id }).await;
        self.expect(|m| matches!(m, ServerMsg::Attached { session } if session.session_id == id)).await;
    }

    pub async fn input(&mut self, id: SessionId, data: &str) {
        self.send(&ClientMsg::Input { session_id: id, data: data.into() }).await;
    }

    /// Runs `Write-Output ('<a>' + '<b>')` and waits for `<a><b>`; the concatenation keeps the
    /// command's own echo from matching.
    pub async fn run_marker(&mut self, id: SessionId, a: &str, b: &str) {
        self.input(id, &format!("Write-Output ('{a}' + '{b}')\r")).await;
        self.output_until(id, &format!("{a}{b}")).await;
    }

    pub async fn close(mut self) {
        let _ = self.ws.close(None).await;
    }
}
