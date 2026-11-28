//! The one Claude file Kaava may change, and only as the user approved it: a project's
//! `.claude/settings.local.json` (the adapters plan, "Decided 2026-11-27 (the user): per-project
//! model and effort; Kaava may change a project's `.claude/settings.local.json` only with approval
//! of the exact diff; never global settings").
//!
//! - [`plan`] reads the file and works out the exact change one key would make, as text and as a
//!   diff, and writes nothing. It refuses a file that is not a JSON object it can read (never
//!   overwritten), one over [`MAX_BYTES`], and any path in Claude's own folder (`~/.claude`,
//!   `CLAUDE_CONFIG_DIR`) or reached through a link.
//! - [`write_approved`] is the only function in Kaava's Claude modules that writes a Claude file
//!   (the static check S5s holds that: `scripts/repo-safety/rs_static.py`'s `S5_ALLOWED`). It takes
//!   a [`Plan`] the user approved, checks again that the file is byte for byte what the plan read,
//!   and replaces it with exactly the plan's text (a temporary file beside it, then a rename).
//!
//! The edit keeps every other key and the file's own formatting: the one member's value is
//! replaced in place, or the member is added after the last one in the file's own indentation,
//! separator and line ending, or removed with its comma. The result is parsed again and must equal
//! the old file with only that key changed, or nothing is written. The file name is a constant:
//! nothing here can name `settings.json`.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use kaava_ipc::project_model::{DiffLine, ProjectModelRefusal};
use serde_json::Value;

/// The file, in the project's `.claude` folder.
pub const FILE: &str = "settings.local.json";
/// The largest file Kaava reads to change (Claude's own files are a few KiB).
pub const MAX_BYTES: u64 = 256 * 1024;

/// Why a change was not planned or not made: the wire's reason and the words.
pub type Refused = (ProjectModelRefusal, String);

/// The exact change, as read: what the file is now, and what it would be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub project: PathBuf,
    pub file: PathBuf,
    pub key: String,
    /// The file's bytes when it was read (`None`: it does not exist).
    pub before: Option<Vec<u8>>,
    /// Its bytes after the change.
    pub after: Vec<u8>,
    /// The key's value before and after, as JSON text (`None`: absent).
    pub old_value: Option<String>,
    pub new_value: Option<String>,
    pub diff: Vec<DiffLine>,
    /// The file is deleted instead ([`plan_undo`] only: the undo of the write that created it,
    /// which leaves it holding only `{}`).
    pub remove: bool,
}

impl Plan {
    /// Whether it would change nothing.
    pub fn unchanged(&self) -> bool {
        !self.remove && (self.before.as_deref() == Some(self.after.as_slice()) || (self.before.is_none() && self.new_value.is_none()))
    }
}

/// A recorded write, as an undo needs it (`state::project_models`): the file's bytes before it
/// (`None`: there was no file) and right after it, the key's value it wrote (JSON text), and
/// whether that write created the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    pub before: Option<Vec<u8>>,
    pub after: Vec<u8>,
    pub after_value: Option<String>,
    pub created: bool,
}

/// Claude's own folders a project-local file must never be in: the user's `~/.claude`, and any
/// `CLAUDE_CONFIG_DIR` or `KAAVA_CLAUDE_CONFIG_DIR` in the supervisor's or the user's environment.
pub fn claude_homes(user_env: Option<&crate::environment::EnvVars>) -> Vec<PathBuf> {
    homes_from(&|name| std::env::var_os(name), user_env)
}

/// [`claude_homes`] with the supervisor's own environment as `own` (a test's stand-in).
fn homes_from(own: &dyn Fn(&str) -> Option<std::ffi::OsString>, user_env: Option<&crate::environment::EnvVars>) -> Vec<PathBuf> {
    let theirs = |name: &str| user_env.and_then(|e| crate::environment::get(e, name));
    let mut out = Vec::new();
    for name in ["CLAUDE_CONFIG_DIR", "KAAVA_CLAUDE_CONFIG_DIR"] {
        if let Some(v) = own(name).filter(|v| !v.is_empty()) {
            out.push(PathBuf::from(v));
        }
        if let Some(v) = theirs(name).filter(|v| !v.is_empty()) {
            out.push(PathBuf::from(v));
        }
    }
    for home in [own("USERPROFILE"), theirs("USERPROFILE")].into_iter().flatten() {
        out.push(PathBuf::from(home).join(".claude"));
    }
    out
}

