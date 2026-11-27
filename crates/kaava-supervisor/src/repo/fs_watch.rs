//! A recursive file watcher that names what changed, so a filter can drop an event before it wakes
//! anything (the Spy and status bar plan, Task 9; repo safety §7). `dir_watch.rs`'s change
//! notification only says that something changed: a `cargo build` writing thousands of files into
//! `target\` would wake it thousands of times.
//!
//! - `ReadDirectoryChangesW` with overlapped I/O on each watched folder, recursive (or, with
//!   [`Options`], only the folder's own entries), into a buffer of its own (64 KiB by default: the
//!   most a network folder takes). What a watch does not cover Windows never queues for it.
//! - One thread waits on up to [`PER_THREAD`] watches (`WaitForMultipleObjects` takes 64 handles,
//!   one is the thread's own control event); more watches start another thread.
//! - Each event's path, relative to the watched folder, goes through the watch's `classify` before
//!   anything else: it returns the change's bits, or 0 to drop it. Only when a completed read leaves
//!   some bits is `on_change` called, once per read, with their union.
//! - An overflow (the buffer filled before the read was taken: Windows says 0 bytes, or
//!   `ERROR_NOTIFY_ENUM_DIR`) is [`OVERFLOW`]: something changed, no one knows what. A watched
//!   folder that goes away, or a read that cannot be re-armed, is [`GONE`], and the watch then
//!   stops waking.
//! - Removing a watch cancels its read, waits for the cancel to finish, and closes its handle
//!   before it returns. The folder is opened with every share flag, so the watch never stands in
//!   the way of a rename or a delete.

use std::{
    collections::VecDeque,
    io,
    os::windows::ffi::OsStrExt,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread::JoinHandle,
};

use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
    Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
        FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FILE_NOTIFY_INFORMATION, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        ReadDirectoryChangesW,
    },
    System::{
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        Threading::{CreateEventW, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects},
    },
};

/// The most watches one thread waits on.
pub const PER_THREAD: usize = 63;
/// The default buffer per watch.
pub const BUFFER: usize = 64 * 1024;
/// The buffer overflowed: anything may have changed.
pub const OVERFLOW: u32 = 1 << 31;
/// The watched folder went away (or its read could not be re-armed): the watch is dead.
pub const GONE: u32 = 1 << 30;

/// The least time between two reads a watch thread takes (see `run`): 100 a second at most.
const PACE: std::time::Duration = std::time::Duration::from_millis(10);

/// `ERROR_NOTIFY_ENUM_DIR`: the changes did not fit (as 0 bytes do).
const ERROR_NOTIFY_ENUM_DIR: u32 = 1022;

/// A watch's filter: an event's path relative to the watched folder (`\`-separated, as Windows
/// spells it) to its change bits, 0 to drop it. Called on the watch thread for every event.
pub type Classify = Box<dyn Fn(&str) -> u32 + Send>;
/// Called on the watch thread with the union of a read's kept bits (never 0).
pub type OnChange = Box<dyn Fn(u32) + Send>;

/// How one watch reads (see [`FsWatcher::add_with`]).
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Everything under the folder (the default), or only its own entries: its files, and its
    /// subfolders' names and times, not what is in them.
    pub recursive: bool,
    /// This watch's buffer, in bytes (clamped as [`FsWatcher::with_buffer`]'s); `None`: the
    /// watcher's own.
    pub buffer: Option<usize>,
    /// Only a folder's names changing (`FILE_NOTIFY_CHANGE_DIR_NAME`: a folder created, deleted or
    /// renamed), not files: a watch that waits for a folder to appear is then not woken by every
    /// write of the files beside it (Windows filters before anything wakes).
    pub folders_only: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { recursive: true, buffer: None, folders_only: false }
    }
}

/// What the watches saw, for tests and the harness: every event Windows sent, the events a filter
/// kept, the `on_change` calls, and the overflows.
#[derive(Debug, Default)]
pub struct Counters {
    pub events: AtomicU64,
    pub kept: AtomicU64,
    pub wakes: AtomicU64,
    pub overflows: AtomicU64,
}

/// A watch, until [`FsWatcher::remove`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WatchId {
    thread: usize,
    id: u64,
}

