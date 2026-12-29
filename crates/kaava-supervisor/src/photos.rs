//! Pictures from a phone for an agent ([`kaava_ipc::FEATURE_PHONE_PHOTOS`]; docs/design/phone-remote).
//!
//! - **Kept** in Kaava's own data folder (`photos\<YYYYMMDD-HHMMSS>-<8 hex of the sha256>.jpg`), never
//!   in the project, for [`PHOTO_DAYS`] and at most [`MAX_PHOTOS_KEPT`]. The phone makes each a JPEG;
//!   anything else is refused, and a phone says a picture's name, never a path.
//! - **Given** as a file dragged into the terminal is: its path in a paste of its own, which Claude and
//!   Codex turn into an attached picture. That takes them a moment, so the next paste waits until the
//!   screen shows one picture more, or [`EACH`] has gone by; what stays a path is a path the agent can
//!   read. The words and Enter go last ([`give`]).

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use anyhow::Result;
use base64::Engine as _;
use kaava_ipc::{MAX_PHOTO_BYTES, MAX_PHOTOS_KEPT, PHOTO_DAYS, RemoteInput, RemoteRefusal};
use sha2::{Digest, Sha256};

use crate::session::SessionManager;

const DIR: &str = "photos";
/// The longest wait for one picture to be attached, and for all of them (a phone waits ten seconds
/// for its answer).
const EACH: Duration = Duration::from_millis(1200);
const ALL: Duration = Duration::from_secs(6);
const LOOK: Duration = Duration::from_millis(40);

/// A name [`put`] made: never a path.
pub fn is_name(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() == 28 && b[8] == b'-' && b[15] == b'-' && name.ends_with(".jpg") && b[..8].iter().chain(&b[9..15]).all(u8::is_ascii_digit) && b[16..24].iter().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

/// The picture `name`, if it is still kept.
pub fn path_of(data: &Path, name: &str) -> Option<PathBuf> {
    let p = data.join(DIR).join(name);
    (is_name(name) && p.is_file()).then_some(p)
}

/// Keeps the picture `b64`; its name.
pub fn put(data: &Path, b64: &str) -> Result<String, RemoteRefusal> {
    // Refused by its length before it is decoded.
    if b64.len() / 4 * 3 > MAX_PHOTO_BYTES + 3 {
        return Err(RemoteRefusal::NoPhoto);
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|_| RemoteRefusal::NoPhoto)?;
    if bytes.len() > MAX_PHOTO_BYTES || !bytes.starts_with(&[0xff, 0xd8, 0xff]) || !bytes.ends_with(&[0xff, 0xd9]) {
        return Err(RemoteRefusal::NoPhoto);
    }
    let now = SystemTime::now();
    let ms = now.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_millis() as i64;
    let sha: String = Sha256::digest(&bytes)[..4].iter().map(|b| format!("{b:02x}")).collect();
    let name = format!("{}-{sha}.jpg", crate::mockups::inbox::stamp(ms));
    let dir = data.join(DIR);
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(&dir)?;
        // Whole beside it, then moved into place.
        let part = dir.join(format!("{name}.part"));
        std::fs::write(&part, &bytes)?;
        std::fs::rename(&part, dir.join(&name))
    };
    write().map_err(|e| {
        eprintln!("a phone's picture was not kept: {e}");
        RemoteRefusal::Failed
    })?;
    clean(data, now);
    Ok(name)
}

/// Removes pictures older than [`PHOTO_DAYS`], and the oldest past [`MAX_PHOTOS_KEPT`]. Only files
/// [`put`] made (half written ones too).
pub fn clean(data: &Path, now: SystemTime) {
    let Ok(all) = std::fs::read_dir(data.join(DIR)) else { return };
    let mut kept: Vec<(SystemTime, PathBuf)> = Vec::new();
    for e in all.flatten() {
        let name = e.file_name();
        let Some(name) = name.to_str().filter(|n| is_name(n.strip_suffix(".part").unwrap_or(n))) else { continue };
        let Ok(at) = e.metadata().and_then(|m| m.modified()) else { continue };
        let age = now.duration_since(at).unwrap_or_default();
        if age > Duration::from_secs(PHOTO_DAYS * 86_400) || (name.ends_with(".part") && age > Duration::from_secs(3600)) {
            let _ = std::fs::remove_file(e.path());
        } else {
            kept.push((at, e.path()));
        }
    }
    kept.sort();
    for (_, p) in kept.iter().take(kept.len().saturating_sub(MAX_PHOTOS_KEPT)) {
        let _ = std::fs::remove_file(p);
    }
}

