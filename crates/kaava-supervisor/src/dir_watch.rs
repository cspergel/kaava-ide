//! Wakes on changes to one directory's files, so the endpoint keeper (`main.rs`) need not poll.
//!
//! A change notification (`FindFirstChangeNotificationW`) on the directory alone, not its
//! subdirectories: a file created, deleted or renamed (`FILE_NOTIFY_CHANGE_FILE_NAME`) or written
//! (`FILE_NOTIFY_CHANGE_LAST_WRITE`). A thread of its own waits on it, with no timer armed in
//! between other than a long fallback: an idle supervisor is woken by nothing else. Changes that
//! come while the callback runs are not lost: Windows records them, and the wait after the re-arm
//! (`FindNextChangeNotification`) returns at once. A notification says only that something
//! changed, so the callback re-checks whatever it cares about.

use std::{
    io,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    thread::JoinHandle,
    time::Duration,
};

use windows_sys::Win32::{
    Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Storage::FileSystem::{
        FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FindCloseChangeNotification, FindFirstChangeNotificationW,
        FindNextChangeNotification,
    },
    System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject},
};

/// A change notification handle (closed with `FindCloseChangeNotification`, not `CloseHandle`).
struct Change(HANDLE);

// SAFETY: a kernel handle, usable from any thread; only the watch thread uses it after `start`.
unsafe impl Send for Change {}

impl Change {
    fn open(dir: &Path, filter: u32, subtree: bool) -> io::Result<Self> {
        let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `wide` is NUL-terminated.
        let h = unsafe { FindFirstChangeNotificationW(wide.as_ptr(), i32::from(subtree), filter) };
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(h))
    }
}

impl Drop for Change {
    fn drop(&mut self) {
        // SAFETY: a handle FindFirstChangeNotificationW returned, closed once.
        unsafe { FindCloseChangeNotification(self.0) };
    }
}

/// Watches a directory until dropped (see the module docs).
pub struct DirWatch {
    stop: OwnedHandle,
    thread: Option<JoinHandle<()>>,
}

impl DirWatch {
    /// Calls `wake` on its own thread after each change to `dir`'s files, and every `fallback`
    /// that passes without one (for a notification a network or redirected path never delivers).
    /// Should the notification stop working (it cannot be re-armed), it calls `wake` every
    /// `degraded` from then on: a poll, as without a notification. An error if `dir` cannot be
    /// watched (it does not exist, say): then nothing runs.
    pub fn start(dir: &Path, fallback: Duration, degraded: Duration, wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        Self::start_filtered("dir-watch", dir, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE, false, fallback, degraded, wake)
    }

    /// As [`Self::start`], its thread named `name` (`dir-watch-<what>`: the harness's `idlewake`
    /// counts wakeups by thread name).
    pub fn start_named(name: &'static str, dir: &Path, fallback: Duration, degraded: Duration, wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        Self::start_filtered(name, dir, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE, false, fallback, degraded, wake)
    }

    /// As [`Self::start`], woken only when a file in `dir` is made, renamed or removed: never by a
    /// write (a Claude started in a shell tab, `agents::claude::shell_claude`, on `sessions/`: a
    /// new pid file wakes it, another Claude rewriting its status does not).
    pub fn start_names(name: &'static str, dir: &Path, fallback: Duration, degraded: Duration, wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        Self::start_filtered(name, dir, FILE_NOTIFY_CHANGE_FILE_NAME, false, fallback, degraded, wake)
    }

    /// As [`Self::start`] over `dir` and every folder under it, also woken by a file's size changing
    /// (an append): the Spy's, on a conversation's project folder. Its one handle is on `dir` itself,
    /// so a folder under it can still be moved (Claude moves `<id>/` on a worktree's exit; a watch
    /// inside it made that fail).
    pub fn start_tree(dir: &Path, fallback: Duration, degraded: Duration, wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        Self::start_filtered("dir-watch-spy", dir, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE, true, fallback, degraded, wake)
    }

    /// As [`Self::start`], woken only when a folder in `dir` is made, renamed or removed (the Spy's,
    /// on `projects/` while a conversation's project folder does not exist yet).
    pub fn start_folders(dir: &Path, fallback: Duration, degraded: Duration, wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        Self::start_filtered("dir-watch-spy", dir, FILE_NOTIFY_CHANGE_DIR_NAME, false, fallback, degraded, wake)
    }

    /// As [`Self::start`] over `dir` and every folder under it, woken only when a file or a folder
    /// is made, renamed or removed: never by a write (Codex's linker, on `sessions\`: a new
    /// rollout or day folder wakes it, a rollout appended to does not).
    pub fn start_tree_names(dir: &Path, fallback: Duration, degraded: Duration, wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        Self::start_filtered("dir-watch-codex", dir, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME, true, fallback, degraded, wake)
    }

    fn start_filtered(name: &'static str, dir: &Path, filter: u32, subtree: bool, fallback: Duration, degraded: Duration, wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        let change = Change::open(dir, filter, subtree)?;
        // SAFETY: an unnamed manual-reset event, not signaled; checked, then owned.
        let stop = unsafe {
            let h = CreateEventW(std::ptr::null(), 1, 0, std::ptr::null());
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            OwnedHandle::from_raw_handle(h)
        };
        let stop_raw = SendHandle(stop.as_raw_handle());
        let thread = std::thread::Builder::new().name(name.into()).spawn(move || watch(change, stop_raw, fallback, degraded, wake))?;
        Ok(Self { stop, thread: Some(thread) })
    }
}

