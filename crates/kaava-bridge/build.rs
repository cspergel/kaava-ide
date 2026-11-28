//! The PWA's files, built into the bridge (the plan's §2.9 and Task 7): the bridge serves the phone
//! app itself, from the user's own PC, through Tailscale Serve.
//!
//! `KAAVA_PHONE_WEB` names the phone app's build (`apps/phone`, `vite build`; the desktop's
//! `prepare-supervisor.mjs` builds it and sets this). Every file in it is embedded with
//! `include_bytes!`, so the binary carries its own app and reads nothing from disk to serve it.
//! Without it (a plain `cargo build` or `cargo test`), only `web/index.html`, a placeholder, is.
//! A file of a type the bridge doesn't serve fails the build, as does a missing folder.

use std::{
    env,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

/// The file types served (`src/serve.rs` `content_type` names each).
const TYPES: &[&str] = &["html", "js", "css", "svg", "webmanifest", "json", "png", "ico", "txt", "woff2"];

fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) {
    let mut entries: Vec<_> = fs::read_dir(dir).unwrap_or_else(|e| panic!("KAAVA_PHONE_WEB: {}: {e}", dir.display())).map(|e| e.unwrap()).collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().into_string().expect("a file name in UTF-8");
        let path = e.path();
        if path.is_dir() {
            walk(&path, &format!("{rel}{name}/"), out);
            continue;
        }
        let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("");
        assert!(TYPES.contains(&ext), "KAAVA_PHONE_WEB: {rel}{name}: the bridge serves no .{ext} file");
        assert!(name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')), "KAAVA_PHONE_WEB: {rel}{name}: an unusual file name");
        out.push((format!("{rel}{name}"), path));
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=KAAVA_PHONE_WEB");
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let mut files = Vec::new();
    let built = match env::var_os("KAAVA_PHONE_WEB").filter(|v| !v.is_empty()) {
        Some(dir) => {
            let dir = PathBuf::from(dir);
            println!("cargo:rerun-if-changed={}", dir.display());
            walk(&dir, "", &mut files);
            assert!(files.iter().any(|(p, _)| p == "index.html"), "KAAVA_PHONE_WEB: no index.html in {}", dir.display());
            true
        }
        None => {
            let placeholder = manifest.join("web").join("index.html");
            println!("cargo:rerun-if-changed={}", placeholder.display());
            files.push(("index.html".into(), placeholder));
            false
        }
    };
    let mut src = String::from("// Made by build.rs: the phone app's files.\n");
    writeln!(src, "/// Whether this is the phone app's build (`KAAVA_PHONE_WEB`), not the placeholder.").unwrap();
    writeln!(src, "pub const BUILT: bool = {built};").unwrap();
    writeln!(src, "/// Each file's path (from the app's root, no leading `/`) and bytes.").unwrap();
    writeln!(src, "pub const FILES: &[(&str, &[u8])] = &[").unwrap();
    for (rel, path) in &files {
        println!("cargo:rerun-if-changed={}", path.display());
        writeln!(src, "    ({rel:?}, include_bytes!({:?})),", path.display().to_string()).unwrap();
    }
    src.push_str("];\n");
    fs::write(PathBuf::from(env::var("OUT_DIR").unwrap()).join("web_files.rs"), src).unwrap();
}
