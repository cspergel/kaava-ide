//! The name of the project folder Claude Code keeps a working directory's transcripts in
//! (`<claude>/projects/<name>/`; C§2, observed on 2.1.330): every UTF-16 code unit that is not
//! `[A-Za-z0-9]` becomes `-`; past 200 characters, the first 200 are kept and `-` plus the absolute
//! value of the path's 32-bit Java-style string hash, in base 36, is added.

/// The project-folder name of `cwd`, spelled as Claude records it.
pub fn encode(cwd: &str) -> String {
    let units: Vec<u16> = cwd.encode_utf16().collect();
    let mut name: String = units.iter().map(|&u| if u < 128 && (u as u8).is_ascii_alphanumeric() { u as u8 as char } else { '-' }).collect();
    if units.len() > LIMIT {
        name.truncate(LIMIT);
        name.push('-');
        name.push_str(&base36(java_hash(&units).unsigned_abs()));
    }
    name
}

/// The longest name kept whole.
const LIMIT: usize = 200;

/// Java's `String.hashCode` over UTF-16 code units.
fn java_hash(units: &[u16]) -> i32 {
    units.iter().fold(0i32, |h, &u| h.wrapping_mul(31).wrapping_add(i32::from(u)))
}

fn base36(mut n: u32) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if n == 0 {
        return "0".into();
    }
    let mut out = Vec::new();
    while n > 0 {
        out.push(DIGITS[(n % 36) as usize]);
        n /= 36;
    }
    out.reverse();
    String::from_utf8(out).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The vectors in tests/fixtures/claude-sessions/README.md.
    #[test]
    fn the_fixture_vectors() {
        assert_eq!(encode(r"C:\Users\USER\Documents\Coding Projects\kaava-IDE"), "C--Users-USER-Documents-Coding-Projects-kaava-IDE");
        assert_eq!(encode(r"C:\Users\USER\repo\.claude\worktrees\wt1"), "C--Users-USER-repo--claude-worktrees-wt1");
        assert_eq!(encode("D:\\work\\a_b.c \u{1F600}"), "D--work-a-b-c---", "an emoji is two code units, two dashes");
        let long = format!("C:\\Users\\USER\\scratch\\long\\\u{fc} space.dir\\pad_{}\\pad_{}\\pad_{}", "a".repeat(40), "b".repeat(48), "c".repeat(74));
        let name = encode(&long);
        assert_eq!(&name[..200], &encode(&long[..long.char_indices().nth(200).unwrap().0])[..200]);
        assert!(name.ends_with("-q9ustv"), "{name}");
        assert_eq!(name.len(), 207);
    }

    #[test]
    fn a_non_ascii_letter_is_one_dash() {
        assert_eq!(encode("C:\\\u{fc}"), "C---");
    }

    #[test]
    fn exactly_200_is_kept_whole_and_201_is_hashed() {
        let at = |n: usize| format!("C:\\{}", "x".repeat(n - 3));
        assert_eq!(encode(&at(200)), format!("C--{}", "x".repeat(197)), "200 characters: no hash");
        let long = encode(&at(201));
        assert_eq!(&long[..200], &encode(&at(200))[..200]);
        assert_eq!(&long[200..], format!("-{}", base36(java_hash(&at(201).encode_utf16().collect::<Vec<_>>()).unsigned_abs())));
    }

    #[test]
    fn the_hash_is_javas() {
        // "hello".hashCode() is 99162322; "polygenelubricants" hashes to i32::MIN.
        assert_eq!(java_hash(&"hello".encode_utf16().collect::<Vec<_>>()), 99_162_322);
        assert_eq!(java_hash(&"polygenelubricants".encode_utf16().collect::<Vec<_>>()), i32::MIN);
        assert_eq!(base36(i32::MIN.unsigned_abs()), "zik0zk");
        assert_eq!(base36(0), "0");
    }
}
