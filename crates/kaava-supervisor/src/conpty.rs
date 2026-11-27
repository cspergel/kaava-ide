//! Kaava's own pseudoconsoles: the pipe, `CreatePseudoConsole`, and the program in it, made as
//! Windows Terminal 1.25 makes them (`ConptyConnection.cpp`, `Utils::CreateOverlappedPipe`).
//!
//! - **The pipe.** Under the bundled ConPTY (1.25, `vendor/conpty`): one unnamed, overlapped,
//!   duplex pipe with a 128 KiB quota each way, created through the pipe driver as WT does
//!   (`NtCreateNamedPipeFile` with an empty name under `\Device\NamedPipe\`, so there is no name
//!   to find or connect to). Its client end is handed to `CreatePseudoConsole` as both input and
//!   output, and closed: OpenConsole holds the only copy. OpenConsole 1.25 sees the overlapped
//!   handle and writes overlapped, so a flood no longer blocks its API thread on a full 4 KiB pipe.
//!   Under the inbox conhost (no bundle) the pipes are two synchronous anonymous ones, as
//!   portable-pty made them (the inbox conhost here predates 1.22 and does blocking I/O on both),
//!   with the same 128 KiB size hint.
//! - **The flags.** See [`session_flags`].
//! - **The program.** `CreateProcessW` with `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`, no inherited
//!   handles (`bInheritHandles` FALSE: the pseudoconsole is the only thing the child gets), and
//!   invalid standard handles under `STARTF_USESTDHANDLES`, so a redirected supervisor stdio can
//!   never leak in. Its command line, environment block and directory are built exactly as
//!   portable-pty 0.9's `CommandBuilder` built them ([`Command`]).
//!
//! ConPTY's functions come from the bundled `conpty.dll` that `dll_search::load_conpty` loaded by
//! its full path (`ConptyCreatePseudoConsole`, ...), else from kernel32. Nothing is ever loaded by
//! bare name.
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString, c_void},
    io,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    sync::{Arc, OnceLock},
};

use windows_sys::Win32::{
    Foundation::{ERROR_BROKEN_PIPE, ERROR_IO_PENDING, HANDLE, INVALID_HANDLE_VALUE},
    System::Console::{COORD, HPCON},
};

use crate::dll_search::{self, ConsoleHost};

/// The console asks the terminal where the cursor is and starts the program there.
pub const INHERIT_CURSOR: u32 = 0x1;
/// Pre-1.22 hosts only (the inbox conhost here): reflow quirks on resize. A no-op in 1.25.
const RESIZE_QUIRK: u32 = 0x2;
/// Pre-1.22 hosts only: ask the terminal for win32-input-mode. 1.25 always asks.
const WIN32_INPUT_MODE: u32 = 0x4;
/// `--textMeasurement graphemes` (1.25). The pre-1.22 hosts' `PASSTHROUGH_MODE` had this value.
pub const GLYPH_WIDTH_GRAPHEMES: u32 = 0x08;
/// `--textMeasurement wcswidth`.
pub const GLYPH_WIDTH_WCSWIDTH: u32 = 0x10;
/// `--textMeasurement console`.
pub const GLYPH_WIDTH_CONSOLE: u32 = 0x18;
/// The glyph-width mode every bundled session gets: wcswidth, the mode whose cursor matches the
/// session's terminal (Kaava's engine, xterm.js 6 + unicode11: neither clusters graphemes).
///
/// The console host keeps a cursor of its own and uses it for whatever it works out itself (a
/// program's cursor queries and moves through the console API become VT at its columns), so it
/// must measure text as the terminal draws it. `tests/glyph_width.rs` prints 22 cases (emoji, VS15
/// and VS16, ZWJ sequences, flags, keycaps, CJK, combining marks, Indic, jamo, zero-width) in each
/// mode: wcswidth puts the cursor where the terminal does in 21, graphemes (OpenConsole's own
/// default, and what a new Windows Terminal tab passes) in 14, console in 10. The one wcswidth
/// miss is a Hangul jamo vowel and final, which unicode11 counts as 0 and wcswidth as 1.
pub const GLYPH_WIDTH: u32 = GLYPH_WIDTH_WCSWIDTH;

/// The pipe quota each way, WT 1.25's (`CreateOverlappedPipe(PIPE_ACCESS_DUPLEX, 128 * 1024)`).
pub const PIPE_QUOTA: u32 = 128 * 1024;

/// The flags a session's pseudoconsole is created with, as Windows Terminal 1.25 passes them
/// (`ConptyConnection::Initialize`): [`INHERIT_CURSOR`] only for a restored session (WT: one with
/// a session id, reopened into an existing buffer; without it the console would clear the screen
/// the restored text is on), plus a glyph width ([`GLYPH_WIDTH`]: Kaava's renderer's, where WT
/// passes its own, graphemes). 1.25 tests no other bit:
/// portable-pty's `RESIZE_QUIRK | WIN32_INPUT_MODE` are gone, and its leftover `PASSTHROUGH_MODE`
/// constant (0x8) would now switch on grapheme clustering.
///
/// The inbox conhost (no bundle) keeps the `0x7` it has always had: it predates 1.22, so the two
/// old bits still mean something to it, and 0x8 would be its passthrough mode.
pub fn session_flags(host: &ConsoleHost, restored: bool) -> u32 {
    match host {
        ConsoleHost::Bundled(_) => (if restored { INHERIT_CURSOR } else { 0 }) | GLYPH_WIDTH,
        ConsoleHost::Inbox(_) => INHERIT_CURSOR | RESIZE_QUIRK | WIN32_INPUT_MODE,
    }
}

