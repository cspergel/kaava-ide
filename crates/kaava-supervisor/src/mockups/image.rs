//! A mockup's or shot's pixel size from its first [`HEADER_BYTES`] bytes (§3.3, CM6: a new image
//! costs one header read until the overlay opens it), and [`kaava_ipc::ClientMsg::ImageRead`]'s
//! one read of a file's bytes, in its allowed folders only (§5; CM-A5).
//!
//! The header gives the size of a PNG (its IHDR), a GIF (its screen descriptor) and a WebP (VP8,
//! VP8L or VP8X). A JPEG's size is in a frame header past the first bytes, an SVG's in its text,
//! HTML has none: their size is absent, never guessed.

use std::{
    io::Read,
    path::{Path, PathBuf},
};

use kaava_ipc::{
    ServerMsg,
    mockups::{HEADER_BYTES, HTML_MAX_BYTES, IMAGE_MAX_BYTES, ImageRefusal, MockupFileKind},
};

/// The first [`HEADER_BYTES`] of `p` (fewer when it is shorter), or none when it can't be read.
pub fn header(p: &Path) -> Option<Vec<u8>> {
    let mut f = std::fs::File::open(p).ok()?;
    let mut buf = Vec::with_capacity(HEADER_BYTES);
    f.by_ref().take(HEADER_BYTES as u64).read_to_end(&mut buf).ok()?;
    Some(buf)
}

/// The pixel size a header says, for `kind` (and only when the bytes are that kind's: a `.png` that
/// isn't one says nothing). A zero side is none.
pub fn size(kind: MockupFileKind, b: &[u8]) -> Option<(u32, u32)> {
    let be32 = |i: usize| -> Option<u32> { Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?)) };
    let le16 = |i: usize| -> Option<u32> { Some(u32::from(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))) };
    let le24 = |i: usize| -> Option<u32> {
        let s = b.get(i..i + 3)?;
        Some(u32::from(s[0]) | u32::from(s[1]) << 8 | u32::from(s[2]) << 16)
    };
    let wh = match kind {
        MockupFileKind::Png => {
            if b.get(..8)? != b"\x89PNG\r\n\x1a\n" || b.get(12..16)? != b"IHDR" {
                return None;
            }
            (be32(16)?, be32(20)?)
        }
        MockupFileKind::Gif => {
            if !matches!(b.get(..6)?, b"GIF87a" | b"GIF89a") {
                return None;
            }
            (le16(6)?, le16(8)?)
        }
        MockupFileKind::Webp => {
            if b.get(..4)? != b"RIFF" || b.get(8..12)? != b"WEBP" {
                return None;
            }
            match b.get(12..16)? {
                b"VP8X" => (le24(24)? + 1, le24(27)? + 1),
                b"VP8L" => {
                    if *b.get(20)? != 0x2f {
                        return None;
                    }
                    let bits = u32::from_le_bytes(b.get(21..25)?.try_into().ok()?);
                    ((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1)
                }
                b"VP8 " => {
                    if b.get(23..26)? != [0x9d, 0x01, 0x2a] {
                        return None;
                    }
                    (le16(26)? & 0x3fff, le16(28)? & 0x3fff)
                }
                _ => return None,
            }
        }
        _ => return None,
    };
    (wh.0 > 0 && wh.1 > 0).then_some(wh)
}

/// A JPEG's pixel size from its first frame header (SOF0-SOF15, but not DHT, JPG or DAC), read
/// from the whole file's bytes; none when it has none.
pub fn jpeg_size(b: &[u8]) -> Option<(u32, u32)> {
    if !b.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut i = 2;
    while i + 4 <= b.len() {
        if b[i] != 0xff {
            return None;
        }
        let m = b[i + 1];
        if m == 0xff {
            i += 1;
            continue;
        }
        if m == 0xd8 || (0xd0..=0xd7).contains(&m) || m == 0x01 {
            i += 2;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]]));
        if len < 2 {
            return None;
        }
        if (0xc0..=0xcf).contains(&m) && !matches!(m, 0xc4 | 0xc8 | 0xcc) {
            let s = b.get(i + 5..i + 9)?;
            let (h, w) = (u32::from(u16::from_be_bytes([s[0], s[1]])), u32::from(u16::from_be_bytes([s[2], s[3]])));
            return (w > 0 && h > 0).then_some((w, h));
        }
        i += 2 + len;
    }
    None
}

