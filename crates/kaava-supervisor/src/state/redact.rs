//! The redactor (the adapters plan, §2.5; Task B2; AP11): the keys that live tabs started with,
//! held in memory only while such a tab runs, and masked ([`mask`]) in everything Kaava
//! stores before it is sealed or written: a saved screen, a timeline frame, a brief, a sealed
//! title, command line or label, and the supervisor's log. A CLI or a shell printing its own
//! environment is covered so. The agent's own transcript is not: it is the agent's file, which
//! Kaava never writes.
//!
//! - **Exact matches,** in each form a key can take in what is stored: its UTF-8 bytes, its form
//!   inside a JSON string (a brief), and its UTF-16LE bytes (a log written wide). A key printed
//!   across a soft wrap is still one run of text in a saved screen (the engine keeps wrapped rows
//!   as one line); one split by a program's own line break is not, and is not looked for.
//! - **Short keys are not looked for** ([`MIN_LEN`]): masking a 3-letter word in every screen
//!   would wreck them, and a real key is far longer.
//! - **Cost while no tab holds a key:** one atomic load per check (P1).

use std::{
    borrow::Cow,
    sync::{
        Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

use crate::environment::{SecretValue, zero_bytes};

/// What each char of a key is replaced with: a key is masked char for char, so a masked screen
/// keeps its columns and a frame's runs their widths.
pub const MASK_CHAR: char = '\u{2022}';

/// The mask of a key of `chars` chars.
pub fn mask(chars: usize) -> String {
    std::iter::repeat_n(MASK_CHAR, chars).collect()
}

/// The shortest key looked for, in bytes.
pub const MIN_LEN: usize = 8;

/// One form of one key, and what replaces it. Zeroed when dropped.
struct Form {
    needle: Vec<u8>,
    mask: Vec<u8>,
}

impl Drop for Form {
    fn drop(&mut self) {
        zero_bytes(&mut self.needle);
    }
}

/// The forms of `value` looked for: UTF-8, its JSON string form if that differs, UTF-16LE.
fn forms(value: &str) -> Vec<Form> {
    let masked = mask(value.chars().count());
    let mut out = vec![Form { needle: value.as_bytes().to_vec(), mask: masked.as_bytes().to_vec() }];
    if let Ok(json) = serde_json::to_string(value) {
        let inner = json.as_bytes()[1..json.len() - 1].to_vec();
        if inner != value.as_bytes() {
            out.push(Form { needle: inner, mask: masked.as_bytes().to_vec() });
        }
    }
    out.push(Form { needle: value.encode_utf16().flat_map(u16::to_le_bytes).collect(), mask: masked.encode_utf16().flat_map(u16::to_le_bytes).collect() });
    out
}

/// Every key held by a live tab.
pub struct Redactor {
    held: Mutex<Vec<(u64, Vec<Form>)>>,
    /// How many holders there are: the fast "nothing to do" check.
    count: AtomicUsize,
    next: AtomicU64,
}

impl Default for Redactor {
    fn default() -> Self {
        Self::new()
    }
}

impl Redactor {
    pub const fn new() -> Self {
        Redactor { held: Mutex::new(Vec::new()), count: AtomicUsize::new(0), next: AtomicU64::new(1) }
    }

    /// Holds `values` (a tab's keys) until [`Self::release`] of the token returned; `None` if
    /// none is long enough to look for.
    pub fn hold(&self, values: &[SecretValue]) -> Option<u64> {
        let forms: Vec<Form> = values.iter().map(SecretValue::as_str).filter(|v| v.len() >= MIN_LEN).flat_map(forms).collect();
        if forms.is_empty() {
            return None;
        }
        let token = self.next.fetch_add(1, Ordering::Relaxed);
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        held.push((token, forms));
        self.count.store(held.len(), Ordering::SeqCst);
        Some(token)
    }

    /// Lets go of holder `token`'s keys (zeroed).
    pub fn release(&self, token: u64) {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        held.retain(|(t, _)| *t != token);
        self.count.store(held.len(), Ordering::SeqCst);
    }

    /// How many holders there are.
    pub fn holders(&self) -> usize {
        self.count.load(Ordering::SeqCst)
    }

    /// `bytes` with every held key masked: borrowed unchanged when there is nothing to mask.
    pub fn scrub<'a>(&self, bytes: &'a [u8]) -> Cow<'a, [u8]> {
        self.scrub_with(bytes, &[])
    }

    /// As [`Self::scrub`], with `extra` keys masked too (an ended tab's, unsealed again for its
    /// brief).
    pub fn scrub_with<'a>(&self, bytes: &'a [u8], extra: &[SecretValue]) -> Cow<'a, [u8]> {
        if self.count.load(Ordering::SeqCst) == 0 && extra.is_empty() {
            return Cow::Borrowed(bytes);
        }
        let extra: Vec<Form> = extra.iter().map(SecretValue::as_str).filter(|v| v.len() >= MIN_LEN).flat_map(forms).collect();
        let held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Cow::Borrowed(bytes);
        for f in held.iter().flat_map(|(_, f)| f.iter()).chain(extra.iter()) {
            if let Some(masked) = replace(&out, f) {
                out = Cow::Owned(masked);
            }
        }
        out
    }

    /// As [`Self::scrub`], for text.
    pub fn scrub_str<'a>(&self, text: &'a str) -> Cow<'a, str> {
        match self.scrub(text.as_bytes()) {
            Cow::Borrowed(_) => Cow::Borrowed(text),
            // Masking whole UTF-8 sequences with UTF-8 keeps it UTF-8.
            Cow::Owned(b) => Cow::Owned(String::from_utf8(b).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())),
        }
    }
}

