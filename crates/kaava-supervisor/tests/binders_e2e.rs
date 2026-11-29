//! Project binders end to end (docs/plans/2026-11-27-project-binders.md, Task 4): the `binders`
//! messages on a real server and manager with a scratch `state.db`, real shells in scratch folders.
//! No Claude: a worktree tab is a shell in Claude Code's worktree folder (the adapter's rule, M4).
//! Every wait is bounded.
mod common;
mod scratch_git;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use common::{Client, Frame};
use kaava_ipc::{BinderVia, ClientMsg, MembershipEntry, Program, ServerMsg, SessionId, TabRecord, WorktreeRepo};
use kaava_supervisor::{
    binders::hub::Hub,
    server::{ServerConfig, serve_with},
    session::SessionManager,
    state::Store,
};
use tokio::{net::TcpListener, sync::Notify, task::JoinHandle};

const TOKEN: &str = "binders-e2e-token-binders-e2e-token-binders-e2e-token-0123456789ab";

struct Server {
    port: u16,
    manager: Arc<SessionManager>,
    hub: Arc<Mutex<Option<Arc<Hub>>>>,
    task: JoinHandle<anyhow::Result<()>>,
}

impl Server {
    fn hub(&self) -> Arc<Hub> {
        self.hub.lock().unwrap().clone().expect("the binders hub")
    }

    /// Ends every session and the server (bounded: kill_all's own limits).
    async fn stop(self) {
        let m = Arc::clone(&self.manager);
        tokio::task::spawn_blocking(move || m.kill_all()).await.unwrap();
        self.task.abort();
        let _ = self.task.await;
    }
}

async fn start(state: &Path) -> Server {
    common::bundled_conpty();
    let store = Arc::new(Store::open(state).unwrap());
    let manager = Arc::new(SessionManager::new(1 << 20).with_store(store).unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let hub = Arc::new(Mutex::new(None));
    let config = ServerConfig { binders_hub: Some(Arc::clone(&hub)), ..ServerConfig::default() };
    let task = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), config));
    Server { port, manager, hub, task }
}

/// A connection, and whether its welcome listed the feature.
async fn connect(port: u16) -> (Client, bool) {
    let mut c = Client::connect_raw(port).await;
    c.send(&ClientMsg::Hello { token: TOKEN.into(), role: None }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Welcome { features, .. }) => (c, features.iter().any(|f| f == kaava_ipc::FEATURE_BINDERS)),
        other => panic!("expected welcome, got {other:?}"),
    }
}

/// Scratch folders: `api` (with Claude Code's worktree folder `kaava-s03` in it), `web`, `infra`,
/// `notes`.
fn folders() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("Shop");
    for f in [r"api\.claude\worktrees\kaava-s03", "web", "infra", "notes"] {
        std::fs::create_dir_all(work.join(f)).unwrap();
    }
    (dir, work)
}

fn p(work: &Path, f: &str) -> String {
    work.join(f).to_string_lossy().into_owned()
}

async fn spawn_in(c: &mut Client, folder: &str) -> (SessionId, String) {
    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: Some(folder.into()), cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    (session.session_id, session.key.unwrap())
}

async fn save(c: &mut Client, id: Option<&str>, name: Option<&str>, roots: &[String]) -> String {
    c.send(&ClientMsg::SaveBinder { id: id.map(Into::into), name: name.map(Into::into), roots: roots.to_vec(), primary: None, take: false }).await;
    match c.expect(|m| matches!(m, ServerMsg::BinderSaved { .. } | ServerMsg::BinderRefused { .. })).await {
        ServerMsg::BinderSaved { id } => id,
        other => panic!("refused: {other:?}"),
    }
}