/// The MIME type an image of `kind` is sent as.
pub fn mime(kind: MockupFileKind) -> Option<&'static str> {
    Some(match kind {
        MockupFileKind::Png => "image/png",
        MockupFileKind::Jpeg => "image/jpeg",
        MockupFileKind::Webp => "image/webp",
        MockupFileKind::Gif => "image/gif",
        MockupFileKind::Svg => "image/svg+xml",
        MockupFileKind::Html => "text/html",
        MockupFileKind::Unknown => return None,
    })
}

/// Where an [`kaava_ipc::ClientMsg::ImageRead`] may read (§5): the project's (or its lead's
/// worktree's) `{folder}/mockups/` and `{folder}/shots/`, this project's inbox, its captures.
pub struct Roots<'a> {
    /// The read root: the project, or its lead's worktree.
    pub read_root: &'a Path,
    /// The Chief of Staff folder, relative (`docs/cos`).
    pub folder: &'a str,
}

impl super::Hub {
    /// [`kaava_ipc::ClientMsg::ImageRead`]: `path`'s bytes, once (never watched): a mockup or shot
    /// named relative to the project (`docs/cos/mockups/…`), a staged file's path in the inbox, or
    /// `capture:<id>`. Anything outside those folders is refused, never read (a link out of one
    /// too); an image over 20 MB, an HTML mockup over 2 MB, and a type not of §3.3 likewise.
    pub fn image_read(&self, project: &str, path: &str, roots: &Roots<'_>) -> ServerMsg {
        let refused = |r| ServerMsg::Image { project: project.to_owned(), path: path.to_owned(), mime: None, data: None, text: None, w: None, h: None, refused: Some(r) };
        let (file, base) = if let Some(id) = path.strip_prefix("capture:") {
            return self.capture_read(project, path, id);
        } else if Path::new(path).is_absolute() {
            // A staged file: in this project's inbox folder, nowhere else.
            let p = PathBuf::from(path);
            let dir = super::folder(&self.data, super::INBOX_DIR, project);
            if p.parent() != Some(dir.as_path()) {
                return refused(ImageRefusal::OutsideRoots);
            }
            (p, self.data.clone())
        } else {
            let rel = path.replace('\\', "/");
            let folder = roots.folder.trim_end_matches('/');
            let inside = ["mockups", "shots"].iter().any(|s| rel.strip_prefix(&format!("{folder}/{s}/")).is_some_and(|rest| !rest.is_empty()));
            if !super::plain_rel(&rel) || !inside {
                return refused(ImageRefusal::OutsideRoots);
            }
            (roots.read_root.join(rel.replace('/', "\\")), roots.read_root.to_path_buf())
        };
        let kind = super::kind_of(&file.to_string_lossy());
        let Some(mime) = mime(kind) else { return refused(ImageRefusal::WrongType) };
        let Ok(meta) = std::fs::metadata(&file) else { return refused(ImageRefusal::NotFound) };
        if !meta.is_file() {
            return refused(ImageRefusal::NotFound);
        }
        // No link (or junction) out of the folders: the file's real place must be under the read
        // root's (or the data folder's), in the folder it is named in.
        let real_ok = match (file.canonicalize(), file.parent().and_then(|p| p.canonicalize().ok()), base.canonicalize()) {
            (Ok(r), Some(dir), Ok(base)) => r.parent() == Some(dir.as_path()) && r.starts_with(&base),
            _ => false,
        };
        if !real_ok || std::fs::symlink_metadata(&file).is_ok_and(|m| m.file_type().is_symlink()) {
            return refused(ImageRefusal::OutsideRoots);
        }
        let max = if kind == MockupFileKind::Html { HTML_MAX_BYTES } else { IMAGE_MAX_BYTES };
        if meta.len() > max {
            return refused(ImageRefusal::TooLarge);
        }
        let Ok(bytes) = std::fs::read(&file) else { return refused(ImageRefusal::NotFound) };
        if bytes.len() as u64 > max {
            return refused(ImageRefusal::TooLarge);
        }
        image_msg(project, path, kind, mime, bytes)
    }
}

