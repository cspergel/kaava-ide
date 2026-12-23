//! Claude Code started inside a shell tab (`claude` typed at its prompt): found by its pid file
//! and linked as a Claude tab's process is, so the Spy, the collision radar and the usage meter
//! follow it, and the tab's agents show as a Claude tab's do. Read-only.
//!
//! - **What wakes it:** while a live shell tab uses a Claude folder, one change notification on
//!   that folder's `sessions/` for names only ([`DirWatch::start_names`]): a pid file made or
//!   removed. Never a write, so the status rewrites of Claude instances outside Kaava wake
//!   nothing. A `sessions/` not there yet is waited for by a notification on the Claude folder for
//!   a folder made. No timer runs but the watch's long fallback.
//! - **What it reads:** only pid files it has not judged yet (each path with its creation time):
//!   the file once, its process's creation time, and its parents from one process snapshot
//!   ([`chain`]). One whose chain reaches a live shell tab's own process, by its pid and its
//!   creation time ([`owner`]), is that tab's; every other is judged and never read again until a
//!   new file takes its name.
//! - **One at a time:** a shell tab follows one Claude. Another found in it while the first runs
//!   is left unjudged, and looked at again when the first ends.
//! - **Its end:** a thread waits on the process's handle (no poll); when it exits the tab is
//!   released ([`Release`]) and its folder looked at again.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, Weak},
    time::{Duration, SystemTime},
};

use super::pidfile::{self, Read};
use crate::dir_watch::DirWatch;

pub type SessionId = u32;
/// A process: its pid and creation time (FILETIME ticks).
pub type Proc = (u32, u64);
/// A tab's own first process, and the Claude it follows now (M8 D8).
pub type TabProcesses = (Proc, Option<Proc>);
/// Adopts Claude process `pid` (created at `start`, FILETIME ticks) for shell tab `id`, its Claude
/// folder `home`: true if it did (the tab still lives and is a shell).
pub type Adopt = Box<dyn Fn(SessionId, u32, u64, &Path) -> bool + Send + Sync>;
/// Shell tab `id`'s Claude ended: its link undone.
pub type Release = Box<dyn Fn(SessionId) + Send + Sync>;

/// How far up a process's parents a shell tab's process may be (a shell in a shell, `cmd /c`,
/// npm's `claude.cmd` and its node).
pub const MAX_DEPTH: usize = 8;
/// A notification that never comes (a network path) is made up for this often.
const FALLBACK: Duration = Duration::from_secs(300);
/// A folder whose notification stopped working is looked at this often.
const DEGRADED: Duration = Duration::from_secs(30);
/// A pid file read half-written is read again after this, a few times.
const TORN_RETRY: Duration = Duration::from_millis(250);
const TORN_TRIES: u32 = 4;

/// What a shell tab follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Follow {
    Idle,
    /// A Claude (pid, creation time).
    Adopted(u32, u64),
    /// Its Claude exited and its link is being undone: nothing is claimed until that is done (a
    /// new Claude's adoption is never torn down by the old one's release).
    Releasing,
}

struct Shell {
    home: PathBuf,
    pid: u32,
    start: u64,
    follow: Follow,
}

/// A pid file judged: its creation time, and the creation time of the live process its name's pid
/// was then (none if none ran). NTFS gives a file made again under a name just freed the old one's
/// creation time (tunnelling): a new process behind the pid tells the new file from the old.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Judged {
    created: Option<SystemTime>,
    process: Option<u64>,
}

#[derive(Default)]
struct State {
    shells: HashMap<SessionId, Shell>,
    /// One per Claude folder in use, by the folder.
    watches: HashMap<PathBuf, DirWatch>,
    /// Each pid file judged ([`Judged`]).
    judged: HashMap<PathBuf, Judged>,
    stopped: bool,
    /// Pid files read (a test's counter).
    reads: u64,
}

pub struct ShellClaudes {
    state: Mutex<State>,
    hooks: OnceLock<(Adopt, Release)>,
    me: Weak<ShellClaudes>,
}