/// `hay` with every `f.needle` replaced by `f.mask`, or `None` if it has none.
fn replace(hay: &[u8], f: &Form) -> Option<Vec<u8>> {
    let finder = memchr::memmem::Finder::new(&f.needle);
    let mut at = finder.find(hay)?;
    let mut out = Vec::with_capacity(hay.len());
    let mut from = 0;
    loop {
        out.extend_from_slice(&hay[from..at]);
        out.extend_from_slice(&f.mask);
        from = at + f.needle.len();
        match finder.find(&hay[from..]) {
            Some(next) => at = from + next,
            None => break,
        }
    }
    out.extend_from_slice(&hay[from..]);
    Some(out)
}

/// The supervisor's redactor: every store and the log pass through it.
pub fn global() -> &'static Redactor {
    static R: Redactor = Redactor::new();
    &R
}

/// The supervisor's log through the redactor: its stderr (the launcher's `supervisor.log`) becomes
/// a pipe that one thread reads, line by line, masking held keys before it writes each line to the
/// file. The thread sleeps in a blocking read while nothing is logged (P1: no wakeups). Dropping the
/// guard puts the file back as stderr and waits (bounded) for the last lines to be written.
pub struct LogFilter {
    original: isize,
    write: isize,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl LogFilter {
    /// Installs the filter over this process's stderr; `None` (stderr left as it is) if it has
    /// none or a pipe can't be made.
    pub fn install() -> Option<Self> {
        use windows_sys::Win32::{
            Foundation::INVALID_HANDLE_VALUE,
            System::{
                Console::{GetStdHandle, STD_ERROR_HANDLE, SetStdHandle},
                Pipes::CreatePipe,
            },
        };
        // SAFETY: plain Win32 calls on this process's own handles.
        unsafe {
            let original = GetStdHandle(STD_ERROR_HANDLE);
            if original.is_null() || original == INVALID_HANDLE_VALUE {
                return None;
            }
            let (mut read, mut write) = (std::ptr::null_mut(), std::ptr::null_mut());
            if CreatePipe(&mut read, &mut write, std::ptr::null(), 64 * 1024) == 0 {
                return None;
            }
            let (orig, rd) = (original as isize, read as isize);
            let thread = std::thread::Builder::new().name("log-redact".into()).spawn(move || pump(rd, orig, global())).ok();
            if thread.is_none() || SetStdHandle(STD_ERROR_HANDLE, write) == 0 {
                windows_sys::Win32::Foundation::CloseHandle(write);
                return None;
            }
            Some(LogFilter { original: orig, write: write as isize, thread })
        }
    }
}

impl Drop for LogFilter {
    fn drop(&mut self) {
        use windows_sys::Win32::{
            Foundation::CloseHandle,
            System::Console::{STD_ERROR_HANDLE, SetStdHandle},
        };
        // SAFETY: handles this guard owns or put in place.
        unsafe {
            SetStdHandle(STD_ERROR_HANDLE, self.original as _);
            CloseHandle(self.write as _);
        }
        // The pipe's end: the thread writes what is left and stops. Bounded, in case a write to the
        // file hangs.
        if let Some(t) = self.thread.take() {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while !t.is_finished() && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}

/// Reads `read` (a pipe) until it ends, writing each line to `out` with `r`'s keys masked. A line
/// is cut at 64 KiB if it has no end by then.
fn pump(read: isize, out: isize, r: &Redactor) {
    use windows_sys::Win32::{Foundation::CloseHandle, Storage::FileSystem::ReadFile};
    const MAX_LINE: usize = 64 * 1024;
    let mut buf = vec![0u8; 8192];
    let mut line: Vec<u8> = Vec::new();
    loop {
        let mut n = 0u32;
        // SAFETY: a pipe handle this thread owns; `buf` valid for its length.
        let ok = unsafe { ReadFile(read as _, buf.as_mut_ptr(), buf.len() as u32, &mut n, std::ptr::null_mut()) };
        if ok == 0 || n == 0 {
            break;
        }
        line.extend_from_slice(&buf[..n as usize]);
        if let Some(end) = line.iter().rposition(|&b| b == b'\n') {
            let rest = line.split_off(end + 1);
            write_all(out, &r.scrub(&line));
            line = rest;
        } else if line.len() >= MAX_LINE {
            write_all(out, &r.scrub(&line));
            line.clear();
        }
    }
    if !line.is_empty() {
        write_all(out, &r.scrub(&line));
    }
    zero_bytes(&mut buf);
    // SAFETY: closed once, by its owner.
    unsafe { CloseHandle(read as _) };
}

fn write_all(out: isize, mut bytes: &[u8]) {
    use windows_sys::Win32::Storage::FileSystem::WriteFile;
    while !bytes.is_empty() {
        let mut n = 0u32;
        // SAFETY: a valid handle; `bytes` valid for its length.
        if unsafe { WriteFile(out as _, bytes.as_ptr(), bytes.len() as u32, &mut n, std::ptr::null_mut()) } == 0 || n == 0 {
            return;
        }
        bytes = &bytes[n as usize..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The log's pump over a real pipe into a real file: a held key, written in two pieces across
    /// the pipe (as `eprintln!` may), never reaches the file; the rest of the line does.
    #[test]
    fn the_log_pump_masks_a_key_split_across_writes() {
        use std::os::windows::io::IntoRawHandle;
        use windows_sys::Win32::{Foundation::CloseHandle, System::Pipes::CreatePipe};
        let r: &'static Redactor = Box::leak(Box::new(Redactor::new()));
        let t = r.hold(&[key(MARKER)]).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("supervisor.log");
        let file = std::fs::File::create(&path).unwrap().into_raw_handle() as isize;
        let (mut rd, mut wr) = (std::ptr::null_mut(), std::ptr::null_mut());
        assert_ne!(unsafe { CreatePipe(&mut rd, &mut wr, std::ptr::null(), 0) }, 0);
        let rd = rd as isize;
        let pump = std::thread::spawn(move || pump(rd, file, r));
        let (a, b) = MARKER.split_at(10);
        for piece in ["spawn failed: token ", a, b, " rejected\nsecond line\n", "no end"] {
            write_all(wr as isize, piece.as_bytes());
        }
        unsafe { CloseHandle(wr) };
        pump.join().unwrap();
        unsafe { CloseHandle(file as _) };
        let log = std::fs::read_to_string(&path).unwrap();
        let m = mk(MARKER);
        assert_eq!(log, format!("spawn failed: token {m} rejected\nsecond line\nno end"));
        r.release(t);
    }

    fn key(s: &str) -> SecretValue {
        SecretValue::new(s.into())
    }

    const MARKER: &str = "sk-kaava-MARKER-0123456789";

    /// The mask of `s`, char for char.
    fn mk(s: &str) -> String {
        mask(s.chars().count())
    }

    #[test]
    fn nothing_held_borrows_and_changes_nothing() {
        let r = Redactor::new();
        let text = format!("ANTHROPIC_AUTH_TOKEN={MARKER}");
        assert!(matches!(r.scrub(text.as_bytes()), Cow::Borrowed(_)));
        assert_eq!(r.holders(), 0);
    }

    #[test]
    fn every_form_of_a_held_key_is_masked_until_it_is_released() {
        let r = Redactor::new();
        let t = r.hold(&[key(MARKER)]).unwrap();
        let screen = format!("PS> env\r\nTOKEN={MARKER}\r\nagain {MARKER}{MARKER}.");
        let m = mk(MARKER);
        assert_eq!(&*r.scrub(screen.as_bytes()), format!("PS> env\r\nTOKEN={m}\r\nagain {m}{m}.").as_bytes());
        assert_eq!(r.scrub_str(&screen).chars().count(), screen.chars().count(), "masked char for char");
        let wide: Vec<u8> = format!("x{MARKER}y").encode_utf16().flat_map(u16::to_le_bytes).collect();
        let masked_wide: Vec<u8> = format!("x{m}y").encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(&*r.scrub(&wide), &masked_wide[..], "the UTF-16LE form");
        assert_eq!(r.scrub_str(&format!("[{MARKER}]")), format!("[{m}]"));
        r.release(t);
        assert_eq!(&*r.scrub(screen.as_bytes()), screen.as_bytes(), "released: no longer looked for");
        assert_eq!(r.holders(), 0);
    }

    #[test]
    fn a_keys_json_form_is_masked_in_a_brief() {
        let r = Redactor::new();
        let quoted = "abc\"def\\ghi-0123";
        r.hold(&[key(quoted)]).unwrap();
        let brief = serde_json::to_vec(&serde_json::json!({ "last_reply": format!("token {quoted} printed") })).unwrap();
        let out = r.scrub(&brief);
        let parsed: serde_json::Value = serde_json::from_slice(&out).expect("still JSON");
        assert_eq!(parsed["last_reply"], format!("token {} printed", mk(quoted)));
    }

    #[test]
    fn two_tabs_keys_are_held_apart_and_short_keys_are_not_looked_for() {
        let r = Redactor::new();
        let a = r.hold(&[key("first-key-aaaaaaa")]).unwrap();
        let b = r.hold(&[key("second-key-bbbbbbb"), key("short")]).unwrap();
        assert_eq!(r.hold(&[key("1234567")]), None, "7 bytes: shorter than MIN_LEN");
        assert!(r.hold(&[key("12345678")]).is_some(), "8 bytes: looked for");
        r.release(a);
        assert_eq!(&*r.scrub(b"first-key-aaaaaaa second-key-bbbbbbb short"), format!("first-key-aaaaaaa {} short", mk("second-key-bbbbbbb")).as_bytes());
        r.release(b);
    }

    #[test]
    fn extra_keys_mask_an_ended_tabs_brief() {
        let r = Redactor::new();
        assert_eq!(&*r.scrub_with(format!("a{MARKER}b").as_bytes(), &[key(MARKER)]), format!("a{}b", mk(MARKER)).as_bytes());
    }
}

/// Every store Kaava seals passes through the global redactor (P4): a saved screen, a timeline
/// frame, a brief, a title. Each test holds a marker of its own, so tests running at once don't
/// see each other's.
#[cfg(test)]
mod stores {
    use std::sync::Arc;

    use super::*;
    use crate::state::{Db, Kind, records, snapshots};

    const UUID: &str = "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab";

    fn open_db() -> (tempfile::TempDir, Db) {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = Db::open(dir.path(), Arc::new(|| 1_764_000_000_000)).unwrap();
        let new = records::NewSession { uuid: UUID.into(), run_id: "r".into(), program: kaava_ipc::Program::Shell, cwd: r"C:\x".into(), cols: 80, rows: 24, cmdline: "pwsh".into() };
        records::session_spawned(&mut db, &new).unwrap();
        (dir, db)
    }

    fn files_hold(dir: &std::path::Path, needle: &[u8]) -> bool {
        ["state.db", "state.db-wal"].iter().any(|f| std::fs::read(dir.join(f)).unwrap_or_default().windows(needle.len()).any(|w| w == needle))
    }

    #[test]
    fn a_saved_screen_is_masked_before_it_is_sealed_and_only_while_held() {
        const K: &str = "sk-store-SCREEN-5544332211";
        let (dir, mut db) = open_db();
        let stream = format!("\x1b[1mPS> env\x1b[0m\r\nANTHROPIC_AUTH_TOKEN={K}\r\n").into_bytes();
        let snap = |s: &[u8]| snapshots::Snapshot { stream: s.to_vec(), cols: 80, rows: 24, stream_offset: s.len() as u64, kitty_flags: 0, alt_screen: false, width_table: 1 };
        let t = global().hold(&[SecretValue::new(K.into())]).unwrap();
        snapshots::store(&mut db, UUID, &snap(&stream)).unwrap();
        let loaded = String::from_utf8(snapshots::load(&mut db, UUID).unwrap().unwrap().stream).unwrap();
        assert!(!loaded.contains(K), "the key was saved: {loaded}");
        assert!(loaded.contains(&format!("ANTHROPIC_AUTH_TOKEN={}\r\n", mask(K.len()))), "{loaded}");
        if crate::engine::snapshot::audit(&stream).is_ok() {
            assert!(crate::engine::snapshot::audit(loaded.as_bytes()).is_ok(), "masking broke a stream that audited");
        }
        db.conn().execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
        assert!(!files_hold(dir.path(), K.as_bytes()));
        global().release(t);
        // Released (its tab has ended and its last screen is saved): no longer looked for.
        snapshots::store(&mut db, UUID, &snap(&stream)).unwrap();
        assert!(String::from_utf8(snapshots::load(&mut db, UUID).unwrap().unwrap().stream).unwrap().contains(K));
    }

    #[test]
    fn a_timeline_frame_is_masked_run_by_run_keeping_its_widths() {
        use crate::timeline::frame::{self, Frame, Run, Style};
        const K: &str = "sk-store-FRAME-9988776655";
        let (_dir, mut db) = open_db();
        let text = format!("TOKEN={K}");
        let f = Frame { cols: 80, rows: 2, alt: false, cursor: None, lines: vec![vec![Run { col: 0, cells: text.len() as u16, style: Style::default(), text: text.clone() }], vec![]] };
        let t = global().hold(&[SecretValue::new(K.into())]).unwrap();
        let sealed = frame::seal(&mut db, "frame-1", &f).unwrap();
        global().release(t);
        let back = frame::open(&db, &sealed.sealed, frame::FORMAT, "frame-1").unwrap();
        let run = &back.lines[0][0];
        assert_eq!(run.text, format!("TOKEN={}", mask(K.len())));
        assert_eq!((run.col, run.cells, run.text.chars().count()), (0, text.len() as u16, text.chars().count()), "its width changed");
    }

    #[test]
    fn a_brief_and_a_title_are_masked_by_the_seal_itself() {
        const K: &str = "sk-store-BRIEF-1122334455";
        let (_dir, mut db) = open_db();
        let t = global().hold(&[SecretValue::new(K.into())]).unwrap();
        let brief = serde_json::to_vec(&kaava_ipc::Brief { last_reply: Some(format!("printed {K}")), ..Default::default() }).unwrap();
        let sealed = db.seal(Kind::Brief, 1, UUID, &brief).unwrap();
        let title = db.seal(Kind::Title, 1, UUID, format!("pwsh {K}").as_bytes()).unwrap();
        global().release(t);
        let kept = db.open_sealed(&sealed, Kind::Brief, 1, UUID).unwrap();
        let kept: kaava_ipc::Brief = serde_json::from_slice(&kept).expect("still a brief");
        assert_eq!(kept.last_reply, Some(format!("printed {}", mask(K.len()))));
        assert_eq!(db.open_sealed(&title, Kind::Title, 1, UUID).unwrap(), format!("pwsh {}", mask(K.len())).into_bytes());
    }
}