type CreateFn = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> i32;
type ResizeFn = unsafe extern "system" fn(HPCON, COORD) -> i32;
type CloseFn = unsafe extern "system" fn(HPCON);

/// One console host's ConPTY functions, and the pipes it gets.
struct Api {
    create: CreateFn,
    resize: ResizeFn,
    close: CloseFn,
    /// The bundled 1.25 host: the overlapped duplex pipe. Else two synchronous pipes.
    overlapped: bool,
}

/// The ConPTY of this process's console host ([`dll_search::load_conpty`]), resolved once.
fn api() -> io::Result<&'static Api> {
    static API: OnceLock<Result<Api, String>> = OnceLock::new();
    let host = dll_search::load_conpty()?;
    API.get_or_init(|| match host {
        ConsoleHost::Bundled(_) => bundled_api(),
        ConsoleHost::Inbox(_) => {
            use windows_sys::Win32::System::Console::{ClosePseudoConsole, CreatePseudoConsole, ResizePseudoConsole};
            Ok(Api { create: CreatePseudoConsole, resize: ResizePseudoConsole, close: ClosePseudoConsole, overlapped: false })
        }
    })
    .as_ref()
    .map_err(|e| io::Error::other(e.clone()))
}

fn bundled_api() -> Result<Api, String> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    let module = dll_search::bundled_conpty_module().ok_or("the bundled conpty.dll is not loaded")?;
    let get = |name: &str| {
        let z = format!("{name}\0");
        // SAFETY: `module` stays loaded for the life of the process; the name is NUL-terminated.
        unsafe { GetProcAddress(module, z.as_ptr()) }.ok_or_else(|| format!("the bundled conpty.dll has no {name}"))
    };
    // SAFETY: the bundle is the verified 1.25 build (build.rs checks its hash), whose exports have
    // these signatures (microsoft/terminal src/inc/conpty-static.h).
    unsafe {
        Ok(Api {
            create: std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateFn>(get("ConptyCreatePseudoConsole")?),
            resize: std::mem::transmute::<unsafe extern "system" fn() -> isize, ResizeFn>(get("ConptyResizePseudoConsole")?),
            close: std::mem::transmute::<unsafe extern "system" fn() -> isize, CloseFn>(get("ConptyClosePseudoConsole")?),
            overlapped: true,
        })
    }
}

fn last_error() -> io::Error {
    io::Error::last_os_error()
}

fn hresult(what: &str, hr: i32) -> io::Result<()> {
    if hr >= 0 { Ok(()) } else { Err(io::Error::other(format!("{what} failed: HRESULT {:#010x}", hr as u32))) }
}

/// Our end of a console's pipe: shared by the reader and the writer when it is the duplex pipe.
struct PipeHandle {
    handle: OwnedHandle,
    overlapped: bool,
}

/// A manual-reset event for one thread's overlapped operations.
struct Event(OwnedHandle);

impl Event {
    fn new() -> io::Result<Self> {
        use windows_sys::Win32::System::Threading::CreateEventW;
        // SAFETY: an unnamed manual-reset event, initially unset, not inheritable.
        let h = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if h.is_null() { Err(last_error()) } else { Ok(Self(unsafe { OwnedHandle::from_raw_handle(h) })) }
    }
}

impl PipeHandle {
    fn raw(&self) -> HANDLE {
        self.handle.as_raw_handle()
    }

    /// One ReadFile or WriteFile, waited for. `event` is the calling thread's own (overlapped only).
    fn io(&self, event: Option<&Event>, op: impl FnOnce(HANDLE, *mut windows_sys::Win32::System::IO::OVERLAPPED, *mut u32) -> i32) -> io::Result<usize> {
        use windows_sys::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};
        let mut done = 0u32;
        match event {
            None => {
                if op(self.raw(), std::ptr::null_mut(), &mut done) == 0 {
                    return Err(last_error());
                }
                Ok(done as usize)
            }
            Some(event) => {
                // SAFETY: an all-zero OVERLAPPED is valid; it lives on this stack frame until the
                // operation is complete (GetOverlappedResult waits for it).
                let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
                ov.hEvent = event.0.as_raw_handle();
                if op(self.raw(), &mut ov, std::ptr::null_mut()) == 0 {
                    let e = last_error();
                    if e.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                        return Err(e);
                    }
                }
                // SAFETY: `ov` is the operation just started on this handle; TRUE waits for it.
                if unsafe { GetOverlappedResult(self.raw(), &ov, &mut done, 1) } == 0 {
                    return Err(last_error());
                }
                Ok(done as usize)
            }
        }
    }
}

/// Reads the console's output.
pub struct Reader {
    pipe: Arc<PipeHandle>,
    event: Option<Event>,
}