/// Process `pid`'s parents (each pid with its creation time), nearest first, from `parents` (a
/// snapshot: pid to parent pid) and `start_of` (a live process's creation time), [`MAX_DEPTH`] at
/// most. A parent created after its child is not its parent (its pid was reused once the real
/// one ended): the chain stops there.
pub fn chain(pid: u32, start: u64, parents: &HashMap<u32, u32>, start_of: &dyn Fn(u32) -> Option<u64>) -> Vec<(u32, u64)> {
    let mut out = Vec::new();
    let (mut p, mut s) = (pid, start);
    for _ in 0..MAX_DEPTH {
        let Some(&up) = parents.get(&p) else { break };
        if up == 0 || up == p {
            break;
        }
        let Some(up_start) = start_of(up) else { break };
        if up_start > s {
            break;
        }
        out.push((up, up_start));
        (p, s) = (up, up_start);
    }
    out
}

/// The shell tab among `shells` (id, its process's pid and creation time) whose process is in
/// `chain`, if any.
pub fn owner(chain: &[(u32, u64)], shells: &[(SessionId, u32, u64)]) -> Option<SessionId> {
    shells.iter().find(|(_, pid, start)| chain.iter().any(|(p, s)| p == pid && s == start)).map(|(id, ..)| *id)
}

impl ShellClaudes {
    pub fn new() -> Arc<Self> {
        Arc::new_cyclic(|me| ShellClaudes { state: Mutex::default(), hooks: OnceLock::new(), me: me.clone() })
    }

    /// What adopts a Claude and what releases it (once; a second pair is ignored).
    pub fn hooks(&self, adopt: Adopt, release: Release) {
        let _ = self.hooks.set((adopt, release));
    }

    /// Shell tab `id` started: its process `pid` created at `start`, its Claude folder `home`.
    pub fn shell_started(&self, id: SessionId, home: &Path, pid: u32, start: u64) {
        let watch = {
            let mut st = self.state.lock().unwrap();
            if st.stopped {
                return;
            }
            st.shells.insert(id, Shell { home: home.to_path_buf(), pid, start, follow: Follow::Idle });
            !st.watches.contains_key(home)
        };
        if watch {
            self.watch(home);
        }
    }

    /// Shell tab `id` ended (its link, if any, ends with the session); its folder's watch stops
    /// with its last shell tab.
    pub fn shell_ended(&self, id: SessionId) {
        let gone = {
            let mut st = self.state.lock().unwrap();
            match st.shells.remove(&id) {
                Some(s) if !st.shells.values().any(|o| o.home == s.home) => {
                    st.judged.retain(|p, _| !p.starts_with(&s.home));
                    st.watches.remove(&s.home)
                }
                _ => None,
            }
        };
        // Dropped outside the lock: dropping a watch joins its thread, which may be waiting for
        // the lock in a scan.
        drop(gone);
    }

    /// Whether shell tab `id` follows a Claude now.
    pub fn adopted(&self, id: SessionId) -> bool {
        self.state.lock().unwrap().shells.get(&id).is_some_and(|s| matches!(s.follow, Follow::Adopted(..)))
    }

    /// Shell tab `id`'s own process, and the Claude it follows now (M8 D8: the hook's chain check).
    pub fn processes(&self, id: SessionId) -> Option<TabProcesses> {
        let st = self.state.lock().unwrap();
        let s = st.shells.get(&id)?;
        let followed = match s.follow {
            Follow::Adopted(p, t) => Some((p, t)),
            _ => None,
        };
        Some(((s.pid, s.start), followed))
    }

    /// Looks at shell tab `id`'s Claude folder's pid files now, not on its next notice (M8: a
    /// hook named the tab's conversation before its pid file was seen).
    pub fn look_now(&self, id: SessionId) {
        let home = self.state.lock().unwrap().shells.get(&id).map(|s| s.home.clone());
        if let Some(home) = home {
            self.scan(&home, TORN_TRIES);
        }
    }

    /// Pid files read so far.
    pub fn reads(&self) -> u64 {
        self.state.lock().unwrap().reads
    }

    /// Folders watched now.
    pub fn watches(&self) -> usize {
        self.state.lock().unwrap().watches.len()
    }

    pub fn stop(&self) {
        let watches = {
            let mut st = self.state.lock().unwrap();
            st.stopped = true;
            std::mem::take(&mut st.watches)
        };
        drop(watches);
    }