/// Waits (up to 15 s) for every session of `ids` to have ended.
async fn ended(m: &SessionManager, ids: &[SessionId]) {
    let end = tokio::time::Instant::now() + Duration::from_secs(15);
    while ids.iter().any(|id| m.is_alive(*id)) {
        assert!(tokio::time::Instant::now() < end, "a killed session did not end");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Every message for `for_` (bounded), output frames dropped.
async fn collect(c: &mut Client, for_: Duration) -> Vec<ServerMsg> {
    let end = tokio::time::Instant::now() + for_;
    let mut out = Vec::new();
    while let Ok(f) = tokio::time::timeout_at(end, c.next()).await {
        match f {
            Frame::Msg(m) => out.push(m),
            Frame::Output(..) => {}
            Frame::Closed => break,
        }
    }
    out
}

/// [`collect`], after the messages a request's reply was waited past since the last take (see
/// [`collect_entries`]): what a change sent is counted whether it came before that reply or after.
async fn collect_after(c: &mut Client, for_: Duration) -> Vec<ServerMsg> {
    let mut all = c.take_passed();
    all.extend(collect(c, for_).await);
    all
}

/// Every message since the last collect until entries for each of `ids` have come, then 700 ms
/// more, so anything sent after them is still seen. It starts with the messages a request's reply
/// was waited past (`save`'s `expect`): on a loaded machine the hub's pass may send a `membership`
/// before that reply, and it is sent once. Bounded by `common::T` only as a guard against a hang:
/// the wait ends when the entries have come.
async fn collect_entries(c: &mut Client, ids: &[SessionId]) -> Vec<ServerMsg> {
    let end = tokio::time::Instant::now() + common::T;
    let mut all = c.take_passed();
    while !ids.iter().all(|id| entry_of(&entries(&all), *id).is_some()) {
        assert!(tokio::time::Instant::now() < end, "no entry for {ids:?} within {:?}: {all:?}", common::T);
        all.extend(collect(c, Duration::from_millis(200)).await);
    }
    all.extend(collect(c, Duration::from_millis(700)).await);
    all
}

/// The membership entries `msgs` carry, by session.
fn entries(msgs: &[ServerMsg]) -> Vec<MembershipEntry> {
    msgs.iter().filter_map(|m| if let ServerMsg::Membership { entries } = m { Some(entries.clone()) } else { None }).flatten().collect()
}

fn entry_of(es: &[MembershipEntry], id: SessionId) -> Option<&MembershipEntry> {
    es.iter().rev().find(|e| e.session_id == id)
}

/// Two roots with a tab each, a third tab elsewhere: the whole state at the watch; a third root
/// added sends the list and no membership (no tab is in it); a fourth, the folder of the other
/// tab, sends that tab's entry alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_root_added_sends_the_list_and_only_the_entries_it_changes() {
    let state = tempfile::tempdir().unwrap();
    let (_d, work) = folders();
    let srv = start(state.path()).await;
    let (mut c, listed) = connect(srv.port).await;
    assert!(listed, "binders are listed with state.db");
    let shop = save(&mut c, None, Some("Shop"), &[p(&work, "api"), p(&work, "web")]).await;
    let (a, _) = spawn_in(&mut c, &p(&work, "api")).await;
    let (b, _) = spawn_in(&mut c, &p(&work, "web")).await;
    let (n, _) = spawn_in(&mut c, &p(&work, "notes")).await;
    c.send(&ClientMsg::WatchBinders).await;
    let first = collect_entries(&mut c, &[a, b, n]).await;
    // The list at once; the latest one (a folder read after the first answer adds its own binder).
    let ServerMsg::Binders { binders } = first.iter().rev().find(|m| matches!(m, ServerMsg::Binders { .. })).expect("the list at once") else { unreachable!() };
    let es = entries(&first);
    assert_eq!((entry_of(&es, a).unwrap().binder_id.as_str(), entry_of(&es, a).unwrap().via), (shop.as_str(), BinderVia::Root));
    assert_eq!((entry_of(&es, b).unwrap().binder_id.as_str(), entry_of(&es, b).unwrap().via), (shop.as_str(), BinderVia::Root));
    let notes = entry_of(&es, n).unwrap().clone();
    assert_eq!(notes.via, BinderVia::Own, "a folder no binder holds gets one of its own");
    let own = binders.iter().find(|x| x.id == notes.binder_id).expect("the implicit binder is listed");
    assert!(!own.explicit && own.roots[0].path.ends_with("notes"));

    // A third root, with no tab in it: the list, and no membership at all.
    save(&mut c, Some(&shop), None, &[p(&work, "api"), p(&work, "web"), p(&work, "infra")]).await;
    let after = collect_after(&mut c, Duration::from_millis(1500)).await;
    let lists = after.iter().filter(|m| matches!(m, ServerMsg::Binders { .. })).count();
    assert_eq!(lists, 1, "{after:?}");
    assert_eq!(entries(&after), [], "a root no tab is in moved a tab");

    // The notes folder joins Shop (its implicit binder is taken without asking): that tab alone.
    save(&mut c, Some(&shop), None, &[p(&work, "api"), p(&work, "web"), p(&work, "infra"), p(&work, "notes")]).await;
    let after = collect_entries(&mut c, &[n]).await;
    let es = entries(&after);
    assert_eq!(es.iter().map(|e| (e.session_id, e.binder_id.as_str(), e.via)).collect::<Vec<_>>(), [(n, shop.as_str(), BinderVia::Root)]);
    srv.stop().await;
}

/// A shell in Claude Code's worktree folder of a root's repository is in that root's binder, with
/// the worktree (the adapter's rule, before its `.git` file exists: M4).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worktree_tab_is_grouped_under_its_repositorys_binder() {
    let state = tempfile::tempdir().unwrap();
    let (_d, work) = folders();
    let srv = start(state.path()).await;
    let (mut c, _) = connect(srv.port).await;
    let shop = save(&mut c, None, Some("Shop"), &[p(&work, "api")]).await;
    let wt = p(&work, r"api\.claude\worktrees\kaava-s03");
    let (w, _) = spawn_in(&mut c, &wt).await;
    c.send(&ClientMsg::WatchBinders).await;
    let es = entries(&collect_entries(&mut c, &[w]).await);
    let e = entry_of(&es, w).expect("an entry");
    assert_eq!((e.binder_id.as_str(), e.via), (shop.as_str(), BinderVia::Worktree));
    assert!(e.worktree.as_ref().is_some_and(|x| x.path.eq_ignore_ascii_case(&wt)), "{e:?}");
    srv.stop().await;
}

