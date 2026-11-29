#![allow(dead_code)]
use std::{collections::HashMap, time::Duration};

use futures_util::{SinkExt, StreamExt};
use kaava_ipc::{ClientMsg, Program, ServerMsg, SessionId, decode_output};
use tokio::{net::TcpStream, time::timeout_at};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Message, client::IntoClientRequest, http::HeaderValue},
};

pub mod guard;

pub const T: Duration = Duration::from_secs(30);

/// Runs this process's sessions under the vendored ConPTY, as the supervisor exe does with the
/// copy next to it: cargo builds test binaries into directories of their own, which hold no copy
/// (see `kaava_supervisor::dll_search::use_conpty_from`). Call before the first session starts.
pub fn bundled_conpty() {
    kaava_supervisor::dll_search::use_conpty_from(env!("KAAVA_CONPTY_VENDOR_DIR"));
}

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

/// One row of the process table.
#[derive(Debug, Clone)]
pub struct Entry {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    /// Creation time (FILETIME ticks); `None` if it has exited or cannot be queried.
    pub created: Option<u64>,
}

/// Every process in the table, with its creation time.
fn all_processes() -> Vec<Entry> {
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
            found.push(Entry {
                pid: e.th32ProcessID,
                ppid: e.th32ParentProcessID,
                name: String::from_utf16_lossy(&e.szExeFile[..len]),
                created: None,
            });
            more = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    for e in &mut found {
        e.created = kaava_ipc::endpoint::process_started(e.pid);
    }
    found
}

/// The pids of `root` and its descendants in `all`. A parent id is only a number: once a parent
/// has exited, its id can be reused, and the processes it started then look like children of the
/// new owner. So a process counts as a child only if it was created no earlier than its parent;
/// one whose creation time (or whose parent's) is unknown is not followed.
pub fn descendants(all: &[Entry], root: u32) -> Vec<u32> {
    let created = |pid: u32| all.iter().find(|e| e.pid == pid).and_then(|e| e.created);
    let mut seen = std::collections::HashSet::from([root]);
    let mut frontier = vec![root];
    let mut tree = vec![root];
    while let Some(parent) = frontier.pop() {
        let Some(parent_created) = created(parent) else { continue };
        for e in all.iter().filter(|e| e.ppid == parent && e.pid != parent) {
            if e.created.is_some_and(|c| c >= parent_created) && seen.insert(e.pid) {
                tree.push(e.pid);
                frontier.push(e.pid);
            }
        }
    }
    tree
}

/// The full path of a running process's executable (`None` if it has exited or cannot be opened).
pub fn image_path(pid: u32) -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
    };
    // SAFETY: a handle opened and closed here, and a correctly sized buffer.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 32 * 1024];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut n) != 0;
        CloseHandle(h);
        ok.then(|| std::path::PathBuf::from(std::ffi::OsString::from_wide(&buf[..n as usize])))
    }
}

/// The command line `pid` was started with, if it can be read.
pub fn command_line(pid: u32) -> Option<String> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    };
    #[link(name = "ntdll", kind = "raw-dylib")]
    unsafe extern "system" {
        fn NtQueryInformationProcess(process: HANDLE, class: u32, info: *mut core::ffi::c_void, len: u32, ret: *mut u32) -> i32;
    }
    /// `ProcessCommandLineInformation`: a UNICODE_STRING, its text in the same buffer.
    const PROCESS_COMMAND_LINE_INFORMATION: u32 = 60;
    // SAFETY: a handle opened and closed here; the buffer is 8-aligned and its size is passed.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = vec![0u64; 8 * 1024];
        let mut ret = 0u32;
        let status = NtQueryInformationProcess(h, PROCESS_COMMAND_LINE_INFORMATION, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut ret);
        CloseHandle(h);
        if status < 0 {
            return None;
        }
        let len = (buf[0] & 0xFFFF) as usize / 2;
        let text = buf[1] as *const u16;
        Some(String::from_utf16_lossy(std::slice::from_raw_parts(text, len)))
    }
}

/// `root` and all of its running descendants, each held open. A descendant whose parent has
/// already exited is not found (Windows does not reparent), so take this while the tree is whole.
pub fn process_tree(root: u32) -> Vec<Proc> {
    let all = all_processes();
    descendants(&all, root)
        .into_iter()
        .filter_map(|pid| all.iter().find(|e| e.pid == pid).and_then(|e| Proc::open(pid, &e.name)))
        .collect()
}

// A test's frames, a few at a time: a message's size is no cost here (it passed the lint's bound
// once `SessionInfo` gained `agent`).
#[allow(clippy::large_enum_variant)]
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
    /// The messages [`Self::expect`] and [`Self::output_until`] passed over while they waited for
    /// something else, oldest first, until [`Self::take_passed`] or [`Self::expect_kept`] takes
    /// them: a message that came while a test waited on another (a `link` before its tab's output,
    /// a `membership` before a request's reply) is not lost to a test that waits for it after.
    passed: Vec<ServerMsg>,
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
        Ok(Self { ws, output: HashMap::new(), raw: HashMap::new(), cursor: HashMap::new(), passed: Vec::new() })
    }

    pub async fn connect(port: u16, token: &str) -> Self {
        let mut c = Self::connect_raw(port).await;
        c.send(&ClientMsg::Hello { token: token.into(), role: None }).await;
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
                    self.passed.push(m);
                }
                Frame::Output(id, data) => self.record(id, &data),
                Frame::Closed => panic!("connection closed while waiting"),
            }
        }
    }

    /// As [`Self::expect`], but a matching message already passed over (while waiting on something
    /// else) counts: the oldest such is taken first. For a message whose order against the others
    /// is not what the test is about (a `link`, which may come before the tab's first output).
    pub async fn expect_kept(&mut self, pred: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
        match self.passed.iter().position(&pred) {
            Some(i) => self.passed.remove(i),
            None => self.expect(pred).await,
        }
    }

    /// The messages passed over since the last take (see `passed`), oldest first.
    pub fn take_passed(&mut self) -> Vec<ServerMsg> {
        std::mem::take(&mut self.passed)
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
                Ok(Frame::Msg(m)) => self.passed.push(m),
                Ok(Frame::Closed) => panic!("closed before {needle:?}; output: {}", self.output(id)),
                Err(_) => panic!("timed out waiting for {needle:?}; output: {}", self.output(id)),
            }
        }
    }

    /// Spawns a shell session (not attached) and returns its id.
    pub async fn spawn_shell(&mut self) -> SessionId {
        self.send(&ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 100, rows: 30, profile: None, command: None }).await;
        let ServerMsg::Spawned { session } = self.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
        session.session_id
    }

    pub async fn attach(&mut self, id: SessionId) {
        self.send(&ClientMsg::Attach { session_id: id }).await;
        self.expect(|m| matches!(m, ServerMsg::Attached { session, .. } if session.session_id == id)).await;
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