impl Reader {
    /// Reads what the pipe holds, up to `buf.len()`, waiting for at least one byte. 0 at the end
    /// (the console host has gone).
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        use windows_sys::Win32::Storage::FileSystem::ReadFile;
        let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        let ptr = buf.as_mut_ptr();
        // SAFETY: `buf` outlives the call, which waits for the read to complete.
        match self.pipe.io(self.event.as_ref(), |h, ov, n| unsafe { ReadFile(h, ptr, len, n, ov) }) {
            Err(e) if e.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) => Ok(0),
            r => r,
        }
    }

    /// Something that can end a read blocked in another thread.
    pub fn canceller(&self) -> Canceller {
        Canceller(Arc::clone(&self.pipe))
    }
}

/// Ends the reads pending on a console's pipe (`CancelIoEx`), so a reader blocked on a console
/// host that never closes its end returns. Only the overlapped pipe can be cancelled this way.
pub struct Canceller(Arc<PipeHandle>);

impl Canceller {
    pub fn cancel(&self) {
        if self.0.overlapped {
            // SAFETY: a valid handle; NULL cancels every operation this process has pending on it.
            unsafe { windows_sys::Win32::System::IO::CancelIoEx(self.0.raw(), std::ptr::null()) };
        }
    }
}

/// Writes the console's input.
pub struct Writer {
    pipe: Arc<PipeHandle>,
    event: Option<Event>,
}

impl Writer {
    pub fn write_all(&mut self, mut data: &[u8]) -> io::Result<()> {
        use windows_sys::Win32::Storage::FileSystem::WriteFile;
        while !data.is_empty() {
            let len = u32::try_from(data.len()).unwrap_or(u32::MAX);
            let ptr = data.as_ptr();
            // SAFETY: `data` outlives the call, which waits for the write to complete.
            let n = self.pipe.io(self.event.as_ref(), |h, ov, n| unsafe { WriteFile(h, ptr, len, n, ov) })?;
            if n == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            data = &data[n..];
        }
        Ok(())
    }
}

/// The pipe(s) for one console: our ends, and the console host's (closed once the host has them).
struct Pipes {
    reader: Arc<PipeHandle>,
    writer: Arc<PipeHandle>,
    host_input: OwnedHandle,
    host_output: Option<OwnedHandle>,
}

/// The unnamed overlapped duplex pipe of WT 1.25 (`Utils::CreateOverlappedPipe`).
fn overlapped_duplex_pipe(quota: u32) -> io::Result<Pipes> {
    let (server, client) = nt_pipe::duplex(quota)?;
    let ours = Arc::new(PipeHandle { handle: server, overlapped: true });
    Ok(Pipes { reader: Arc::clone(&ours), writer: ours, host_input: client, host_output: None })
}

/// Two synchronous anonymous pipes (the inbox conhost's).
fn synchronous_pipes(quota: u32) -> io::Result<Pipes> {
    use windows_sys::Win32::System::Pipes::CreatePipe;
    let pipe = || -> io::Result<(OwnedHandle, OwnedHandle)> {
        let (mut r, mut w): (HANDLE, HANDLE) = (INVALID_HANDLE_VALUE, INVALID_HANDLE_VALUE);
        // SAFETY: out pointers to locals; no security attributes, so neither end is inheritable.
        if unsafe { CreatePipe(&mut r, &mut w, std::ptr::null(), quota) } == 0 {
            return Err(last_error());
        }
        // SAFETY: both handles were just created and are owned by nothing else.
        Ok(unsafe { (OwnedHandle::from_raw_handle(r), OwnedHandle::from_raw_handle(w)) })
    };
    let (in_read, in_write) = pipe()?;
    let (out_read, out_write) = pipe()?;
    Ok(Pipes {
        reader: Arc::new(PipeHandle { handle: out_read, overlapped: false }),
        writer: Arc::new(PipeHandle { handle: in_write, overlapped: false }),
        host_input: in_read,
        host_output: Some(out_write),
    })
}

/// A pseudoconsole. Dropping it calls ClosePseudoConsole: the console sends its programs
/// CTRL_CLOSE_EVENT and ends once they have gone. (The bundled ConPTY returns at once; the inbox
/// one can wait until the host has exited, which may need its last output read.)
pub struct PseudoConsole {
    hpc: HPCON,
    api: &'static Api,
    flags: u32,
}

// SAFETY: an HPCON is a handle to a heap block that ConPTY's functions use from any thread.
unsafe impl Send for PseudoConsole {}
// SAFETY: as above; resize and close take no lock of ours, and ConPTY serializes them itself.
unsafe impl Sync for PseudoConsole {}

impl Drop for PseudoConsole {
    fn drop(&mut self) {
        // SAFETY: `hpc` came from this API's create and is closed exactly once.
        unsafe { (self.api.close)(self.hpc) };
    }
}

fn coord(cols: u16, rows: u16) -> COORD {
    COORD { X: i16::try_from(cols).unwrap_or(i16::MAX), Y: i16::try_from(rows).unwrap_or(i16::MAX) }
}

