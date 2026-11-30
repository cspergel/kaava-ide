//! The inbox (docs/plans/2026-11-29-change-requests-and-mockups.md, §3.6; CM-A4): Kaava's staging
//! folder for the files a user attaches to a goal or a change, in its own data folder
//! (`inbox\<project hash>\<YYYYMMDD-HHMMSS>-<8 hex of the sha256>.<ext>`), never in the project.
//!
//! - **In:** a dropped file's path (copied), or a picked or pasted file's bytes (base64); at most
//!   [`INBOX_MAX_FILES`] staged per project and [`INBOX_MAX_BYTES`] each; the types of §3.3 by
//!   name, an image's bytes checked to be that image. Anything else is refused with why, and
//!   nothing is staged. The same bytes staged again for a project are the same entry.
//! - **Copied ✓:** when the `cos` watch builds, each file in `{root}/mockups\` and `{root}/shots\`
//!   whose size equals a staged file's is hashed (once per size and time), and a match marks the
//!   entry copied and deletes Kaava's copy. Nothing else is hashed (CM6).
//! - **Gone:** on Remove, after [`INBOX_DAYS`] (expiry, at start and once a day: no new timer),
//!   and by Clear all. Not sealed: the lead reads the file as it is; that is why it goes once
//!   copied. Rows hold no file name ([`crate::state::mockups::InboxRow`]).

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use base64::Engine as _;
use kaava_ipc::{
    ServerMsg,
    mockups::{INBOX_DAYS, INBOX_MAX_BYTES, INBOX_MAX_FILES, InboxEntry, InboxEntryState, InboxFrom, InboxRefusal, MockupFileKind},
};
use sha2::{Digest, Sha256};

use super::{Hub, INBOX_DIR, ext_of, folder, image, kind_of, kind_word, word_kind};
use crate::state::{Db, mockups::InboxRow};

/// The most original names kept in memory.
const NAMES_MAX: usize = 1024;