/// A tab moved to another binder stays there when roots change, and after a restart; closing and
/// reopening a binder answers exactly its tabs and its restorable sessions, and starts nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_and_reopen_answer_exactly_the_binders_tabs_and_a_moved_tab_stays() {
    let state = tempfile::tempdir().unwrap();
    let (_d, work) = folders();
    let (shop, notes, keys) = {
        let srv = start(state.path()).await;
        let (mut c, _) = connect(srv.port).await;
        let shop = save(&mut c, None, Some("Shop"), &[p(&work, "api")]).await;
        let notes = save(&mut c, None, Some("Notes"), &[p(&work, "notes")]).await;
        let (a, ka) = spawn_in(&mut c, &p(&work, "api")).await;
        let (b, kb) = spawn_in(&mut c, &p(&work, "notes")).await;
        let (m, km) = spawn_in(&mut c, &p(&work, "notes")).await;
        c.send(&ClientMsg::WatchBinders).await;
        collect_entries(&mut c, &[a, b, m]).await;
        // Moved before its tab has a row: kept once the layout is saved.
        c.send(&ClientMsg::MoveTab { session_id: m, binder_id: shop.clone() }).await;
        let es = entries(&collect_entries(&mut c, &[m]).await);
        assert_eq!(entry_of(&es, m).map(|e| (e.binder_id.as_str(), e.via)), Some((shop.as_str(), BinderVia::Tab)));
        let tabs = vec![
            TabRecord { position: 0, session_key: ka.clone(), project: Some(p(&work, "api")) },
            TabRecord { position: 1, session_key: kb.clone(), project: Some(p(&work, "notes")) },
            TabRecord { position: 2, session_key: km.clone(), project: Some(p(&work, "notes")) },
        ];
        c.send(&ClientMsg::SaveLayout { client: "desktop".into(), tabs, layout: serde_json::json!({}) }).await;
        // Notes's roots change: the moved tab stays in Shop (no entry for it).
        save(&mut c, Some(&notes), None, &[p(&work, "notes"), p(&work, "web")]).await;
        let es = entries(&collect_after(&mut c, Duration::from_millis(1200)).await);
        assert!(entry_of(&es, m).is_none(), "a moved tab moved back: {es:?}");
        for id in [a, b, m] {
            c.send(&ClientMsg::Kill { session_id: id }).await;
        }
        ended(&srv.manager, &[a, b, m]).await;
        c.send(&ClientMsg::Flush).await;
        c.expect(|x| matches!(x, ServerMsg::Flushed)).await;
        srv.stop().await;
        (shop, notes, (ka, kb, km))
    };
    // The next run: the three are restored sessions; Shop holds api's and the moved one.
    let srv = start(state.path()).await;
    let (mut c, _) = connect(srv.port).await;
    c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::State { .. })).await;
    c.send(&ClientMsg::SetBinderOpen { id: shop.clone(), open: false }).await;
    let closed = c.expect(|m| matches!(m, ServerMsg::BinderClosed { .. } | ServerMsg::BinderRefused { .. })).await;
    assert_eq!(closed, ServerMsg::BinderClosed { id: shop.clone() });
    c.send(&ClientMsg::SetBinderOpen { id: shop.clone(), open: true }).await;
    let ServerMsg::BinderState { id, tabs, sessions } = c.expect(|m| matches!(m, ServerMsg::BinderState { .. })).await else { unreachable!() };
    assert_eq!(id, shop);
    let (ka, _kb, km) = keys;
    assert_eq!(tabs.iter().map(|t| t.session_key.as_str()).collect::<Vec<_>>(), [ka.as_str(), km.as_str()]);
    let mut got: Vec<&str> = sessions.iter().map(|s| s.key.as_deref().unwrap()).collect();
    got.sort_unstable();
    let mut want = vec![ka.as_str(), km.as_str()];
    want.sort_unstable();
    assert_eq!(got, want);
    assert!(sessions.iter().all(|s| !s.alive && s.restored.is_some()), "reopen started something: {sessions:?}");
    assert!(srv.manager.list().is_empty(), "a session was started by a reopen");
    // Notes answers its own, the moved one not among them.
    c.send(&ClientMsg::SetBinderOpen { id: notes.clone(), open: true }).await;
    let ServerMsg::BinderState { tabs, .. } = c.expect(|m| matches!(m, ServerMsg::BinderState { .. })).await else { unreachable!() };
    assert_eq!(tabs.len(), 1);
    srv.stop().await;
}

