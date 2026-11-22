//! Sessions must never pick up a `conpty.dll` from PATH (DLL planting; native parity).
//!
//! portable-pty loads `conpty.dll` by bare name the first time a pseudoconsole is created, and
//! keeps whatever it got for the life of the process. So this is a test binary of its own: it must
//! start as a fresh process in which ConPTY has not been loaded yet. Keep it to this one test.

use std::{
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    time::Duration,
};

use kaava_ipc::Program;
use kaava_supervisor::{
    pty::SpawnSpec,
    session::{Event, SessionManager},
};
use windows_sys::Win32::{
    Foundation::FreeLibrary,
    System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW, GetProcAddress, LoadLibraryW},
};

const T: Duration = Duration::from_secs(30);
const MARKER: &str = "kaava-dll-search-marker";
const CONPTY_EXPORTS: [&str; 3] = ["ClosePseudoConsole", "CreatePseudoConsole", "ResizePseudoConsole"];

fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// Full path of the `conpty.dll` loaded in this process, if any.
fn loaded_conpty() -> Option<PathBuf> {
    // SAFETY: plain module queries with a NUL-terminated name and a correctly sized buffer.
    unsafe {
        let module = GetModuleHandleW(wide("conpty.dll").as_ptr());
        if module.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 32 * 1024];
        let len = GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) as usize;
        assert!(len > 0 && len < buf.len(), "GetModuleFileNameW failed");
        Some(PathBuf::from(OsString::from_wide(&buf[..len])))
    }
}

