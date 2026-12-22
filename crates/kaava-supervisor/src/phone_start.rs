//! Starting a session from the phone (`docs/plans/2026-11-27-phone-companion.md`, "Decided
//! 2026-11-27: start from phone"; `kaava_ipc::phone_start`). Two actions, each through the path a
//! desktop click takes, with every check that path has, and only while the desktop's setting
//! "Allow starting sessions from my phone" (`phone_start`) is on:
//!
//! - **New session in a project** ([`start`]): a new Claude tab's own spec
//!   (`programs::spawn_spec_profiled`, so `claude` resolves as for "New Claude tab") in the
//!   binder's primary folder; isolated, `SessionManager::spawn_isolated_with`, the one place that
//!   adds `--worktree <name>` (`worktree.rs`), with Kaava's own name. No argument else, ever.
//! - **Resume** ([`resume`]): `SessionManager::resume_check` then `resume_agent` in
//!   `ResumeMode::Resume` only, so exactly `resume.rs`'s `--resume <id>`: never Fork, never
//!   Choose, never `--continue`.
//!
//! The order of the checks: the setting (off: nothing else is looked at, nothing is written),
//! the device, the ids, the rate limit ([`Limiter`]: at most 3 per device per 10 minutes, taken
//! only by a start that passed the others), then the spawn. Every start that got that far is
//! recorded ([`record`]: a row in `phone_starts`, migration 0012) and its tab carries
//! `started_from`, restored with it ([`started_from_all`]). The bridge's role can't change the
//! setting: `set_setting` is refused for it (`bridge::rule`).

use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, Weak},
};

use anyhow::Result;
use kaava_ipc::{
    MAX_PHONE_STARTS, PHONE_START_SETTING, PHONE_START_WINDOW_MS, PhoneDevice, Program, ResumeMode, ResumeSession, ServerMsg, SessionId, StartBinder, StartOptions, StartProfile, StartRefusal, StartResumable, StartSession, StartedFrom,
    phone_start::{PHONE_START_COLS, PHONE_START_ROWS},
};
use rusqlite::{OptionalExtension, params};

use crate::{
    backlog::Backlog,
    session::SessionManager,
    state::{Db, Store},
};

/// The most rows `phone_starts` keeps (the oldest go first).
pub const AUDIT_ROWS: i64 = 500;

/// The rate limit, per device, in memory: at most [`MAX_PHONE_STARTS`] in any
/// [`PHONE_START_WINDOW_MS`].
#[derive(Debug, Default)]
pub struct Limiter {
    starts: Mutex<HashMap<String, VecDeque<u64>>>,
}

impl Limiter {
    /// Takes one start for `device` at `now` (Unix ms), or says when the next may go. Checked and
    /// taken under one lock, so two starts at once can't both take the last one.
    pub fn take(&self, device: &str, now: u64) -> std::result::Result<(), u64> {
        let mut all = self.starts.lock().unwrap();
        let q = all.entry(device.to_owned()).or_default();
        while q.front().is_some_and(|t| now.saturating_sub(*t) >= PHONE_START_WINDOW_MS) {
            q.pop_front();
        }
        if q.len() >= MAX_PHONE_STARTS {
            return Err(q.front().copied().unwrap_or(now) + PHONE_START_WINDOW_MS);
        }
        q.push_back(now);
        Ok(())
    }
}

/// What the server shares for this feature: the limiter, the connections that asked for the
/// options (told again when the setting changes), and the desktops to tell of a phone start.
#[derive(Default)]
pub struct Hub {
    pub limiter: Limiter,
    watchers: Mutex<Vec<Weak<Backlog>>>,
    desktops: Mutex<Vec<Weak<Backlog>>>,
}

impl Hub {
    /// `backlog` asked for the options: it is told again on each change of the setting.
    pub fn watch(&self, backlog: &Arc<Backlog>) {
        add(&self.watchers, backlog);
    }

    /// `backlog` is a desktop (it loaded its state, and isn't the bridge): it is told of each start.
    pub fn desktop(&self, backlog: &Arc<Backlog>) {
        add(&self.desktops, backlog);
    }

    /// The connections watching the options now.
    pub fn watchers(&self) -> Vec<Arc<Backlog>> {
        live(&self.watchers)
    }