/// A closed binder holds no worktree watch, and takes none until it is reopened.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_closed_binder_has_no_watch() {
    let state = tempfile::tempdir().unwrap();
    let (_d, work) = folders();
    let srv = start(state.path()).await;
    let (mut c, _) = connect(srv.port).await;
    let hub = srv.hub();
    hub.use_worktree_reader(Arc::new(|root: &str| Some(WorktreeRepo { root: root.into(), common_dir: format!(r"{root}\.git"), worktrees: vec![], more: 0, unreadable: 0 })));
    let shop = save(&mut c, None, Some("Shop"), &[p(&work, "api")]).await;
    // A tab that has just written (its screen not saved yet: the saver waits 2 s of quiet).
    let (id, key) = spawn_in(&mut c, &p(&work, "api")).await;
    c.send(&ClientMsg::Input { session_id: id, data: "echo kaava-close-marker\r".into() }).await;
    let end = tokio::time::Instant::now() + Duration::from_secs(20);
    while !srv.manager.raw_scrollback(id).is_some_and(|b| String::from_utf8_lossy(&b).contains("kaava-close-marker")) {
        assert!(tokio::time::Instant::now() < end, "the shell never echoed");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    c.send(&ClientMsg::WatchWorktrees { binder_id: shop.clone() }).await;
    let ServerMsg::Worktrees { repos, .. } = c.expect(|m| matches!(m, ServerMsg::Worktrees { .. })).await else { unreachable!() };
    assert_eq!(repos.len(), 1);
    assert_eq!(hub.worktree_watches(), 1);
    c.send(&ClientMsg::SetBinderOpen { id: shop.clone(), open: false }).await;
    c.expect(|m| matches!(m, ServerMsg::BinderClosed { .. })).await;
    // Its screens were saved before it closed (§2.6: the latest are kept).
    let store = Arc::clone(srv.manager.store().unwrap());
    let saved = store.exec(move |db| kaava_supervisor::state::snapshots::load(db, &key).map_err(|e| anyhow::anyhow!("{e:?}"))).unwrap();
    assert!(saved.is_some_and(|s| String::from_utf8_lossy(&s.stream).contains("kaava-close-marker")), "closed before its screen was saved");
    assert_eq!(hub.worktree_watches(), 0, "a closed binder still watched");
    c.send(&ClientMsg::WatchWorktrees { binder_id: shop.clone() }).await;
    assert!(c.expect_error().await.contains("closed"));
    assert_eq!(hub.worktree_watches(), 0);
    srv.stop().await;
}