/// The [`ServerMsg::Image`] of `bytes` (an HTML mockup as text, an image as base64 with its size).
pub(crate) fn image_msg(project: &str, path: &str, kind: MockupFileKind, mime: &str, bytes: Vec<u8>) -> ServerMsg {
    use base64::Engine as _;
    if kind == MockupFileKind::Html {
        let text = String::from_utf8_lossy(&bytes).into_owned();
        return ServerMsg::Image { project: project.to_owned(), path: path.to_owned(), mime: Some(mime.to_owned()), data: None, text: Some(text), w: None, h: None, refused: None };
    }
    let wh = if kind == MockupFileKind::Jpeg { jpeg_size(&bytes) } else { size(kind, &bytes[..bytes.len().min(HEADER_BYTES)]) };
    ServerMsg::Image { project: project.to_owned(), path: path.to_owned(), mime: Some(mime.to_owned()), data: Some(base64::engine::general_purpose::STANDARD.encode(&bytes)), text: None, w: wh.map(|x| x.0), h: wh.map(|x| x.1), refused: None }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A PNG header of `w` × `h` (the signature and IHDR's first fields: what [`size`] reads).
    pub fn png(w: u32, h: u32) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b.extend([8, 6, 0, 0, 0]);
        b
    }

    #[test]
    fn the_header_says_the_size_of_what_it_is() {
        assert_eq!(size(MockupFileKind::Png, &png(1536, 1024)), Some((1536, 1024)));
        assert_eq!(size(MockupFileKind::Png, &png(0, 10)), None, "a zero side");
        assert_eq!(size(MockupFileKind::Png, b"GIF89a\x10\0\x20\0"), None, "a .png that is a GIF says nothing");
        assert_eq!(size(MockupFileKind::Gif, b"GIF89a\x10\x02\x20\x01"), Some((528, 288)));
        // WebP: VP8X (24-bit sides minus one), VP8L (14-bit), VP8 (lossy frame header).
        let mut x = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x10\0\0\0".to_vec();
        x.extend([0xff, 0x05, 0x00, 0xff, 0x03, 0x00]);
        assert_eq!(size(MockupFileKind::Webp, &x), Some((1536, 1024)));
        let mut l = b"RIFF\0\0\0\0WEBPVP8L\0\0\0\0\x2f".to_vec();
        l.extend(((1439u32) | (899u32 << 14)).to_le_bytes());
        assert_eq!(size(MockupFileKind::Webp, &l), Some((1440, 900)));
        let mut v = b"RIFF\0\0\0\0WEBPVP8 \0\0\0\0\0\0\0\x9d\x01\x2a".to_vec();
        v.extend(1440u16.to_le_bytes());
        v.extend(900u16.to_le_bytes());
        assert_eq!(size(MockupFileKind::Webp, &v), Some((1440, 900)));
        // A JPEG, an SVG, HTML: not in the first bytes; a cut header: none.
        assert_eq!(size(MockupFileKind::Jpeg, b"\xff\xd8\xff\xe0\0\x10JFIF"), None);
        assert_eq!(size(MockupFileKind::Svg, b"<svg width=\"10\""), None);
        assert_eq!(size(MockupFileKind::Png, &png(5, 5)[..20]), None);
        assert_eq!(size(MockupFileKind::Webp, &x[..26]), None);
    }

    /// A JPEG's size from its frame header, past an APP0 segment; a JPEG with none says nothing.
    #[test]
    fn a_jpegs_size_is_in_its_frame_header() {
        let mut j = vec![0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10];
        j.extend([0u8; 14]);
        j.extend([0xff, 0xc0, 0x00, 0x11, 0x08, 0x03, 0x84, 0x05, 0xa0, 0x03]);
        assert_eq!(jpeg_size(&j), Some((1440, 900)));
        assert_eq!(jpeg_size(&[0xff, 0xd8, 0xff, 0xd9]), None);
        assert_eq!(jpeg_size(b"not a jpeg"), None);
    }

    /// CM-A5: `image_read` reads only `{folder}/mockups/` and `{folder}/shots/` in the read root
    /// (the lead's worktree when there is one) and this project's inbox; it refuses a path out of
    /// them (`..`, another folder, another project's inbox, a link out), a type not of §3.3, an
    /// image over 20 MB and an HTML mockup over 2 MB (exactly at the cap is read), and a missing
    /// file. An HTML mockup comes back as text, an image as base64 with its size.
    #[test]
    fn an_image_is_read_only_from_its_folders() {
        use base64::Engine as _;
        let f = crate::mockups::inbox::tests::fixture();
        let p = f.project.to_string_lossy().into_owned();
        let wt = f.dir.path().join("wt");
        let w = |rel: &str, b: &[u8]| {
            let q = wt.join(rel.replace('/', "\\"));
            std::fs::create_dir_all(q.parent().unwrap()).unwrap();
            std::fs::write(q, b).unwrap();
        };
        w("docs/cos/mockups/a.png", &png(1536, 1024));
        w("docs/cos/shots/s.na.20261129-1402.png", &png(1440, 900));
        w("docs/cos/mockups/b.html", b"<!doctype html><main data-zone=\"x\">X</main>");
        w("docs/cos/mockups/notes.txt", b"x");
        w("src/secret.png", &png(1, 1));
        let mut html = b"<html>".to_vec();
        html.resize(HTML_MAX_BYTES as usize, b' ');
        w("docs/cos/mockups/cap.html", &html);
        html.push(b' ');
        w("docs/cos/mockups/over.html", &html);
        let big = std::fs::File::create(wt.join("docs\\cos\\shots\\big.png")).unwrap();
        big.set_len(IMAGE_MAX_BYTES + 1).unwrap();
        let roots = Roots { read_root: &wt, folder: "docs/cos" };
        let read = |path: &str| f.hub.image_read(&p, path, &roots);
        let refused = |path: &str| match read(path) {
            ServerMsg::Image { refused, data, text, .. } => {
                assert!(refused.is_none() || (data.is_none() && text.is_none()));
                refused
            }
            m => panic!("{m:?}"),
        };
        let ServerMsg::Image { mime, data: Some(data), w: Some(1536), h: Some(1024), refused: None, .. } = read("docs/cos/mockups/a.png") else { panic!() };
        assert_eq!((mime.as_deref(), base64::engine::general_purpose::STANDARD.decode(data).unwrap()), (Some("image/png"), png(1536, 1024)));
        assert_eq!(refused("docs/cos/shots/s.na.20261129-1402.png"), None);
        let ServerMsg::Image { mime, text: Some(t), data: None, .. } = read("docs/cos/mockups/b.html") else { panic!() };
        assert_eq!((mime.as_deref(), t.contains("data-zone")), (Some("text/html"), true));
        assert_eq!(refused("docs/cos/mockups/cap.html"), None, "exactly 2 MB is read");
        assert_eq!(refused("docs/cos/mockups/over.html"), Some(ImageRefusal::TooLarge));
        assert_eq!(refused("docs/cos/shots/big.png"), Some(ImageRefusal::TooLarge));
        assert_eq!(refused("docs/cos/mockups/notes.txt"), Some(ImageRefusal::WrongType));
        assert_eq!(refused("docs/cos/mockups/none.png"), Some(ImageRefusal::NotFound));
        for out in ["src/secret.png", "docs/cos/mockups/../../../src/secret.png", "docs/cos/mockups/", "docs/cos/other/a.png", "docs/cos/mockupsx/a.png", "docs\\cos\\..\\..\\src\\secret.png"] {
            assert_eq!(refused(out), Some(ImageRefusal::OutsideRoots), "{out}");
        }
        // Absolute: this project's inbox only.
        assert_eq!(refused(&wt.join("src\\secret.png").to_string_lossy()), Some(ImageRefusal::OutsideRoots));
        let staged = f.hub.stage(&p, &kaava_ipc::mockups::InboxFrom::Bytes(base64::engine::general_purpose::STANDARD.encode(png(3, 4))), "x.png");
        let ServerMsg::InboxStaged { path: Some(sp), .. } = staged else { panic!() };
        assert_eq!(refused(&sp), None);
        assert_eq!(f.hub.image_read("C:\\Other", &sp, &roots), ServerMsg::Image { project: "C:\\Other".into(), path: sp.clone(), mime: None, data: None, text: None, w: None, h: None, refused: Some(ImageRefusal::OutsideRoots) }, "another project's inbox");
        // A junction out of the folder (a link the lead made): refused, never followed.
        let out = f.dir.path().join("outside");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("x.png"), png(2, 2)).unwrap();
        let link = wt.join("docs\\cos\\shots\\linked");
        let mut mklink = std::process::Command::new("cmd");
        std::os::windows::process::CommandExt::creation_flags(&mut mklink, 0x0800_0000); // CREATE_NO_WINDOW
        if mklink.args(["/C", "mklink", "/J"]).arg(&link).arg(&out).output().is_ok_and(|o| o.status.success()) {
            assert_eq!(refused("docs/cos/shots/linked/x.png"), Some(ImageRefusal::OutsideRoots));
            std::fs::remove_dir(&link).unwrap();
        }
    }

    /// CM6: a header read is at most 32 bytes, whatever the file's size.
    #[test]
    fn a_header_read_is_at_most_32_bytes() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("big.png");
        let mut b = png(10, 20);
        b.resize(1 << 20, 7);
        std::fs::write(&p, &b).unwrap();
        assert_eq!(header(&p).unwrap().len(), HEADER_BYTES);
        assert!(header(&d.path().join("none.png")).is_none());
    }
}
