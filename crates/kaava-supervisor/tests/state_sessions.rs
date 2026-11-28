//! Sessions kept across supervisor runs (Phase 1 plan, Task 4), on the real `kaava-supervisor`
//! with a scratch state folder: a session that ended before a clean stop, and one that was running
//! when the supervisor was killed, come back to a connection that sent `load_state`, and to no
//! other.
mod common;

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use common::{Client, Frame, Proc, process_tree};
use kaava_ipc::{ClientMsg, Endpoint, FEATURE_PERSIST, Program, ServerMsg, SessionInfo, TabRecord, endpoint};
use serde_json::json;

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const START: Duration = Duration::from_secs(15);

fn stop(state: &Path) -> std::process::Output {
    Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", state).env("KAAVA_TEST", "1").stdin(Stdio::null()).output().unwrap()
}

/// Never leave a supervisor behind, even when an assertion fails.
struct StopOnDrop(PathBuf);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = stop(&self.0);
    }
}

/// A supervisor of its own on `state`, as a test runs one; its stderr appended to
/// `supervisor.log` there, as the launcher does.
fn start(state: &Path) -> (Child, Endpoint) {
    let log = std::fs::OpenOptions::new().create(true).append(true).open(state.join("supervisor.log")).unwrap();
    let mut child = Command::new(EXE)
        .arg("run")
        .env("KAAVA_STATE_DIR", state)
        .env("KAAVA_TEST", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .unwrap();
    let deadline = Instant::now() + START;
    loop {
        if let Some(ep) = endpoint::read_live(state)
            && ep.pid == child.id()
        {
            return (child, ep);
        }
        assert!(child.try_wait().unwrap().is_none(), "the supervisor exited at start");
        assert!(Instant::now() < deadline, "no endpoint within {START:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn wait_exit(child: &mut Child) {
    let deadline = Instant::now() + START;
    while child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "the supervisor did not exit");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A connection, and the features its welcome listed.
async fn connect(ep: &Endpoint) -> (Client, Vec<String>) {
    let mut c = Client::connect_raw(ep.port).await;
    c.send(&ClientMsg::Hello { token: ep.token.clone(), role: None }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Welcome { features, .. }) => (c, features),
        other => panic!("expected welcome, got {other:?}"),
    }
}

async fn load_state(c: &mut Client) -> ServerMsg {
    c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::State { .. })).await
}

fn tabs_of(state: &ServerMsg) -> Vec<TabRecord> {
    match state {
        ServerMsg::State { tabs, .. } => tabs.clone(),
        _ => unreachable!(),
    }
}

async fn list(c: &mut Client) -> Vec<SessionInfo> {
    c.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    sessions
}

async fn spawn_shell(c: &mut Client) -> SessionInfo {
    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 100, rows: 30, profile: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    session
}