/// Recursive folder watches on a few threads (see the module docs). Dropping it stops them all.
pub struct FsWatcher {
    threads: Mutex<Vec<Worker>>,
    counters: Arc<Counters>,
    buffer: usize,
    next: AtomicU64,
    /// Its threads' name (`fs-watch-<what>`: the harness's `idlewake` counts wakeups by name).
    name: &'static str,
}

impl Default for FsWatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl FsWatcher {
    pub fn new() -> Self {
        Self::with_buffer(BUFFER)
    }

    /// With `bytes` of buffer per watch (a test's tiny one overflows at once).
    pub fn with_buffer(bytes: usize) -> Self {
        Self::build(bytes, "fs-watch")
    }

    /// Its threads named `name`, so that a thread's wakeups say whose watch they are.
    pub fn named(name: &'static str) -> Self {
        Self::build(BUFFER, name)
    }

    fn build(bytes: usize, name: &'static str) -> Self {
        Self { threads: Mutex::default(), counters: Arc::default(), buffer: bytes.clamp(64, BUFFER), next: AtomicU64::new(1), name }
    }

    pub fn counters(&self) -> &Counters {
        &self.counters
    }

    /// The threads it runs (tests: 63 watches share one).
    pub fn threads(&self) -> usize {
        self.threads.lock().unwrap().len()
    }

    /// Watches `dir` and everything under it. The first read is armed before it returns, so a
    /// change made after it is seen. An error if `dir` cannot be opened (it does not exist, say).
    pub fn add(&self, dir: &Path, classify: Classify, on_change: OnChange) -> io::Result<WatchId> {
        self.add_with(dir, Options::default(), classify, on_change)
    }

    /// [`add`](Self::add), with this watch's own [`Options`].
    pub fn add_with(&self, dir: &Path, opts: Options, classify: Classify, on_change: OnChange) -> io::Result<WatchId> {
        let handle = open_dir(dir)?;
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut threads = self.threads.lock().unwrap();
        let thread = match threads.iter().position(|w| w.count < PER_THREAD) {
            Some(i) => i,
            None => {
                threads.push(Worker::start(Arc::clone(&self.counters), self.name)?);
                threads.len() - 1
            }
        };
        let (tx, rx) = mpsc::channel();
        let bytes = opts.buffer.map_or(self.buffer, |b| b.clamp(64, BUFFER));
        let watch = Watch::new(handle, bytes, opts.recursive, opts.folders_only, classify, on_change)?;
        threads[thread].command(Cmd::Add(id, Box::new(watch), tx));
        threads[thread].count += 1;
        drop(threads);
        match rx.recv_timeout(ANSWER) {
            Ok(Ok(())) => Ok(WatchId { thread, id }),
            Ok(Err(e)) => {
                self.threads.lock().unwrap()[thread].count -= 1;
                Err(e)
            }
            Err(_) => Err(io::Error::other("the watch thread did not answer")),
        }
    }

    /// Stops watch `id`: its read cancelled and its handle closed before this returns. Nothing for
    /// a watch already removed.
    pub fn remove(&self, id: WatchId) {
        let (tx, rx) = mpsc::channel();
        {
            let mut threads = self.threads.lock().unwrap();
            let Some(w) = threads.get_mut(id.thread) else { return };
            w.command(Cmd::Remove(id.id, tx));
        }
        if rx.recv_timeout(ANSWER).unwrap_or(false) {
            self.threads.lock().unwrap()[id.thread].count -= 1;
        }
    }
}

impl Drop for FsWatcher {
    fn drop(&mut self) {
        let threads = std::mem::take(&mut *self.threads.lock().unwrap());
        for mut w in threads {
            w.command(Cmd::Stop);
            let Some(t) = w.thread.take() else { continue };
            // Bounded: a thread that does not stop is left (with its event) rather than waited
            // for forever.
            if join_within(t, ANSWER) {
                // SAFETY: the event the thread used; it has returned.
                unsafe { CloseHandle(w.control.0) };
            }
        }
    }
}

/// How long a caller waits for a watch thread's answer (an add, a remove, a stop).
const ANSWER: std::time::Duration = std::time::Duration::from_secs(5);