/// W2's idle (a short window; the gate's minute is measured in Task 10): once the state is sent,
/// nothing changes, so the hub runs no pass, sends nothing and doesn't wake.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_supervisor_does_no_binder_work() {
    let state = tempfile::tempdir().unwrap();
    let (_d, work) = folders();
    let srv = start(state.path()).await;
    let (mut c, _) = connect(srv.port).await;
    save(&mut c, None, Some("Shop"), &[p(&work, "api")]).await;
    let (id, _) = spawn_in(&mut c, &p(&work, "api")).await;
    c.send(&ClientMsg::WatchBinders).await;
    collect_entries(&mut c, &[id]).await;
    let hub = srv.hub();
    let n = |h: &Hub| {
        let k = h.counters();
        [k.passes.load(std::sync::atomic::Ordering::Relaxed), k.sends.load(std::sync::atomic::Ordering::Relaxed), k.wakeups.load(std::sync::atomic::Ordering::Relaxed)]
    };
    let before = n(&hub);
    let quiet = collect(&mut c, Duration::from_secs(3)).await;
    assert!(!quiet.iter().any(|m| matches!(m, ServerMsg::Binders { .. } | ServerMsg::Membership { .. })), "{quiet:?}");
    let after = n(&hub);
    assert_eq!(after[..2], before[..2], "the hub ran a pass or sent while nothing changed");
    // A condition variable may wake once by itself (Windows says so); a timer would wake it every
    // time it fires (a 200 ms one: 15 times here).
    assert!(after[2] - before[2] <= 1, "the hub woke {} times while idle", after[2] - before[2]);
    // A watcher that comes now, with nothing changing, is sent the whole state at once.
    let (mut late, _) = connect(srv.port).await;
    late.send(&ClientMsg::WatchBinders).await;
    let got = collect(&mut late, Duration::from_millis(800)).await;
    assert!(got.iter().any(|m| matches!(m, ServerMsg::Binders { binders } if binders.len() == 1)), "{got:?}");
    assert_eq!(entries(&got).len(), 1, "{got:?}");
    assert!(collect(&mut c, Duration::from_millis(300)).await.is_empty(), "the first watcher was sent it again");
    srv.stop().await;
}

/// A connection that never sent `watch_binders` (a protocol-v1 client among them) is sent none of
/// it, however the binders change on another connection.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_that_does_not_watch_is_sent_none_of_it() {
    let state = tempfile::tempdir().unwrap();
    let (_d, work) = folders();
    let srv = start(state.path()).await;
    let (mut c, _) = connect(srv.port).await;
    let (mut v1, _) = connect(srv.port).await;
    c.send(&ClientMsg::WatchBinders).await;
    let shop = save(&mut c, None, Some("Shop"), &[p(&work, "api")]).await;
    let (a, _) = spawn_in(&mut c, &p(&work, "api")).await;
    let notes = save(&mut c, None, Some("Notes"), &[p(&work, "notes")]).await;
    c.send(&ClientMsg::MoveTab { session_id: a, binder_id: notes }).await;
    save(&mut c, Some(&shop), None, &[p(&work, "api"), p(&work, "web")]).await;
    let watched = collect_entries(&mut c, &[a]).await;
    assert!(watched.iter().any(|m| matches!(m, ServerMsg::Membership { .. })), "the watcher heard nothing: {watched:?}");
    let heard = collect_after(&mut v1, Duration::from_millis(500)).await;
    let binders: Vec<&ServerMsg> = heard
        .iter()
        .filter(|m| matches!(m, ServerMsg::Binders { .. } | ServerMsg::Membership { .. } | ServerMsg::BinderSaved { .. } | ServerMsg::BinderRefused { .. } | ServerMsg::Worktrees { .. }))
        .collect();
    assert_eq!(binders, Vec::<&ServerMsg>::new());
    srv.stop().await;
}

