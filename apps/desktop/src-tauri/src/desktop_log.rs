//! What `desktop.log` records about how the window ends: every exit and its reason, a Rust panic
//! (message and place), and a WebView2 process failure (kind, reason, exit code). One line each,
//! appended, with a UTC time and the pid. Never terminal content: the lines carry only what is
//! named here.
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Why the window or the app ended, as Tauri reports it ([`exit_text`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Exit {
    /// The main window was asked to close: its close button, Alt+F4, the taskbar, or a `WM_CLOSE`
    /// from another program (Windows tells them apart for no one).
    CloseRequested,
    /// The main window is gone.
    WindowDestroyed,
    /// The app is about to exit: `None` when its last window closed, `Some(code)` when the app
    /// itself asked (`AppHandle::exit`).
    ExitRequested(Option<i32>),
    /// The event loop ended; the process exits next.
    Exit,
    /// Tauri could not build or run the app.
    Error(String),
}

pub fn exit_text(exit: &Exit) -> String {
    match exit {
        Exit::CloseRequested => "the window was asked to close (its close button, Alt+F4, the taskbar or another program)".into(),
        Exit::WindowDestroyed => "the window was destroyed".into(),
        Exit::ExitRequested(None) => "exit requested: the last window closed".into(),
        Exit::ExitRequested(Some(code)) => format!("exit requested by the app with code {code}"),
        Exit::Exit => "exiting".into(),
        Exit::Error(e) => format!("error: {e}"),
    }
}

/// A panic's line: its message (or the payload's type when it is not a string) and its place.
pub fn panic_text(message: Option<&str>, location: Option<(&str, u32, u32)>) -> String {
    let message = message.unwrap_or("(a payload that is not a string)");
    match location {
        Some((file, line, col)) => format!("panic at {file}:{line}:{col}: {message}"),
        None => format!("panic (no location): {message}"),
    }
}

/// `COREWEBVIEW2_PROCESS_FAILED_KIND`'s values by name; an unknown one by its number.
fn kind_name(kind: i32) -> String {
    match kind {
        0 => "the browser process exited".into(),
        1 => "the renderer process exited".into(),
        2 => "the renderer is unresponsive".into(),
        3 => "a frame's renderer process exited".into(),
        4 => "a utility process exited".into(),
        5 => "the sandbox helper process exited".into(),
        6 => "the GPU process exited".into(),
        7 => "a PPAPI plugin process exited".into(),
        8 => "the PPAPI broker process exited".into(),
        9 => "an unknown process exited".into(),
        other => format!("process failure kind {other}"),
    }
}

/// `COREWEBVIEW2_PROCESS_FAILED_REASON`'s values by name.
fn reason_name(reason: i32) -> String {
    match reason {
        0 => "unexpected".into(),
        1 => "unresponsive".into(),
        2 => "terminated".into(),
        3 => "crashed".into(),
        4 => "launch failed".into(),
        5 => "out of memory".into(),
        6 => "profile deleted".into(),
        other => format!("reason {other}"),
    }
}

/// A WebView2 `ProcessFailed` event's line. `reason`, `exit_code` and `description` come from
/// `ICoreWebView2ProcessFailedEventArgs2`, which an old runtime may not have.
pub fn process_failed_text(kind: i32, reason: Option<i32>, exit_code: Option<i32>, description: Option<&str>) -> String {
    let mut text = format!("WebView2 process failed: {}", kind_name(kind));
    if let Some(reason) = reason {
        text += &format!(", {}", reason_name(reason));
    }
    if let Some(code) = exit_code {
        text += &format!(", exit code {code} (0x{:08X})", code as u32);
    }
    if let Some(d) = description.filter(|d| !d.is_empty()) {
        text += &format!(" [{d}]");
    }
    text
}

/// `2026-11-24T14:30:00.123Z`: UTC, from the system clock, no time-zone lookup.
pub fn utc_stamp(at: SystemTime) -> String {
    let since = at.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = since.as_secs();
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let (y, m, d) = civil_from_days(days as i64);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rem / 3600, rem / 60 % 60, rem % 60, since.subsec_millis())
}

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian (Howard Hinnant's
/// `civil_from_days`).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// One line of the log: time, pid, text.
pub fn line(at: SystemTime, pid: u32, text: &str) -> String {
    format!("{} [pid {pid}] {text}\n", utc_stamp(at))
}

/// Appends `text` as one line to `path` (opened, written, closed: nothing is buffered, so a line
/// written just before the process ends is there). Never fails the caller.
pub fn append_to(path: &Path, text: &str) {
    let line = line(SystemTime::now(), std::process::id(), text);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().append(true).create(true).open(path) {
        let _ = file.write_all(line.as_bytes());
    }
}

/// Appends `text` to `desktop.log` in the state directory.
pub fn append(text: &str) {
    if let Ok(dir) = kaava_ipc::paths::state_dir() {
        append_to(&dir.join(crate::DESKTOP_LOG), text);
    }
}

/// A panic hook that hands [`panic_text`] to `write`, then runs `next` (the hook it replaces, so
/// the usual message still goes to stderr). It runs before the unwinding, or before the abort of a
/// panic that cannot unwind.
pub fn panic_hook(
    write: impl Fn(&str) + Send + Sync + 'static,
    next: Box<dyn Fn(&std::panic::PanicHookInfo<'_>) + Send + Sync + 'static>,
) -> Box<dyn Fn(&std::panic::PanicHookInfo<'_>) + Send + Sync + 'static> {
    Box::new(move |info| {
        let location = info.location().map(|l| (l.file(), l.line(), l.column()));
        write(&panic_text(info.payload_as_str(), location));
        next(info);
    })
}

/// Every panic from here on is written to `desktop.log` first.
pub fn install_panic_hook() {
    let next = std::panic::take_hook();
    std::panic::set_hook(panic_hook(append, next));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    #[test]
    fn the_stamp_is_utc_with_milliseconds() {
        let at = |secs: u64, ms: u64| UNIX_EPOCH + Duration::from_secs(secs) + Duration::from_millis(ms);
        assert_eq!(utc_stamp(at(0, 0)), "1970-01-01T00:00:00.000Z");
        assert_eq!(utc_stamp(at(951_782_400, 0)), "2000-02-29T00:00:00.000Z", "a leap day");
        assert_eq!(utc_stamp(at(1_795_000_000, 123)), "2026-11-18T11:06:40.123Z");
        assert_eq!(utc_stamp(at(4_107_542_400, 0)), "2100-03-01T00:00:00.000Z", "2100 is not a leap year");
        assert_eq!(utc_stamp(at(86_399, 999)), "1970-01-01T23:59:59.999Z", "the last millisecond of a day");
    }

    #[test]
    fn a_line_has_the_time_the_pid_and_the_text_and_ends_in_a_newline() {
        let at = UNIX_EPOCH + Duration::from_secs(1_795_000_000);
        assert_eq!(line(at, 4242, "exiting"), "2026-11-18T11:06:40.000Z [pid 4242] exiting\n");
    }

    #[test]
    fn every_exit_says_why() {
        assert!(exit_text(&Exit::CloseRequested).contains("asked to close"));
        assert_eq!(exit_text(&Exit::WindowDestroyed), "the window was destroyed");
        assert_eq!(exit_text(&Exit::ExitRequested(None)), "exit requested: the last window closed");
        assert_eq!(exit_text(&Exit::ExitRequested(Some(3))), "exit requested by the app with code 3");
        assert_eq!(exit_text(&Exit::Exit), "exiting");
        assert_eq!(exit_text(&Exit::Error("no webview".into())), "error: no webview");
    }

    #[test]
    fn a_process_failure_names_its_kind_reason_and_exit_code() {
        assert_eq!(
            process_failed_text(0, Some(3), Some(-1_073_741_819), None),
            "WebView2 process failed: the browser process exited, crashed, exit code -1073741819 (0xC0000005)"
        );
        assert_eq!(process_failed_text(2, Some(1), None, None), "WebView2 process failed: the renderer is unresponsive, unresponsive");
        assert_eq!(process_failed_text(1, None, None, None), "WebView2 process failed: the renderer process exited", "an old runtime: kind only");
        assert_eq!(process_failed_text(6, Some(5), Some(0), Some("GPU")), "WebView2 process failed: the GPU process exited, out of memory, exit code 0 (0x00000000) [GPU]");
        assert_eq!(process_failed_text(42, Some(17), None, Some("")), "WebView2 process failed: process failure kind 42, reason 17", "unknown values by number");
        for kind in 0..=9 {
            assert!(!process_failed_text(kind, None, None, None).contains("kind"), "kind {kind} has a name");
        }
        for reason in 0..=6 {
            assert!(!process_failed_text(0, Some(reason), None, None).contains("reason"), "reason {reason} has a name");
        }
    }

    #[test]
    fn a_panic_is_written_with_its_message_and_place_before_the_next_hook() {
        // The hook is global: a panic on another test's thread meanwhile goes to the hook it replaced.
        let me = std::thread::current().id();
        let mine = move || std::thread::current().id() == me;
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let order = Arc::new(Mutex::new(Vec::<&str>::new()));
        let (l, o1, o2) = (lines.clone(), order.clone(), order.clone());
        let previous: Arc<dyn Fn(&std::panic::PanicHookInfo<'_>) + Send + Sync> = Arc::from(std::panic::take_hook());
        let others = previous.clone();
        std::panic::set_hook(panic_hook(
            move |text| {
                if mine() {
                    l.lock().unwrap().push(text.to_string());
                    o1.lock().unwrap().push("log");
                }
            },
            Box::new(move |info| if mine() { o2.lock().unwrap().push("next") } else { others(info) }),
        ));
        let here = line!() + 1;
        let caught = std::panic::catch_unwind(|| panic!("boom {}", 7));
        let caught_str = std::panic::catch_unwind(|| std::panic::panic_any(5_u8));
        std::panic::set_hook(Box::new(move |info| previous(info)));
        assert!(caught.is_err() && caught_str.is_err());
        let lines = lines.lock().unwrap();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].starts_with(&format!("panic at {}:{here}:", file!())), "{}", lines[0]);
        assert!(lines[0].ends_with(": boom 7"), "{}", lines[0]);
        assert!(lines[1].ends_with("(a payload that is not a string)"), "{}", lines[1]);
        assert_eq!(*order.lock().unwrap(), ["log", "next", "log", "next"], "the replaced hook still runs, after the line");
    }

    #[test]
    fn lines_are_appended_never_replacing_what_is_there() {
        let dir = std::env::temp_dir().join(format!("kaava-desktop-exitlog-test-{}", std::process::id()));
        let path = dir.join("sub").join("desktop.log");
        let _ = std::fs::remove_dir_all(&dir);
        append_to(&path, "first");
        append_to(&path, "second");
        let text = std::fs::read_to_string(&path).unwrap();
        let got: Vec<&str> = text.lines().collect();
        assert_eq!(got.len(), 2, "{text}");
        assert!(got[0].ends_with(&format!("[pid {}] first", std::process::id())), "{text}");
        assert!(got[1].ends_with("] second"), "{text}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