/// Joins `t` if it ends within `limit`; false (and `t` left running) if not.
pub(crate) fn join_within(t: JoinHandle<()>, limit: std::time::Duration) -> bool {
    let deadline = std::time::Instant::now() + limit;
    while !t.is_finished() {
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let _ = t.join();
    true
}

/// A kernel handle, moved to the watch thread.
struct Handle(HANDLE);
// SAFETY: kernel handles are usable from any thread.
unsafe impl Send for Handle {}

fn open_dir(dir: &Path) -> io::Result<Handle> {
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a NUL-terminated path; the handle is checked.
    let h = unsafe {
        CreateFileW(
            wide.as_ptr(),
            FILE_LIST_DIRECTORY,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE || h.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(Handle(h))
}

fn new_event() -> io::Result<Handle> {
    // SAFETY: an unnamed manual-reset event, not signaled; checked.
    let h = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    if h.is_null() { Err(io::Error::last_os_error()) } else { Ok(Handle(h)) }
}

/// One folder's watch: its handle, its read's `OVERLAPPED` and buffer (boxed: they must not move
/// while a read is pending), and its filter.
struct Watch {
    dir: HANDLE,
    ov: Box<OVERLAPPED>,
    /// `u32`s: the records are DWORD-aligned.
    buf: Box<[u32]>,
    /// Its whole tree, or only its own entries.
    recursive: bool,
    folders_only: bool,
    classify: Classify,
    on_change: OnChange,
    /// Its read is pending (armed and not completed or cancelled).
    pending: bool,
    /// It is dead ([`GONE`] reported): never armed again.
    dead: bool,
}

// SAFETY: the handles and the buffer are used by one thread at a time (the caller, then the watch
// thread it is moved to).
unsafe impl Send for Watch {}

impl Watch {
    fn new(dir: Handle, bytes: usize, recursive: bool, folders_only: bool, classify: Classify, on_change: OnChange) -> io::Result<Self> {
        let event = match new_event() {
            Ok(e) => e,
            Err(e) => {
                // SAFETY: the folder handle just opened, closed once.
                unsafe { CloseHandle(dir.0) };
                return Err(e);
            }
        };
        let ov = Box::new(OVERLAPPED { hEvent: event.0, ..Default::default() });
        Ok(Self { dir: dir.0, ov, buf: vec![0u32; bytes / 4].into_boxed_slice(), recursive, folders_only, classify, on_change, pending: false, dead: false })
    }

    /// Arms the next read. False if it cannot be (the folder is gone).
    fn arm(&mut self) -> bool {
        // SAFETY: the event belongs to this watch.
        unsafe { ResetEvent(self.ov.hEvent) };
        let filter = if self.folders_only { FILE_NOTIFY_CHANGE_DIR_NAME } else { FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE };
        // SAFETY: the buffer and the OVERLAPPED are boxed and live until the read has completed or
        // been cancelled and waited for (`close`).
        let ok = unsafe {
            ReadDirectoryChangesW(self.dir, self.buf.as_mut_ptr().cast(), (self.buf.len() * 4) as u32, i32::from(self.recursive), filter, std::ptr::null_mut(), &mut *self.ov, None)
        };
        // SAFETY: reads the calling thread's last error.
        self.pending = ok != 0 || unsafe { GetLastError() } == ERROR_IO_PENDING;
        self.pending
    }

    /// Takes the completed read: the union of its kept bits (and re-arms it).
    fn complete(&mut self, counters: &Counters, name: &mut String) -> u32 {
        self.pending = false;
        let mut bytes = 0u32;
        // SAFETY: the read on this handle and OVERLAPPED has completed (its event is signaled).
        let ok = unsafe { GetOverlappedResult(self.dir, &*self.ov, &mut bytes, 0) };
        let mut bits = 0;
        if ok == 0 {
            // SAFETY: as above.
            match unsafe { GetLastError() } {
                ERROR_NOTIFY_ENUM_DIR => bits |= OVERFLOW,
                ERROR_OPERATION_ABORTED => {}
                _ => bits |= GONE,
            }
        } else if bytes == 0 {
            bits |= OVERFLOW;
        } else {
            bits |= self.parse(bytes as usize, counters, name);
        }
        if bits & OVERFLOW != 0 {
            counters.overflows.fetch_add(1, Ordering::Relaxed);
        }
        if bits & GONE == 0 && !self.arm() {
            bits |= GONE;
        }
        if bits & GONE != 0 {
            self.dead = true;
        }
        bits
    }

    /// The records in the first `len` bytes of the buffer, through the filter.
    fn parse(&self, len: usize, counters: &Counters, name: &mut String) -> u32 {
        let base = self.buf.as_ptr().cast::<u8>();
        let (mut at, mut bits) = (0usize, 0u32);
        let header = std::mem::offset_of!(FILE_NOTIFY_INFORMATION, FileName);
        while at + header <= len {
            // SAFETY: `at` is a record's start inside the bytes Windows wrote (DWORD-aligned).
            let rec = unsafe { &*base.add(at).cast::<FILE_NOTIFY_INFORMATION>() };
            let chars = (rec.FileNameLength as usize / 2).min((len - at - header) / 2);
            // SAFETY: the record's name, `chars` UTF-16 units inside the written bytes.
            let units = unsafe { std::slice::from_raw_parts(base.add(at + header).cast::<u16>(), chars) };
            name.clear();
            name.extend(char::decode_utf16(units.iter().copied()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)));
            counters.events.fetch_add(1, Ordering::Relaxed);
            let b = (self.classify)(name);
            if b != 0 {
                counters.kept.fetch_add(1, Ordering::Relaxed);
                bits |= b & !(OVERFLOW | GONE);
            }
            if rec.NextEntryOffset == 0 {
                break;
            }
            at += rec.NextEntryOffset as usize;
        }
        bits
    }

    /// Cancels its read, waits for it, and closes its handles.
    fn close(mut self) {
        if self.pending {
            let mut bytes = 0u32;
            // SAFETY: the pending read on this handle; waited for before the buffer is freed.
            unsafe {
                CancelIoEx(self.dir, &*self.ov);
                GetOverlappedResult(self.dir, &*self.ov, &mut bytes, 1);
            }
            self.pending = false;
        }
        // SAFETY: both handles belong to this watch, closed once; no read is pending.
        unsafe {
            CloseHandle(self.dir);
            CloseHandle(self.ov.hEvent);
        }
    }
}

enum Cmd {
    Add(u64, Box<Watch>, mpsc::Sender<io::Result<()>>),
    /// Answers whether it was there.
    Remove(u64, mpsc::Sender<bool>),
    Stop,
}

/// One watch thread, as the pool sees it.
struct Worker {
    control: Handle,
    queue: Arc<Mutex<VecDeque<Cmd>>>,
    thread: Option<JoinHandle<()>>,
    /// Watches it holds or is about to (counted under the pool's lock).
    count: usize,
}

impl Worker {
    fn start(counters: Arc<Counters>, name: &str) -> io::Result<Self> {
        let control = new_event()?;
        let queue: Arc<Mutex<VecDeque<Cmd>>> = Arc::default();
        let (q, c) = (Arc::clone(&queue), Handle(control.0));
        let thread = std::thread::Builder::new().name(name.into()).spawn(move || run(c, q, counters));
        match thread {
            Ok(t) => Ok(Self { control, queue, thread: Some(t), count: 0 }),
            Err(e) => {
                // SAFETY: the event just made, closed once.
                unsafe { CloseHandle(control.0) };
                Err(e)
            }
        }
    }

    fn command(&mut self, cmd: Cmd) {
        self.queue.lock().unwrap().push_back(cmd);
        // SAFETY: the thread's control event, open until the pool drops this worker.
        unsafe { SetEvent(self.control.0) };
    }
}

fn run(control: Handle, queue: Arc<Mutex<VecDeque<Cmd>>>, counters: Arc<Counters>) {
    let mut watches: Vec<(u64, Box<Watch>)> = Vec::new();
    let mut name = String::new();
    let mut handles: Vec<HANDLE> = Vec::with_capacity(PER_THREAD + 1);
    loop {
        handles.clear();
        handles.push(control.0);
        // A dead watch's event stays as it is: it is left out of the wait until removed.
        let live: Vec<usize> = (0..watches.len()).filter(|&i| !watches[i].1.dead).collect();
        handles.extend(live.iter().map(|&i| watches[i].1.ov.hEvent));
        // SAFETY: every handle is open; the lowest signaled index wins, so commands come first.
        let r = unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, INFINITE) };
        let i = r.wrapping_sub(WAIT_OBJECT_0) as usize;
        if i == 0 {
            // SAFETY: this thread's control event.
            unsafe { ResetEvent(control.0) };
            let cmds: Vec<Cmd> = queue.lock().unwrap().drain(..).collect();
            for cmd in cmds {
                match cmd {
                    Cmd::Add(id, mut w, done) => {
                        if w.arm() {
                            watches.push((id, w));
                            let _ = done.send(Ok(()));
                        } else {
                            let e = io::Error::last_os_error();
                            Watch::close(*w);
                            let _ = done.send(Err(e));
                        }
                    }
                    Cmd::Remove(id, done) => {
                        let at = watches.iter().position(|(w, _)| *w == id);
                        if let Some(at) = at {
                            Watch::close(*watches.swap_remove(at).1);
                        }
                        let _ = done.send(at.is_some());
                    }
                    Cmd::Stop => {
                        for (_, w) in watches.drain(..) {
                            Watch::close(*w);
                        }
                        return;
                    }
                }
            }
        } else if (1..handles.len()).contains(&i) {
            let w = &mut watches[live[i - 1]].1;
            let bits = w.complete(&counters, &mut name);
            if bits != 0 {
                counters.wakes.fetch_add(1, Ordering::Relaxed);
                (w.on_change)(bits);
            }
            // At most one read a pace per thread: a build writing thousands of files a second is
            // then taken in batches (the kernel queues what comes meanwhile into the watch's
            // buffer), not a wake per file. 64 KiB holds hundreds of records, so a pace's worth of
            // even a heavy build never overflows it.
            std::thread::sleep(PACE);
        } else if !watches.is_empty() {
            // The wait failed: a watch's handle is no longer sane. Close them all (each reports
            // nothing more) and go on serving commands on the control event alone.
            for (_, w) in watches.drain(..) {
                Watch::close(*w);
            }
        } else {
            // Even the control event cannot be waited on: stop, and drop what is queued so no
            // caller waits for an answer that never comes.
            queue.lock().unwrap().clear();
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::atomic::AtomicU32,
        time::{Duration, Instant},
    };

    use super::*;

    /// A watch whose filter keeps everything but paths under `target\` (bit 1), and the union of
    /// what it was woken with.
    fn watch(w: &FsWatcher, dir: &Path) -> (WatchId, Arc<AtomicU32>, Arc<AtomicU64>) {
        let (bits, wakes) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU64::new(0)));
        let (b, n) = (Arc::clone(&bits), Arc::clone(&wakes));
        let id = w
            .add(
                dir,
                Box::new(|p: &str| -> u32 { if p == "target" || p.starts_with("target\\") { 0 } else { 1 } }),
                Box::new(move |x| {
                    b.fetch_or(x, Ordering::SeqCst);
                    n.fetch_add(1, Ordering::SeqCst);
                }),
            )
            .unwrap();
        (id, bits, wakes)
    }

    fn until(what: &str, f: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !f() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Thousands of writes under `target\` (a build) reach the filter and wake nothing.
    #[test]
    fn a_build_under_a_dropped_folder_wakes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("target").join("debug")).unwrap();
        let w = FsWatcher::new();
        let (_id, _bits, wakes) = watch(&w, dir.path());
        for i in 0..300 {
            std::fs::write(dir.path().join("target").join("debug").join(format!("o{i}.rlib")), b"x").unwrap();
        }
        until("the events to reach the filter", || w.counters().events.load(Ordering::SeqCst) >= 300);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(wakes.load(Ordering::SeqCst), 0, "a write under target\\ woke the watch");
        assert_eq!(w.counters().kept.load(Ordering::SeqCst), 0);
        assert_eq!(w.counters().wakes.load(Ordering::SeqCst), 0);
    }

    /// A named watcher's threads carry its name (the harness counts each supervisor thread's
    /// wakeups by name: the usage service's watch, the plan watch's, the repo hub's, the Spy's).
    #[test]
    fn a_named_watchers_thread_carries_the_name() {
        let dir = tempfile::tempdir().unwrap();
        let w = FsWatcher::named("fs-watch-test");
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        w.add(dir.path(), Box::new(|_: &str| 1u32), Box::new(move |_| _ = tx.lock().unwrap().send(std::thread::current().name().map(str::to_owned)))).unwrap();
        std::fs::write(dir.path().join("f"), b"x").unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap().as_deref(), Some("fs-watch-test"));
    }

    /// One write in `src\` wakes it, at once, with the filter's bits, and a quiet folder then wakes
    /// it no more.
    #[test]
    fn a_write_in_src_wakes_it_once() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        let w = FsWatcher::new();
        let (_id, bits, wakes) = watch(&w, dir.path());
        let at = Instant::now();
        std::fs::write(dir.path().join("src").join("main.rs"), b"fn main() {}").unwrap();
        until("the wake", || wakes.load(Ordering::SeqCst) >= 1);
        assert!(at.elapsed() < Duration::from_secs(2), "woken after {:?}", at.elapsed());
        assert_eq!(bits.load(Ordering::SeqCst), 1);
        std::thread::sleep(Duration::from_millis(300)); // the write's last records
        let after = wakes.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(wakes.load(Ordering::SeqCst), after, "woken again with nothing changing");
        assert!(after <= 3, "one write (created, then written: a few records) woke it {after} times");
    }

    /// The path the filter is given is relative, `\`-separated, nested names included.
    #[test]
    fn the_filter_gets_the_relative_path() {
        let dir = tempfile::tempdir().unwrap();
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let s = Arc::clone(&seen);
        let w = FsWatcher::new();
        let _id = w
            .add(
                dir.path(),
                Box::new(move |p: &str| -> u32 {
                    s.lock().unwrap().push(p.to_owned());
                    0
                }),
                Box::new(|_: u32| {}),
            )
            .unwrap();
        std::fs::create_dir_all(dir.path().join(".git").join("refs")).unwrap();
        std::fs::write(dir.path().join(".git").join("MERGE_HEAD"), b"x").unwrap();
        until("MERGE_HEAD's event", || seen.lock().unwrap().iter().any(|p| p == ".git\\MERGE_HEAD"));
        assert!(seen.lock().unwrap().iter().any(|p| p == ".git\\refs"), "{:?}", seen.lock().unwrap());
    }

    /// A watch of a folder's own entries gets its files and its subfolders' names, never a record
    /// from inside a subfolder: a folder's 300 writes reach no filter at all.
    #[test]
    fn a_watch_of_its_own_entries_never_sees_inside_a_subfolder() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("target").join("debug");
        std::fs::create_dir_all(&sub).unwrap();
        for i in 0..30 {
            std::fs::write(sub.join(format!("o{i}.rlib")), b"x").unwrap();
        }
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let s = Arc::clone(&seen);
        let w = FsWatcher::new();
        let opts = Options { recursive: false, buffer: Some(4096), ..Options::default() };
        let classify: Classify = Box::new(move |p: &str| {
            s.lock().unwrap().push(p.to_owned());
            1
        });
        let _id = w.add_with(dir.path(), opts, classify, Box::new(|_: u32| {})).unwrap();
        for i in 0..300 {
            std::fs::write(sub.join(format!("o{}.rlib", i % 30)), format!("{i}")).unwrap();
        }
        std::fs::write(dir.path().join("README.md"), b"x").unwrap();
        until("the top-level file's event", || seen.lock().unwrap().iter().any(|p| p == "README.md"));
        std::thread::sleep(Duration::from_millis(200));
        let seen = seen.lock().unwrap();
        assert!(seen.iter().all(|p| !p.contains('\\')), "a record from inside a subfolder: {seen:?}");
        assert!(seen.len() <= 6, "{} records for one top-level write: {seen:?}", seen.len());
    }

    /// A burst that overflows a tiny buffer wakes it with OVERFLOW (R9): never silently lost.
    #[test]
    fn an_overflow_wakes_it_as_everything_changed() {
        let dir = tempfile::tempdir().unwrap();
        let w = FsWatcher::with_buffer(256);
        let (bits, wakes) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU64::new(0)));
        let (b, n) = (Arc::clone(&bits), Arc::clone(&wakes));
        // A filter slow enough that the burst outruns the reads, and that drops everything: only
        // the overflow can wake it.
        let _id = w
            .add(
                dir.path(),
                Box::new(|_: &str| -> u32 {
                    std::thread::sleep(Duration::from_millis(2));
                    0
                }),
                Box::new(move |x| {
                    b.fetch_or(x, Ordering::SeqCst);
                    n.fetch_add(1, Ordering::SeqCst);
                }),
            )
            .unwrap();
        for i in 0..400 {
            std::fs::write(dir.path().join(format!("a-rather-long-file-name-{i:04}.txt")), b"x").unwrap();
        }
        until("the overflow", || bits.load(Ordering::SeqCst) & OVERFLOW != 0);
        assert!(w.counters().overflows.load(Ordering::SeqCst) >= 1);
        assert_eq!(bits.load(Ordering::SeqCst) & !OVERFLOW, 0, "only the overflow woke it");
    }

    /// 63 watches share one thread; the 64th starts a second.
    #[test]
    fn sixty_three_watches_share_one_thread() {
        let dirs: Vec<_> = (0..64).map(|_| tempfile::tempdir().unwrap()).collect();
        let w = FsWatcher::new();
        let mut woken = Vec::new();
        for d in &dirs[..63] {
            woken.push(watch(&w, d.path()).2);
        }
        assert_eq!(w.threads(), 1);
        std::fs::write(dirs[62].path().join("last"), b"x").unwrap();
        std::fs::write(dirs[0].path().join("first"), b"x").unwrap();
        until("the first and the 63rd watch", || woken[0].load(Ordering::SeqCst) >= 1 && woken[62].load(Ordering::SeqCst) >= 1);
        let _w64 = watch(&w, dirs[63].path());
        assert_eq!(w.threads(), 2);
    }

    /// The folder opened with nobody else allowed in: fails while any handle to it is open.
    fn open_alone(dir: &Path) -> io::Result<std::fs::File> {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).share_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(dir)
    }

    /// A removed watch has closed its folder's handle before `remove` returns, and a change to the
    /// folder then wakes nothing.
    #[test]
    fn a_removed_watch_closes_its_handle() {
        let dir = tempfile::tempdir().unwrap();
        let w = FsWatcher::new();
        let (id, _bits, wakes) = watch(&w, dir.path());
        assert!(open_alone(dir.path()).is_err(), "the watch holds no handle to its folder: this test has no teeth");
        w.remove(id);
        drop(open_alone(dir.path()).expect("the removed watch's handle is still open"));
        std::fs::write(dir.path().join("f"), b"x").unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(wakes.load(Ordering::SeqCst), 0, "woken after it was removed");
        w.remove(id); // twice: nothing
    }

    /// The watch never stands in the way: a file in its folder can be renamed over and deleted, and
    /// a subfolder renamed, while it watches.
    #[test]
    fn the_watch_never_blocks_a_rename_or_a_delete() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        let w = FsWatcher::new();
        let _id = watch(&w, dir.path());
        std::fs::write(dir.path().join("a.tmp"), b"x").unwrap();
        std::fs::rename(dir.path().join("a.tmp"), dir.path().join("a")).unwrap();
        std::fs::remove_file(dir.path().join("a")).unwrap();
        std::fs::rename(dir.path().join("sub"), dir.path().join("sub2")).unwrap();
    }

    /// The watched folder deleted: GONE, once, and the watch wakes no more.
    #[test]
    fn a_folder_that_goes_away_is_gone() {
        let parent = tempfile::tempdir().unwrap();
        let dir = parent.path().join("w");
        std::fs::create_dir(&dir).unwrap();
        let w = FsWatcher::new();
        let (_id, bits, _wakes) = watch(&w, &dir);
        std::fs::remove_dir(&dir).unwrap();
        // Its name is free at once, while the watch still holds the handle: a folder deleted and
        // made again (a checkout) is never refused.
        std::fs::create_dir(&dir).expect("the deleted folder's name is still held");
        until("GONE", || bits.load(Ordering::SeqCst) & GONE != 0);
    }

    #[test]
    fn a_missing_folder_cannot_be_watched() {
        let dir = tempfile::tempdir().unwrap();
        assert!(FsWatcher::new().add(&dir.path().join("nope"), Box::new(|_: &str| 1u32), Box::new(|_: u32| {})).is_err());
    }
}
