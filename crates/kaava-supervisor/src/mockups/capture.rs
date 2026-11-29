//! Capture (docs/plans/2026-11-29-change-requests-and-mockups.md, §2.7, §3.7; CM-A6): one capture
//! of this PC's own page per click, in a hidden headless Microsoft Edge, kept sealed in Kaava's
//! data folder (`captures\<project hash>\<id>.sealed`).
//!
//! - **What:** `http://` or `https://` on `localhost`, `127.0.0.1` or `[::1]` (any port, no user
//!   part), or an HTML or SVG file under the project or its lead's worktree. Anything else is
//!   refused before anything starts: "Kaava captures only this PC's own pages".
//! - **How:** the installed Edge, found from the registry's App Paths (read only), one process per
//!   click with no window (`CREATE_NO_WINDOW`, `--headless`), a fresh `--user-data-dir` in Kaava's
//!   data folder (deleted after), no first run, extensions, sync, background networking or
//!   component updates, and `--host-resolver-rules` mapping every name but `localhost` and
//!   `127.0.0.1` to nothing. It runs in a job object, so Edge's own child processes go with it,
//!   and is killed after [`CAPTURE_TIMEOUT_MS`].
//! - **No outside connection (CM7):** while it runs, the job's processes' TCP connections are read
//!   every 50 ms ([`outside`]); one to anything but `127.0.0.1` or `::1` kills it, keeps nothing,
//!   and turns Capture off until the supervisor restarts (the plan's Risks: "a failure there
//!   disables Capture until fixed").
//! - **Kept** sealed under the day keys ([`crate::state::Kind::Capture`]), 7 days, at most
//!   [`CAPTURE_MAX_BYTES`] a project (oldest first out), Clear all. **Hand to the lead** writes
//!   an unsealed copy into the inbox, which follows the inbox's rules.
//! - **Your OK per origin:** the page asks; "Allow for this project" is kept
//!   ([`kaava_ipc::ClientMsg::CaptureAllow`], `capture_origins`), and "Just this once" sends the
//!   capture alone. The supervisor never captures without a client's request.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow, bail};
use kaava_ipc::{
    ServerMsg,
    mockups::{CAPTURE_MAX_BYTES, CAPTURE_TIMEOUT_MS, CaptureRefusal, CaptureTarget, INBOX_DAYS, ImageRefusal, MockupFileKind},
};

use super::{CAPTURES_DIR, Hub, folder, image, kind_of};
use crate::state::{Db, Kind, Sealed, mockups::CaptureRow};

/// `CREATE_NO_WINDOW`: Edge is started with no console and, headless, no window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// The sealed format of a capture: its PNG's bytes.
const CAPTURE_FORMAT: u32 = 1;
/// The largest side Capture renders.
pub const SIDE_MAX: u32 = 4096;

/// Capture's state: the Edge to run (found once; a test's stand-in), the timeout, whether an
/// outside connection turned Capture off, and its counters.
pub struct State {
    edge: Mutex<Option<Option<PathBuf>>>,
    timeout_ms: AtomicU64,
    off: AtomicBool,
    /// Edge processes started, and running now.
    started: AtomicU32,
    running: AtomicU32,
}

impl Default for State {
    fn default() -> Self {
        State { edge: Mutex::new(None), timeout_ms: AtomicU64::new(CAPTURE_TIMEOUT_MS), off: AtomicBool::new(false), started: AtomicU32::new(0), running: AtomicU32::new(0) }
    }
}

/// The origin of `url` if it is this PC's own page (§3.7): `http://localhost:5173`. None for
/// another scheme or host, a user part, or a bad port.
pub fn local_origin(url: &str) -> Option<String> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = &rest[..end];
    if auth.contains(['@', '\\', ' ']) || auth.is_empty() {
        return None;
    }
    let (host, port) = if let Some(v6) = auth.strip_prefix('[') {
        let (h, after) = v6.split_once(']')?;
        (format!("[{}]", h.to_ascii_lowercase()), after.strip_prefix(':').map(str::to_owned).or_else(|| after.is_empty().then(String::new))?)
    } else {
        match auth.split_once(':') {
            Some((h, p)) => (h.to_ascii_lowercase(), p.to_owned()),
            None => (auth.to_ascii_lowercase(), String::new()),
        }
    };
    if !matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]") {
        return None;
    }
    if !port.is_empty() && port.parse::<u16>().is_err() {
        return None;
    }
    Some(if port.is_empty() { format!("{scheme}://{host}") } else { format!("{scheme}://{host}:{port}") })
}