    /// Starts `home`'s watch: on `sessions/`; else on `home` for `sessions/` to be made; else on
    /// `home`'s parent for `home` to be made (a Claude never run yet). Each is swapped for the next
    /// once what it waits for is there, from a thread of its own (a watch can't drop itself). A
    /// parent not there either: none (the next shell tab started with this folder tries again).
    fn watch(&self, home: &Path) {
        let sessions = home.join("sessions");
        let me = self.me.clone();
        let made = if sessions.is_dir() {
            let h = home.to_path_buf();
            DirWatch::start_names("dir-watch-shell-claude", &sessions, FALLBACK, DEGRADED, move || {
                if let Some(m) = me.upgrade() {
                    m.scan(&h, TORN_TRIES);
                }
            })
        } else {
            let (watched, want) = match home.parent() {
                _ if home.is_dir() => (home.to_path_buf(), sessions),
                Some(p) if p.is_dir() => (p.to_path_buf(), home.to_path_buf()),
                _ => return,
            };
            let h = home.to_path_buf();
            DirWatch::start_folders(&watched, FALLBACK, DEGRADED, move || {
                let (me, h) = (me.clone(), h.clone());
                if want.is_dir() {
                    let _ = std::thread::Builder::new().name("shell-claude-swap".into()).spawn(move || {
                        if let Some(m) = me.upgrade() {
                            m.swap(&h);
                        }
                    });
                }
            })
        };
        let Ok(w) = made else { return };
        let old = {
            let mut st = self.state.lock().unwrap();
            if st.stopped || !st.shells.values().any(|s| s.home == home) {
                Some(w)
            } else {
                st.watches.insert(home.to_path_buf(), w)
            }
        };
        drop(old);
    }

    /// What `home`'s watch waited for was made: the next watch replaces it, and it is looked at.
    fn swap(&self, home: &Path) {
        let old = self.state.lock().unwrap().watches.remove(home);
        drop(old);
        self.watch(home);
        self.scan(home, TORN_TRIES);
    }