impl PseudoConsole {
    /// A pseudoconsole of `cols` x `rows` with `flags` ([`session_flags`]), under this process's
    /// console host, and our ends of its pipe(s).
    pub fn open(cols: u16, rows: u16, flags: u32) -> io::Result<(Self, Reader, Writer)> {
        let api = api()?;
        let pipes = if api.overlapped { overlapped_duplex_pipe(PIPE_QUOTA)? } else { synchronous_pipes(PIPE_QUOTA)? };
        let host_output = pipes.host_output.as_ref().unwrap_or(&pipes.host_input);
        let mut hpc: HPCON = 0;
        // SAFETY: valid pipe handles (ConPTY duplicates them); `hpc` is an out pointer.
        let hr = unsafe { (api.create)(coord(cols, rows), pipes.host_input.as_raw_handle(), host_output.as_raw_handle(), flags, &mut hpc) };
        hresult("CreatePseudoConsole", hr)?;
        // The host's ends are closed here (`pipes` goes): the console host has its own copies.
        let console = Self { hpc, api, flags };
        let event = |p: &PipeHandle| if p.overlapped { Event::new().map(Some) } else { Ok(None) };
        let reader = Reader { event: event(&pipes.reader)?, pipe: Arc::clone(&pipes.reader) };
        let writer = Writer { event: event(&pipes.writer)?, pipe: Arc::clone(&pipes.writer) };
        Ok((console, reader, writer))
    }

