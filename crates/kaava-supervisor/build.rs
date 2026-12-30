//! Puts the vendored Microsoft ConPTY (`vendor/conpty/<version>/`, see its README) next to every
//! binary this package builds, after checking it is byte for byte the verified release.
//!
//! The supervisor loads `conpty.dll` from its own directory (`dll_search::load_conpty`), and
//! `conpty.dll` starts the `OpenConsole.exe` next to it, so both must sit beside
//! `kaava-supervisor.exe` in `target/<profile>/`. (Test binaries live in directories of their own,
//! `build/<pkg>/<hash>/out` in cargo's current layout, which a build script cannot know: tests load
//! the bundle from the vendor directory instead, `dll_search::use_conpty_from`.) `OUT_DIR` is
//! `target/<profile>/build/<package>-<hash>/out` (or `build/<package>/<hash>/out` in cargo's newer
//! build-dir layout), so the profile directory is the parent of the nearest `build` directory
//! above it, also under `--target <triple>`. (A `build-dir` configured outside the target
//! directory is not supported: the files would land in the wrong place, and the tests say so.)
use std::{
    fs,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

/// Relative to this package's directory.
const VENDOR_DIR: &str = "../../vendor/conpty/1.25.261109001/x64";
/// The SHA-256 of each file, as recorded in the vendor README when the package was verified.
const FILES: [(&str, &str); 2] = [
    ("conpty.dll", "e971856f89748dc3b458125e9afdd79b5e9574a7c937676116d3cbbd3b71f492"),
    ("OpenConsole.exe", "b17e48b07ef153b420f0a6e178bacd31fb4c3390e21ae746586213fc0719a775"),
];

/// The DLLs only the Windows notification uses (src/notify/toast.rs, win_toast.rs, shortcut.rs):
/// delay-loaded into the supervisor's binary, so an idle supervisor (the notification off, the
/// shortcut's panel never opened) loads none of them; each loads on its first call.
const DELAY_LOADED: &[&str] = &["combase.dll", "api-ms-win-core-winrt-l1-1-0.dll", "ole32.dll", "oleaut32.dll", "propsys.dll", "shell32.dll", "user32.dll", "iphlpapi.dll"];

fn main() {
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        for dll in DELAY_LOADED {
            println!("cargo:rustc-link-arg-bin=kaava-supervisor=/DELAYLOAD:{dll}");
        }
        println!("cargo:rustc-link-arg-bin=kaava-supervisor=delayimp.lib");
    }
    // The vendored binaries are x64 only (vendor/conpty/<version>/x64).
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if arch != "x86_64" {
        println!(
            "cargo:warning=the bundled ConPTY is x64 only; not copying it for target arch {arch:?}: sessions will run under the inbox conhost"
        );
        return;
    }
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let profile_dir = out
        .ancestors()
        .find(|p| p.file_name().is_some_and(|n| n == "build"))
        .and_then(Path::parent)
        .unwrap_or_else(|| panic!("OUT_DIR {} is not under target/<profile>/build", out.display()))
        .to_path_buf();
    // Without the `..` (GetFullPathNameW), and without the `\\?\` prefix `canonicalize` adds.
    let src_dir = std::path::absolute(manifest.join(VENDOR_DIR)).expect("an absolute vendor path");
    for (name, want) in FILES {
        let src = src_dir.join(name);
        println!("cargo:rerun-if-changed={}", src.display());
        let bytes = fs::read(&src).unwrap_or_else(|e| panic!("cannot read the vendored {}: {e}", src.display()));
        let got = hex(&Sha256::digest(&bytes));
        assert!(
            got == want,
            "{} is not the verified Microsoft ConPTY build: its SHA-256 is {got}, expected {want} \
             (vendor/conpty/1.25.261109001/README.md). Restore it from git, or re-verify a new release.",
            src.display()
        );
        let dest = profile_dir.join(name);
        install(&bytes, &dest);
        // Run again if the copy is deleted or changed (cargo compares it with the last run).
        println!("cargo:rerun-if-changed={}", dest.display());
    }
    // For the tests: they load the bundle from here, and check that sessions use exactly it.
    println!("cargo:rustc-env=KAAVA_CONPTY_DLL_SHA256={}", FILES[0].1);
    println!("cargo:rustc-env=KAAVA_CONPTY_VENDOR_DIR={}", src_dir.display());
}

/// Writes `bytes` to `dest` unless it already holds exactly them: a running supervisor (or a
/// session's OpenConsole) keeps its copy open, and replacing an identical file must not fail on it.
fn install(bytes: &[u8], dest: &Path) {
    if fs::read(dest).is_ok_and(|have| have == bytes) {
        return;
    }
    fs::create_dir_all(dest.parent().expect("a directory")).unwrap_or_else(|e| panic!("cannot create {}: {e}", dest.display()));
    fs::write(dest, bytes).unwrap_or_else(|e| {
        panic!(
            "cannot write {}: {e}. A different copy is in use (a running kaava-supervisor or its \
             sessions' OpenConsole.exe): stop it, then build again.",
            dest.display()
        )
    });
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}