    /// Looks at `home`'s pid files not judged yet (see the module docs); `tries`: how many more
    /// times a half-written one is read again.
    fn scan(&self, home: &Path, tries: u32) {
        let dir = home.join("sessions");
        let files: Vec<(PathBuf, u32, Option<SystemTime>)> = match std::fs::read_dir(&dir) {
            Ok(rd) => rd
                .filter_map(Result::ok)
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let pid = name.strip_suffix(".json")?.parse::<u32>().ok()?;
                    let created = e.metadata().ok().and_then(|m| m.created().ok());
                    Some((e.path(), pid, created))
                })
                .collect(),
            Err(_) => return,
        };
        let todo: Vec<(PathBuf, u32, Option<SystemTime>)> = {
            let mut st = self.state.lock().unwrap();
            if st.stopped || !st.shells.values().any(|s| s.home == home) {
                return;
            }
            // A file gone is forgotten (its name may come back as another process's).
            st.judged.retain(|p, _| !p.starts_with(&dir) || files.iter().any(|(f, ..)| f == p));
            files.into_iter().filter(|(p, pid, c)| st.judged.get(p).is_none_or(|j| j.created != *c || j.process != process::started(*pid))).collect()
        };
        if todo.is_empty() {
            return;
        }
        let parents = process::parents();
        let mut torn = false;
        for (path, pid, created) in todo {
            let read = match std::fs::read(&path) {
                Ok(b) => pidfile::parse(&b, pid),
                Err(_) => Read::Missing,
            };
            self.state.lock().unwrap().reads += 1;
            let file = match read {
                Read::File(f) => f,
                Read::Torn => {
                    torn = true;
                    continue;
                }
                Read::Missing => continue,
                Read::Bad => {
                    self.judge(&path, created, pid);
                    continue;
                }
            };
            // Its process, if it still runs: the one the file names (a stale file's pid reused
            // by another process is not Claude).
            if process::started(file.pid) != Some(file.proc_start) {
                self.judge(&path, created, pid);
                continue;
            }
            let up = chain(file.pid, file.proc_start, &parents, &process::started);
            let shells: Vec<(SessionId, u32, u64)> = self.state.lock().unwrap().shells.iter().filter(|(_, s)| s.home == home).map(|(id, s)| (*id, s.pid, s.start)).collect();
            match owner(&up, &shells) {
                Some(id) => {
                    if self.claim(&path, created, id, (file.pid, file.proc_start)) {
                        self.adopt(id, file.pid, file.proc_start, home);
                    }
                }
                None => self.judge(&path, created, pid),
            }
        }
        if torn && tries > 0 {
            std::thread::sleep(TORN_RETRY);
            self.scan(home, tries - 1);
        }
    }

    /// Pid file `path` (its name's pid `pid`) judged: not read again while it and its pid's
    /// process stay the same.
    fn judge(&self, path: &Path, created: Option<SystemTime>, pid: u32) {
        let j = Judged { created, process: process::started(pid) };
        self.state.lock().unwrap().judged.insert(path.to_path_buf(), j);
    }

    /// Shell tab `id` takes Claude `claude` (its pid file `path`) if nothing has: not judged since
    /// (another scan, the watch's or an exit's, may have taken it), and the tab follows no other
    /// (one that does looks at it again when its own ends: it stays unjudged). One lock: two scans
    /// never both take it.
    fn claim(&self, path: &Path, created: Option<SystemTime>, id: SessionId, claude: (u32, u64)) -> bool {
        let j = Judged { created, process: Some(claude.1) };
        let mut st = self.state.lock().unwrap();
        if st.judged.get(path) == Some(&j) {
            return false;
        }
        let Some(s) = st.shells.get_mut(&id) else { return false };
        // Following one, or still undoing the last: this one waits (unjudged) for its turn.
        if s.follow != Follow::Idle {
            return false;
        }
        s.follow = Follow::Adopted(claude.0, claude.1);
        st.judged.insert(path.to_path_buf(), j);
        true
    }

    /// Shell tab `id`, which claimed Claude `pid` ([`Self::claim`]), follows it from now on, until
    /// it exits; given back if it can't be (the process ended, the tab is no shell now).
    fn adopt(&self, id: SessionId, pid: u32, start: u64, home: &Path) {
        let give_back = || {
            if let Some(s) = self.state.lock().unwrap().shells.get_mut(&id).filter(|s| s.follow == Follow::Adopted(pid, start)) {
                s.follow = Follow::Idle;
            }
        };
        let Some((adopt, _)) = self.hooks.get() else { return give_back() };
        // Its handle first: the process is waited on, and it is still the one the file names.
        let Some(handle) = process::Handle::open(pid, start) else { return give_back() };
        if !adopt(id, pid, start, home) {
            return give_back();
        }
        let me = self.me.clone();
        let spawned = std::thread::Builder::new().name("shell-claude-exit".into()).spawn(move || {
            handle.wait();
            if let Some(m) = me.upgrade() {
                m.exited(id, pid, start);
            }
        });
        if spawned.is_err() {
            self.exited(id, pid, start);
        }
    }

    /// Claude `pid` of shell tab `id` exited: the tab is released if it still follows that one
    /// (releasing: nothing is claimed meanwhile, and `adopted` is false, so a late link report is
    /// dropped), then its folder is looked at again (another Claude may run in it).
    fn exited(&self, id: SessionId, pid: u32, start: u64) {
        let home = {
            let mut st = self.state.lock().unwrap();
            match st.shells.get_mut(&id) {
                Some(s) if s.follow == Follow::Adopted(pid, start) => {
                    s.follow = Follow::Releasing;
                    Some(s.home.clone())
                }
                _ => None,
            }
        };
        let Some(home) = home else { return };
        if let Some((_, release)) = self.hooks.get() {
            release(id);
        }
        if let Some(s) = self.state.lock().unwrap().shells.get_mut(&id).filter(|s| s.follow == Follow::Releasing) {
            s.follow = Follow::Idle;
        }
        // Another Claude found in it while this one ran was left unjudged: looked at now.
        self.scan(&home, TORN_TRIES);
    }
}

/// The processes' facts it reads: their parents (one snapshot), a live one's creation time, and a
/// handle to wait on.
pub(crate) mod process {
    use std::{
        collections::HashMap,
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    };

    use windows_sys::Win32::{
        Foundation::{FILETIME, INVALID_HANDLE_VALUE, WAIT_TIMEOUT},
        System::{
            Diagnostics::Debug::ReadProcessMemory,
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
            Threading::{GetProcessTimes, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_VM_READ, WaitForSingleObject},
        },
    };

    /// Every process's parent's pid, as Windows has them now.
    pub fn parents() -> HashMap<u32, u32> {
        table().into_iter().map(|(pid, (parent, _))| (pid, parent)).collect()
    }