impl Drop for DirWatch {
    fn drop(&mut self) {
        // SAFETY: the event lives as long as self; the thread wakes at once and returns.
        unsafe { SetEvent(self.stop.as_raw_handle()) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The stop event's handle, borrowed by the watch thread (`DirWatch` joins it before closing it).
struct SendHandle(HANDLE);

// SAFETY: see `Change`; the event outlives the thread.
unsafe impl Send for SendHandle {}

fn millis(d: Duration) -> u32 {
    u32::try_from(d.as_millis()).unwrap_or(INFINITE - 1)
}

fn watch(change: Change, stop: SendHandle, fallback: Duration, degraded: Duration, wake: impl Fn()) {
    let handles = [stop.0, change.0];
    loop {
        // SAFETY: both handles stay open until this function returns. The lowest signaled index
        // wins, so a stop is seen before any change.
        let r = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, millis(fallback)) };
        if r == WAIT_OBJECT_0 + 1 {
            // Re-armed before `wake` checks, so a change during the check wakes it again.
            // SAFETY: a live change notification handle.
            if unsafe { FindNextChangeNotification(change.0) } == 0 {
                break;
            }
        } else if r != WAIT_TIMEOUT {
            break; // stopped, or the wait failed
        }
        wake();
    }
    drop(change);
    // Stopped: nothing more. Otherwise the notification is broken: poll until stopped.
    // SAFETY: the stop event is open until the thread is joined.
    while unsafe { WaitForSingleObject(stop.0, 0) } != WAIT_OBJECT_0 {
        wake();
        // SAFETY: as above.
        if unsafe { WaitForSingleObject(stop.0, millis(degraded)) } == WAIT_OBJECT_0 {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
            mpsc,
        },
        time::Instant,
    };

    use super::*;

    const LONG: Duration = Duration::from_secs(600);

    fn counting(dir: &Path, fallback: Duration) -> (DirWatch, Arc<AtomicUsize>) {
        let n = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&n);
        let w = DirWatch::start(dir, fallback, LONG, move || {
            counter.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
        (w, n)
    }

    /// The watch's thread carries the name it was started with (the harness counts each
    /// supervisor thread's wakeups by name).
    #[test]
    fn its_thread_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let _w = DirWatch::start_named("dir-watch-test", dir.path(), LONG, LONG, move || {
            let _ = tx.send(std::thread::current().name().map(str::to_owned));
        })
        .unwrap();
        std::fs::write(dir.path().join("f"), b"x").unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap().as_deref(), Some("dir-watch-test"));
    }

    /// Each kind of change the endpoint keeper must see (its file deleted, written anew,
    /// renamed over) wakes the watch at once, with no timer to wait for.
    #[test]
    fn every_change_to_a_file_wakes_it_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let _w = DirWatch::start(dir.path(), LONG, LONG, move || {
            let _ = tx.send(Instant::now());
        })
        .unwrap();
        let file = dir.path().join("supervisor.json");
        let tmp = dir.path().join("supervisor.json.tmp");
        let wakes_at_once = |what: &str, step: &dyn Fn()| {
            std::thread::sleep(Duration::from_millis(100));
            while rx.try_recv().is_ok() {} // wakes from the step before
            let at = Instant::now();
            step();
            let woke = rx.recv_timeout(Duration::from_secs(2)).unwrap_or_else(|_| panic!("a file {what} did not wake the watch"));
            assert!(woke.duration_since(at) < Duration::from_millis(500), "a file {what}: woke after {:?}", woke.duration_since(at));
        };
        wakes_at_once("created", &|| std::fs::write(&file, b"one").unwrap());
        wakes_at_once("deleted", &|| std::fs::remove_file(&file).unwrap());
        wakes_at_once("renamed over", &|| {
            std::fs::write(&tmp, b"two").unwrap();
            std::fs::rename(&tmp, &file).unwrap();
        });
        wakes_at_once("deleted again", &|| std::fs::remove_file(&file).unwrap());
    }

    /// Re-armed after each wake: a quiet directory does not keep it awake (a handle left signaled
    /// would wake it in a busy loop).
    #[test]
    fn a_quiet_directory_does_not_wake_it() {
        let dir = tempfile::tempdir().unwrap();
        let (_w, n) = counting(dir.path(), LONG);
        std::fs::write(dir.path().join("f"), b"x").unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while n.load(Ordering::SeqCst) == 0 {
            assert!(Instant::now() < deadline, "the change did not wake it");
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(200));
        let before = n.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(500));
        let woken = n.load(Ordering::SeqCst) - before;
        assert!(woken <= 1, "woken {woken} times in 500 ms with nothing changing");
    }

    /// The fallback wakes it with nothing changing.
    #[test]
    fn the_fallback_wakes_it_without_a_change() {
        let dir = tempfile::tempdir().unwrap();
        let (_w, n) = counting(dir.path(), Duration::from_millis(100));
        std::thread::sleep(Duration::from_millis(1000));
        let woken = n.load(Ordering::SeqCst);
        assert!((3..=12).contains(&woken), "woken {woken} times in 1 s with a 100 ms fallback");
    }

    #[test]
    fn dropping_it_stops_its_thread() {
        let dir = tempfile::tempdir().unwrap();
        let (w, n) = counting(dir.path(), Duration::from_millis(20));
        std::thread::sleep(Duration::from_millis(100));
        drop(w);
        let after = n.load(Ordering::SeqCst);
        std::fs::write(dir.path().join("f"), b"x").unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(n.load(Ordering::SeqCst), after, "woken after it was dropped");
    }

    #[test]
    fn a_missing_directory_cannot_be_watched() {
        let dir = tempfile::tempdir().unwrap();
        assert!(DirWatch::start(&dir.path().join("nope"), LONG, LONG, || {}).is_err());
    }
}