    /// Tells every desktop of a start (`but`: the connection that asked, told already).
    pub fn tell_desktops(&self, m: &ServerMsg, but: &Arc<Backlog>) {
        for b in live(&self.desktops) {
            if !Arc::ptr_eq(&b, but) {
                b.send(m.clone());
            }
        }
    }

    /// A connection ended.
    pub fn forget(&self, backlog: &Arc<Backlog>) {
        for list in [&self.watchers, &self.desktops] {
            list.lock().unwrap().retain(|w| w.strong_count() > 0 && !std::ptr::eq(w.as_ptr(), Arc::as_ptr(backlog)));
        }
    }
}

pub(crate) fn add(list: &Mutex<Vec<Weak<Backlog>>>, backlog: &Arc<Backlog>) {
    let mut l = list.lock().unwrap();
    l.retain(|w| w.strong_count() > 0);
    if !l.iter().any(|w| std::ptr::eq(w.as_ptr(), Arc::as_ptr(backlog))) {
        l.push(Arc::downgrade(backlog));
    }
}

pub(crate) fn live(list: &Mutex<Vec<Weak<Backlog>>>) -> Vec<Arc<Backlog>> {
    list.lock().unwrap().iter().filter_map(Weak::upgrade).collect()
}

/// Whether the setting is on in `store` (no store: off).
pub fn allowed(store: Option<&Arc<Store>>) -> bool {
    let Some(store) = store else { return false };
    store.exec(|db| Ok(db.conn().query_row("SELECT value FROM settings WHERE key = ?1", [PHONE_START_SETTING], |r| r.get::<_, String>(0)).optional()?)).ok().flatten().is_some_and(|v| v == "on")
}

/// What the phone may start now: off, nothing; on, the open binders, the profiles (id and name),
/// and the ended Claude sessions whose Resume checks pass. Blocking (the checks read Claude's
/// folder): off the runtime.
pub fn options(manager: &SessionManager) -> ServerMsg {
    let off = ServerMsg::StartOptions(StartOptions { on: false, binders: Vec::new(), profiles: Vec::new(), resumable: Vec::new() });
    let Some(store) = manager.store().filter(|s| allowed(Some(s))) else { return off };
    let Ok((binders, profiles)) = store.exec(|db| Ok((crate::binders::store::list(db)?, crate::state::profiles::list(db)?))) else { return off };
    let binders = binders
        .into_iter()
        .filter(|b| b.open)
        .filter_map(|b| {
            let folder = b.primary()?.path.clone();
            let isolate = crate::agents::claude::worktree::repo_root(std::path::Path::new(&folder)).is_some();
            Some(StartBinder { id: b.id.clone(), name: b.shown_name(), folder, isolate })
        })
        .collect();
    let profiles = profiles.into_iter().map(|p| StartProfile { id: p.id, name: p.name }).collect();
    let resumable = manager
        .list_with_restored()
        .into_iter()
        .filter(|s| s.program == Program::Claude && !s.alive)
        .filter_map(|s| {
            let conversation_id = manager.link_of(s.session_id)?.conversation_id?;
            match manager.resume_check(s.session_id) {
                ServerMsg::ResumeReady { folder, .. } => Some(StartResumable { session_id: s.session_id, conversation_id, folder }),
                _ => None,
            }
        })
        .collect();
    ServerMsg::StartOptions(StartOptions { on: true, binders, profiles, resumable })
}

fn refused(reason: StartRefusal) -> ServerMsg {
    ServerMsg::StartRefused { reason, session_id: None, retry_at: None, resume: None }
}

/// The checks every start makes first: the setting, then the device. `Ok`: the device.
fn gate(manager: &SessionManager, device: Option<PhoneDevice>) -> std::result::Result<PhoneDevice, StartRefusal> {
    if !allowed(manager.store()) {
        return Err(StartRefusal::Off);
    }
    device.filter(PhoneDevice::valid).ok_or(StartRefusal::NotAllowed)
}