/// Types `r` with its pictures first. Each write is checked as any other of a phone's is, and one
/// already made for this `r.id` is not made again.
pub async fn give(manager: &SessionManager, data: &Path, r: &RemoteInput) -> Result<(), RemoteRefusal> {
    crate::remote::check(r)?;
    let paths = r.photos.iter().map(|n| path_of(data, n).ok_or(RemoteRefusal::NoPhoto)).collect::<Result<Vec<_>, _>>()?;
    let each = EACH.min(ALL / paths.len().max(1) as u32);
    for (n, path) in paths.iter().enumerate() {
        let Some(before) = manager.remote_photo(r, n, &path.to_string_lossy())? else { continue };
        let from = Instant::now();
        while from.elapsed() < each {
            tokio::time::sleep(LOOK).await;
            if manager.pictures_shown(r.session_id) > before {
                break;
            }
        }
    }
    manager.remote_input(r)
}

/// How many attached pictures `text` shows, as both agents write them: `[Image #1]`.
pub fn pictures(text: &str) -> usize {
    text.matches("[Image #").count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(b: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(b)
    }
    fn jpeg(len: usize) -> Vec<u8> {
        let mut b = vec![7u8; len];
        b[..3].copy_from_slice(&[0xff, 0xd8, 0xff]);
        b[len - 2..].copy_from_slice(&[0xff, 0xd9]);
        b
    }

    #[test]
    fn only_a_whole_jpeg_of_the_size_is_kept_under_a_name_that_is_no_path() {
        let d = tempfile::tempdir().unwrap();
        let name = put(d.path(), &b64(&jpeg(500))).unwrap();
        assert!(is_name(&name), "{name}");
        assert_eq!(std::fs::read(path_of(d.path(), &name).unwrap()).unwrap(), jpeg(500));
        assert!(put(d.path(), &b64(&jpeg(MAX_PHOTO_BYTES))).is_ok(), "the largest");
        let cut = &jpeg(500)[..400];
        for (what, bad) in [("too large", b64(&jpeg(MAX_PHOTO_BYTES + 1))), ("cut short", b64(cut)), ("a PNG", b64(b"\x89PNG\r\n\x1a\n....")), ("not base64", "/9j/ !".into()), ("nothing", String::new())] {
            assert_eq!(put(d.path(), &bad), Err(RemoteRefusal::NoPhoto), "{what}");
        }
        assert_eq!(std::fs::read_dir(d.path().join(DIR)).unwrap().count(), 2, "nothing refused leaves a file");
        std::fs::write(d.path().join("secret.jpg"), "x").unwrap();
        for bad in ["..\\secret.jpg", "../secret.jpg", "secret.jpg", "20261229-160000-0a1b2c3d.jpg", "20261229-160000-..\\..\\a.jpg", "20261229-160000-0A1B2C3D.jpg", ""] {
            assert_eq!(path_of(d.path(), bad), None, "{bad}");
        }
    }

    #[test]
    fn old_pictures_go_and_the_oldest_past_the_most_and_nothing_else() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join(DIR);
        std::fs::create_dir(&dir).unwrap();
        let now = SystemTime::now();
        let day = Duration::from_secs(86_400);
        let make = |name: &str, age: Duration| {
            let f = std::fs::File::create(dir.join(name)).unwrap();
            f.set_modified(now - age).unwrap();
        };
        make("20261201-000000-00000000.jpg", day * PHOTO_DAYS as u32 + Duration::from_secs(60));
        make("20261201-000000-00000001.jpg", day * PHOTO_DAYS as u32 - Duration::from_secs(60));
        make("20261201-000000-00000002.jpg.part", day);
        make("mine.jpg", day * 100);
        for n in 0..MAX_PHOTOS_KEPT {
            make(&format!("20261229-000000-{n:08x}.jpg"), Duration::from_secs(n as u64 + 1));
        }
        clean(d.path(), now);
        let left = |n: &str| dir.join(n).exists();
        assert!(!left("20261201-000000-00000000.jpg") && !left("20261201-000000-00000002.jpg.part"));
        assert!(!left("20261201-000000-00000001.jpg"), "young enough, but the oldest of one too many");
        assert!(left("20261229-000000-00000000.jpg") && left(&format!("20261229-000000-{:08x}.jpg", MAX_PHOTOS_KEPT - 1)));
        assert!(left("mine.jpg"), "not a file of Kaava's");
    }
}