/// The installed Microsoft Edge, from the App Paths key (machine, then user), read only; none
/// when it isn't there.
pub fn find_edge() -> Option<PathBuf> {
    use windows_sys::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let key: Vec<u16> = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\msedge.exe".encode_utf16().chain([0]).collect();
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        let mut buf = vec![0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: `buf` is `len` bytes; the key and the (default) value name are NUL-terminated.
        let rc = unsafe { RegGetValueW(root as HKEY, key.as_ptr(), std::ptr::null(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut len) };
        if rc == 0 {
            let s = String::from_utf16_lossy(&buf[..(len as usize / 2)]).trim_end_matches('\0').trim().trim_matches('"').to_owned();
            let p = PathBuf::from(s);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// The flags of §3.7, for `url` rendered at `w` × `h` into `shot` with the profile `profile`.
pub fn edge_args(url: &str, w: u32, h: u32, shot: &Path, profile: &Path) -> Vec<String> {
    vec![
        "--headless".into(),
        format!("--screenshot={}", shot.display()),
        format!("--window-size={w},{h}"),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-extensions".into(),
        "--disable-sync".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--hide-scrollbars".into(),
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1".into(),
        url.into(),
    ]
}

/// A file's `file:` URL (its path's `\` as `/`, the characters a URL can't hold escaped).
pub fn file_url(p: &Path) -> String {
    let s = p.to_string_lossy();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s).replace('\\', "/");
    let mut out = String::from("file:///");
    for c in s.chars() {
        match c {
            '%' => out.push_str("%25"),
            ' ' => out.push_str("%20"),
            '#' => out.push_str("%23"),
            '?' => out.push_str("%3F"),
            c => out.push(c),
        }
    }
    out
}

/// Whether a connection's far end is outside this PC's page (CM7): anything but `127.0.0.1` and
/// `::1` (an unconnected end, all zeros, is a listener's: not a connection).
pub fn outside(remote: IpAddr) -> bool {
    !(remote == IpAddr::V4(Ipv4Addr::LOCALHOST) || remote == IpAddr::V6(Ipv6Addr::LOCALHOST) || remote.is_unspecified())
}

/// The far ends of the TCP connections owned by `pids` (IPv4 and IPv6; the system's table).
pub fn remotes(pids: &[u32]) -> Vec<IpAddr> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, MIB_TCP6TABLE_OWNER_PID, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL};
    let mut out = Vec::new();
    for af in [2u32, 23u32] {
        let mut size = 0u32;
        let mut buf: Vec<u64> = Vec::new();
        for _ in 0..4 {
            // SAFETY: the table is written into `buf`, `size` bytes long; a too-small one only sets `size`.
            let rc = unsafe { GetExtendedTcpTable(buf.as_mut_ptr().cast(), &mut size, 0, af, TCP_TABLE_OWNER_PID_ALL, 0) };
            if rc == 0 {
                if af == 2 {
                    // SAFETY: the call filled `buf` with a MIB_TCPTABLE_OWNER_PID of `dwNumEntries` rows.
                    let rows = unsafe {
                        let t = &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID);
                        std::slice::from_raw_parts(t.table.as_ptr(), t.dwNumEntries as usize)
                    };
                    out.extend(rows.iter().filter(|r| pids.contains(&r.dwOwningPid)).map(|r| IpAddr::V4(Ipv4Addr::from(u32::from_be(r.dwRemoteAddr)))));
                } else {
                    // SAFETY: as above, the IPv6 table.
                    let rows = unsafe {
                        let t = &*(buf.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID);
                        std::slice::from_raw_parts(t.table.as_ptr(), t.dwNumEntries as usize)
                    };
                    out.extend(rows.iter().filter(|r| pids.contains(&r.dwOwningPid)).map(|r| IpAddr::V6(Ipv6Addr::from(r.ucRemoteAddr))));
                }
                break;
            }
            if rc != 122 {
                break;
            }
            buf = vec![0u64; (size as usize).div_ceil(8) + 64];
            size = (buf.len() * 8) as u32;
        }
    }
    out
}