/// The refusals reach the client as `binder_refused`: a folder that is another project's (named),
/// a folder with a live tab removed, a forget with a live tab, a move to no binder.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn refusals_are_said_and_change_nothing() {
    use kaava_ipc::BinderRefusal;
    let state = tempfile::tempdir().unwrap();
    let (_d, work) = folders();
    let srv = start(state.path()).await;
    let (mut c, _) = connect(srv.port).await;
    let shop = save(&mut c, None, Some("Shop"), &[p(&work, "api"), p(&work, "web")]).await;
    let notes = save(&mut c, None, Some("Notes"), &[p(&work, "notes")]).await;
    let (a, _) = spawn_in(&mut c, &p(&work, "web")).await;
    let refusal = |m: &ServerMsg| matches!(m, ServerMsg::BinderRefused { .. });
    c.send(&ClientMsg::SaveBinder { id: Some(notes.clone()), name: None, roots: vec![p(&work, "notes"), p(&work, "api")], primary: None, take: false }).await;
    let ServerMsg::BinderRefused { reason, by, .. } = c.expect(refusal).await else { unreachable!() };
    assert_eq!((reason, by.as_deref()), (BinderRefusal::Taken, Some(shop.as_str())));
    c.send(&ClientMsg::SaveBinder { id: Some(shop.clone()), name: None, roots: vec![p(&work, "api")], primary: None, take: false }).await;
    let ServerMsg::BinderRefused { reason, path, .. } = c.expect(refusal).await else { unreachable!() };
    assert_eq!(reason, BinderRefusal::LiveTab);
    assert!(path.is_some_and(|x| x.ends_with("web")));
    c.send(&ClientMsg::ForgetBinder { id: shop.clone() }).await;
    let ServerMsg::BinderRefused { reason, .. } = c.expect(refusal).await else { unreachable!() };
    assert_eq!(reason, BinderRefusal::LiveTab);
    c.send(&ClientMsg::MoveTab { session_id: a, binder_id: "no-such-binder".into() }).await;
    let ServerMsg::BinderRefused { reason, .. } = c.expect(refusal).await else { unreachable!() };
    assert_eq!(reason, BinderRefusal::Unknown);
    c.send(&ClientMsg::SaveBinder { id: None, name: None, roots: vec![p(&work, "nowhere")], primary: None, take: false }).await;
    let ServerMsg::BinderRefused { reason, .. } = c.expect(refusal).await else { unreachable!() };
    assert_eq!(reason, BinderRefusal::Missing);
    // With `move`, the folder moves; Forget once nothing is live.
    c.send(&ClientMsg::SaveBinder { id: Some(notes.clone()), name: None, roots: vec![p(&work, "notes"), p(&work, "api")], primary: None, take: true }).await;
    assert_eq!(c.expect(|m| matches!(m, ServerMsg::BinderSaved { .. })).await, ServerMsg::BinderSaved { id: notes.clone() });
    c.send(&ClientMsg::Kill { session_id: a }).await;
    ended(&srv.manager, &[a]).await;
    c.send(&ClientMsg::ForgetBinder { id: shop.clone() }).await;
    assert_eq!(c.expect(|m| matches!(m, ServerMsg::BinderForgotten { .. })).await, ServerMsg::BinderForgotten { id: shop });
    srv.stop().await;
}

/// Changes are coalesced: eight tabs started back to back reach a watcher in a few `membership`
/// messages (one every 500 ms at most), and every tab is in them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn changes_are_sent_at_most_twice_a_second() {
    let state = tempfile::tempdir().unwrap();
    let (_d, work) = folders();
    let srv = start(state.path()).await;
    let (mut c, _) = connect(srv.port).await;
    save(&mut c, None, Some("Shop"), &[p(&work, "api")]).await;
    c.send(&ClientMsg::WatchBinders).await;
    collect(&mut c, Duration::from_millis(800)).await;
    let started = tokio::time::Instant::now();
    for _ in 0..8 {
        c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: Some(p(&work, "api")), cols: 100, rows: 30, profile: None, command: None }).await;
    }
    let msgs = collect(&mut c, Duration::from_millis(2500)).await;
    let spawned: Vec<SessionId> = msgs.iter().filter_map(|m| if let ServerMsg::Spawned { session } = m { Some(session.session_id) } else { None }).collect();
    assert_eq!(spawned.len(), 8);
    let es = entries(&msgs);
    assert!(spawned.iter().all(|id| entry_of(&es, *id).is_some()), "a tab got no entry: {es:?}");
    let sends = msgs.iter().filter(|m| matches!(m, ServerMsg::Membership { .. })).count();
    let window = started.elapsed().as_millis() as usize;
    assert!(sends <= window / 500 + 1, "{sends} membership messages in {window} ms");
    assert!(sends < 8, "one message per tab: nothing coalesced");
    srv.stop().await;
}