/// `p` folded for comparison: canonical when it exists, `\` separators, no `\\?\`, lower case.
pub(crate) fn fold(p: &Path) -> String {
    let c = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = c.to_string_lossy().replace('/', "\\");
    s.trim_start_matches(r"\\?\").trim_end_matches('\\').to_lowercase()
}

/// Whether `a` is `b` or inside it (folded paths).
pub(crate) fn within(a: &str, b: &str) -> bool {
    !b.is_empty() && (a == b || a.starts_with(&format!("{b}\\")))
}

/// Whether `p` exists and is a link of any kind: a symlink, a junction, any reparse point (on
/// Windows every symlink and junction is a reparse point, so the attribute alone decides).
pub(crate) fn is_link(p: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    p.symlink_metadata().is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
}

/// Where the file is for the project in folder `project`, checked: an existing absolute folder;
/// its `.claude` and the file not links; not in any of `homes`.
pub fn locate(project: &Path, homes: &[PathBuf]) -> Result<PathBuf, Refused> {
    if !project.is_absolute() || !project.is_dir() {
        return Err((ProjectModelRefusal::NotAFolder, format!("{} isn't a folder", project.display())));
    }
    let dir = project.join(".claude");
    let file = dir.join(FILE);
    for p in [&dir, &file] {
        if is_link(p) {
            return Err((ProjectModelRefusal::NotProjectLocal, format!("{} is a link: Kaava changes only a plain file in the project", p.display())));
        }
    }
    if dir.symlink_metadata().is_ok_and(|m| !m.is_dir()) {
        return Err((ProjectModelRefusal::NotProjectLocal, format!("{} isn't a folder", dir.display())));
    }
    if file.symlink_metadata().is_ok_and(|m| !m.is_file()) {
        return Err((ProjectModelRefusal::NotProjectLocal, format!("{} isn't a plain file", file.display())));
    }
    let at = fold(&dir);
    for h in homes {
        let h = fold(h);
        if within(&at, &h) || within(&h, &at) {
            return Err((ProjectModelRefusal::NotProjectLocal, format!("{} is Claude's own folder: Kaava never changes Claude's global settings", dir.display())));
        }
    }
    Ok(file)
}

/// One top-level member of a JSON object, by byte offsets into its text.
#[derive(Debug, Clone)]
struct Member {
    key: String,
    key_start: usize,
    key_end: usize,
    value_start: usize,
    value_end: usize,
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    i
}

/// The end of the string starting at `b[i] == '"'` (just past its closing quote).
fn string_end(b: &[u8], mut i: usize) -> Option<usize> {
    i += 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

/// The end of the value starting at `b[i]`.
fn value_end(b: &[u8], i: usize) -> Option<usize> {
    match *b.get(i)? {
        b'"' => string_end(b, i),
        b'{' | b'[' => {
            let (mut depth, mut j) = (0usize, i);
            while j < b.len() {
                match b[j] {
                    b'"' => {
                        j = string_end(b, j)?;
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(j + 1);
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            None
        }
        _ => {
            let mut j = i;
            while j < b.len() && !matches!(b[j], b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n') {
                j += 1;
            }
            Some(j)
        }
    }
}

/// The object's `{` and `}` offsets and its top-level members, in `text` that is known to parse as
/// a JSON object.
fn members(text: &str) -> Option<(usize, usize, Vec<Member>)> {
    let b = text.as_bytes();
    let open = skip_ws(b, 0);
    if b.get(open) != Some(&b'{') {
        return None;
    }
    let mut out = Vec::new();
    let mut i = skip_ws(b, open + 1);
    if b.get(i) == Some(&b'}') {
        return Some((open, i, out));
    }
    loop {
        let key_start = i;
        let key_end = string_end(b, i)?;
        let key: String = serde_json::from_str(&text[key_start..key_end]).ok()?;
        i = skip_ws(b, key_end);
        if b.get(i) != Some(&b':') {
            return None;
        }
        let value_start = skip_ws(b, i + 1);
        let value_end = value_end(b, value_start)?;
        out.push(Member { key, key_start, key_end, value_start, value_end });
        i = skip_ws(b, value_end);
        match b.get(i) {
            Some(b',') => i = skip_ws(b, i + 1),
            Some(b'}') => return Some((open, i, out)),
            _ => return None,
        }
    }
}

/// `text` with member `key` set to `value` (JSON text) or removed (`None`), keeping the rest.
fn edit(text: &str, key: &str, value: Option<&str>) -> Option<String> {
    let (open, close, ms) = members(text)?;
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let at = ms.iter().position(|m| m.key == key);
    let mut out = text.to_owned();
    match (at, value) {
        (Some(i), Some(v)) => out.replace_range(ms[i].value_start..ms[i].value_end, v),
        (Some(i), None) => {
            let range = if let Some(next) = ms.get(i + 1) {
                ms[i].key_start..next.key_start
            } else if i > 0 {
                ms[i - 1].value_end..ms[i].value_end
            } else {
                open + 1..close
            };
            out.replace_range(range, "");
        }
        (None, Some(v)) => {
            let quoted = serde_json::to_string(key).ok()?;
            match ms.first() {
                None => out.replace_range(open + 1..close, &format!("{nl}  {quoted}: {v}{nl}")),
                Some(first) => {
                    let last = ms.last()?;
                    let sep = &text[first.key_end..first.value_start];
                    let sep = if sep.contains(['\r', '\n']) { ": " } else { sep };
                    let line_start = text[..first.key_start].rfind('\n').map_or(0, |n| n + 1);
                    let lead = &text[line_start..first.key_start];
                    let member = if line_start > open && lead.bytes().all(|c| c == b' ' || c == b'\t') { format!(",{nl}{lead}{quoted}{sep}{v}") } else { format!(", {quoted}{sep}{v}") };
                    out.insert_str(last.value_end, &member);
                }
            }
        }
        (None, None) => {}
    }
    Some(out)
}

/// The change from `before` to `after`, line by line: the changed lines, with one unchanged line
/// on each side.
pub fn diff(before: &str, after: &str) -> Vec<DiffLine> {
    let a: Vec<&str> = if before.is_empty() { Vec::new() } else { before.lines().collect() };
    let b: Vec<&str> = after.lines().collect();
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suf = a[pre..].iter().rev().zip(b[pre..].iter().rev()).take_while(|(x, y)| x == y).count();
    if pre == a.len() && pre == b.len() {
        return Vec::new();
    }
    let line = |op: &str, t: &str| DiffLine { op: op.into(), text: t.into() };
    let mut out = Vec::new();
    if pre > 0 {
        out.push(line(" ", a[pre - 1]));
    }
    out.extend(a[pre..a.len() - suf].iter().map(|t| line("-", t)));
    out.extend(b[pre..b.len() - suf].iter().map(|t| line("+", t)));
    if suf > 0 {
        out.push(line(" ", a[a.len() - suf]));
    }
    out
}

/// The file's text without a UTF-8 byte order mark, and the mark.
fn split_bom(b: &[u8]) -> (&[u8], &[u8]) {
    if b.starts_with(&[0xEF, 0xBB, 0xBF]) { (&b[3..], &b[..3]) } else { (b, &[]) }
}

/// Reads file `file` (already [`locate`]d) as it is now: `None` if it does not exist.
fn read_now(file: &Path) -> Result<Option<Vec<u8>>, Refused> {
    match file.symlink_metadata() {
        Ok(m) if m.len() > MAX_BYTES => Err((ProjectModelRefusal::Malformed, format!("{} is over {} KiB: Kaava leaves it as it is", file.display(), MAX_BYTES / 1024))),
        Ok(_) => fs::read(file).map(Some).map_err(|e| (ProjectModelRefusal::Malformed, format!("{} can't be read: {e}", file.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err((ProjectModelRefusal::Malformed, format!("{} can't be read: {e}", file.display()))),
    }
}

/// Key `key` of the project's `.claude/settings.local.json` as it reads now (read only): `None`
/// when there is no such file, key or readable object.
pub fn read_value(project: &Path, key: &str) -> Option<Value> {
    if !project.is_absolute() {
        return None;
    }
    let file = project.join(".claude").join(FILE);
    let bytes = read_now(&file).ok().flatten()?;
    let v: Value = serde_json::from_slice(split_bom(&bytes).0).ok()?;
    v.get(key).cloned()
}

/// The exact change setting `key` to the JSON string `value` (or removing it: `None`) would make to
/// the `.claude/settings.local.json` of the project in folder `project`. Reads only.
pub fn plan(project: &Path, key: &str, value: Option<&str>, homes: &[PathBuf]) -> Result<Plan, Refused> {
    let file = locate(project, homes)?;
    let before = read_now(&file)?;
    let shown = file.display();
    let malformed = |why: String| (ProjectModelRefusal::Malformed, format!("{shown} {why}: Kaava leaves it as it is"));
    let new_value = value.map(|v| serde_json::to_string(v).expect("a string serializes"));
    let (text, bom, old) = match &before {
        None => (String::new(), &[][..], Value::Object(Default::default())),
        Some(bytes) => {
            let (body, bom) = split_bom(bytes);
            let text = std::str::from_utf8(body).map_err(|_| malformed("isn't UTF-8 text".into()))?.to_owned();
            let parsed: Value = serde_json::from_str(&text).map_err(|e| malformed(format!("isn't valid JSON (line {}, column {})", e.line(), e.column())))?;
            if !parsed.is_object() {
                return Err(malformed("isn't a JSON object".into()));
            }
            (text, bom, parsed)
        }
    };
    let map = old.as_object().expect("an object");
    let old_value = map.get(key).map(Value::to_string);
    if before.is_some() && members(&text).is_some_and(|(_, _, ms)| ms.iter().filter(|m| m.key == key).count() > 1) {
        return Err(malformed(format!("sets {key} twice")));
    }
    let after_text = match &before {
        None => match &new_value {
            Some(v) => format!("{{\n  {}: {v}\n}}\n", serde_json::to_string(key).expect("a string serializes")),
            None => String::new(),
        },
        Some(_) => edit(&text, key, new_value.as_deref()).ok_or_else(|| malformed("can't be read as a JSON object".into()))?,
    };
    // The result must be the old file with only `key` changed, or nothing is written.
    let mut want = map.clone();
    match &value {
        Some(v) => {
            want.insert(key.to_owned(), Value::String((*v).to_owned()));
        }
        None => {
            want.remove(key);
        }
    }
    if !(before.is_none() && value.is_none()) {
        let got: Value = serde_json::from_str(&after_text).map_err(|_| malformed("can't be changed safely".into()))?;
        if got != Value::Object(want) {
            return Err(malformed("can't be changed safely".into()));
        }
    }
    let mut after = bom.to_vec();
    after.extend_from_slice(after_text.as_bytes());
    Ok(Plan { project: project.to_path_buf(), file, key: key.into(), diff: diff(&text, &after_text), before, after, old_value, new_value, remove: false })
}

/// The file's text (without a byte order mark), lossy: for a diff only.
fn shown_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(split_bom(bytes).0).into_owned()
}

/// Key `key` of the JSON object in `bytes`, as JSON text (`None`: absent, or not an object).
fn value_in(bytes: &[u8], key: &str) -> Option<Value> {
    serde_json::from_slice::<Value>(split_bom(bytes).0).ok()?.get(key).cloned()
}

/// The exact change undoing the recorded write `rec` would make to the project's
/// `.claude/settings.local.json` (reads only; [`write_approved`] writes it, as any plan):
/// - **The file existed before:** it goes back to exactly its bytes from before, and only if it is
///   still byte for byte what that write left. Changed since: refused, and left as it is.
/// - **That write created it:** only `key` is removed (the file may have gained other keys since),
///   and only while `key` still holds the value that write gave it. If the file then holds only
///   `{}`, the plan deletes it ([`Plan::remove`]): Kaava made it, its record says so.
pub fn plan_undo(project: &Path, key: &str, rec: &Recorded, homes: &[PathBuf]) -> Result<Plan, Refused> {
    let file = locate(project, homes)?;
    let now = read_now(&file)?;
    let changed = || (ProjectModelRefusal::Stale, format!("{} changed since Kaava's change, so it can't be undone: Kaava leaves it as it is", file.display()));
    if !rec.created {
        let Some(before) = &rec.before else { return Err((ProjectModelRefusal::Stale, "that change's record doesn't keep the file it changed".into())) };
        if now.as_deref() != Some(rec.after.as_slice()) {
            return Err(changed());
        }
        let old_value = value_in(&rec.after, key).map(|v| v.to_string());
        let new_value = value_in(before, key).map(|v| v.to_string());
        let diff = diff(&shown_text(&rec.after), &shown_text(before));
        return Ok(Plan { project: project.to_path_buf(), file, key: key.into(), before: now, after: before.clone(), old_value, new_value, diff, remove: false });
    }
    let Some(bytes) = &now else { return Err(changed()) };
    let wrote = rec.after_value.as_deref().and_then(|v| serde_json::from_str::<Value>(v).ok());
    if wrote.is_none() || value_in(bytes, key) != wrote {
        return Err(changed());
    }
    let mut p = plan(project, key, None, homes)?;
    let left: Option<Value> = serde_json::from_slice(split_bom(&p.after).0).ok();
    if left.as_ref().and_then(Value::as_object).is_some_and(serde_json::Map::is_empty) {
        p.remove = true;
        p.diff = diff(&shown_text(bytes), "");
    }
    Ok(p)
}

/// Writes the approved `plan`: only if the file is still exactly as the plan read it (and still
/// passes [`locate`]), and then exactly the plan's bytes, through a temporary file beside it and a
/// rename, so the file is never half written. Makes the project's `.claude` folder if there is
/// none. `Ok(false)`: the plan changes nothing, and nothing was written.
pub fn write_approved(plan: &Plan, homes: &[PathBuf]) -> Result<bool, Refused> {
    let file = locate(&plan.project, homes)?;
    if file != plan.file {
        return Err((ProjectModelRefusal::Stale, "the file is not the one shown: preview again".into()));
    }
    if read_now(&file)? != plan.before {
        return Err((ProjectModelRefusal::Stale, format!("{} changed since it was shown: preview again", file.display())));
    }
    if plan.unchanged() {
        return Ok(false);
    }
    let failed = |e: io::Error| (ProjectModelRefusal::WriteFailed, format!("{} wasn't written: {e}", file.display()));
    if plan.remove {
        // An undo of the write that made it (`plan_undo`): the file only, never its folder.
        fs::remove_file(&file).map_err(failed)?;
        return Ok(true);
    }
    let dir = file.parent().expect("in .claude");
    if !dir.exists() {
        fs::create_dir(dir).map_err(failed)?;
    }
    let tmp = dir.join(format!("{FILE}.kaava-{}.tmp", std::process::id()));
    fs::write(&tmp, &plan.after).map_err(failed)?;
    // `rename` replaces the file (MoveFileExW with MOVEFILE_REPLACE_EXISTING): never half written.
    if let Err(e) = fs::rename(&tmp, &file) {
        let _ = fs::remove_file(&tmp);
        return Err(failed(e));
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn put(p: &Path, text: &[u8]) -> PathBuf {
        let f = p.join(".claude").join(FILE);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(&f, text).unwrap();
        f
    }

    fn after(p: &Path, value: Option<&str>) -> String {
        String::from_utf8(plan(p, "effortLevel", value, &[]).unwrap().after).unwrap()
    }

    /// Every other key and the file's formatting are kept: the value replaced in place, a member
    /// added in the file's own indentation, separator and line ending, a member removed with its
    /// comma; a byte order mark kept.
    #[test]
    fn the_change_keeps_every_other_key_and_the_files_formatting() {
        let p = project();
        let other = "{\n    \"permissions\": {\n        \"allow\": [\"Bash(npm test)\"]\n    },\n    \"effortLevel\": \"low\",\n    \"env\": { \"A\": \"}\\\"{\" }\n}\n";
        put(p.path(), other.as_bytes());
        assert_eq!(after(p.path(), Some("high")), other.replace("\"low\"", "\"high\""), "only the value");
        assert_eq!(after(p.path(), None), other.replace("    \"effortLevel\": \"low\",\n", ""), "removed with its comma");
        // Added: four spaces, `": "`, LF, after the last member.
        let no_key = "{\n    \"permissions\": {\"allow\": []},\n    \"env\": {}\n}\n";
        put(p.path(), no_key.as_bytes());
        assert_eq!(after(p.path(), Some("medium")), "{\n    \"permissions\": {\"allow\": []},\n    \"env\": {},\n    \"effortLevel\": \"medium\"\n}\n");
        // CRLF, tabs and a tight separator.
        put(p.path(), b"\xef\xbb\xbf{\r\n\t\"model\":\"opus\"\r\n}");
        let plan = plan(p.path(), "effortLevel", Some("xhigh"), &[]).unwrap();
        assert_eq!(plan.after, b"\xef\xbb\xbf{\r\n\t\"model\":\"opus\",\r\n\t\"effortLevel\":\"xhigh\"\r\n}");
        // One line; the last member removed; the only member removed.
        put(p.path(), br#"{"a": 1, "effortLevel": "low"}"#);
        assert_eq!(after(p.path(), Some("max")), r#"{"a": 1, "effortLevel": "max"}"#);
        assert_eq!(after(p.path(), None), r#"{"a": 1}"#);
        put(p.path(), br#"{"b": [1, {"c": "]"}]}"#);
        assert_eq!(after(p.path(), Some("low")), r#"{"b": [1, {"c": "]"}], "effortLevel": "low"}"#);
        put(p.path(), b"{ \"effortLevel\": \"low\" }");
        assert_eq!(after(p.path(), None), "{}");
        put(p.path(), b"{}");
        assert_eq!(after(p.path(), Some("low")), "{\n  \"effortLevel\": \"low\"\n}");
    }

    /// An approved write, made, and recorded as `state::project_models` records it.
    fn approve(p: &Path, value: Option<&str>) -> Recorded {
        let plan = plan(p, "effortLevel", value, &[]).unwrap();
        assert!(write_approved(&plan, &[]).unwrap());
        Recorded { created: plan.before.is_none(), before: plan.before, after: plan.after, after_value: plan.new_value }
    }

    fn undone(p: &Path, rec: &Recorded) -> Plan {
        let plan = plan_undo(p, "effortLevel", rec, &[]).unwrap();
        assert!(write_approved(&plan, &[]).unwrap(), "written");
        plan
    }

    /// Undo puts back exactly the bytes from before, not an edit that reads the same: `{ }` stays
    /// `{ }` (removing the member again would give `{}`), a byte order mark, CRLF and a tight
    /// separator come back as they were. The plan writes nothing until approved.
    #[test]
    fn an_undo_restores_the_files_exact_bytes_from_before() {
        let p = project();
        for before in [&b"{ }"[..], b"\xef\xbb\xbf{\r\n\t\"model\":\"opus\",\r\n\t\"effortLevel\":\"low\"\r\n}", br#"{"a":1}"#, b"{\n  \"effortLevel\": \"high\",\n  \"env\": {}\n}\n"] {
            let f = put(p.path(), before);
            let rec = approve(p.path(), Some("xhigh"));
            assert!(!rec.created);
            let plan = plan_undo(p.path(), "effortLevel", &rec, &[]).unwrap();
            assert_eq!(fs::read(&f).unwrap(), rec.after, "a plan writes nothing");
            assert_eq!((plan.after.as_slice(), plan.remove, plan.old_value.as_deref()), (before, false, Some("\"xhigh\"")));
            assert!(plan.diff.iter().any(|l| l.op == "-" && l.text.contains("xhigh")), "{:?}", plan.diff);
            assert!(write_approved(&plan, &[]).unwrap());
            assert_eq!(fs::read(&f).unwrap(), before, "exactly the bytes from before");
        }
    }

    /// Changed since Kaava's write, even by whitespace alone: refused, left as it is. And changed
    /// between the undo's preview and its approval: refused too, theirs kept.
    #[test]
    fn an_undo_is_refused_once_the_file_changed_since() {
        let p = project();
        let f = put(p.path(), b"{\"effortLevel\": \"low\"}");
        let rec = approve(p.path(), Some("high"));
        for theirs in [&b"{\"effortLevel\": \"high\", \"model\": \"opus\"}"[..], b"{\"effortLevel\":  \"high\"}", b"{\"effortLevel\": \"high\"}\n"] {
            fs::write(&f, theirs).unwrap();
            let (reason, message) = plan_undo(p.path(), "effortLevel", &rec, &[]).unwrap_err();
            assert_eq!(reason, ProjectModelRefusal::Stale, "{message}");
            assert!(message.contains("changed since"), "{message}");
            assert_eq!(fs::read(&f).unwrap(), theirs);
        }
        fs::remove_file(&f).unwrap();
        assert_eq!(plan_undo(p.path(), "effortLevel", &rec, &[]).unwrap_err().0, ProjectModelRefusal::Stale, "deleted since");
        // As Kaava left it: the undo is planned; then changed before it is approved.
        fs::write(&f, &rec.after).unwrap();
        let plan = plan_undo(p.path(), "effortLevel", &rec, &[]).unwrap();
        fs::write(&f, b"{}").unwrap();
        assert_eq!(write_approved(&plan, &[]).unwrap_err().0, ProjectModelRefusal::Stale);
        assert_eq!(fs::read(&f).unwrap(), b"{}");
        // A record that says the file was there but kept no bytes of it: refused.
        let broken = Recorded { before: None, created: false, ..rec };
        assert_eq!(plan_undo(p.path(), "effortLevel", &broken, &[]).unwrap_err().0, ProjectModelRefusal::Stale);
    }

    /// The write that created the file: undo removes only its key. Nothing else in it: the file is
    /// deleted (its folder kept). Keys added since: they stay, and so does the file. Its key
    /// changed since: refused.
    #[test]
    fn undoing_the_write_that_created_the_file_removes_only_its_key_and_then_an_empty_file() {
        let p = project();
        let f = p.path().join(".claude").join(FILE);
        let rec = approve(p.path(), Some("high"));
        assert!(rec.created && rec.before.is_none());
        let plan = plan_undo(p.path(), "effortLevel", &rec, &[]).unwrap();
        assert!(plan.remove && !plan.unchanged());
        assert_eq!(plan.diff.iter().map(|l| format!("{}{}", l.op, l.text)).collect::<Vec<_>>(), ["-{", "-  \"effortLevel\": \"high\"", "-}"]);
        assert!(f.exists(), "a plan writes nothing");
        assert!(write_approved(&plan, &[]).unwrap());
        assert!(!f.exists(), "Kaava made it, and it would hold only {{}}: deleted");
        assert!(p.path().join(".claude").is_dir(), "the folder is kept");
        // Another key added since: only Kaava's goes, the file stays.
        let rec = approve(p.path(), Some("high"));
        fs::write(&f, b"{\n  \"effortLevel\": \"high\",\n  \"model\": \"opus\"\n}\n").unwrap();
        let plan = undone(p.path(), &rec);
        assert!(!plan.remove);
        assert_eq!(fs::read(&f).unwrap(), b"{\n  \"model\": \"opus\"\n}\n");
        // Its key changed since (or gone): refused, left as it is.
        fs::remove_file(&f).unwrap();
        let rec = approve(p.path(), Some("high"));
        for theirs in [&b"{\"effortLevel\": \"low\"}"[..], b"{\"model\": \"opus\"}"] {
            fs::write(&f, theirs).unwrap();
            assert_eq!(plan_undo(p.path(), "effortLevel", &rec, &[]).unwrap_err().0, ProjectModelRefusal::Stale);
            assert_eq!(fs::read(&f).unwrap(), theirs);
        }
    }

    /// A file that held only `{}` before Kaava's write is not Kaava's: undo puts `{}` back and
    /// keeps the file, though it holds nothing.
    #[test]
    fn a_file_kaava_did_not_create_is_never_deleted() {
        let p = project();
        let f = put(p.path(), b"{}");
        let rec = approve(p.path(), Some("low"));
        let plan = undone(p.path(), &rec);
        assert!(!plan.remove);
        assert_eq!(fs::read(&f).unwrap(), b"{}", "kept, as it was");
        // The same file as if Kaava had created it: deleted. The record alone decides.
        fs::write(&f, &rec.after).unwrap();
        undone(p.path(), &Recorded { created: true, before: None, ..rec });
        assert!(!f.exists());
    }

    /// A file that doesn't exist: made with the one key; removing from none changes nothing.
    #[test]
    fn a_new_file_holds_the_one_key() {
        let p = project();
        let plan = plan(p.path(), "effortLevel", Some("high"), &[]).unwrap();
        assert_eq!((plan.before.as_deref(), plan.after.as_slice()), (None, &b"{\n  \"effortLevel\": \"high\"\n}\n"[..]));
        assert_eq!(plan.diff.iter().map(|l| format!("{}{}", l.op, l.text)).collect::<Vec<_>>(), ["+{", "+  \"effortLevel\": \"high\"", "+}"]);
        assert!(!p.path().join(".claude").exists(), "a plan writes nothing");
        assert!(super::plan(p.path(), "effortLevel", None, &[]).unwrap().unchanged());
    }

    /// A malformed file is refused with a clear message and never overwritten, even by a plan
    /// made before it went bad.
    #[test]
    fn a_malformed_file_is_refused_and_never_overwritten() {
        let p = project();
        for (bad, why) in [
            (&b"{\n  \"effortLevel\": \"low\",\n}\n"[..], "isn't valid JSON (line 3, column 1)"),
            (b"// a comment\n{}", "isn't valid JSON (line 1, column 1)"),
            (b"[1, 2]", "isn't a JSON object"),
            (b"\xff\xfe{\x00}\x00", "isn't UTF-8 text"),
            (br#"{"effortLevel": "low", "effortLevel": "high"}"#, "sets effortLevel twice"),
        ] {
            let f = put(p.path(), bad);
            let (reason, message) = plan(p.path(), "effortLevel", Some("high"), &[]).unwrap_err();
            assert_eq!(reason, ProjectModelRefusal::Malformed, "{message}");
            assert!(message.contains(why) && message.contains("Kaava leaves it as it is") && message.contains(&f.display().to_string()), "{message}");
            assert_eq!(fs::read(&f).unwrap(), bad);
        }
        // One byte over the limit, though it is a good object: refused for its size.
        let mut over = b"{}".to_vec();
        over.resize(MAX_BYTES as usize + 1, b' ');
        let f = put(p.path(), &over);
        let (reason, message) = plan(p.path(), "effortLevel", Some("high"), &[]).unwrap_err();
        assert_eq!(reason, ProjectModelRefusal::Malformed, "over the limit");
        assert!(message.contains("is over 256 KiB"), "{message}");
        assert_eq!(fs::read(&f).unwrap(), over);
        // At the limit it is read.
        let mut big = b"{}".to_vec();
        big.resize(MAX_BYTES as usize, b' ');
        fs::write(&f, &big).unwrap();
        assert!(plan(p.path(), "effortLevel", Some("high"), &[]).is_ok());
        // A good plan, then the file goes bad: refused as changed, the bad file kept.
        put(p.path(), b"{}");
        let good = plan(p.path(), "effortLevel", Some("high"), &[]).unwrap();
        fs::write(&f, b"{oops").unwrap();
        assert_eq!(write_approved(&good, &[]).unwrap_err().0, ProjectModelRefusal::Stale);
        assert_eq!(fs::read(&f).unwrap(), b"{oops");
    }

    /// The write is exactly the plan, only while the file is as it was read; the committed
    /// `settings.json` beside it is never touched; no temporary file is left.
    #[test]
    fn the_approved_write_is_exactly_the_plan_and_only_while_the_file_is_unchanged() {
        let p = project();
        let committed = p.path().join(".claude").join("settings.json");
        fs::create_dir_all(committed.parent().unwrap()).unwrap();
        fs::write(&committed, b"{\"model\": \"sonnet\"}").unwrap();
        let fresh = plan(p.path(), "effortLevel", Some("high"), &[]).unwrap();
        assert!(write_approved(&fresh, &[]).unwrap());
        let f = p.path().join(".claude").join(FILE);
        assert_eq!(fs::read(&f).unwrap(), fresh.after);
        // A second write of the same plan: the file is no longer as it was read.
        assert_eq!(write_approved(&fresh, &[]).unwrap_err().0, ProjectModelRefusal::Stale);
        // Changed by someone else between the preview and the approval: refused, theirs kept.
        let p2 = plan(p.path(), "effortLevel", Some("low"), &[]).unwrap();
        fs::write(&f, b"{\"effortLevel\": \"medium\"}").unwrap();
        assert_eq!(write_approved(&p2, &[]).unwrap_err().0, ProjectModelRefusal::Stale);
        assert_eq!(fs::read(&f).unwrap(), b"{\"effortLevel\": \"medium\"}");
        // Nothing to change: nothing written.
        let same = plan(p.path(), "effortLevel", Some("medium"), &[]).unwrap();
        assert!(same.unchanged() && same.diff.is_empty());
        assert!(!write_approved(&same, &[]).unwrap());
        assert_eq!(fs::read(&committed).unwrap(), b"{\"model\": \"sonnet\"}", "the committed file is never touched");
        let names: Vec<_> = fs::read_dir(p.path().join(".claude")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(names.len(), 2, "no temporary file left: {names:?}");
    }

    /// Never in Claude's own folder: a project that is the home folder (its `.claude` is
    /// `~/.claude`), a project inside a Claude folder, or a Claude folder inside the project's
    /// `.claude`; never through a link.
    #[test]
    fn never_in_claudes_own_folder_and_never_through_a_link() {
        let home = project();
        let claude = home.path().join(".claude");
        fs::create_dir_all(&claude).unwrap();
        fs::write(claude.join("settings.json"), b"{}").unwrap();
        let homes = vec![claude.clone()];
        for p in [home.path().to_path_buf(), claude.join("projects")] {
            fs::create_dir_all(&p).unwrap();
            let (reason, message) = plan(&p, "effortLevel", Some("high"), &homes).unwrap_err();
            assert_eq!(reason, ProjectModelRefusal::NotProjectLocal, "{}: {message}", p.display());
            assert!(message.contains("never changes Claude's global settings"), "{message}");
        }
        // The same check when the approved plan is written (the folder became Claude's since).
        let other = project();
        let ok = plan(other.path(), "effortLevel", Some("high"), &[]).unwrap();
        assert_eq!(write_approved(&ok, &[other.path().join(".claude")]).unwrap_err().0, ProjectModelRefusal::NotProjectLocal);
        assert!(!other.path().join(".claude").exists(), "nothing written");
        // A sibling whose name starts the same is not inside.
        let near = home.path().join(".claude-work");
        fs::create_dir_all(&near).unwrap();
        assert!(plan(&near, "effortLevel", Some("high"), &homes).is_ok());
        // A `.claude` that is a junction to Claude's folder is a link: refused.
        let linked = project();
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(linked.path().join(".claude")).arg(&claude).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let r = plan(linked.path(), "effortLevel", Some("high"), &[]);
        let _ = fs::remove_dir(linked.path().join(".claude"));
        assert_eq!(r.unwrap_err().0, ProjectModelRefusal::NotProjectLocal);
        assert_eq!(fs::read(claude.join("settings.json")).unwrap(), b"{}");
        assert!(!claude.join(FILE).exists());
        // A `.claude` that is a file: the settings file can't be read there, so nothing is planned
        // (never read as "no file yet", which would make the folder over it).
        let odd = project();
        fs::write(odd.path().join(".claude"), b"not a folder").unwrap();
        assert!(plan(odd.path(), "effortLevel", Some("high"), &[]).is_err());
        assert_eq!(fs::read(odd.path().join(".claude")).unwrap(), b"not a folder");
        // Not a folder.
        assert_eq!(plan(Path::new("relative"), "effortLevel", Some("high"), &[]).unwrap_err().0, ProjectModelRefusal::NotAFolder);
        assert_eq!(plan(&home.path().join("none"), "effortLevel", Some("high"), &[]).unwrap_err().0, ProjectModelRefusal::NotAFolder);
    }

    /// Claude's own folders come from the user's environment too: `~/.claude` and any
    /// `CLAUDE_CONFIG_DIR` there (an empty one is no folder).
    #[test]
    fn claudes_folders_include_the_users_own() {
        let env: crate::environment::EnvVars = vec![("USERPROFILE".into(), r"C:\Users\someone".into()), ("claude_config_dir".into(), r"D:\claude-alt".into()), ("KAAVA_CLAUDE_CONFIG_DIR".into(), "".into())];
        let homes = claude_homes(Some(&env));
        for want in [r"C:\Users\someone\.claude", r"D:\claude-alt"] {
            assert!(homes.contains(&PathBuf::from(want)), "{want} not in {homes:?}");
        }
        assert!(!homes.contains(&PathBuf::new()), "an empty variable named a folder: {homes:?}");
        // The supervisor's own environment, as a stand-in: its folders too, an empty one none.
        let own = |name: &str| match name {
            "KAAVA_CLAUDE_CONFIG_DIR" => Some(r"E:\scratch-claude".into()),
            "CLAUDE_CONFIG_DIR" => Some("".into()),
            "USERPROFILE" => Some(r"C:\Users\kaava".into()),
            _ => None,
        };
        let homes = homes_from(&own, None);
        assert_eq!(homes, [PathBuf::from(r"E:\scratch-claude"), PathBuf::from(r"C:\Users\kaava\.claude")]);
    }

    #[test]
    fn the_diff_shows_the_changed_lines_with_one_line_around_them() {
        let d = |a: &str, b: &str| diff(a, b).iter().map(|l| format!("{}{}", l.op, l.text)).collect::<Vec<_>>();
        assert_eq!(d("{\n  \"a\": 1,\n  \"effortLevel\": \"low\"\n}\n", "{\n  \"a\": 1,\n  \"effortLevel\": \"high\"\n}\n"), ["   \"a\": 1,", "-  \"effortLevel\": \"low\"", "+  \"effortLevel\": \"high\"", " }"]);
        assert_eq!(d("{}", "{}"), Vec::<String>::new());
        assert_eq!(d("", "{\n}\n"), ["+{", "+}"]);
    }
}