/// Its tab, saved; and read back, so it is known to be written (the state thread works in order).
async fn save_tab(c: &mut Client, key: &str) {
    let tab = TabRecord { position: 0, session_key: key.into(), project: None };
    c.send(&ClientMsg::SaveLayout { client: "desktop".into(), tabs: vec![tab.clone()], layout: json!({"preset": "focus"}) }).await;
    assert_eq!(tabs_of(&load_state(c).await), [tab]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_ended_before_a_clean_stop_comes_back_to_a_state_client_only() {
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());
    let (mut child, ep) = start(state.path());
    let (mut c, features) = connect(&ep).await;
    assert!(features.iter().any(|f| f == FEATURE_PERSIST), "{features:?}");
    let ServerMsg::State { tabs, window, layout, .. } = load_state(&mut c).await else { unreachable!() };
    assert_eq!((tabs.len(), window, layout), (0, None, None), "a new state folder");

    let s = spawn_shell(&mut c).await;
    let key = s.key.clone().unwrap();
    c.attach(s.session_id).await;
    // Program output, not the typed command (PSReadLine colours a command's words apart).
    c.run_marker(s.session_id, "kaava-its-last-", "screen").await;
    c.input(s.session_id, "exit 7\r").await;
    let exited = c.expect(|m| matches!(m, ServerMsg::Exited { .. })).await;
    assert_eq!(exited, ServerMsg::Exited { session_id: s.session_id, exit_code: Some(7), killed: false });
    save_tab(&mut c, &key).await;
    c.close().await;
    assert!(stop(state.path()).status.success());
    wait_exit(&mut child);

    let (mut child, ep) = start(state.path());
    let (mut plain, _) = connect(&ep).await;
    assert_eq!(list(&mut plain).await, [], "a connection that never sent load_state was shown a restored session");
    let (mut c, _) = connect(&ep).await;
    let st = load_state(&mut c).await;
    assert_eq!(tabs_of(&st), [TabRecord { position: 0, session_key: key.clone(), project: None }]);
    let ServerMsg::State { layout, .. } = st else { unreachable!() };
    assert_eq!(layout, Some(json!({"preset": "focus"})));
    let sessions = list(&mut c).await;
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    let r = &sessions[0];
    assert_eq!((r.key.as_deref(), r.alive, r.exit_code, r.program), (Some(key.as_str()), false, Some(7), Program::Shell));
    let restored = r.restored.clone().expect("marked restored");
    assert!(!restored.lost, "it exited by itself, before the stop");
    assert_eq!(list(&mut plain).await, [], "still none for the other connection");

    // Its last screen comes back (Task 8): saved at its exit, shown as a snapshot at its size,
    // with Windows Terminal's marker line under it.
    c.send(&ClientMsg::Attach { session_id: r.session_id }).await;
    let ServerMsg::Attached { cols, rows, .. } = c.expect(|m| matches!(m, ServerMsg::Attached { session, .. } if session.session_id == r.session_id)).await else { unreachable!() };
    assert_eq!((cols, rows), (Some(100), Some(30)), "a saved screen is a snapshot at its saved size");
    c.output_until(r.session_id, "kaava-its-last-screen").await;
    c.output_until(r.session_id, "[Restored ").await;

    // Removing it (a kill of an ended session) removes its rows: it does not come back again.
    c.send(&ClientMsg::Kill { session_id: r.session_id }).await;
    assert_eq!(list(&mut c).await, []);
    let _ = load_state(&mut c).await; // the removal is written before this is read
    c.close().await;
    plain.close().await;
    assert!(stop(state.path()).status.success());
    wait_exit(&mut child);
    let db = rusqlite::Connection::open(state.path().join("state.db")).unwrap();
    let left: (i64, i64) = db.query_row("SELECT (SELECT count(*) FROM sessions), (SELECT count(*) FROM tabs)", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(left, (0, 0), "a removed session's rows were kept");
}

/// Ends what is left of the supervisor's process tree (its sessions' consoles and programs, which
/// end with it by themselves), by pid, while its handle keeps the pid from being reused.
fn end_leftovers(tree: &[Proc]) {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess},
    };
    for p in tree {
        if !p.exited_within(Duration::from_secs(10)) {
            // SAFETY: a handle opened and closed here, to a process this test started.
            unsafe {
                let h = OpenProcess(PROCESS_TERMINATE, 0, p.pid);
                if !h.is_null() {
                    TerminateProcess(h, 1);
                    CloseHandle(h);
                }
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_running_when_the_supervisor_is_killed_comes_back_lost() {
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());
    let (mut child, ep) = start(state.path());
    let (mut c, _) = connect(&ep).await;
    let _ = load_state(&mut c).await;
    let s = spawn_shell(&mut c).await;
    let key = s.key.clone().unwrap();
    save_tab(&mut c, &key).await;
    // Its prompt drawn, then quiet long enough to be saved (2 s after its output).
    c.attach(s.session_id).await;
    c.run_marker(s.session_id, "kaava-before-", "the-kill").await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let tree = process_tree(child.id());
    assert!(tree.len() >= 2, "the session's processes: {tree:?}");
    child.kill().unwrap(); // TerminateProcess, on this test's own handle
    child.wait().unwrap();
    end_leftovers(&tree);

    let (mut child, ep) = start(state.path());
    let (mut plain, _) = connect(&ep).await;
    assert_eq!(list(&mut plain).await, []);
    let (mut c, _) = connect(&ep).await;
    assert_eq!(tabs_of(&load_state(&mut c).await), [TabRecord { position: 0, session_key: key.clone(), project: None }]);
    let sessions = list(&mut c).await;
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    let r = &sessions[0];
    assert_eq!((r.key.as_deref(), r.alive, r.exit_code), (Some(key.as_str()), false, None));
    assert!(r.restored.as_ref().is_some_and(|x| x.lost), "running when the supervisor was killed: lost, {r:?}");
    // Its screen as it was saved before the kill comes back.
    c.attach(r.session_id).await;
    c.output_until(r.session_id, "kaava-before-the-kill").await;
    c.output_until(r.session_id, "[Restored ").await;

    // Continued (Task 8, `reopen`): the same session and key, alive, a new shell under the old
    // screen and the marker, which takes input.
    c.send(&ClientMsg::Detach { session_id: r.session_id }).await;
    c.send(&ClientMsg::Reopen { session_id: r.session_id }).await;
    let ServerMsg::Spawned { session: again } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    assert_eq!((again.session_id, again.key.as_deref(), again.alive, again.restored.is_none()), (r.session_id, Some(key.as_str()), true, true));
    let mut d = connect(&ep).await.0;
    d.attach(r.session_id).await;
    d.output_until(r.session_id, "kaava-before-the-kill").await;
    d.output_until(r.session_id, "[Restored ").await;
    d.run_marker(r.session_id, "kaava-after-", "the-restart").await;
    assert!(!d.output(r.session_id).contains(" is gone: "), "its folder is still there");
    // The new shell writes under the old screen and the marker, not over them: a client attached
    // now sees all three, in that order, top to bottom.
    let mut e = connect(&ep).await.0;
    e.attach(r.session_id).await;
    e.output_until(r.session_id, "kaava-before-the-kill").await;
    e.output_until(r.session_id, "[Restored ").await;
    e.output_until(r.session_id, "kaava-after-the-restart").await;
    e.close().await;
    let sessions = list(&mut d).await;
    assert!(sessions.iter().any(|s| s.session_id == r.session_id && s.alive), "a continued session is an ordinary live one: {sessions:?}");
    d.close().await;
    c.close().await;
    plain.close().await;
    assert!(stop(state.path()).status.success());
    wait_exit(&mut child);
}

/// P6: a saved screen that will not open gives its notice, never the screen and never a failed
/// start: a blob changed on disk is damaged; a key that no longer unwraps (another Windows
/// sign-in) is unreadable. The supervisor starts and runs sessions as usual.
#[tokio::test(flavor = "multi_thread")]
async fn a_screen_that_will_not_open_gives_its_notice() {
    type Tamper = fn(&rusqlite::Connection);
    let damaged: Tamper = |db| {
        let mut blob: Vec<u8> = db.query_row("SELECT data FROM snapshots", [], |r| r.get(0)).unwrap();
        let last = blob.len() - 1;
        blob[last] ^= 0x01;
        db.execute("UPDATE snapshots SET data = ?1", [blob]).unwrap();
    };
    let unreadable: Tamper = |db| {
        db.execute("UPDATE keys SET wrapped = X'00010203'", []).unwrap();
    };
    for (name, tamper, notice, screen) in [
        ("damaged", damaged, "[Saved screen was damaged]", kaava_ipc::SavedScreen::Damaged),
        ("unreadable", unreadable, "[Saved screen can't be opened: it was saved under another Windows sign-in or the key was lost]", kaava_ipc::SavedScreen::Unreadable),
    ] {
        let state = tempfile::tempdir().unwrap();
        let _guard = StopOnDrop(state.path().to_path_buf());
        let (mut child, ep) = start(state.path());
        let (mut c, _) = connect(&ep).await;
        let _ = load_state(&mut c).await;
        let s = spawn_shell(&mut c).await;
        let key = s.key.clone().unwrap();
        c.attach(s.session_id).await;
        c.run_marker(s.session_id, "kaava-probe-", "screen").await;
        c.input(s.session_id, "exit 3\r").await;
        c.expect(|m| matches!(m, ServerMsg::Exited { .. })).await;
        save_tab(&mut c, &key).await;
        c.close().await;
        assert!(stop(state.path()).status.success());
        wait_exit(&mut child);
        {
            let db = rusqlite::Connection::open(state.path().join("state.db")).unwrap();
            let saved: i64 = db.query_row("SELECT count(*) FROM snapshots", [], |r| r.get(0)).unwrap();
            assert_eq!(saved, 1, "{name}: its screen was saved at its exit");
            tamper(&db);
        }

        let (mut child, ep) = start(state.path());
        let (mut c, _) = connect(&ep).await;
        let _ = load_state(&mut c).await;
        let sessions = list(&mut c).await;
        let r = sessions.iter().find(|x| x.key.as_deref() == Some(key.as_str())).unwrap_or_else(|| panic!("{name}: not restored: {sessions:?}"));
        c.send(&ClientMsg::Attach { session_id: r.session_id }).await;
        let ServerMsg::Attached { session, .. } = c.expect(|m| matches!(m, ServerMsg::Attached { session, .. } if session.session_id == r.session_id)).await else { unreachable!() };
        assert_eq!(session.restored.map(|x| x.screen), Some(screen), "{name}");
        c.output_until(r.session_id, notice).await;
        assert!(!c.output(r.session_id).contains("kaava-probe-screen"), "{name}: the saved screen was shown");
        assert!(!c.output(r.session_id).contains("[Restored "), "{name}: a marker over a notice");
        // A normal start: a new session runs.
        let fresh = spawn_shell(&mut c).await;
        c.attach(fresh.session_id).await;
        c.run_marker(fresh.session_id, "kaava-still-", "working").await;
        c.send(&ClientMsg::Kill { session_id: fresh.session_id }).await;
        c.close().await;
        assert!(stop(state.path()).status.success());
        wait_exit(&mut child);
    }
}

/// E8, its log half: what a session showed, its title and what its screen held never reach
/// `supervisor.log`, as UTF-8 or UTF-16LE, through a save, a crash, a restore, a continue and a
/// Clear all (the supervisor logs ids, counts and codes only).
#[tokio::test(flavor = "multi_thread")]
async fn the_log_never_holds_what_a_session_showed() {
    const SECRET: &str = "kaava-e8-secret-on-the-screen";
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());
    let (mut child, ep) = start(state.path());
    let (mut c, _) = connect(&ep).await;
    let _ = load_state(&mut c).await;
    let s = spawn_shell(&mut c).await;
    let key = s.key.clone().unwrap();
    save_tab(&mut c, &key).await;
    c.attach(s.session_id).await;
    // On the screen and in the title; typed in two halves, so only the output holds it whole.
    c.run_marker(s.session_id, "kaava-e8-secret-", "on-the-screen").await;
    c.input(s.session_id, "$Host.UI.RawUI.WindowTitle = ('kaava-e8-secret-' + 'on-the-screen')\r").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    c.send(&ClientMsg::Flush).await;
    c.expect(|m| matches!(m, ServerMsg::Flushed)).await;
    let tree = process_tree(child.id());
    child.kill().unwrap();
    wait_exit(&mut child);
    end_leftovers(&tree);

    let (mut child, ep) = start(state.path());
    let (mut c, _) = connect(&ep).await;
    let _ = load_state(&mut c).await;
    let r = list(&mut c).await.into_iter().find(|x| x.key.as_deref() == Some(key.as_str())).expect("restored");
    c.attach(r.session_id).await;
    c.output_until(r.session_id, SECRET).await;
    c.send(&ClientMsg::Detach { session_id: r.session_id }).await;
    c.send(&ClientMsg::Reopen { session_id: r.session_id }).await;
    c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await;
    c.send(&ClientMsg::ClearSaved { session_id: None }).await;
    c.expect(|m| matches!(m, ServerMsg::Cleared { .. })).await;
    c.close().await;
    assert!(stop(state.path()).status.success());
    wait_exit(&mut child);

    let log = std::fs::read(state.path().join("supervisor.log")).unwrap();
    assert!(String::from_utf8_lossy(&log).contains("listening on"), "the log was not written");
    let wide: Vec<u8> = SECRET.encode_utf16().flat_map(u16::to_le_bytes).collect();
    for (form, needle) in [("UTF-8", SECRET.as_bytes()), ("UTF-16LE", &wide[..])] {
        assert!(!log.windows(needle.len()).any(|w| w == needle), "supervisor.log holds the screen's text ({form}):\n{}", String::from_utf8_lossy(&log));
    }
}

/// A restored session that is not a shell, or not restored at all, is not continued.
#[tokio::test(flavor = "multi_thread")]
async fn only_a_restored_shell_is_continued() {
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());
    let (mut child, ep) = start(state.path());
    let (mut c, _) = connect(&ep).await;
    let _ = load_state(&mut c).await;
    let s = spawn_shell(&mut c).await;
    c.send(&ClientMsg::Reopen { session_id: s.session_id }).await;
    assert!(c.expect_error().await.contains("not a restored session"));
    c.send(&ClientMsg::Kill { session_id: s.session_id }).await;
    c.close().await;
    assert!(stop(state.path()).status.success());
    wait_exit(&mut child);
}

/// Not a test: prepares E4's `restore20` state (Phase 1 plan, Task 8), 20 shell sessions of 10 000
/// lines each, saved with their tabs, in the folder `KAAVA_RESTORE20_DIR` names (a scratch folder;
/// the guard refuses the real one). `ui-perf.ps1 -Case startup -StartupState <that folder>` starts
/// from a copy of its `state.db`. Run with `--ignored prepare_restore20`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "prepares a measurement's state; run with KAAVA_RESTORE20_DIR set"]
async fn prepare_restore20() {
    let Some(dir) = std::env::var_os("KAAVA_RESTORE20_DIR").map(PathBuf::from) else { panic!("set KAAVA_RESTORE20_DIR to a scratch folder") };
    std::fs::create_dir_all(&dir).unwrap();
    assert!(!dir.join("state.db").exists(), "{} already holds a state.db", dir.display());
    let _guard = StopOnDrop(dir.clone());
    let (mut child, ep) = start(&dir);
    let (mut c, _) = connect(&ep).await;
    let _ = load_state(&mut c).await;
    let mut tabs = Vec::new();
    for i in 0..20u32 {
        let s = spawn_shell(&mut c).await;
        c.attach(s.session_id).await;
        c.input(s.session_id, &format!("1..10000 | ForEach-Object {{ \"restore20 session {i:02} line $_ of a long history\" }}; Write-Output ('restore20-' + 'done-{i:02}')\r")).await;
        tabs.push((s.session_id, TabRecord { position: i, session_key: s.key.clone().unwrap(), project: None }));
    }
    for (i, (id, _)) in tabs.iter().enumerate() {
        c.output_until(*id, &format!("restore20-done-{i:02}")).await;
    }
    let records: Vec<TabRecord> = tabs.iter().map(|(_, t)| t.clone()).collect();
    let shown = records[0].session_key.clone();
    c.send(&ClientMsg::SaveLayout { client: "desktop".into(), tabs: records.clone(), layout: json!({"v": 1, "preset": "focus", "split": null, "shown": shown}) }).await;
    c.send(&ClientMsg::Flush).await;
    c.expect(|m| matches!(m, ServerMsg::Flushed)).await;
    assert_eq!(tabs_of(&load_state(&mut c).await), records);
    c.close().await;
    assert!(stop(&dir).status.success());
    wait_exit(&mut child);
    let db = rusqlite::Connection::open(dir.join("state.db")).unwrap();
    let (n, raw): (i64, i64) = db.query_row("SELECT count(*), coalesce(sum(raw_len), 0) FROM snapshots", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(n, 20, "every session's screen saved");
    println!("restore20: 20 sessions, {raw} bytes of screens");
}

/// Quit Kaava… → End all sessions and quit (the Phase 1 plan, "Decided 2026-11-27 (the user): Quit
/// Kaava"): the desktop's `shutdown` over its own connection ends every session (none of its
/// processes is left), saves their screens, and the supervisor exits; the next run offers the tab
/// back, ended, with its last screen.
#[tokio::test(flavor = "multi_thread")]
async fn a_clients_shutdown_ends_its_sessions_saves_their_screens_and_the_next_run_offers_them_back() {
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());
    let (mut child, ep) = start(state.path());
    let (mut c, _) = connect(&ep).await;
    let _ = load_state(&mut c).await;
    let s = spawn_shell(&mut c).await;
    let key = s.key.clone().unwrap();
    save_tab(&mut c, &key).await;
    c.attach(s.session_id).await;
    // Program output, then at once the quit: no idle save has had its 2 s.
    c.run_marker(s.session_id, "kaava-before-", "the-quit").await;
    let tree = process_tree(child.id());
    assert!(tree.iter().any(|p| p.name.eq_ignore_ascii_case("pwsh.exe") || p.name.eq_ignore_ascii_case("powershell.exe") || p.name.eq_ignore_ascii_case("cmd.exe")), "the session's shell: {tree:?}");
    c.send(&ClientMsg::Shutdown).await;
    wait_exit(&mut child);
    let left: Vec<_> = tree.iter().filter(|p| !p.exited_within(Duration::from_secs(10))).map(|p| p.name.clone()).collect();
    end_leftovers(&tree);
    assert!(left.is_empty(), "still running after the quit: {left:?}");
    assert!(endpoint::read_live(state.path()).is_none(), "the supervisor is gone");

    let (mut child, ep) = start(state.path());
    let (mut c, _) = connect(&ep).await;
    assert_eq!(tabs_of(&load_state(&mut c).await), [TabRecord { position: 0, session_key: key.clone(), project: None }]);
    let sessions = list(&mut c).await;
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    let r = &sessions[0];
    assert_eq!((r.key.as_deref(), r.alive), (Some(key.as_str()), false), "{r:?}");
    assert!(r.restored.as_ref().is_some_and(|x| !x.lost), "ended by the quit, not lost: {r:?}");
    c.attach(r.session_id).await;
    c.output_until(r.session_id, "kaava-before-the-quit").await;
    c.output_until(r.session_id, "[Restored ").await;
    c.close().await;
    assert!(stop(state.path()).status.success());
    wait_exit(&mut child);
}