/// Lane W-C's desktop lists no closed binder's tabs in `save_layout`: the supervisor keeps their
/// rows, so after a relaunch the reopen still answers them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_closed_binders_tabs_come_back_after_a_layout_save_without_them_and_a_relaunch() {
    let state = tempfile::tempdir().unwrap();
    let (_d, work) = folders();
    let (shop, ka) = {
        let srv = start(state.path()).await;
        let (mut c, _) = connect(srv.port).await;
        let shop = save(&mut c, None, Some("Shop"), &[p(&work, "api")]).await;
        save(&mut c, None, Some("Notes"), &[p(&work, "notes")]).await;
        let (a, ka) = spawn_in(&mut c, &p(&work, "api")).await;
        let (b, kb) = spawn_in(&mut c, &p(&work, "notes")).await;
        let tab = |k: &str, position| TabRecord { position, session_key: k.into(), project: None };
        c.send(&ClientMsg::SaveLayout { client: "desktop".into(), tabs: vec![tab(&ka, 0), tab(&kb, 1)], layout: serde_json::json!({}) }).await;
        c.send(&ClientMsg::Kill { session_id: a }).await;
        c.send(&ClientMsg::Kill { session_id: b }).await;
        ended(&srv.manager, &[a, b]).await;
        c.send(&ClientMsg::SetBinderOpen { id: shop.clone(), open: false }).await;
        c.expect(|m| matches!(m, ServerMsg::BinderClosed { .. })).await;
        // The desktop's next save leaves the closed binder's tab out.
        c.send(&ClientMsg::SaveLayout { client: "desktop".into(), tabs: vec![tab(&kb, 0)], layout: serde_json::json!({}) }).await;
        c.send(&ClientMsg::Flush).await;
        c.expect(|m| matches!(m, ServerMsg::Flushed)).await;
        srv.stop().await;
        (shop, ka)
    };
    let srv = start(state.path()).await;
    let (mut c, _) = connect(srv.port).await;
    c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::State { .. })).await;
    c.send(&ClientMsg::SetBinderOpen { id: shop.clone(), open: true }).await;
    let ServerMsg::BinderState { tabs, sessions, .. } = c.expect(|m| matches!(m, ServerMsg::BinderState { .. })).await else { unreachable!() };
    assert_eq!(tabs.iter().map(|t| t.session_key.as_str()).collect::<Vec<_>>(), [ka.as_str()], "the closed binder's tab was lost");
    assert_eq!(sessions.iter().map(|s| s.key.as_deref().unwrap()).collect::<Vec<_>>(), [ka.as_str()]);
    srv.stop().await;
}