    /// Every process's parent's pid and its program's file name, as Windows has them now.
    pub fn table() -> HashMap<u32, (u32, String)> {
        let mut out = HashMap::new();
        // SAFETY: the snapshot handle is checked, then owned; the entry is a local with its size set.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE || snap.is_null() {
                return out;
            }
            let snap = OwnedHandle::from_raw_handle(snap);
            let mut e: PROCESSENTRY32W = std::mem::zeroed();
            e.dwSize = u32::try_from(std::mem::size_of::<PROCESSENTRY32W>()).unwrap_or(0);
            let mut more = Process32FirstW(snap.as_raw_handle(), &mut e) != 0;
            while more {
                let end = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
                out.insert(e.th32ProcessID, (e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..end])));
                more = Process32NextW(snap.as_raw_handle(), &mut e) != 0;
            }
        }
        out
    }

    /// Live process `pid`'s creation time (FILETIME ticks), if it runs.
    pub fn started(pid: u32) -> Option<u64> {
        Handle::open_any(pid).map(|(_, s)| s)
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQueryInformationProcess(process: *mut core::ffi::c_void, class: i32, info: *mut core::ffi::c_void, len: u32, got: *mut u32) -> i32;
    }

    /// Process `pid`'s command line and current folder, from its own parameters block (64-bit, as
    /// every Codex is). Only read; `None` if it can't be.
    pub fn parameters(pid: u32) -> Option<(String, Option<String>)> {
        // x64: PEB.ProcessParameters, and in it the UNICODE_STRINGs CurrentDirectory and CommandLine.
        const PARAMETERS: usize = 0x20;
        const FOLDER: usize = 0x38;
        const LINE: usize = 0x70;
        // SAFETY: the handle is checked, then owned; every read goes into a local of the size asked,
        // and counts only if all of it was read.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid);
            if h.is_null() {
                return None;
            }
            let _owned = OwnedHandle::from_raw_handle(h);
            let read = |at: usize, out: &mut [u8]| {
                let mut got = 0;
                (ReadProcessMemory(h, at as *const _, out.as_mut_ptr().cast(), out.len(), &mut got) != 0 && got == out.len()).then_some(())
            };
            let word = |at: usize| {
                let mut b = [0u8; 8];
                read(at, &mut b).map(|()| usize::from_le_bytes(b))
            };
            let text = |at: usize| {
                let bytes = word(at)? & 0xffff;
                let mut b = vec![0u8; bytes];
                read(word(at + 8)?, &mut b)?;
                Some(String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()))
            };
            // PROCESS_BASIC_INFORMATION: six words, the second the PEB's address.
            let mut basic = [0usize; 6];
            if NtQueryInformationProcess(h, 0, basic.as_mut_ptr().cast(), std::mem::size_of_val(&basic) as u32, std::ptr::null_mut()) < 0 || basic[1] == 0 {
                return None;
            }
            let block = word(basic[1] + PARAMETERS)?;
            Some((text(block + LINE)?, text(block + FOLDER).filter(|f| !f.is_empty())))
        }
    }

    /// A live process's handle, to wait on.
    pub struct Handle(OwnedHandle);

    impl Handle {
        /// `pid`'s handle and creation time, if it runs.
        fn open_any(pid: u32) -> Option<(Self, u64)> {
            // SAFETY: the handle is checked, then owned; out-pointers are locals.
            unsafe {
                let h = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if h.is_null() {
                    return None;
                }
                let handle = OwnedHandle::from_raw_handle(h);
                let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
                if GetProcessTimes(h, &mut created, &mut exited, &mut kernel, &mut user) == 0 || WaitForSingleObject(h, 0) != WAIT_TIMEOUT {
                    return None;
                }
                Some((Self(handle), (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime)))
            }
        }

        /// `pid`'s handle if it runs and was created at `start`.
        pub fn open(pid: u32, start: u64) -> Option<Self> {
            Self::open_any(pid).filter(|(_, s)| *s == start).map(|(h, _)| h)
        }

        /// Waits for it to exit.
        pub fn wait(&self) {
            // SAFETY: the handle is open for as long as self lives.
            unsafe { WaitForSingleObject(self.0.as_raw_handle(), INFINITE) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn starts(table: &[(u32, u64)]) -> impl Fn(u32) -> Option<u64> + '_ {
        move |pid| table.iter().find(|(p, _)| *p == pid).map(|(_, s)| *s)
    }

    /// claude (40) ← node (30) ← cmd (20) ← pwsh (10, the shell tab's) ← the supervisor (5).
    #[test]
    fn a_claude_run_in_a_shell_tab_is_that_tabs() {
        let parents: HashMap<u32, u32> = [(40, 30), (30, 20), (20, 10), (10, 5)].into();
        let table = [(30, 300), (20, 200), (10, 100), (5, 50)];
        let up = chain(40, 400, &parents, &starts(&table));
        assert_eq!(up, [(30, 300), (20, 200), (10, 100), (5, 50)]);
        assert_eq!(owner(&up, &[(7, 99, 1), (3, 10, 100)]), Some(3));
    }

    /// A Claude started outside Kaava (its chain reaches no shell tab's process) is nobody's.
    #[test]
    fn a_claude_outside_kaava_is_nobodys() {
        let parents: HashMap<u32, u32> = [(40, 30), (30, 2)].into();
        let table = [(30, 300), (2, 20)];
        let up = chain(40, 400, &parents, &starts(&table));
        assert_eq!(owner(&up, &[(3, 10, 100)]), None);
    }

    /// The shell tab's pid with another creation time is another process (a pid reused): not it.
    #[test]
    fn a_reused_pid_is_not_the_shell() {
        let parents: HashMap<u32, u32> = [(40, 10)].into();
        let table = [(10, 150)];
        let up = chain(40, 400, &parents, &starts(&table));
        assert_eq!(up, [(10, 150)]);
        assert_eq!(owner(&up, &[(3, 10, 100)]), None, "the tab's process was created at 100");
    }

    /// A parent created after its child is a pid reused once the real parent ended: the chain stops.
    #[test]
    fn a_parent_newer_than_its_child_ends_the_chain() {
        let parents: HashMap<u32, u32> = [(40, 10), (10, 5)].into();
        let table = [(10, 500), (5, 50)];
        assert_eq!(chain(40, 400, &parents, &starts(&table)), []);
        // A loop, a pid of 0, an exited parent: the chain ends there too.
        let looped: HashMap<u32, u32> = [(40, 40)].into();
        assert_eq!(chain(40, 400, &looped, &starts(&table)), []);
        let zero: HashMap<u32, u32> = [(40, 0)].into();
        assert_eq!(chain(40, 400, &zero, &starts(&table)), []);
        let gone: HashMap<u32, u32> = [(40, 99)].into();
        assert_eq!(chain(40, 400, &gone, &starts(&table)), []);
    }

    /// At most MAX_DEPTH parents are walked.
    #[test]
    fn the_chain_is_bounded() {
        let parents: HashMap<u32, u32> = (2..40).map(|p| (p, p - 1)).collect();
        let table: Vec<(u32, u64)> = (1..40).map(|p| (p, u64::from(p))).collect();
        assert_eq!(chain(39, 39, &parents, &starts(&table)).len(), MAX_DEPTH);
    }

    /// While a tab's Claude is being released, the tab follows nothing (a late link report is
    /// dropped) and takes no other Claude (a new adoption is never torn down by the old release);
    /// once released it may take one again.
    #[test]
    fn nothing_is_claimed_while_a_release_runs() {
        let hub = ShellClaudes::new();
        let weak = Arc::downgrade(&hub);
        let during = Arc::new(Mutex::new(None));
        let d = Arc::clone(&during);
        hub.hooks(
            Box::new(|_, _, _, _: &Path| true),
            Box::new(move |id| {
                let h = weak.upgrade().unwrap();
                *d.lock().unwrap() = Some((h.adopted(id), h.claim(Path::new(r"C:\c\sessions\77.json"), None, id, (77, 7))));
            }),
        );
        hub.state.lock().unwrap().shells.insert(9, Shell { home: PathBuf::from(r"C:\c"), pid: 1, start: 1, follow: Follow::Idle });
        assert!(hub.claim(Path::new(r"C:\c\sessions\40.json"), None, 9, (40, 4)));
        assert!(hub.adopted(9));
        assert!(!hub.claim(Path::new(r"C:\c\sessions\41.json"), None, 9, (41, 4)), "one Claude per tab");
        hub.exited(9, 40, 4);
        assert_eq!(*during.lock().unwrap(), Some((false, false)), "released: not adopted, nothing claimed");
        assert!(!hub.adopted(9));
        assert!(hub.claim(Path::new(r"C:\c\sessions\41.json"), None, 9, (41, 4)), "after it, the next one");
    }

    /// A pid file judged stays judged while its pid's process is the same; a new process behind
    /// the same name (NTFS gives a file made again under it the old creation time) is read again.
    #[test]
    fn a_new_process_behind_a_judged_name_is_read_again() {
        let dir = std::env::temp_dir().join(format!("kaava-shell-claude-j-{}", std::process::id()));
        let sessions = dir.join("sessions");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&sessions).unwrap();
        let hub = ShellClaudes::new();
        hub.state.lock().unwrap().shells.insert(9, Shell { home: dir.clone(), pid: 1, start: 1, follow: Follow::Idle });
        // A Bad file named for this process (alive): judged with this process's start.
        let me = std::process::id();
        let path = sessions.join(format!("{me}.json"));
        std::fs::write(&path, b"{}").unwrap();
        hub.scan(&dir, 0);
        hub.scan(&dir, 0);
        assert_eq!(hub.reads(), 1, "judged: read once");
        // The same name and creation time, another process behind the pid: read again.
        let created = std::fs::metadata(&path).unwrap().created().ok();
        hub.state.lock().unwrap().judged.insert(path.clone(), Judged { created, process: Some(1) });
        hub.scan(&dir, 0);
        assert_eq!(hub.reads(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// This test process, its pid file in a scratch Claude folder, adopted for a "shell" whose
    /// process is this one's parent; released once it is told the process ended; a pid file of
    /// nobody's is read once and never again.
    #[test]
    fn a_pid_file_of_a_shells_child_is_adopted_and_others_are_read_once() {
        let dir = std::env::temp_dir().join(format!("kaava-shell-claude-{}", std::process::id()));
        let sessions = dir.join("sessions");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&sessions).unwrap();
        let me = std::process::id();
        let my_start = process::started(me).unwrap();
        let parents = process::parents();
        let parent = parents[&me];
        let parent_start = process::started(parent).expect("the test's parent runs");
        let body = |pid: u32, start: u64| format!(r#"{{"pid":{pid},"sessionId":"917e8226-72f4-4aad-be86-7c89bcfddeec","cwd":"C:\\w","procStart":"{start}","status":"idle"}}"#);
        // Another Claude's (a process that does not run: pid 4 is the System's, never ours).
        std::fs::write(sessions.join("4.json"), body(4, 1)).unwrap();
        let hub = ShellClaudes::new();
        let adopted = Arc::new(Mutex::new(Vec::new()));
        let released = Arc::new(Mutex::new(Vec::new()));
        let (a, r) = (Arc::clone(&adopted), Arc::clone(&released));
        hub.hooks(
            Box::new(move |id, pid, start, home: &Path| {
                a.lock().unwrap().push((id, pid, start, home.to_path_buf()));
                true
            }),
            Box::new(move |id| r.lock().unwrap().push(id)),
        );
        hub.shell_started(9, &dir, parent, parent_start);
        assert_eq!(hub.watches(), 1);
        hub.scan(&dir, 0);
        assert_eq!(hub.reads(), 1, "the other Claude's file");
        hub.scan(&dir, 0);
        assert_eq!(hub.reads(), 1, "judged: not read again");
        // This process's own file: its parent is the "shell". The watch wakes on it, and a scan
        // of the test's own races it: it is adopted once.
        std::fs::write(sessions.join(format!("{me}.json")), body(me, my_start)).unwrap();
        hub.scan(&dir, 0);
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while adopted.lock().unwrap().is_empty() && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(*adopted.lock().unwrap(), [(9, me, my_start, dir.clone())]);
        assert!(hub.adopted(9));
        // Told it ended (as its exit thread would be): released once; a stale start is not it.
        hub.exited(9, me, my_start + 1);
        assert!(released.lock().unwrap().is_empty());
        hub.exited(9, me, my_start);
        assert_eq!(*released.lock().unwrap(), [9]);
        assert!(!hub.adopted(9));
        hub.shell_ended(9);
        assert_eq!(hub.watches(), 0, "its last shell tab ended");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