/// A minimal x64 DLL whose only content is an export table forwarding the three ConPTY functions
/// to kernel32 — no code, no imports. Loaded in place of the real conpty.dll, it works exactly like
/// the inbox ConPTY, so without the fix the session still runs and the module check is what fails.
fn decoy_conpty_dll() -> Vec<u8> {
    fn put16(b: &mut [u8], at: usize, v: u16) {
        b[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn put32(b: &mut [u8], at: usize, v: u32) {
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    const HEADERS: usize = 0x200; // = FileAlignment = PointerToRawData of the only section
    const RVA: u32 = 0x1000; // = SectionAlignment = VirtualAddress of the only section

    // Export section: directory, address table, name table, ordinal table, then the strings.
    // Names must be sorted (the loader binary-searches them); CONPTY_EXPORTS is.
    let n = CONPTY_EXPORTS.len();
    let (eat, names, ordinals) = (40, 40 + 4 * n, 40 + 8 * n);
    let mut edata = vec![0u8; 40 + 10 * n];
    fn string(edata: &mut Vec<u8>, s: &str) -> u32 {
        let rva = RVA + edata.len() as u32;
        edata.extend_from_slice(s.as_bytes());
        edata.push(0);
        rva
    }
    let dll_name = string(&mut edata, "conpty.dll");
    for (i, f) in CONPTY_EXPORTS.iter().enumerate() {
        let name = string(&mut edata, f);
        // An address inside the export directory marks a forwarder: "dll.function".
        let forward = string(&mut edata, &format!("kernel32.{f}"));
        put32(&mut edata, eat + 4 * i, forward);
        put32(&mut edata, names + 4 * i, name);
        put16(&mut edata, ordinals + 2 * i, i as u16);
    }
    put32(&mut edata, 12, dll_name);
    put32(&mut edata, 16, 1); // ordinal base
    put32(&mut edata, 20, n as u32); // functions
    put32(&mut edata, 24, n as u32); // names
    put32(&mut edata, 28, RVA + eat as u32);
    put32(&mut edata, 32, RVA + names as u32);
    put32(&mut edata, 36, RVA + ordinals as u32);
    let export_size = edata.len() as u32;
    let raw_size = export_size.next_multiple_of(HEADERS as u32);
    edata.resize(raw_size as usize, 0);

    let mut h = vec![0u8; HEADERS];
    h[0..2].copy_from_slice(b"MZ");
    put32(&mut h, 0x3C, 0x40); // e_lfanew
    h[0x40..0x44].copy_from_slice(b"PE\0\0");
    // COFF file header.
    put16(&mut h, 0x44, 0x8664); // AMD64
    put16(&mut h, 0x46, 1); // sections
    put16(&mut h, 0x54, 0xF0); // SizeOfOptionalHeader (PE32+, 16 data directories)
    put16(&mut h, 0x56, 0x2022); // EXECUTABLE_IMAGE | LARGE_ADDRESS_AWARE | DLL
    // PE32+ optional header.
    let o = 0x58;
    put16(&mut h, o, 0x20B);
    put32(&mut h, o + 8, raw_size); // SizeOfInitializedData
    h[o + 24..o + 32].copy_from_slice(&0x1_8000_0000u64.to_le_bytes()); // ImageBase
    put32(&mut h, o + 32, RVA); // SectionAlignment
    put32(&mut h, o + 36, HEADERS as u32); // FileAlignment
    put16(&mut h, o + 40, 6); // MajorOperatingSystemVersion
    put16(&mut h, o + 48, 6); // MajorSubsystemVersion
    put32(&mut h, o + 56, RVA + export_size.next_multiple_of(RVA)); // SizeOfImage
    put32(&mut h, o + 60, HEADERS as u32); // SizeOfHeaders
    put16(&mut h, o + 68, 2); // Subsystem: Windows GUI
    put16(&mut h, o + 70, 0x0160); // HIGH_ENTROPY_VA | DYNAMIC_BASE | NX_COMPAT
    for (at, v) in [(72, 0x10_0000u64), (80, 0x1000), (88, 0x10_0000), (96, 0x1000)] {
        h[o + at..o + at + 8].copy_from_slice(&v.to_le_bytes()); // stack/heap reserve/commit
    }
    put32(&mut h, o + 108, 16); // NumberOfRvaAndSizes
    put32(&mut h, o + 112, RVA); // export directory
    put32(&mut h, o + 116, export_size);
    // The one section header.
    let s = o + 0xF0;
    h[s..s + 6].copy_from_slice(b".edata");
    put32(&mut h, s + 8, export_size); // VirtualSize
    put32(&mut h, s + 12, RVA);
    put32(&mut h, s + 16, raw_size);
    put32(&mut h, s + 20, HEADERS as u32);
    put32(&mut h, s + 36, 0x4000_0040); // INITIALIZED_DATA | MEM_READ

    h.extend_from_slice(&edata);
    h
}

/// True if `dll` loads and exports every ConPTY function. Loading by full path never searches PATH.
fn is_loadable_conpty(dll: &Path) -> bool {
    // SAFETY: the module is a data-only DLL (no entry point) and is freed right after the lookups.
    unsafe {
        let module = LoadLibraryW(wide(dll).as_ptr());
        if module.is_null() {
            return false;
        }
        let all = CONPTY_EXPORTS.iter().all(|f| {
            let name = format!("{f}\0");
            GetProcAddress(module, name.as_ptr()).is_some()
        });
        FreeLibrary(module);
        all
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    a.as_os_str().to_string_lossy().eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
}

#[test]
fn sessions_never_load_conpty_dll_from_path() {
    let decoy_dir = tempfile::tempdir().unwrap();
    let decoy = decoy_dir.path().join("conpty.dll");
    std::fs::write(&decoy, decoy_conpty_dll()).unwrap();
    let mut dirs = vec![decoy_dir.path().to_path_buf()];
    dirs.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    // SAFETY: the only test in this binary, and nothing else has started threads yet.
    unsafe { std::env::set_var("PATH", std::env::join_paths(dirs).unwrap()) };
    assert_eq!(loaded_conpty(), None, "conpty.dll was loaded before any session started");

    let manager = SessionManager::new(1 << 20);
    let spec = SpawnSpec {
        program: "cmd.exe".into(),
        args: vec!["/c".into(), format!("echo {MARKER}")],
        cwd: std::env::temp_dir(),
        cols: 80,
        rows: 24,
        env: None,
    };
    let info = manager.spawn(Program::Shell, spec).expect("spawn");
    let mut att = manager.attach(info.session_id).expect("attach");
    let mut out = String::from_utf8_lossy(att.snapshot()).into_owned();
    let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    let code = rt.block_on(async {
        loop {
            match tokio::time::timeout(T, att.events.recv()).await {
                Ok(Some(Event::Output(_, b))) => out.push_str(&String::from_utf8_lossy(&b)),
                Ok(Some(Event::Exited(_, code))) => break code,
                Ok(None) => panic!("event channel closed; output: {out:?}"),
                Err(_) => panic!("timed out waiting for exit; output: {out:?}"),
            }
        }
    });
    assert!(out.contains(MARKER), "session output: {out:?}");
    assert_eq!(code, Some(0));

    let exe_dir = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
    match loaded_conpty() {
        // The inbox ConPTY in kernel32 (conhost.exe hosts the session).
        None => eprintln!("sessions use the inbox ConPTY (kernel32)"),
        Some(dll) => assert!(
            dll.parent().is_some_and(|d| same_dir(d, &exe_dir)),
            "a session loaded {} — only a conpty.dll shipped next to {} may be used",
            dll.display(),
            exe_dir.display(),
        ),
    }
    // Guards against a vacuous pass: the decoy is a working conpty.dll, so had PATH been searched
    // it would have been used.
    assert!(is_loadable_conpty(&decoy), "the decoy conpty.dll is not a loadable DLL with the ConPTY exports");
}