    /// The flags it was created with.
    pub fn flags(&self) -> u32 {
        self.flags
    }

    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        // SAFETY: a live pseudoconsole of this API.
        hresult("ResizePseudoConsole", unsafe { (self.api.resize)(self.hpc, coord(cols, rows)) })
    }

    /// Starts `cmd` attached to this console. Returns the process handle (the thread's is closed).
    pub fn spawn(&self, cmd: &Command) -> io::Result<OwnedHandle> {
        use windows_sys::Win32::System::Threading::{
            CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
            InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
            STARTUPINFOEXW, UpdateProcThreadAttribute,
        };
        let (exe, mut cmdline) = cmd.command_line()?;
        let mut env = cmd.environment_block();
        let cwd = cmd.current_directory();

        let mut size = 0usize;
        // SAFETY: a size query; it fails by design (ERROR_INSUFFICIENT_BUFFER) and fills `size`.
        unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size) };
        // `usize`s, so the list is pointer-aligned.
        let mut list = vec![0usize; size.div_ceil(size_of::<usize>()).max(1)];
        let attrs = list.as_mut_ptr().cast::<c_void>();
        // SAFETY: `attrs` points to at least `size` writable bytes.
        if unsafe { InitializeProcThreadAttributeList(attrs, 1, 0, &mut size) } == 0 {
            return Err(last_error());
        }
        struct Delete(*mut c_void);
        impl Drop for Delete {
            fn drop(&mut self) {
                // SAFETY: an initialized attribute list, deleted once.
                unsafe { DeleteProcThreadAttributeList(self.0) };
            }
        }
        let _delete = Delete(attrs);
        // SAFETY: the attribute's value is the HPCON itself (not a pointer to it), as ConPTY's
        // documentation and WT pass it; it stays valid for the CreateProcessW below.
        let ok = unsafe {
            UpdateProcThreadAttribute(
                attrs,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                self.hpc as *const c_void,
                size_of::<HPCON>(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if ok == 0 {
            return Err(last_error());
        }

        // SAFETY: all-zero is a valid STARTUPINFOEXW / PROCESS_INFORMATION.
        let mut si: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        // Explicitly invalid standard handles: otherwise a child can end up with the supervisor's
        // own redirected stdio (its log file) instead of the console (portable-pty's reason too).
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        si.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
        si.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
        si.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
        si.lpAttributeList = attrs;
        let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: NUL-terminated strings and a double-NUL-terminated UTF-16 environment block,
        // all alive for the call; `bInheritHandles` FALSE.
        let ok = unsafe {
            CreateProcessW(
                exe.as_ptr(),
                cmdline.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                env.as_mut_ptr().cast::<c_void>(),
                cwd.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
                &si.StartupInfo,
                &mut pi,
            )
        };
        // The block may hold a profile's key (the adapters plan, AP9): zeroed as soon as Windows
        // has copied it into the child, whether the call worked or not.
        zero_block(&mut env);
        if ok == 0 {
            let e = last_error();
            return Err(io::Error::new(e.kind(), format!("CreateProcessW {:?}: {e}", OsString::from_wide_lossy(&cmdline))));
        }
        // SAFETY: both handles are new and ours; the thread's is not needed.
        unsafe {
            drop(OwnedHandle::from_raw_handle(pi.hThread));
            Ok(OwnedHandle::from_raw_handle(pi.hProcess))
        }
    }
}

/// How many environment blocks [`zero_block`] has zeroed (a test hook: P12, "the environment block
/// zeroed after spawn").
#[doc(hidden)]
pub static BLOCKS_ZEROED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Zeroes an environment block in place (volatile, so it is not optimized out) and counts it once
/// it reads all zero.
fn zero_block(block: &mut [u16]) {
    for c in block.iter_mut() {
        // SAFETY: a plain write through a valid reference.
        unsafe { std::ptr::write_volatile(c, 0) };
    }
    if block.iter().all(|&c| c == 0) {
        BLOCKS_ZEROED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

trait FromWideLossy {
    fn from_wide_lossy(w: &[u16]) -> OsString;
}

impl FromWideLossy for OsString {
    fn from_wide_lossy(w: &[u16]) -> OsString {
        use std::os::windows::ffi::OsStringExt;
        OsString::from_wide(w.strip_suffix(&[0]).unwrap_or(w))
    }
}

/// A program to start in a pseudoconsole: portable-pty 0.9's `CommandBuilder`, as far as Kaava
/// used it, with the same command line, environment block and directory.
#[derive(Clone, Debug)]
pub struct Command {
    argv: Vec<OsString>,
    /// By lowercase name (Windows' names are case-insensitive): (name as last set, value). The
    /// block is written in this order.
    env: BTreeMap<OsString, (OsString, OsString)>,
    cwd: Option<OsString>,
}

/// The map key of an environment variable's name: lowercase, as portable-pty keyed it.
fn env_key(name: &OsStr) -> OsString {
    match name.to_str() {
        Some(s) => s.to_lowercase().into(),
        None => name.to_owned(),
    }
}

/// A command's environment may hold a profile's key: its values are zeroed when it goes.
impl Drop for Command {
    fn drop(&mut self) {
        let mut values: Vec<(OsString, OsString)> = std::mem::take(&mut self.env).into_values().collect();
        crate::environment::zero_env(&mut values);
    }
}

impl Command {
    /// `program`, with this process's environment (the caller may clear it).
    pub fn new(program: impl AsRef<OsStr>) -> Self {
        let mut cmd = Self { argv: vec![program.as_ref().to_owned()], env: BTreeMap::new(), cwd: None };
        for (k, v) in std::env::vars_os() {
            cmd.env(k, v);
        }
        cmd
    }

    pub fn arg(&mut self, arg: impl AsRef<OsStr>) -> &mut Self {
        self.argv.push(arg.as_ref().to_owned());
        self
    }

    pub fn env(&mut self, name: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> &mut Self {
        let name = name.as_ref();
        self.env.insert(env_key(name), (name.to_owned(), value.as_ref().to_owned()));
        self
    }

    pub fn env_clear(&mut self) -> &mut Self {
        self.env.clear();
        self
    }

    pub fn cwd(&mut self, dir: impl AsRef<OsStr>) -> &mut Self {
        self.cwd = Some(dir.as_ref().to_owned());
        self
    }

    fn get_env(&self, name: &str) -> Option<&OsStr> {
        self.env.get(&env_key(OsStr::new(name))).map(|(_, v)| v.as_os_str())
    }

    /// The program as found on the command's own PATH: each directory joined with the name as
    /// given, then with each PATHEXT extension in its place; the name unchanged if none exists.
    /// (An absolute name is found at once: joining it to a directory gives itself.)
    fn search_path(&self, exe: &OsStr) -> OsString {
        if let Some(path) = self.get_env("PATH") {
            let extensions = self.get_env("PATHEXT").unwrap_or(OsStr::new(".EXE"));
            for dir in std::env::split_paths(path) {
                let candidate = dir.join(exe);
                if candidate.exists() {
                    return candidate.into_os_string();
                }
                for ext in std::env::split_paths(extensions) {
                    // Replaces any extension the name already has, as portable-pty did.
                    let Some(ext) = ext.to_str().and_then(|e| e.strip_prefix('.')) else { continue };
                    let candidate = dir.join(exe).with_extension(ext);
                    if candidate.exists() {
                        return candidate.into_os_string();
                    }
                }
            }
        }
        exe.to_owned()
    }

    /// (`lpApplicationName`, `lpCommandLine`), both NUL-terminated UTF-16.
    fn command_line(&self) -> io::Result<(Vec<u16>, Vec<u16>)> {
        let exe = self.search_path(&self.argv[0]);
        let mut cmdline = Vec::new();
        append_quoted(&exe, &mut cmdline);
        for arg in &self.argv[1..] {
            if arg.encode_wide().any(|c| c == 0) {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("a NUL in the argument {arg:?}")));
            }
            cmdline.push(u16::from(b' '));
            append_quoted(arg, &mut cmdline);
        }
        cmdline.push(0);
        Ok((exe.encode_wide().chain([0]).collect(), cmdline))
    }

    /// `NAME=value\0` for each variable, then a final `\0`.
    fn environment_block(&self) -> Vec<u16> {
        let mut block = Vec::new();
        for (name, value) in self.env.values() {
            block.extend(name.encode_wide());
            block.push(u16::from(b'='));
            block.extend(value.encode_wide());
            block.push(0);
        }
        if block.is_empty() {
            block.push(0);
        }
        block.push(0);
        block
    }

    /// The directory if it is one, else the command's USERPROFILE if that is one, else none (the
    /// supervisor's own). A relative one is taken from the supervisor's directory.
    fn current_directory(&self) -> Option<Vec<u16>> {
        let is_dir = |p: &&OsStr| Path::new(p).is_dir();
        let dir = self.cwd.as_deref().filter(is_dir).or_else(|| self.get_env("USERPROFILE").filter(is_dir))?;
        let dir = match std::env::current_dir() {
            Ok(here) if Path::new(dir).is_relative() => here.join(dir).into_os_string(),
            _ => dir.to_owned(),
        };
        Some(dir.encode_wide().chain([0]).collect())
    }
}

/// Appends `arg` quoted as the MSVC runtime parses it (`ArgvQuote`): unquoted if it has no
/// space, tab, newline, vertical tab or quote and is not empty; else in quotes, with the
/// backslashes before a quote or the end doubled and each quote escaped.
fn append_quoted(arg: &OsStr, cmdline: &mut Vec<u16>) {
    let wide: Vec<u16> = arg.encode_wide().collect();
    let needs = |c: &u16| b" \t\n\x0b\"".iter().any(|&s| *c == u16::from(s));
    if !wide.is_empty() && !wide.iter().any(needs) {
        cmdline.extend_from_slice(&wide);
        return;
    }
    let (quote, backslash) = (u16::from(b'"'), u16::from(b'\\'));
    cmdline.push(quote);
    let mut i = 0;
    while i < wide.len() {
        let mut backslashes = 0;
        while i < wide.len() && wide[i] == backslash {
            i += 1;
            backslashes += 1;
        }
        if i == wide.len() {
            cmdline.extend(std::iter::repeat_n(backslash, backslashes * 2));
            break;
        } else if wide[i] == quote {
            cmdline.extend(std::iter::repeat_n(backslash, backslashes * 2 + 1));
        } else {
            cmdline.extend(std::iter::repeat_n(backslash, backslashes));
        }
        cmdline.push(wide[i]);
        i += 1;
    }
    cmdline.push(quote);
}

/// The pipe driver's unnamed pipes (`NtCreateNamedPipeFile` with an empty name), as WT 1.25's
/// `Utils::CreateOverlappedPipe` makes them. ntdll exports these; they are declared here because
/// windows-sys has no `NtCreateNamedPipeFile`.
mod nt_pipe {
    use std::{
        ffi::c_void,
        io,
        os::windows::io::{FromRawHandle, OwnedHandle},
        sync::OnceLock,
    };

    use windows_sys::Win32::Foundation::HANDLE;

    #[repr(C)]
    struct UnicodeString {
        length: u16,
        maximum_length: u16,
        buffer: *const u16,
    }

    #[repr(C)]
    struct ObjectAttributes {
        length: u32,
        root_directory: HANDLE,
        object_name: *const UnicodeString,
        attributes: u32,
        security_descriptor: *const c_void,
        security_quality_of_service: *const c_void,
    }

    #[repr(C)]
    struct IoStatusBlock {
        status: usize,
        information: usize,
    }

    #[link(name = "ntdll", kind = "raw-dylib")]
    unsafe extern "system" {
        fn NtCreateFile(
            file: *mut HANDLE,
            access: u32,
            attributes: *const ObjectAttributes,
            io: *mut IoStatusBlock,
            allocation: *const i64,
            file_attributes: u32,
            share: u32,
            disposition: u32,
            options: u32,
            ea: *const c_void,
            ea_length: u32,
        ) -> i32;
        fn NtCreateNamedPipeFile(
            file: *mut HANDLE,
            access: u32,
            attributes: *const ObjectAttributes,
            io: *mut IoStatusBlock,
            share: u32,
            disposition: u32,
            options: u32,
            pipe_type: u32,
            read_mode: u32,
            completion_mode: u32,
            max_instances: u32,
            inbound_quota: u32,
            outbound_quota: u32,
            default_timeout: *const i64,
        ) -> i32;
        fn RtlNtStatusToDosError(status: i32) -> u32;
    }

    const SYNCHRONIZE: u32 = 0x0010_0000;
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_SHARE_READ: u32 = 0x1;
    const FILE_SHARE_WRITE: u32 = 0x2;
    const FILE_OPEN: u32 = 1;
    const FILE_CREATE: u32 = 2;
    const FILE_SYNCHRONOUS_IO_NONALERT: u32 = 0x20;
    const FILE_NON_DIRECTORY_FILE: u32 = 0x40;
    const OBJ_CASE_INSENSITIVE: u32 = 0x40;
    const FILE_PIPE_BYTE_STREAM_TYPE: u32 = 0;
    const FILE_PIPE_BYTE_STREAM_MODE: u32 = 0;
    const FILE_PIPE_QUEUE_OPERATION: u32 = 0;

    fn check(what: &str, status: i32) -> io::Result<()> {
        if status >= 0 {
            return Ok(());
        }
        // SAFETY: a pure conversion.
        let code = unsafe { RtlNtStatusToDosError(status) };
        let e = io::Error::from_raw_os_error(code as i32);
        Err(io::Error::new(e.kind(), format!("{what}: NTSTATUS {:#010x} ({e})", status as u32)))
    }

    fn attributes(root: HANDLE, name: &UnicodeString) -> ObjectAttributes {
        ObjectAttributes {
            length: size_of::<ObjectAttributes>() as u32,
            root_directory: root,
            object_name: name,
            // No OBJ_INHERIT: neither end is inheritable.
            attributes: OBJ_CASE_INSENSITIVE,
            security_descriptor: std::ptr::null(),
            security_quality_of_service: std::ptr::null(),
        }
    }

    /// `\Device\NamedPipe\`, opened once and kept (WT caches it the same way).
    fn pipe_directory() -> io::Result<HANDLE> {
        static DIR: OnceLock<Result<usize, i32>> = OnceLock::new();
        let dir = DIR.get_or_init(|| {
            let path: Vec<u16> = r"\Device\NamedPipe\".encode_utf16().collect();
            let name = UnicodeString { length: (path.len() * 2) as u16, maximum_length: (path.len() * 2) as u16, buffer: path.as_ptr() };
            let attrs = attributes(std::ptr::null_mut(), &name);
            let mut h: HANDLE = std::ptr::null_mut();
            let mut iosb = IoStatusBlock { status: 0, information: 0 };
            // SAFETY: valid pointers to locals for the call.
            let status = unsafe {
                NtCreateFile(
                    &mut h,
                    SYNCHRONIZE | GENERIC_READ,
                    &attrs,
                    &mut iosb,
                    std::ptr::null(),
                    0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    FILE_OPEN,
                    FILE_SYNCHRONOUS_IO_NONALERT,
                    std::ptr::null(),
                    0,
                )
            };
            if status >= 0 { Ok(h as usize) } else { Err(status) }
        });
        match *dir {
            Ok(h) => Ok(h as HANDLE),
            Err(status) => check("open \\Device\\NamedPipe\\", status).map(|()| std::ptr::null_mut()),
        }
    }

    /// (server, client) of a new unnamed overlapped byte-stream pipe, both read and write, with
    /// `quota` bytes each way.
    pub fn duplex(quota: u32) -> io::Result<(OwnedHandle, OwnedHandle)> {
        let empty = UnicodeString { length: 0, maximum_length: 0, buffer: std::ptr::null() };
        let access = SYNCHRONIZE | GENERIC_READ | GENERIC_WRITE;
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let timeout: i64 = -10_000_000; // 1 s, relative (only WaitNamedPipe uses it)
        let mut iosb = IoStatusBlock { status: 0, information: 0 };

        let mut server: HANDLE = std::ptr::null_mut();
        let attrs = attributes(pipe_directory()?, &empty);
        // SAFETY: valid pointers to locals; options 0 is an overlapped (asynchronous) handle.
        let status = unsafe {
            NtCreateNamedPipeFile(
                &mut server,
                access,
                &attrs,
                &mut iosb,
                share,
                FILE_CREATE,
                0,
                FILE_PIPE_BYTE_STREAM_TYPE,
                FILE_PIPE_BYTE_STREAM_MODE,
                FILE_PIPE_QUEUE_OPERATION,
                1,
                quota,
                quota,
                &timeout,
            )
        };
        check("NtCreateNamedPipeFile", status)?;
        // SAFETY: just created, owned by nothing else.
        let server = unsafe { OwnedHandle::from_raw_handle(server) };

        let mut client: HANDLE = std::ptr::null_mut();
        let attrs = attributes(std::os::windows::io::AsRawHandle::as_raw_handle(&server), &empty);
        // SAFETY: as above; opening the empty name relative to the server opens its client end.
        let status = unsafe {
            NtCreateFile(
                &mut client,
                access,
                &attrs,
                &mut iosb,
                std::ptr::null(),
                0,
                share,
                FILE_OPEN,
                FILE_NON_DIRECTORY_FILE,
                std::ptr::null(),
                0,
            )
        };
        check("open the pipe's client end", status)?;
        // SAFETY: just created, owned by nothing else.
        Ok((server, unsafe { OwnedHandle::from_raw_handle(client) }))
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::ffi::OsStringExt;

    fn quoted(arg: &str) -> String {
        let mut v = Vec::new();
        append_quoted(OsStr::new(arg), &mut v);
        String::from_utf16(&v).unwrap()
    }

    /// The MSVC rules (and portable-pty's output for each, which this must reproduce).
    #[test]
    fn arguments_are_quoted_as_the_msvc_runtime_parses_them() {
        assert_eq!(quoted("plain"), "plain");
        assert_eq!(quoted(r"C:\no\spaces\"), r"C:\no\spaces\");
        assert_eq!(quoted(""), r#""""#);
        assert_eq!(quoted("two words"), r#""two words""#);
        assert_eq!(quoted("tab\there"), "\"tab\there\"");
        assert_eq!(quoted("vt\x0bhere"), "\"vt\x0bhere\"");
        assert_eq!(quoted("nl\nhere"), "\"nl\nhere\"");
        assert_eq!(quoted(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(quoted(r"C:\Program Files\"), r#""C:\Program Files\\""#);
        assert_eq!(quoted(r#"a\"b"#), r#""a\\\"b""#);
        assert_eq!(quoted(r#"a\\b c"#), r#""a\\b c""#);
        assert_eq!(quoted("for /L %i in (1,1,2) do @echo x-%i"), r#""for /L %i in (1,1,2) do @echo x-%i""#);
    }

    #[test]
    fn the_command_line_is_the_found_program_then_each_argument() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("prog.exe");
        std::fs::write(&exe, b"").unwrap();
        let mut cmd = Command::new("prog");
        cmd.env_clear().env("Path", dir.path()).env("PATHEXT", ".COM;.EXE");
        cmd.arg("a b").arg("c");
        let (app, line) = cmd.command_line().unwrap();
        let app = OsString::from_wide(&app[..app.len() - 1]);
        // The PATHEXT entry replaces the extension as spelled there (the file system ignores case).
        let found = dir.path().join("prog.EXE");
        assert_eq!(Path::new(&app), found);
        assert_eq!(String::from_utf16(&line).unwrap(), format!("{} \"a b\" c\0", found.display()));
        // A name found as given comes first.
        let mut exact = Command::new("prog.exe");
        exact.env_clear().env("PATH", dir.path());
        assert_eq!(String::from_utf16(&exact.command_line().unwrap().1).unwrap(), format!("{}\0", exe.display()));
        // Not on PATH: the name as given.
        let mut other = Command::new("missing.exe");
        other.env_clear().env("PATH", dir.path());
        assert_eq!(String::from_utf16(&other.command_line().unwrap().1).unwrap(), "missing.exe\0");
        // An argument with a NUL in it is refused.
        let mut bad = Command::new("prog");
        bad.arg("a\0b");
        assert!(bad.command_line().is_err());
    }

    /// Windows' environment block: sorted case-insensitively, one entry per name whatever its
    /// case (the last set wins, with its spelling), double-NUL-terminated.
    #[test]
    fn the_environment_block_is_sorted_without_case_and_the_last_setting_wins() {
        let mut cmd = Command::new("x");
        cmd.env_clear().env("b", "1").env("A", "2").env("=C:", r"C:\w").env("TERM_program", "old").env("TERM_PROGRAM", "kaava");
        let block = cmd.environment_block();
        let text = String::from_utf16(&block).unwrap();
        assert_eq!(text, "=C:=C:\\w\0A=2\0b=1\0TERM_PROGRAM=kaava\0\0");
        assert_eq!(Command::new("x").env_clear().environment_block(), vec![0, 0]);
    }

    #[test]
    fn the_directory_falls_back_to_userprofile_then_to_none() {
        let dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let mut cmd = Command::new("x");
        cmd.env_clear().env("USERPROFILE", home.path()).cwd(dir.path());
        assert_eq!(cmd.current_directory(), Some(wide(dir.path())));
        cmd.cwd(dir.path().join("missing"));
        assert_eq!(cmd.current_directory(), Some(wide(home.path())));
        cmd.env_clear();
        assert_eq!(cmd.current_directory(), None);
    }

    /// WT 1.25's flags with Kaava's glyph width: inherit-cursor only for a restored session, never the
    /// two bits 1.25 dropped; the inbox host keeps the flags it was made for, and never 0x8.
    #[test]
    fn sessions_get_windows_terminals_flags() {
        let bundled = ConsoleHost::Bundled("x".into());
        assert_eq!(session_flags(&bundled, false), 0x10, "a new session: wcswidth only");
        assert_eq!(session_flags(&bundled, true), 0x11, "a restored session: inherit the cursor, wcswidth");
        assert_eq!(session_flags(&bundled, false) & (RESIZE_QUIRK | WIN32_INPUT_MODE), 0);
        let inbox = ConsoleHost::Inbox("x".into());
        assert_eq!(session_flags(&inbox, false), 0x7);
        assert_eq!(session_flags(&inbox, true), 0x7);
    }

    #[test]
    fn the_duplex_pipe_carries_bytes_both_ways_and_ends_when_the_client_goes() {
        let pipes = overlapped_duplex_pipe(PIPE_QUOTA).unwrap();
        let client = Arc::new(PipeHandle { handle: pipes.host_input, overlapped: true });
        let mut ours_r = Reader { pipe: Arc::clone(&pipes.reader), event: Some(Event::new().unwrap()) };
        let mut ours_w = Writer { pipe: Arc::clone(&pipes.writer), event: Some(Event::new().unwrap()) };
        let mut theirs_r = Reader { pipe: Arc::clone(&client), event: Some(Event::new().unwrap()) };
        let mut theirs_w = Writer { pipe: Arc::clone(&client), event: Some(Event::new().unwrap()) };
        // More than the quota in one write: it completes once the other side has read it all.
        let big = vec![b'x'; 3 * PIPE_QUOTA as usize];
        let writer = std::thread::spawn(move || {
            theirs_w.write_all(&big).unwrap();
            theirs_w
        });
        let mut got = 0;
        let mut buf = vec![0u8; 64 * 1024];
        while got < 3 * PIPE_QUOTA as usize {
            got += ours_r.read(&mut buf).unwrap();
        }
        drop(writer.join().unwrap());
        ours_w.write_all(b"in").unwrap();
        let n = theirs_r.read(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"in");
        drop((theirs_r, client));
        assert_eq!(ours_r.read(&mut buf).unwrap(), 0, "no end of stream once the client end is gone");
    }

    /// A read blocked on a pipe nobody writes returns once cancelled.
    #[test]
    fn a_blocked_read_can_be_cancelled() {
        let pipes = overlapped_duplex_pipe(PIPE_QUOTA).unwrap();
        let mut r = Reader { pipe: Arc::clone(&pipes.reader), event: Some(Event::new().unwrap()) };
        let cancel = r.canceller();
        let t = std::thread::spawn(move || r.read(&mut [0u8; 16]));
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(!t.is_finished());
        cancel.cancel();
        assert!(t.join().unwrap().is_err(), "a cancelled read reported data");
        drop(pipes.host_input);
    }
}