/// The desktop's launch waits for the first `binders` and `membership` before `load_state`, so
/// they are answered at once, from memory and `state.db` (no folder or worktree read first): on a
/// 20-tab state, both within 50 ms of the watch.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_first_answer_to_a_watch_on_a_20_tab_state_comes_within_50_ms() {
    use kaava_supervisor::{binders::store, state::records};
    let state = tempfile::tempdir().unwrap();
    let (_d, work) = folders();
    {
        // A state as an earlier run leaves it: 20 ended tabs in 5 folders, each with its binder.
        let s = Store::open(state.path()).unwrap();
        let folders: Vec<String> = (0..5).map(|i| p(&work, &format!("f{i}"))).collect();
        s.exec(move |db| {
            let mut tabs = Vec::new();
            for n in 0..20u32 {
                let uuid = uuid::Uuid::new_v4().to_string();
                let cwd = folders[n as usize % 5].clone();
                records::session_spawned(db, &records::NewSession { uuid: uuid.clone(), run_id: "earlier".into(), program: Program::Shell, cwd: cwd.clone(), cols: 80, rows: 24, cmdline: "x".into() })?;
                records::session_exited(db, &uuid, Some(0))?;
                store::implicit(db, &cwd, &|_| false)?.unwrap();
                tabs.push(TabRecord { position: n, session_key: uuid, project: Some(cwd) });
            }
            records::save_layout(db, "desktop", &tabs, &serde_json::json!({}))
        })
        .unwrap();
    }
    let srv = start(state.path()).await;
    let reads = || srv.hub().counters().folder_reads.load(std::sync::atomic::Ordering::Relaxed);
    let mut best = Duration::MAX;
    for round in 0..3 {
        let (mut c, _) = connect(srv.port).await;
        let t = std::time::Instant::now();
        c.send(&ClientMsg::WatchBinders).await;
        let ServerMsg::Binders { binders } = c.expect(|m| matches!(m, ServerMsg::Binders { .. })).await else { unreachable!() };
        let ServerMsg::Membership { entries } = c.expect(|m| matches!(m, ServerMsg::Membership { .. })).await else { unreachable!() };
        let took = t.elapsed();
        assert_eq!((binders.len(), entries.len()), (5, 20));
        assert!(took < Duration::from_millis(500), "the first answer took {took:?}");
        if round == 0 {
            assert_eq!(reads(), 0, "a folder was read before the first answer");
            // Read by the pass after the pace, for rule 3, each once.
            tokio::time::sleep(Duration::from_millis(1500)).await;
            assert_eq!(reads(), 20);
        }
        best = best.min(took);
    }
    println!("the first binders and membership: {best:?}");
    assert!(best < Duration::from_millis(50), "the first answer took {best:?}");
    srv.stop().await;
}

/// The reader wired (lane W-B's, from the repository's own files): a shell in a linked worktree
/// outside the repository is in its binder `via: worktree` with its branch (M6, from its `.git`
/// file); `watch_worktrees` lists it; a worktree added by the test's own git (the repo watcher
/// watching the repository) is sent again within the bound.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn linked_worktrees_are_read_and_sent_again_when_one_is_added() {
    let state = tempfile::tempdir().unwrap();
    let repo = scratch_git::Repo::new(&[("README.md", b"x\n")]);
    let fix = repo.worktree("wt-fix");
    let srv = start(state.path()).await;
    let (mut c, _) = connect(srv.port).await;
    let root = repo.path.to_string_lossy().into_owned();
    let shop = save(&mut c, None, Some("Shop"), std::slice::from_ref(&root)).await;
    let (w, _) = spawn_in(&mut c, &fix.to_string_lossy()).await;
    c.send(&ClientMsg::WatchBinders).await;
    let es = entries(&collect_entries(&mut c, &[w]).await);
    let e = entry_of(&es, w).expect("an entry");
    assert_eq!((e.binder_id.as_str(), e.via), (shop.as_str(), BinderVia::Worktree), "{e:?}");
    assert_eq!(e.worktree.as_ref().and_then(|x| x.branch.as_deref()), Some("wt-fix"));
    c.send(&ClientMsg::WatchWorktrees { binder_id: shop.clone() }).await;
    let ServerMsg::Worktrees { repos, .. } = c.expect(|m| matches!(m, ServerMsg::Worktrees { .. })).await else { unreachable!() };
    assert_eq!(repos.len(), 1);
    assert_eq!(repos[0].worktrees.iter().map(|x| x.branch.as_deref()).collect::<Vec<_>>(), [Some("wt-fix")]);
    c.send(&ClientMsg::WatchRepo { path: root.clone() }).await;
    c.expect(|m| matches!(m, ServerMsg::Repo { .. })).await;
    repo.worktree("wt-two");
    let ServerMsg::Worktrees { repos, .. } = c.expect(|m| matches!(m, ServerMsg::Worktrees { repos, .. } if repos.first().is_some_and(|r| r.worktrees.len() == 2))).await else { unreachable!() };
    assert_eq!(repos[0].unreadable, 0);
    srv.stop().await;
}
