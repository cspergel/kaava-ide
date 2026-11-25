//! Char widths exactly as xterm.js 6.0.0 with the unicode11 addon (`activeVersion = '11'`, as
//! `apps/desktop/src/main.ts` sets it) computes them, so the engine lays a row out as the client
//! does: a different width shifts the rest of the row in a snapshot. The table is the fixture
//! `fixtures/unicode11-widths.txt` (dumped from the addon by `apps/desktop/scripts/dump-widths.mjs`,
//! held to it by `apps/desktop/src/widths.test.ts`), compiled in by `build.rs`.

include!(concat!(env!("OUT_DIR"), "/width_table.rs"));

/// The width table's version, kept with every saved screen (`snapshots.width_table`): a screen
/// saved under another table is shown all the same (its text is all there), and the mismatch
/// logged. Bump it whenever the fixture changes.
pub const TABLE_VERSION: u32 = 1;

/// The cells `c` occupies when printed, for `alacritty_terminal::term::Config::char_width` (P3):
/// 0, 1 or 2. `None` for C0 and C1 controls (and DEL), which a terminal executes, never prints.
pub fn char_width(c: char) -> Option<usize> {
    let cp = c as u32;
    if (0x20..0x7f).contains(&cp) {
        return Some(1);
    }
    if cp < 0x20 || (0x7f..0xa0).contains(&cp) {
        return None;
    }
    if cp < 0x1_0000 {
        return Some((BMP[cp as usize / 4] >> (cp % 4 * 2) & 3) as usize);
    }
    let at = RANGES.partition_point(|&(_, last, _)| last < cp);
    Some(RANGES[at].2 as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_printable_codepoint_has_xterm_js_unicode11_width() {
        let mut checked = 0u32;
        for line in include_str!("../../fixtures/unicode11-widths.txt").lines().filter(|l| !l.starts_with('#')) {
            let f: Vec<&str> = line.split(' ').collect();
            let (a, b, w) = (u32::from_str_radix(f[0], 16).unwrap(), u32::from_str_radix(f[1], 16).unwrap(), f[2].parse::<usize>().unwrap());
            for cp in a.max(0x20)..=b {
                if (0x7f..0xa0).contains(&cp) {
                    continue; // controls are executed, never printed
                }
                if let Some(c) = char::from_u32(cp) {
                    assert_eq!(char_width(c), Some(w), "U+{cp:04X}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 1_000_000);
    }

    #[test]
    fn the_cases_unicode_width_gets_differently_follow_xterm() {
        assert_eq!(char_width('\u{1FAE0}'), Some(1)); // 🫠 (Unicode 14): unicode-width 2
        assert_eq!(char_width('\u{AD}'), Some(1)); // soft hyphen: unicode-width 0
        assert_eq!(char_width('\u{2630}'), Some(1)); // ☰
        assert_eq!(char_width('日'), Some(2));
        assert_eq!(char_width('\u{301}'), Some(0));
        assert_eq!(char_width('\u{10FFFF}'), Some(1), "the table's last range");
    }

    #[test]
    fn controls_are_not_printable() {
        for c in ['\0', '\x1b', '\x1f', '\x7f', '\u{80}', '\u{9f}'] {
            assert_eq!(char_width(c), None, "{:?}", c);
        }
        assert_eq!(char_width(' '), Some(1));
        assert_eq!(char_width('~'), Some(1));
        assert_eq!(char_width('\u{a0}'), Some(1));
    }
}