/// A job object its processes die with (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`).
struct Job(windows_sys::Win32::Foundation::HANDLE);

impl Job {
    fn new() -> Option<Job> {
        use windows_sys::Win32::System::JobObjects::{CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject};
        // SAFETY: an unnamed job with default security; its limit set from a zeroed struct.
        unsafe {
            let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if h.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(h, JobObjectExtendedLimitInformation, (&raw const info).cast(), std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32);
            Some(Job(h))
        }
    }

    fn assign(&self, child: &std::process::Child) -> bool {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: both handles are live (the child's is borrowed for the call).
        unsafe { windows_sys::Win32::System::JobObjects::AssignProcessToJobObject(self.0, child.as_raw_handle()) != 0 }
    }

    /// The processes in the job now.
    fn pids(&self) -> Vec<u32> {
        use windows_sys::Win32::System::JobObjects::{JobObjectBasicProcessIdList, QueryInformationJobObject};
        let mut buf = vec![0usize; 2 + 256];
        // SAFETY: `buf` is a JOBOBJECT_BASIC_PROCESS_ID_LIST with room for 256 ids.
        let ok = unsafe { QueryInformationJobObject(self.0, JobObjectBasicProcessIdList, buf.as_mut_ptr().cast(), (buf.len() * std::mem::size_of::<usize>()) as u32, std::ptr::null_mut()) } != 0;
        if !ok {
            return Vec::new();
        }
        // The two u32 counts share the first usize; the ids follow.
        let n = (buf[0] >> 32) as usize;
        buf[1..1 + n.min(256)].iter().map(|p| *p as u32).collect()
    }

    fn kill(&self) {
        // SAFETY: a live job handle.
        unsafe { windows_sys::Win32::System::JobObjects::TerminateJobObject(self.0, 1) };
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: closing our handle kills what is left in it (KILL_ON_JOB_CLOSE).
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// A capture's id: `cap-<YYYYMMDD-HHMMSS>-<4 hex>`.
fn new_id(now: i64) -> String {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    format!("cap-{}-{:04x}", super::inbox::stamp(now), (n ^ std::process::id()) & 0xffff)
}

impl Hub {
    /// From now on, Capture runs `exe` instead of the installed Edge (a test's stand-in), and kills
    /// it after `timeout_ms`.
    #[doc(hidden)]
    pub fn use_edge_for_tests(&self, exe: Option<PathBuf>, timeout_ms: u64) {
        *self.capture.edge.lock().unwrap() = Some(exe);
        self.capture.timeout_ms.store(timeout_ms, Ordering::SeqCst);
    }

    /// Edge processes started so far, and running now (tests: CM8).
    pub fn capture_counts(&self) -> (u32, u32) {
        (self.capture.started.load(Ordering::SeqCst), self.capture.running.load(Ordering::SeqCst))
    }

    /// Whether an outside connection turned Capture off.
    pub fn capture_off(&self) -> bool {
        self.capture.off.load(Ordering::SeqCst)
    }

    fn edge(&self) -> Option<PathBuf> {
        let mut e = self.capture.edge.lock().unwrap();
        e.get_or_insert_with(find_edge).clone()
    }

    /// [`kaava_ipc::ClientMsg::CaptureAllow`]: `origin` allowed for `project` (only this PC's).
    pub fn capture_allow(&self, project: &str, origin: &str) -> Result<()> {
        let o = local_origin(origin).filter(|o| o.eq_ignore_ascii_case(origin.trim().trim_end_matches('/'))).ok_or_else(|| anyhow!("capture_allow: {origin:?} is not this PC's own origin"))?;
        let key = crate::plan_watch::key_of(project);
        self.store.exec(move |db| crate::state::mockups::allow_origin(db, &key, &o))
    }

    /// [`kaava_ipc::ClientMsg::Capture`]: one capture of `target` at `w` × `h` (see the module
    /// docs). `worktree`: the lead's worktree, where a file may be too.
    pub fn capture(&self, project: &str, target: &CaptureTarget, w: u32, h: u32, screen: Option<&str>, worktree: Option<&Path>) -> ServerMsg {
        let refused = |r| ServerMsg::Captured { project: project.to_owned(), id: None, at: None, w: None, h: None, screen: None, refused: Some(r) };
        let url = match target {
            CaptureTarget::Url(u) => match local_origin(u) {
                Some(_) => u.trim().to_owned(),
                None => return refused(CaptureRefusal::NotLocal),
            },
            CaptureTarget::File(f) => {
                let p = Path::new(f);
                let under = |root: &Path| match (p.canonicalize(), root.canonicalize()) {
                    (Ok(p), Ok(r)) => p.starts_with(r),
                    _ => false,
                };
                if !p.is_absolute() || !p.is_file() || !(under(Path::new(project)) || worktree.is_some_and(under)) {
                    return refused(CaptureRefusal::OutsideProject);
                }
                if !matches!(kind_of(f), MockupFileKind::Html | MockupFileKind::Svg) {
                    return refused(CaptureRefusal::OutsideProject);
                }
                file_url(&p.canonicalize().unwrap_or_else(|_| p.to_path_buf()))
            }
        };
        let screen = screen.map(str::trim).filter(|s| !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).map(str::to_owned);
        if self.capture_off() {
            eprintln!("capture is off: an Edge capture connected outside this PC earlier in this run");
            return refused(CaptureRefusal::Failed);
        }
        let Some(edge) = self.edge() else { return refused(CaptureRefusal::NoEdge) };
        let (w, h) = (w.clamp(1, SIDE_MAX), h.clamp(1, SIDE_MAX));
        match self.run(project, &edge, &url, w, h, screen) {
            Ok(m) => m,
            Err(r) => refused(r),
        }
    }

    fn run(&self, project: &str, edge: &Path, url: &str, w: u32, h: u32, screen: Option<String>) -> std::result::Result<ServerMsg, CaptureRefusal> {
        let fail = |e: anyhow::Error| {
            eprintln!("a capture failed: {e:#}");
            CaptureRefusal::Failed
        };
        let now = self.store.exec(|db| Ok(db.now_ms())).map_err(fail)?;
        let id = new_id(now);
        let dir = folder(&self.data, CAPTURES_DIR, project);
        let work = dir.join(format!("work-{id}"));
        let (profile, shot) = (work.join("profile"), work.join("shot.png"));
        std::fs::create_dir_all(&profile).map_err(|e| fail(e.into()))?;
        let result = self.run_edge(edge, url, w, h, &shot, &profile);
        let bytes = std::fs::read(&shot).ok();
        // The profile and the plain image go, whatever happened.
        let _ = std::fs::remove_dir_all(&work);
        result?;
        let bytes = bytes.filter(|b| !b.is_empty()).ok_or(CaptureRefusal::Failed)?;
        let (sw, sh) = image::size(MockupFileKind::Png, &bytes[..bytes.len().min(kaava_ipc::mockups::HEADER_BYTES)]).unwrap_or((w, h));
        let key = crate::plan_watch::key_of(project);
        let sealed_path = dir.join(format!("{id}.sealed"));
        let (i, p, sp, sc) = (id.clone(), key.clone(), sealed_path.clone(), screen.clone());
        self.store
            .exec(move |db| {
                let sealed = db.seal(Kind::Capture, CAPTURE_FORMAT, &i, &bytes)?.to_column();
                std::fs::write(&sp, &sealed)?;
                let row = CaptureRow { id: i, project: p.clone(), path: sp.to_string_lossy().into_owned(), at: now, w: sw, h: sh, bytes: sealed.len() as u64, screen: sc };
                crate::state::mockups::capture_insert(db, &row)?;
                // At most CAPTURE_MAX_BYTES a project: the oldest go first.
                let mut all = crate::state::mockups::captures(db, &p)?;
                let mut total: u64 = all.iter().map(|c| c.bytes).sum();
                while total > CAPTURE_MAX_BYTES && all.len() > 1 {
                    let old = all.remove(0);
                    total -= old.bytes;
                    remove_capture_file(&old.path, db.path().parent());
                    crate::state::mockups::capture_delete(db, &old.id)?;
                }
                Ok(())
            })
            .map_err(fail)?;
        Ok(ServerMsg::Captured { project: project.to_owned(), id: Some(id), at: u64::try_from(now).ok(), w: Some(sw), h: Some(sh), screen, refused: None })
    }

    /// Edge, once, in a job: Ok once it exited by itself in time with no outside connection.
    fn run_edge(&self, edge: &Path, url: &str, w: u32, h: u32, shot: &Path, profile: &Path) -> std::result::Result<(), CaptureRefusal> {
        use std::os::windows::process::CommandExt;
        let job = Job::new().ok_or(CaptureRefusal::Failed)?;
        let mut cmd = Command::new(edge);
        cmd.args(edge_args(url, w, h, shot, profile)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW);
        let mut child = cmd.spawn().map_err(|e| {
            eprintln!("Edge did not start: {e}");
            CaptureRefusal::NoEdge
        })?;
        self.capture.started.fetch_add(1, Ordering::SeqCst);
        self.capture.running.fetch_add(1, Ordering::SeqCst);
        let _running = Running(&self.capture.running);
        if !job.assign(&child) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(CaptureRefusal::Failed);
        }
        let until = Instant::now() + Duration::from_millis(self.capture.timeout_ms.load(Ordering::SeqCst));
        loop {
            let mut pids = job.pids();
            if !pids.contains(&child.id()) {
                pids.push(child.id());
            }
            if let Some(far) = remotes(&pids).into_iter().find(|a| outside(*a)) {
                job.kill();
                let _ = child.wait();
                self.capture.off.store(true, Ordering::SeqCst);
                eprintln!("a capture's Edge connected to {far}, outside this PC: killed, nothing kept, and Capture is off until the supervisor restarts");
                return Err(CaptureRefusal::Failed);
            }
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() >= until => {
                    job.kill();
                    let _ = child.wait();
                    return Err(CaptureRefusal::TimedOut);
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => {
                    job.kill();
                    return Err(CaptureRefusal::Failed);
                }
            }
        }
        // Edge's own children (its GPU and network processes) go with the job too.
        job.kill();
        let gone = Instant::now() + Duration::from_secs(5);
        while !job.pids().is_empty() && Instant::now() < gone {
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }

    /// A capture of this project, opened.
    fn capture_bytes(&self, project: Option<&str>, id: &str) -> Result<(CaptureRow, Vec<u8>)> {
        let i = id.to_owned();
        let data = self.data.clone();
        let (row, bytes) = self.store.exec(move |db| {
            let Some(row) = crate::state::mockups::capture_get(db, &i)? else { bail!("no capture {i}") };
            let p = PathBuf::from(&row.path);
            if !p.starts_with(data.join(CAPTURES_DIR)) {
                bail!("capture {i} is not in Kaava's folder");
            }
            let col = std::fs::read(&p)?;
            let sealed = Sealed::from_column(&col).map_err(|e| anyhow!("capture {i}: {e:?}"))?;
            let plain = db.open_sealed(&sealed, Kind::Capture, CAPTURE_FORMAT, &i).map_err(|e| anyhow!("capture {i}: {e:?}"))?;
            Ok((row, plain))
        })?;
        if let Some(p) = project
            && row.project != crate::plan_watch::key_of(p)
        {
            bail!("capture {id} is another project's");
        }
        Ok((row, bytes))
    }

    /// [`kaava_ipc::ClientMsg::ImageRead`] of `capture:<id>`: the capture, opened (this project's only).
    pub(crate) fn capture_read(&self, project: &str, path: &str, id: &str) -> ServerMsg {
        match self.capture_bytes(Some(project), id) {
            Ok((_, bytes)) => image::image_msg(project, path, MockupFileKind::Png, "image/png", bytes),
            Err(_) => ServerMsg::Image { project: project.to_owned(), path: path.to_owned(), mime: None, data: None, text: None, w: None, h: None, refused: Some(ImageRefusal::NotFound) },
        }
    }

    /// [`kaava_ipc::ClientMsg::CaptureHand`]: capture `id`, unsealed into the inbox (its rules from
    /// then on), named `capture-<id>.png` for the sheet.
    pub fn capture_hand(&self, id: &str) -> Result<ServerMsg> {
        let (row, bytes) = self.capture_bytes(None, id)?;
        let name = format!("capture-{id}.png");
        match self.stage_bytes(&row.project, &bytes, MockupFileKind::Png)? {
            Ok(staged) => Ok(self.staged_msg(&row.project, &name, &staged, &bytes)),
            Err(r) => Ok(ServerMsg::InboxStaged { project: row.project, name, id: None, path: None, sha256: None, bytes: None, kind: None, w: None, h: None, refused: Some(r) }),
        }
    }
}

/// Decrements the running count when a capture ends, however it ends.
struct Running<'a>(&'a AtomicU32);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Deletes a capture's sealed file (only one under `data\captures\`).
fn remove_capture_file(path: &str, data: Option<&Path>) {
    let p = PathBuf::from(path);
    if data.is_some_and(|d| p.starts_with(d.join(CAPTURES_DIR))) {
        let _ = std::fs::remove_file(p);
    }
}

/// Expiry (§3.7), on the state thread: captures older than [`INBOX_DAYS`] (7), and their files.
pub fn expire(db: &mut Db, data: &Path) -> Result<usize> {
    let before = db.now_ms() - i64::from(INBOX_DAYS) * 86_400_000;
    let old = crate::state::mockups::captures_older(db, before)?;
    for c in &old {
        remove_capture_file(&c.path, Some(data));
        crate::state::mockups::capture_delete(db, &c.id)?;
    }
    Ok(old.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// §3.7: only this PC's own pages, by scheme and host, never by a look-alike.
    #[test]
    fn only_this_pcs_own_pages_are_captured() {
        assert_eq!(local_origin("http://localhost:5173/settings").as_deref(), Some("http://localhost:5173"));
        assert_eq!(local_origin("https://127.0.0.1/").as_deref(), Some("https://127.0.0.1"));
        assert_eq!(local_origin("http://[::1]:8080#x").as_deref(), Some("http://[::1]:8080"));
        assert_eq!(local_origin("HTTP://LocalHost:3000?q").as_deref(), Some("http://localhost:3000"));
        for bad in ["http://example.com", "http://localhost.example.com/", "http://user@localhost/", "http://127.0.0.2/", "ftp://localhost/", "file:///C:/x.html", "http://localhost:99999/", "http://localhost:abc/", "localhost:5173", "http://[::2]/", "http://0.0.0.0/", "javascript:alert(1)", "http://localhost\\@evil.com/"] {
            assert!(local_origin(bad).is_none(), "{bad}");
        }
    }

    /// The flags (§3.7): headless, the screenshot, the size, a fresh profile, every outside host
    /// mapped to nothing; the URL last.
    #[test]
    fn edge_is_started_headless_with_every_outside_host_blocked() {
        let a = edge_args("http://localhost:5173/", 1440, 900, Path::new("C:\\d\\shot.png"), Path::new("C:\\d\\profile"));
        for want in ["--headless", "--screenshot=C:\\d\\shot.png", "--window-size=1440,900", "--user-data-dir=C:\\d\\profile", "--no-first-run", "--disable-extensions", "--disable-sync", "--disable-background-networking", "--disable-component-update", "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1"] {
            assert!(a.iter().any(|x| x == want), "{want}");
        }
        assert_eq!(a.last().map(String::as_str), Some("http://localhost:5173/"));
        assert_eq!(file_url(Path::new(r"\\?\C:\Work\My App\a#b.html")), "file:///C:/Work/My%20App/a%23b.html");
    }

    /// CM7's rule: a connection to anything but 127.0.0.1 or ::1 is outside.
    #[test]
    fn only_loopback_is_inside() {
        assert!(!outside("127.0.0.1".parse().unwrap()) && !outside("::1".parse().unwrap()) && !outside("0.0.0.0".parse().unwrap()));
        for o in ["127.0.0.2", "192.168.1.5", "8.8.8.8", "::ffff:8.8.8.8", "fe80::1"] {
            assert!(outside(o.parse().unwrap()), "{o}");
        }
    }
}
