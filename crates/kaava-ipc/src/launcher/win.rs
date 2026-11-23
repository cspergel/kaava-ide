//! Starts the supervisor so that it inherits *only* its three stdio handles.
//!
//! std's `Command` calls `CreateProcessW` with `bInheritHandles = TRUE` and no allow-list, so the
//! child gets every inheritable handle the launcher holds — including the launcher's own
//! stdout/stderr pipes, which then stay open for as long as the supervisor lives (hanging
//! `launcher | cat`, CI log readers, `tauri dev`). `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` restricts
//! inheritance to the handles we name.

use std::{
    ffi::{OsStr, OsString},
    fs::{File, OpenOptions},
    io::{self, Write},
    mem,
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
    path::Path,
    ptr,
};

use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0},
    System::Threading::{
        CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT,
        CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, GetProcessId,
        InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION,
        STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
    },
};

/// The started supervisor's process handle (the thread handle is closed immediately).
pub struct Process(HANDLE);

impl Process {
    /// `Some` once the process has exited.
    pub fn exit_code(&mut self) -> Option<u32> {
        let mut code = 0;
        // SAFETY: self.0 is a process handle we own until drop.
        let exited =
            unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 && GetExitCodeProcess(self.0, &mut code) != 0 };
        exited.then_some(code)
    }

    pub fn pid(&self) -> u32 {
        // SAFETY: self.0 is a process handle we own until drop.
        unsafe { GetProcessId(self.0) }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: we own the handle and close it exactly once.
        unsafe { CloseHandle(self.0) };
    }
}

pub fn spawn_detached(exe: &Path, state_dir: &Path, mut log: File) -> io::Result<Process> {
    let stdin = File::open("NUL")?;
    let stdout = OpenOptions::new().write(true).open("NUL")?;
    let stdio = [stdin.as_raw_handle(), stdout.as_raw_handle(), log.as_raw_handle()];
    for h in stdio {
        // Only inheritable handles may appear in the handle list. These are ours alone and are
        // closed when this function returns.
        // SAFETY: h is a valid handle owned by a File that outlives this call.
        if unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    let attrs = HandleList::new(&stdio)?;
    let flags = CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT;

    // Breakaway lets the supervisor outlive a parent job (e.g. a terminal that kills its job on
    // close). It fails with ACCESS_DENIED when the job forbids breakaway; retry without it.
    match create(exe, state_dir, &stdio, &attrs, flags | CREATE_BREAKAWAY_FROM_JOB) {
        Ok(p) => Ok(p),
        Err(breakaway_err) => {
            let p = create(exe, state_dir, &stdio, &attrs, flags)?;
            let _ = writeln!(
                log,
                "[kaava launcher] CREATE_BREAKAWAY_FROM_JOB failed ({breakaway_err}); \
                 supervisor started inside the launcher's job"
            );
            Ok(p)
        }
    }
}

fn create(exe: &Path, state_dir: &Path, stdio: &[HANDLE; 3], attrs: &HandleList, flags: u32) -> io::Result<Process> {
    let exe = std::path::absolute(exe)?;
    let app = wide(exe.as_os_str())?;
    let mut cmdline = command_line(&exe)?;
    let cwd = wide(state_dir.as_os_str())?;
    let env = env_block(state_dir)?;

    let mut si = STARTUPINFOEXW::default();
    si.StartupInfo.cb = mem::size_of::<STARTUPINFOEXW>() as u32;
    si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    [si.StartupInfo.hStdInput, si.StartupInfo.hStdOutput, si.StartupInfo.hStdError] = *stdio;
    si.lpAttributeList = attrs.as_ptr();
    let mut pi = PROCESS_INFORMATION::default();

    // SAFETY: every pointer refers to a live, NUL-terminated buffer or initialized struct that
    // outlives the call; `cmdline` is a writable buffer as CreateProcessW requires.
    let ok = unsafe {
        CreateProcessW(
            app.as_ptr(),
            cmdline.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            1, // inherit, but only what the handle list names
            flags,
            env.as_ptr().cast(),
            cwd.as_ptr(),
            &si.StartupInfo,
            &mut pi,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreateProcessW succeeded, so pi holds two handles we own.
    unsafe { CloseHandle(pi.hThread) };
    Ok(Process(pi.hProcess))
}

/// A `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` attribute list. Owns the handle array because the list
/// points into it rather than copying it.
struct HandleList {
    buf: Vec<usize>, // usize for alignment
    _handles: Box<[HANDLE]>,
}

impl HandleList {
    fn new(handles: &[HANDLE]) -> io::Result<Self> {
        let handles: Box<[HANDLE]> = handles.into();
        let mut size = 0;
        // SAFETY: a null list asks only for the required size (the call "fails" by design).
        unsafe { InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &mut size) };
        let mut buf = vec![0usize; size.div_ceil(mem::size_of::<usize>())];
        // SAFETY: buf is at least `size` bytes and suitably aligned.
        if unsafe { InitializeProcThreadAttributeList(buf.as_mut_ptr().cast(), 1, 0, &mut size) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let list = Self { buf, _handles: handles };
        // SAFETY: the list is initialized; the handle array lives as long as the list.
        let ok = unsafe {
            UpdateProcThreadAttribute(
                list.as_ptr(),
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                list._handles.as_ptr().cast(),
                mem::size_of_val(&*list._handles),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(list)
    }

    fn as_ptr(&self) -> *mut core::ffi::c_void {
        self.buf.as_ptr().cast_mut().cast()
    }
}

impl Drop for HandleList {
    fn drop(&mut self) {
        // SAFETY: the list was initialized in `new` (Self exists only after that succeeded).
        unsafe { DeleteProcThreadAttributeList(self.as_ptr()) };
    }
}

fn wide(s: &OsStr) -> io::Result<Vec<u16>> {
    let mut v: Vec<u16> = s.encode_wide().collect();
    if v.contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "path contains a NUL character"));
    }
    v.push(0);
    Ok(v)
}

/// `"<exe>"`: argv[0] quoted so a path with spaces stays one argument. The C runtime does not treat
/// backslashes in argv[0] as escapes, and `"` cannot occur in a Windows path, so this is exact.
fn command_line(exe: &Path) -> io::Result<Vec<u16>> {
    let path = wide(exe.as_os_str())?;
    if path.contains(&u16::from(b'"')) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "executable path contains '\"'"));
    }
    let mut line = vec![u16::from(b'"')];
    line.extend_from_slice(&path[..path.len() - 1]);
    line.extend([u16::from(b'"'), 0]);
    Ok(line)
}

/// The launcher's environment plus `KAAVA_STATE_DIR`, as a sorted UTF-16 environment block.
fn env_block(state_dir: &Path) -> io::Result<Vec<u16>> {
    const KEY: &str = "KAAVA_STATE_DIR";
    let mut vars: Vec<(OsString, OsString)> =
        std::env::vars_os().filter(|(k, _)| !k.eq_ignore_ascii_case(KEY)).collect();
    vars.push((KEY.into(), state_dir.into()));
    vars.sort_by_cached_key(|(k, _)| k.to_ascii_uppercase());
    let mut block = Vec::new();
    for (k, v) in vars {
        block.extend(k.encode_wide());
        block.push(u16::from(b'='));
        block.extend(wide(&v)?);
    }
    block.push(0);
    Ok(block)
}
