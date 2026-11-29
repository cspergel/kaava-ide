//! A mockup's or shot's pixel size from its first [`HEADER_BYTES`] bytes (§3.3, CM6: a new image
//! costs one header read until the overlay opens it), and [`kaava_ipc::ClientMsg::ImageRead`]'s
//! one read of a file's bytes, in its allowed folders only (§5; CM-A5).
//!
//! The header gives the size of a PNG (its IHDR), a GIF (its screen descriptor) and a WebP (VP8,
//! VP8L or VP8X). A JPEG's size is in a frame header past the first bytes, an SVG's in its text,
//! HTML has none: their size is absent, never guessed.

use std::{io::Read, path::Path};

use kaava_ipc::mockups::{HEADER_BYTES, MockupFileKind};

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
