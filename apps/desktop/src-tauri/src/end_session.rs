//! The end of the Windows session (a sign-out, a restart, an update's reboot): Kaava's screens are
//! saved before Windows ends it (Phase 1 plan, Task 7; the persistence research, rec. 9).
//!
//! The supervisor has no window, so Windows never asks it (`CTRL_SHUTDOWN_EVENT` reaches services
//! only). The desktop's window is asked: a subclass of it hears `WM_QUERYENDSESSION`, answers TRUE
//! at once (Kaava never blocks a shutdown) and tells the page (`kaava://flush`), which sends the
//! supervisor `flush`; when the supervisor's `flushed` comes back the page says so
//! (`end_session_flushed`). `WM_ENDSESSION` then waits for that, at most [`FLUSH_WAIT`], as Windows
//! Terminal persists from its own `WM_ENDSESSION`. The 2 s idle and 30 s periodic saves bound what
//! is lost when even that is not enough.

use std::{
    sync::{Condvar, Mutex},
    time::Duration,
};

/// The most `WM_ENDSESSION` waits for the page's flush.
pub const FLUSH_WAIT: Duration = Duration::from_secs(2);

pub const WM_QUERYENDSESSION: u32 = 0x0011;
pub const WM_ENDSESSION: u32 = 0x0016;

/// Whether the page's flush has come back since Windows asked.
#[derive(Default)]
pub struct Flushed {
    done: Mutex<bool>,
    cv: Condvar,
}

impl Flushed {
    pub const fn new() -> Self {
        Self { done: Mutex::new(false), cv: Condvar::new() }
    }

    /// Windows asked: a flush is awaited from now on.
    pub fn asked(&self) {
        *self.done.lock().unwrap_or_else(|e| e.into_inner()) = false;
    }

    /// The page's flush came back.
    pub fn done(&self) {
        *self.done.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.cv.notify_all();
    }

    /// Waits up to `limit` for it; whether it came.
    pub fn wait(&self, limit: Duration) -> bool {
        let done = self.done.lock().unwrap_or_else(|e| e.into_inner());
        let (done, _) = self.cv.wait_timeout_while(done, limit, |d| !*d).unwrap_or_else(|e| e.into_inner());
        *done
    }
}

/// What the subclass does with a message: `Some(result)` to answer it (and not pass it on), `None`
/// to pass it on. `tell_page` asks the page to flush; `flushed` is what it answers into.
pub fn on_message(msg: u32, wparam: usize, flushed: &Flushed, tell_page: impl FnOnce()) -> Option<isize> {
    match msg {
        WM_QUERYENDSESSION => {
            flushed.asked();
            tell_page();
            Some(1) // TRUE: the session may end; Kaava never holds it up
        }
        WM_ENDSESSION if wparam != 0 => {
            // The session ends: the page's flush, or at most FLUSH_WAIT. Then passed on.
            flushed.wait(FLUSH_WAIT);
            None
        }
        _ => None,
    }
}

#[cfg(windows)]
mod subclass {
    use std::sync::OnceLock;

    use super::{Flushed, on_message};

    type SubclassProc = unsafe extern "system" fn(isize, u32, usize, isize, usize, usize) -> isize;

    #[link(name = "comctl32")]
    unsafe extern "system" {
        fn SetWindowSubclass(hwnd: isize, proc: SubclassProc, id: usize, data: usize) -> i32;
        fn DefSubclassProc(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
    }

    /// Tells the page to flush its screens.
    pub type Tell = Box<dyn Fn() + Send + Sync>;

    /// The page to tell, and the flush to wait for: one window, set once.
    pub static HOOK: OnceLock<(Tell, &'static Flushed)> = OnceLock::new();

    unsafe extern "system" fn proc(hwnd: isize, msg: u32, wparam: usize, lparam: isize, _id: usize, _data: usize) -> isize {
        if let Some((tell, flushed)) = HOOK.get()
            && let Some(r) = on_message(msg, wparam, flushed, tell)
        {
            return r;
        }
        // SAFETY: the default processing of a message this subclass was given.
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }

    /// Subclasses `hwnd` (on its own thread).
    pub fn install(hwnd: isize) -> bool {
        // SAFETY: our own window, on its thread; `proc` lives for the process.
        unsafe { SetWindowSubclass(hwnd, proc, 0x6b61_6176, 0) != 0 }
    }
}

/// Subclasses the main window `hwnd`: `tell_page` asks the page to flush, `flushed` is answered by
/// the page's `end_session_flushed`. Call on the window's thread, once.
#[cfg(windows)]
pub fn install(hwnd: isize, tell_page: Box<dyn Fn() + Send + Sync>, flushed: &'static Flushed) -> bool {
    subclass::HOOK.set((tell_page, flushed)).is_ok() && subclass::install(hwnd)
}

#[cfg(not(windows))]
pub fn install(_hwnd: isize, _tell_page: Box<dyn Fn() + Send + Sync>, _flushed: &'static Flushed) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        time::Instant,
    };

    use super::*;

    #[test]
    fn query_end_session_is_answered_true_at_once_and_tells_the_page() {
        let flushed = Flushed::default();
        let told = AtomicUsize::new(0);
        let t = Instant::now();
        let tell = || {
            told.fetch_add(1, Ordering::SeqCst);
        };
        assert_eq!(on_message(WM_QUERYENDSESSION, 0, &flushed, tell), Some(1));
        assert!(t.elapsed() < Duration::from_millis(100), "WM_QUERYENDSESSION waited");
        assert_eq!(told.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn end_session_waits_for_the_flush_and_no_more_than_two_seconds_without_it() {
        let flushed = Arc::new(Flushed::default());
        on_message(WM_QUERYENDSESSION, 0, &flushed, || {});
        // The page never answers: at most FLUSH_WAIT.
        let t = Instant::now();
        assert_eq!(on_message(WM_ENDSESSION, 1, &flushed, || {}), None, "passed on to the default processing");
        let waited = t.elapsed();
        assert!(waited >= Duration::from_millis(1900) && waited < Duration::from_millis(2600), "{waited:?}");
        // The page answers after 300 ms: it waits that long, not the whole 2 s.
        on_message(WM_QUERYENDSESSION, 0, &flushed, || {});
        let answer = Arc::clone(&flushed);
        let answering = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            answer.done();
        });
        let t = Instant::now();
        on_message(WM_ENDSESSION, 1, &flushed, || {});
        let waited = t.elapsed();
        answering.join().unwrap();
        assert!(waited >= Duration::from_millis(250) && waited < Duration::from_millis(1500), "{waited:?}");
    }

    #[test]
    fn a_session_that_does_not_end_waits_for_nothing() {
        let flushed = Flushed::default();
        flushed.asked();
        let t = Instant::now();
        // WM_ENDSESSION with FALSE: the shutdown was cancelled.
        assert_eq!(on_message(WM_ENDSESSION, 0, &flushed, || {}), None);
        assert!(t.elapsed() < Duration::from_millis(100));
        assert_eq!(on_message(0x0010, 0, &flushed, || panic!("not asked")), None, "WM_CLOSE is not this subclass's");
    }
}