/// A new Claude session from the phone (see the module docs). The reply to send.
pub fn start(manager: &SessionManager, limiter: &Limiter, req: StartSession, now: u64) -> ServerMsg {
    let device = match gate(manager, req.device) {
        Ok(d) => d,
        Err(r) => return refused(r),
    };
    let Some(store) = manager.store() else { return refused(StartRefusal::Off) };
    let id = req.binder_id.clone();
    // An open binder only: what the options listed (a closed one is under All projects… on the PC).
    let binder = store.exec(move |db| crate::binders::store::get(db, &id)).ok().flatten().filter(|b| b.open);
    let Some(folder) = binder.as_ref().and_then(|b| b.primary()).map(|r| r.path.clone()) else { return refused(StartRefusal::UnknownBinder) };
    if !std::path::Path::new(&folder).is_dir() {
        return refused(StartRefusal::FolderMissing);
    }
    // The profile named (an id from the list, or "Your environment"), else the project's default,
    // as a desktop "New Claude tab" chooses. It sets environment variables only.
    let Ok(chosen) = manager.choose_profile(req.profile_id.as_deref(), Some(&folder)) else { return refused(StartRefusal::UnknownProfile) };
    // Isolated needs a repository (worktree.rs checks the rest at the spawn): said before a start is taken.
    if req.isolated && crate::agents::claude::worktree::repo_root(std::path::Path::new(&folder)).is_none() {
        return refused(StartRefusal::NotIsolated);
    }
    if let Err(retry_at) = limiter.take(&device.id, now) {
        return ServerMsg::StartRefused { reason: StartRefusal::RateLimited, session_id: None, retry_at: Some(retry_at), resume: None };
    }
    let model = manager.project_model_vars(Some(&folder));
    let spawned = crate::programs::spawn_spec_profiled(Program::Claude, Some(folder.clone()), PHONE_START_COLS, PHONE_START_ROWS, chosen.as_ref(), &manager.secrets())
        .map_err(|e| anyhow::anyhow!(e))
        .and_then(|(mut spec, keys)| {
            crate::project_model::apply(&mut spec, &model);
            let launch = crate::profiles::Launch::new(chosen.as_ref(), keys);
            if req.isolated { manager.spawn_isolated_with(spec, "", launch).map(|(info, _)| info) } else { manager.spawn_with(Program::Claude, spec, launch) }
        });
    let row = Row { at: now, kind: if req.isolated { "start_isolated" } else { "start" }, device: &device, binder_id: Some(&req.binder_id), from: None };
    match spawned {
        Ok(info) => {
            let info = manager.set_started_from(info.session_id, StartedFrom { device: device.name.clone(), at: now }).unwrap_or(info);
            record(store, &row, info.key.as_deref(), true);
            ServerMsg::PhoneStarted { session: info, from: None }
        }
        Err(e) => {
            record(store, &row, None, false);
            // Its worktree's checks (worktree.rs `Refused`) say "not isolated: ..."; their words name
            // the folder, so the phone gets the reason only.
            refused(if format!("{e:#}").starts_with("not isolated") { StartRefusal::NotIsolated } else { StartRefusal::Failed })
        }
    }
}

/// Resume from the phone (see the module docs). The reply to send.
pub fn resume(manager: &SessionManager, limiter: &Limiter, req: ResumeSession, now: u64) -> ServerMsg {
    let device = match gate(manager, req.device) {
        Ok(d) => d,
        Err(r) => return refused(r),
    };
    let Some(store) = manager.store() else { return refused(StartRefusal::Off) };
    let id = req.session_id;
    let not = |resume| ServerMsg::StartRefused { reason: StartRefusal::NotResumable, session_id: Some(id), retry_at: None, resume };
    // An ended Claude tab the supervisor has (its own list), with a conversation.
    let ended = manager.list_with_restored().into_iter().find(|s| s.session_id == id).filter(|s| s.program == Program::Claude && !s.alive);
    let Some(old) = ended else { return not(None) };
    // Phase 1's checks first (linked, a transcript, no live writer, its folder): only a Resume in
    // its own checked folder, never Fork nor Choose.
    match manager.resume_check(id) {
        ServerMsg::ResumeReady { .. } => {}
        ServerMsg::ResumeRefused { reason, .. } => return not(Some(reason)),
        _ => return not(None),
    }
    if let Err(retry_at) = limiter.take(&device.id, now) {
        return ServerMsg::StartRefused { reason: StartRefusal::RateLimited, session_id: Some(id), retry_at: Some(retry_at), resume: None };
    }
    let row = Row { at: now, kind: "resume", device: &device, binder_id: None, from: old.key.as_deref() };
    // `resume_agent` runs the checks again under its own spawn (a writer may have started since).
    match manager.resume_agent(id, ResumeMode::Resume, None, None, None) {
        Ok(ServerMsg::Resumed { from, session }) => {
            let session = manager.set_started_from(session.session_id, StartedFrom { device: device.name.clone(), at: now }).unwrap_or(session);
            record(store, &row, session.key.as_deref(), true);
            ServerMsg::PhoneStarted { session, from: Some(from) }
        }
        Ok(ServerMsg::ResumeRefused { reason, .. }) => {
            record(store, &row, None, false);
            not(Some(reason))
        }
        _ => {
            record(store, &row, None, false);
            ServerMsg::StartRefused { reason: StartRefusal::Failed, session_id: Some(id), retry_at: None, resume: None }
        }
    }
}