/// `unix_ms` as this PC's local `YYYYMMDD-HHMMSS`.
pub fn stamp(unix_ms: i64) -> String {
    let l = crate::state::keys::local_ms(unix_ms);
    let (y, m, d) = crate::state::keys::civil_from_days(l.div_euclid(86_400_000));
    let s = l.rem_euclid(86_400_000) / 1000;
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// Whether `b` is what its `kind` says: an image's signature; SVG and HTML are text.
pub(crate) fn bytes_are(kind: MockupFileKind, b: &[u8]) -> bool {
    match kind {
        MockupFileKind::Png | MockupFileKind::Gif | MockupFileKind::Webp => image::size(kind, &b[..b.len().min(kaava_ipc::mockups::HEADER_BYTES)]).is_some(),
        MockupFileKind::Jpeg => b.starts_with(&[0xff, 0xd8, 0xff]),
        MockupFileKind::Svg | MockupFileKind::Html => std::str::from_utf8(b).is_ok(),
        MockupFileKind::Unknown => false,
    }
}

impl Hub {
    /// The original name staged as `id`, if this run knows it.
    fn name_of(&self, id: &str) -> Option<String> {
        self.names.lock().unwrap().get(id).cloned()
    }

    /// [`kaava_ipc::ClientMsg::InboxStage`]: one file staged for project `project`, or refused
    /// with why (nothing staged).
    pub fn stage(&self, project: &str, from: &InboxFrom, name: &str) -> ServerMsg {
        let refused = |r| ServerMsg::InboxStaged { project: project.to_owned(), name: name.to_owned(), id: None, path: None, sha256: None, bytes: None, kind: None, w: None, h: None, refused: Some(r) };
        let (bytes, kind) = match from {
            InboxFrom::Path(p) => {
                let p = Path::new(p);
                let kind = kind_of(&p.to_string_lossy());
                if kind == MockupFileKind::Unknown {
                    return refused(InboxRefusal::WrongType);
                }
                match std::fs::metadata(p) {
                    Ok(m) if p.is_absolute() && m.is_file() => {
                        if m.len() > INBOX_MAX_BYTES {
                            return refused(InboxRefusal::TooLarge);
                        }
                    }
                    _ => return refused(InboxRefusal::NotFound),
                }
                match std::fs::read(p) {
                    Ok(b) if b.len() as u64 <= INBOX_MAX_BYTES => (b, kind),
                    Ok(_) => return refused(InboxRefusal::TooLarge),
                    Err(_) => return refused(InboxRefusal::Unreadable),
                }
            }
            InboxFrom::Bytes(b64) => {
                let kind = kind_of(name);
                if kind == MockupFileKind::Unknown {
                    return refused(InboxRefusal::WrongType);
                }
                // Refused by its length before it is decoded (base64 is 4 characters a 3 bytes).
                if (b64.len() as u64 / 4) * 3 > INBOX_MAX_BYTES + 3 {
                    return refused(InboxRefusal::TooLarge);
                }
                match base64::engine::general_purpose::STANDARD.decode(b64.trim()) {
                    Ok(b) if b.len() as u64 <= INBOX_MAX_BYTES => (b, kind),
                    Ok(_) => return refused(InboxRefusal::TooLarge),
                    Err(_) => return refused(InboxRefusal::Unreadable),
                }
            }
        };
        if !bytes_are(kind, &bytes) {
            return refused(InboxRefusal::WrongType);
        }
        match self.stage_bytes(project, &bytes, kind) {
            Ok(Ok(row)) => {
                self.keep_name(&row.id, name);
                self.staged_msg(project, name, &row, &bytes)
            }
            Ok(Err(r)) => refused(r),
            Err(e) => {
                eprintln!("a file was not staged: {e:#}");
                refused(InboxRefusal::Unreadable)
            }
        }
    }

    fn keep_name(&self, id: &str, name: &str) {
        let mut names = self.names.lock().unwrap();
        if names.len() >= NAMES_MAX {
            names.clear();
        }
        let name: String = name.chars().take(200).collect();
        names.insert(id.to_owned(), name);
    }

    pub(crate) fn staged_msg(&self, project: &str, name: &str, row: &InboxRow, bytes: &[u8]) -> ServerMsg {
        let kind = word_kind(&row.kind);
        let wh = image::size(kind, &bytes[..bytes.len().min(kaava_ipc::mockups::HEADER_BYTES)]);
        ServerMsg::InboxStaged { project: project.to_owned(), name: name.to_owned(), id: Some(row.id.clone()), path: Some(row.path.clone()), sha256: Some(row.sha256.clone()), bytes: Some(row.bytes), kind: Some(kind), w: wh.map(|x| x.0), h: wh.map(|x| x.1), refused: None }
    }

    /// `bytes` (of type `kind`) staged for `project`: its row, the one already staged with the same
    /// bytes, or [`InboxRefusal::TooMany`].
    pub(crate) fn stage_bytes(&self, project: &str, bytes: &[u8], kind: MockupFileKind) -> Result<std::result::Result<InboxRow, InboxRefusal>> {
        let key = crate::plan_watch::key_of(project);
        let sha = crate::cos::specrev::hex(&Sha256::digest(bytes));
        let (k, s) = (key.clone(), sha.clone());
        let (now, rows) = self.store.exec(move |db| Ok((db.now_ms(), crate::state::mockups::inbox_rows(db, &k)?)))?;
        if let Some(r) = rows.iter().find(|r| r.sha256 == s && r.state == "staged" && Path::new(&r.path).is_file()) {
            return Ok(Ok(r.clone()));
        }
        if rows.iter().filter(|r| r.state == "staged").count() >= INBOX_MAX_FILES {
            return Ok(Err(InboxRefusal::TooMany));
        }
        let Some(ext) = ext_of(kind) else { return Ok(Err(InboxRefusal::WrongType)) };
        let base = format!("{}-{}", stamp(now), &sha[..8]);
        let dir = folder(&self.data, INBOX_DIR, project);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{base}.{ext}"));
        // Written whole beside it, then moved into place: a half-written file is never staged.
        let part = dir.join(format!("{base}.{ext}.part"));
        std::fs::write(&part, bytes)?;
        std::fs::rename(&part, &path)?;
        let row = InboxRow { id: format!("ib-{base}"), project: key, path: path.to_string_lossy().into_owned(), sha256: sha, bytes: bytes.len() as u64, kind: kind_word(kind).into(), at: now, state: "staged".into(), copied_to: None };
        let r = row.clone();
        if let Err(e) = self.store.exec(move |db| crate::state::mockups::inbox_insert(db, &r)) {
            let _ = std::fs::remove_file(&path);
            return Err(e);
        }
        Ok(Ok(row))
    }

    /// [`kaava_ipc::ClientMsg::InboxRemove`]: staged file `id` deleted (its row and its file); the
    /// project's entries after it.
    pub fn remove(&self, id: &str) -> Result<ServerMsg> {
        let i = id.to_owned();
        let Some(row) = self.store.exec(move |db| crate::state::mockups::inbox_get(db, &i))? else { bail!("inbox_remove: no staged file {id}") };
        self.delete_file(&row.path);
        let i = id.to_owned();
        self.store.exec(move |db| crate::state::mockups::inbox_delete(db, &i))?;
        self.names.lock().unwrap().remove(id);
        self.state(&row.project)
    }

    /// Deletes a file of the inbox (only one under its folder: a row's path is never trusted
    /// further).
    fn delete_file(&self, path: &str) {
        let p = PathBuf::from(path);
        if p.starts_with(self.data.join(INBOX_DIR)) {
            let _ = std::fs::remove_file(p);
        }
    }

    /// [`ServerMsg::InboxState`]: project `project`'s staged and copied files.
    pub fn state(&self, project: &str) -> Result<ServerMsg> {
        let key = crate::plan_watch::key_of(project);
        let rows = self.store.exec(move |db| crate::state::mockups::inbox_rows(db, &key))?;
        let entries = rows
            .iter()
            .map(|r| InboxEntry { id: r.id.clone(), name: self.name_of(&r.id), state: if r.state == "copied" { InboxEntryState::Copied } else { InboxEntryState::Staged }, copied_to: r.copied_to.clone() })
            .collect();
        Ok(ServerMsg::InboxState { project: project.to_owned(), entries })
    }

    /// The `cos` watch built project `project`, read at `at` (the project, or its lead's worktree)
    /// with its Chief of Staff folder `folder` (relative): each staged file whose copy is in
    /// `{folder}/mockups\` or `{folder}/shots\` (same size, then same sha256) is marked copied and
    /// Kaava's copy deleted. True when one was. A file of another size is never read.
    pub fn confirm(&self, project: &str, at: &Path, folder: &str) -> bool {
        let key = crate::plan_watch::key_of(project);
        let Ok(rows) = self.store.exec(move |db| crate::state::mockups::inbox_rows(db, &key)) else { return false };
        let staged: Vec<&InboxRow> = rows.iter().filter(|r| r.state == "staged").collect();
        if staged.is_empty() {
            return false;
        }
        let mut any = false;
        for sub in ["mockups", "shots"] {
            let dir = at.join(folder.replace('/', "\\")).join(sub);
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.filter_map(Result::ok).take(1000) {
                let Ok(meta) = e.metadata() else { continue };
                if !meta.is_file() {
                    continue;
                }
                let same_size: Vec<&&InboxRow> = staged.iter().filter(|r| r.bytes == meta.len()).collect();
                if same_size.is_empty() {
                    continue;
                }
                let Some(sha) = self.hash(&e.path(), &meta) else { continue };
                for r in same_size.into_iter().filter(|r| r.sha256 == sha) {
                    let to = format!("{}/{sub}/{}", folder.trim_end_matches('/'), e.file_name().to_string_lossy());
                    let (id, t) = (r.id.clone(), to.clone());
                    if self.store.exec(move |db| crate::state::mockups::inbox_copied(db, &id, &t)).is_ok() {
                        self.delete_file(&r.path);
                        any = true;
                    }
                }
            }
        }
        any
    }

    /// `p`'s sha256, once per size and time.
    fn hash(&self, p: &Path, meta: &std::fs::Metadata) -> Option<String> {
        let (mtime, len) = (meta.modified().ok(), meta.len());
        if let Some((t, l, h)) = self.hashed.lock().unwrap().get(p)
            && *t == mtime
            && *l == len
        {
            return Some(h.clone());
        }
        if len > INBOX_MAX_BYTES {
            return None;
        }
        let b = std::fs::read(p).ok()?;
        self.hashes.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let h = crate::cos::specrev::hex(&Sha256::digest(&b));
        let mut m = self.hashed.lock().unwrap();
        if m.len() >= 1024 {
            m.clear();
        }
        m.insert(p.to_path_buf(), (mtime, len, h.clone()));
        Some(h)
    }
}

/// Expiry (§3.6), on the state thread: every row staged more than [`INBOX_DAYS`] ago, and its file
/// (only under `data\inbox\`), deleted. Returns how many.
pub fn expire(db: &mut Db, data: &Path) -> Result<usize> {
    let before = db.now_ms() - i64::from(INBOX_DAYS) * 86_400_000;
    let old = crate::state::mockups::inbox_older(db, before)?;
    for r in &old {
        let p = PathBuf::from(&r.path);
        if p.starts_with(data.join(INBOX_DIR)) {
            let _ = std::fs::remove_file(p);
        }
        crate::state::mockups::inbox_delete(db, &r.id)?;
    }
    Ok(old.len())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    };

    use super::*;
    use crate::state::Store;

    pub(crate) struct Fixture {
        pub dir: tempfile::TempDir,
        pub hub: Arc<Hub>,
        pub clock: Arc<AtomicI64>,
        pub project: PathBuf,
        pub store: Arc<Store>,
    }

    pub(crate) fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let project = dir.path().join("proj");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::create_dir_all(project.join("docs").join("cos")).unwrap();
        let clock = Arc::new(AtomicI64::new(1_795_966_200_000));
        let c = Arc::clone(&clock);
        let store = Arc::new(Store::open_with(&state, Arc::new(move || c.load(Ordering::SeqCst))).unwrap());
        let hub = Hub::new(Arc::clone(&store)).unwrap();
        Fixture { dir, hub, clock, project, store }
    }

    fn png(w: u32, h: u32, len: usize) -> Vec<u8> {
        let mut b = image::tests::png(w, h);
        b.resize(len, 1);
        b
    }

    fn staged(m: &ServerMsg) -> (Option<String>, Option<String>, Option<InboxRefusal>) {
        let ServerMsg::InboxStaged { id, path, refused, .. } = m else { panic!("{m:?}") };
        (id.clone(), path.clone(), *refused)
    }

    fn entries(m: &ServerMsg) -> Vec<(String, Option<String>, InboxEntryState, Option<String>)> {
        let ServerMsg::InboxState { entries, .. } = m else { panic!("{m:?}") };
        entries.iter().map(|e| (e.id.clone(), e.name.clone(), e.state, e.copied_to.clone())).collect()
    }

    /// §3.6: a dropped file is copied into Kaava's data folder (never the project), hashed, sized
    /// from its header, named by its time and hash; the same bytes again are the same entry; a
    /// pasted file's bytes too. The original name is only in memory.
    #[test]
    fn a_file_is_staged_in_kaavas_folder_only() {
        let f = fixture();
        let p = f.project.to_string_lossy().into_owned();
        let drop = f.dir.path().join("Drop").join("themes-v2.png");
        std::fs::create_dir_all(drop.parent().unwrap()).unwrap();
        std::fs::write(&drop, png(1536, 1024, 5000)).unwrap();
        let before = crate::cos::tests::tree_hash(&f.project);
        let m = f.hub.stage(&p, &InboxFrom::Path(drop.to_string_lossy().into_owned()), "themes-v2.png");
        let ServerMsg::InboxStaged { id: Some(id), path: Some(path), sha256: Some(sha), bytes: Some(5000), kind: Some(MockupFileKind::Png), w: Some(1536), h: Some(1024), refused: None, .. } = &m else { panic!("{m:?}") };
        assert!(Path::new(path).starts_with(f.hub.data().join(INBOX_DIR)), "{path}");
        assert!(!path.contains("themes") && !path.contains("proj"), "no name in the path: {path}");
        assert!(id.starts_with("ib-") && id.ends_with(&sha[..8]) && path.ends_with(&format!("{}.png", &id[3..])));
        assert_eq!(std::fs::read(path).unwrap(), std::fs::read(&drop).unwrap());
        assert_eq!(crate::cos::tests::tree_hash(&f.project), before, "CM2: nothing in the project");
        // Again: the same entry, no second copy.
        assert_eq!(staged(&f.hub.stage(&p, &InboxFrom::Path(drop.to_string_lossy().into_owned()), "again.png")).0.as_deref(), Some(id.as_str()));
        // Pasted bytes.
        let b64 = base64::engine::general_purpose::STANDARD.encode(png(10, 20, 100));
        let (id2, _, r) = staged(&f.hub.stage(&p, &InboxFrom::Bytes(b64), "pasted.png"));
        assert!(id2.is_some() && r.is_none());
        let e = entries(&f.hub.state(&p).unwrap());
        assert_eq!(e.iter().map(|x| (x.1.as_deref(), x.2)).collect::<Vec<_>>(), [(Some("again.png"), InboxEntryState::Staged), (Some("pasted.png"), InboxEntryState::Staged)]);
        // CM7: the rows hold no name.
        f.store.close().unwrap();
        for e in std::fs::read_dir(f.dir.path().join("state")).unwrap().flatten().filter(|e| e.path().is_file()) {
            let bytes = std::fs::read(e.path()).unwrap();
            assert!(!bytes.windows(9).any(|w| w == b"themes-v2" || w == b"pasted.pn"), "{}", e.path().display());
        }
    }

    /// Every refusal says why and stages nothing: a type not of §3.3, bytes that aren't the type
    /// they're named, no such file, a relative path, over 20 MB (by the path's size and by the
    /// base64's length), bad base64, and an 11th file.
    #[test]
    fn a_file_that_cant_be_staged_is_refused_with_why() {
        let f = fixture();
        let p = f.project.to_string_lossy().into_owned();
        let d = f.dir.path().join("Drop");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("brief.pdf"), b"%PDF").unwrap();
        std::fs::write(d.join("fake.png"), b"<html>not a png</html>").unwrap();
        let big = std::fs::File::create(d.join("big.png")).unwrap();
        big.set_len(INBOX_MAX_BYTES + 1).unwrap();
        let path = |n: &str| InboxFrom::Path(d.join(n).to_string_lossy().into_owned());
        let r = |m: ServerMsg| staged(&m).2;
        assert_eq!(r(f.hub.stage(&p, &path("brief.pdf"), "brief.pdf")), Some(InboxRefusal::WrongType));
        assert_eq!(r(f.hub.stage(&p, &path("fake.png"), "fake.png")), Some(InboxRefusal::WrongType));
        assert_eq!(r(f.hub.stage(&p, &path("none.png"), "none.png")), Some(InboxRefusal::NotFound));
        assert_eq!(r(f.hub.stage(&p, &InboxFrom::Path("Drop\\x.png".into()), "x.png")), Some(InboxRefusal::NotFound));
        assert_eq!(r(f.hub.stage(&p, &path("big.png"), "big.png")), Some(InboxRefusal::TooLarge));
        let huge = "A".repeat((INBOX_MAX_BYTES as usize / 3) * 4 + 16);
        assert_eq!(r(f.hub.stage(&p, &InboxFrom::Bytes(huge), "x.png")), Some(InboxRefusal::TooLarge));
        assert_eq!(r(f.hub.stage(&p, &InboxFrom::Bytes("not base64!".into()), "x.png")), Some(InboxRefusal::Unreadable));
        assert_eq!(r(f.hub.stage(&p, &InboxFrom::Bytes("AAAA".into()), "x.docx")), Some(InboxRefusal::WrongType));
        assert!(entries(&f.hub.state(&p).unwrap()).is_empty() && !f.hub.data().join(INBOX_DIR).exists(), "nothing staged");
        // The boundary: exactly 20 MB is staged; ten files, then the eleventh is refused.
        let exact = png(1, 1, INBOX_MAX_BYTES as usize);
        std::fs::write(d.join("exact.png"), &exact).unwrap();
        assert_eq!(r(f.hub.stage(&p, &path("exact.png"), "exact.png")), None);
        for i in 0..INBOX_MAX_FILES - 1 {
            let b = base64::engine::general_purpose::STANDARD.encode(png(1, 1, 100 + i));
            assert_eq!(r(f.hub.stage(&p, &InboxFrom::Bytes(b), "n.png")), None, "{i}");
        }
        let b = base64::engine::general_purpose::STANDARD.encode(png(1, 1, 99));
        assert_eq!(r(f.hub.stage(&p, &InboxFrom::Bytes(b), "n.png")), Some(InboxRefusal::TooMany));
    }

    /// Copied ✓ (§3.6, CM6): the lead's copy in `{root}/mockups/` with the staged file's size and
    /// hash marks it copied and deletes Kaava's copy; a file of another size is never read; one of
    /// the same size and other bytes is hashed once and matches nothing.
    #[test]
    fn the_leads_copy_is_confirmed_by_size_then_hash() {
        let f = fixture();
        let p = f.project.to_string_lossy().into_owned();
        let bytes = png(1536, 1024, 4000);
        let (id, path, _) = staged(&f.hub.stage(&p, &InboxFrom::Bytes(base64::engine::general_purpose::STANDARD.encode(&bytes)), "themes-v2.png"));
        let (id, path) = (id.unwrap(), path.unwrap());
        let m = f.project.join("docs").join("cos").join("mockups");
        std::fs::create_dir_all(&m).unwrap();
        std::fs::write(m.join("index.md"), "# Mockups\n").unwrap();
        std::fs::write(m.join("other.png"), png(5, 5, 4000)).unwrap();
        assert!(!f.hub.confirm(&p, &f.project, "docs/cos"));
        assert_eq!(f.hub.hashes(), 1, "only the same-size file was hashed");
        assert!(!f.hub.confirm(&p, &f.project, "docs/cos"));
        assert_eq!(f.hub.hashes(), 1, "and only once");
        std::fs::write(m.join("2026-11-29-themes.png"), &bytes).unwrap();
        assert!(f.hub.confirm(&p, &f.project, "docs/cos"));
        assert!(!Path::new(&path).exists(), "Kaava's copy deleted");
        assert_eq!(entries(&f.hub.state(&p).unwrap()), [(id.clone(), Some("themes-v2.png".to_owned()), InboxEntryState::Copied, Some("docs/cos/mockups/2026-11-29-themes.png".to_owned()))]);
        assert!(!f.hub.confirm(&p, &f.project, "docs/cos"), "nothing staged: nothing read");
        // Remove: the row goes too; an unknown id is an error.
        assert!(entries(&f.hub.remove(&id).unwrap()).is_empty());
        assert!(f.hub.remove("ib-none").is_err());
    }

    /// Gone (§3.6, CM7): after 7 days (the boundary exclusive), on Remove, and by Clear all; only
    /// the inbox's own files are deleted.
    #[test]
    fn the_inbox_empties_after_seven_days_and_by_clear_all() {
        let f = fixture();
        let p = f.project.to_string_lossy().into_owned();
        let stage = |n: usize| staged(&f.hub.stage(&p, &InboxFrom::Bytes(base64::engine::general_purpose::STANDARD.encode(png(1, 1, 100 + n))), "a.png")).1.unwrap();
        let first = stage(0);
        f.clock.fetch_add(86_400_000, Ordering::SeqCst);
        let second = stage(1);
        let data = f.hub.data().to_path_buf();
        let run = |d: &Path| {
            let d = d.to_path_buf();
            f.store.exec(move |db| expire(db, &d)).unwrap()
        };
        f.clock.fetch_add(6 * 86_400_000, Ordering::SeqCst);
        assert_eq!(run(&data), 0, "exactly 7 days: kept");
        f.clock.fetch_add(1, Ordering::SeqCst);
        assert_eq!(run(&data), 1);
        assert!(!Path::new(&first).exists() && Path::new(&second).exists());
        // Clear all: the rows and the folder.
        f.store.exec(crate::state::expiry::clear_all).unwrap();
        assert!(entries(&f.hub.state(&p).unwrap()).is_empty());
        assert!(!data.join(INBOX_DIR).exists() && !Path::new(&second).exists());
        assert!(data.join("state.db").exists(), "the database stays");
    }

    #[test]
    fn a_stamp_is_local_time() {
        let s = stamp(1_795_966_200_000);
        assert_eq!(s.len(), 15);
        assert_eq!(&s[8..9], "-");
    }
}