/// One audit row's facts.
struct Row<'a> {
    at: u64,
    kind: &'static str,
    device: &'a PhoneDevice,
    binder_id: Option<&'a str>,
    /// A Resume's ended tab, by its key.
    from: Option<&'a str>,
}

/// Records a start that passed the checks (`started`: its process started, as `session`).
fn record(store: &Arc<Store>, row: &Row<'_>, session: Option<&str>, started: bool) {
    let (at, kind, device_id, device_name) = (row.at as i64, row.kind, row.device.id.clone(), row.device.name.clone());
    let (binder, from, session) = (row.binder_id.map(str::to_owned), row.from.map(str::to_owned), session.map(str::to_owned));
    store.submit(move |db| {
        let r = db.conn().execute(
            "INSERT INTO phone_starts (at, kind, device_id, device_name, binder_id, from_uuid, session_uuid, outcome) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![at, kind, device_id, device_name, binder, from, session, if started { "started" } else { "failed" }],
        );
        let r = r.and_then(|_| db.conn().execute("DELETE FROM phone_starts WHERE id <= (SELECT max(id) FROM phone_starts) - ?1", [AUDIT_ROWS]));
        if let Err(e) = r {
            eprintln!("state.db: could not record a start from the phone: {e}");
        }
    });
}

/// Every tab started from a phone, by its key (for the restored tabs' `started_from`).
pub fn started_from_all(db: &mut Db) -> Result<HashMap<String, StartedFrom>> {
    let mut stmt = db.conn().prepare("SELECT session_uuid, device_name, at FROM phone_starts WHERE outcome = 'started' AND session_uuid IS NOT NULL ORDER BY id")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, StartedFrom { device: r.get(1)?, at: r.get::<_, i64>(2)?.max(0) as u64 })))?;
    let mut out = HashMap::new();
    for row in rows {
        let (k, v) = row?;
        out.insert(k, v);
    }
    Ok(out)
}

/// The id of the session a reply names, if it started one.
pub fn started(m: &ServerMsg) -> Option<SessionId> {
    match m {
        ServerMsg::PhoneStarted { session, .. } => Some(session.session_id),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u64 = PHONE_START_WINDOW_MS;

    #[test]
    fn three_starts_per_device_per_ten_minutes_and_the_fourth_is_told_when() {
        let l = Limiter::default();
        let t0 = 1_800_000_000_000;
        for k in 0..3 {
            assert_eq!(l.take("phone-a", t0 + k * 1000), Ok(()), "start {k}");
        }
        assert_eq!(l.take("phone-a", t0 + 5000), Err(t0 + W), "the fourth, told when the first leaves the window");
        assert_eq!(l.take("phone-b", t0 + 5000), Ok(()), "per device");
        // The boundary: one ms before the first leaves, still refused; at the window, taken.
        assert_eq!(l.take("phone-a", t0 + W - 1), Err(t0 + W));
        assert_eq!(l.take("phone-a", t0 + W), Ok(()));
        assert_eq!(l.take("phone-a", t0 + W), Err(t0 + 1000 + W), "a refusal takes nothing");
    }
}
