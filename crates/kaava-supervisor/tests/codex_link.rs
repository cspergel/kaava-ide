//! P8 (the adapters plan, Task C2): Codex's link matrix, K1-K10. The matcher's cases run on it
//! alone (pure); the day folder across midnight (K7), the torn first line (K9) and idle costing
//! nothing (P3) run through the linker's own watch, on a scratch Codex home with rollouts written
//! as Codex writes them (`tests/fixtures/codex/README.md`; verify with H-P1). Every wait is bounded.
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use kaava_supervisor::agents::{
    clock,
    codex::{
        link::{AMBIGUOUS, Matcher, NOT_LINKED_AFTER, State},
        rollout::Meta,
        watch,
    },
    link::{Change, Linker, SessionId, TabProcess},
    new_sessions::SessionWatch,
};

const SHOP: &str = r"C:\Work\Shop";
const A: &str = "019ac3f2-7d4e-7a10-9b2c-3e5f6a7b8c9d";
const B: &str = "019ac412-0b1c-7e22-8a3d-4c5e6f708192";
const C: &str = "019ac420-1111-7333-8444-555566667777";
const T0: u64 = 1_795_684_500_000;

fn meta(id: &str, cwd: &str, at_ms: u64) -> Meta {
    Meta { id: id.into(), cwd: cwd.into(), at_ms, cli_version: Some("0.170.0".into()), interactive: true, forked_from: None }
}

fn linked(id: &str, cwd: &str) -> Change {
    Change::Linked { id: id.into(), cwd: Some(cwd.into()), new_conversation: true }
}

/// K1: one tab, a new rollout of its folder after its spawn: linked. The folder is compared as
/// Windows names folders (case, a trailing `\`, `\\?\`).
#[test]
fn k1_a_new_rollout_in_the_tabs_folder_links_it() {
    let mut m = Matcher::default();
    m.track(1, SHOP, T0, Instant::now(), None);
    let r = meta(A, r"\\?\c:\work\shop\", T0 + 1500);
    assert_eq!(m.rollout(&r), [(1, linked(A, r"\\?\c:\work\shop\"))]);
    assert_eq!(m.rollout(&r), [], "the same rollout again changes nothing");
}

/// K2: a rollout another terminal started in the same folder before the tab's spawn is not its;
/// nor one of another folder, `codex exec`'s, or a subagent's.
#[test]
fn k2_an_earlier_or_foreign_rollout_is_not_the_tabs() {
    let mut m = Matcher::default();
    m.track(1, SHOP, T0, Instant::now(), None);
    assert_eq!(m.rollout(&meta(A, SHOP, T0 - 1)), [], "a millisecond before the spawn");
    assert_eq!(m.rollout(&meta(B, r"C:\Work\Other", T0 + 5)), []);
    assert_eq!(m.rollout(&Meta { interactive: false, ..meta(B, SHOP, T0 + 5) }), [], "not the TUI's");
    assert_eq!(m.state(1), Some(&State::Pending));
    assert_eq!(m.rollout(&meta(C, SHOP, T0)), [(1, linked(C, SHOP))], "at the spawn's own millisecond");
}

/// K3: two tabs in one folder spawned 3 s apart: neither is linked, by either rollout (never a guess).
#[test]
fn k3_two_tabs_spawned_close_together_are_both_not_linked() {
    let mut m = Matcher::default();
    m.track(1, SHOP, T0, Instant::now(), None);
    m.track(2, SHOP, T0 + 3000, Instant::now(), None);
    let mut first = m.rollout(&meta(A, SHOP, T0 + 4000));
    first.sort_by_key(|(id, _)| *id);
    assert_eq!(first, [(1, Change::NotLinked), (2, Change::NotLinked)]);
    assert_eq!(m.rollout(&meta(B, SHOP, T0 + 4100)), [], "the second rollout links neither");
    assert_eq!(m.state(1), Some(&State::NotLinked { open: false }));
}

/// K3's edge: just under [`AMBIGUOUS`] apart is ambiguous; exactly that far is not.
#[test]
fn k3_the_ambiguity_window_is_exactly_its_bound() {
    let w = AMBIGUOUS.as_millis() as u64;
    let mut m = Matcher::default();
    m.track(1, SHOP, T0, Instant::now(), None);
    m.track(2, SHOP, T0 + w - 1, Instant::now(), None);
    assert_eq!(m.rollout(&meta(A, SHOP, T0 + w + 5)).len(), 2, "both told not linked");
    let mut m = Matcher::default();
    m.track(1, SHOP, T0, Instant::now(), None);
    m.track(2, SHOP, T0 + w, Instant::now(), None);
    assert_eq!(m.rollout(&meta(A, SHOP, T0 + w + 5)), [(2, linked(A, SHOP))]);
}

/// K4: the same, 30 s apart, each rollout started after its own tab and before the next spawn:
/// each linked to its own, in either order of arrival (Codex makes the file late; its
/// `session_meta` time is its start).
#[test]
fn k4_tabs_far_apart_each_get_their_own() {
    for second_first in [false, true] {
        let mut m = Matcher::default();
        m.track(1, SHOP, T0, Instant::now(), None);
        m.track(2, SHOP, T0 + 30_000, Instant::now(), None);
        let (r1, r2) = (meta(A, SHOP, T0 + 800), meta(B, SHOP, T0 + 30_800));
        let got: Vec<_> = if second_first { [m.rollout(&r2), m.rollout(&r1)].concat() } else { [m.rollout(&r1), m.rollout(&r2)].concat() };
        let mut got = got;
        got.sort_by_key(|(id, _)| *id);
        assert_eq!(got, [(1, linked(A, SHOP)), (2, linked(B, SHOP))], "second first: {second_first}");
    }
}

/// K5: `/new` in a lone tab (a new rollout, no tab pending): relinked, a new conversation.
#[test]
fn k5_new_in_a_lone_tab_relinks_it() {
    let mut m = Matcher::default();
    m.track(1, SHOP, T0, Instant::now(), None);
    m.rollout(&meta(A, SHOP, T0 + 500));
    assert_eq!(m.rollout(&meta(B, SHOP, T0 + 60_000)), [(1, linked(B, SHOP))]);
    assert_eq!(m.state(1), Some(&State::Linked { id: B.into(), cwd: Some(SHOP.into()) }));
}

/// K6: `/new` with another Codex tab in the folder: which tab made it can't be told, so each
/// linked tab that could have is unlinked ("not linked"), never relinked by a guess.
#[test]
fn k6_new_with_another_tab_in_the_folder_unlinks() {
    let mut m = Matcher::default();
    m.track(1, SHOP, T0, Instant::now(), None);
    m.track(2, SHOP, T0 + 30_000, Instant::now(), None);
    m.rollout(&meta(A, SHOP, T0 + 500));
    m.rollout(&meta(B, SHOP, T0 + 30_500));
    let mut got = m.rollout(&meta(C, SHOP, T0 + 90_000));
    got.sort_by_key(|(id, _)| *id);
    assert_eq!(got, [(1, Change::NotLinked), (2, Change::NotLinked)]);
    // A tab in another folder is no rival.
    let mut m = Matcher::default();
    m.track(1, SHOP, T0, Instant::now(), None);
    m.track(2, r"C:\Work\Other", T0, Instant::now(), None);
    m.rollout(&meta(A, SHOP, T0 + 500));
    assert_eq!(m.rollout(&meta(C, SHOP, T0 + 90_000)), [(1, linked(C, SHOP))]);
}

/// K8: a Resume is linked from the start; its rollout (a resume appends, no new `session_meta`)
/// and the id seen again change nothing, and a fork's new rollout goes to a pending fork tab.
#[test]
fn k8_a_resume_is_linked_from_the_start() {
    let mut m = Matcher::default();
    m.track(1, SHOP, T0, Instant::now(), Some((A.into(), Some(SHOP.into()))));
    assert_eq!(m.state(1), Some(&State::Linked { id: A.into(), cwd: Some(SHOP.into()) }));
    assert_eq!(m.rollout(&meta(A, SHOP, T0 + 10)), []);
    m.track(2, SHOP, T0 + 60_000, Instant::now(), None);
    assert_eq!(m.rollout(&Meta { forked_from: Some(A.into()), ..meta(B, SHOP, T0 + 60_400) }), [(2, linked(B, SHOP))]);
}

/// K10: no rollout in 2 minutes at the prompt: not linked; not at the prompt, looked at again; a
/// rollout that comes later (Codex makes it at the first prompt) still links it.
#[test]
fn k10_no_rollout_at_the_prompt_is_not_linked_until_one_comes() {
    let start = Instant::now();
    let mut m = Matcher::default();
    m.track(1, SHOP, T0, start, None);
    assert_eq!(m.tick(start + NOT_LINKED_AFTER - Duration::from_millis(1), &|_| true), [], "a millisecond early");
    assert_eq!(m.tick(start + NOT_LINKED_AFTER, &|_| false), [], "not at its prompt");
    assert_eq!(m.deadline(), Some(start + NOT_LINKED_AFTER + Duration::from_secs(1)));
    assert_eq!(m.tick(start + NOT_LINKED_AFTER + Duration::from_secs(1), &|_| true), [(1, Change::NotLinked)]);
    assert_eq!(m.deadline(), None, "nothing armed");
    assert_eq!(m.rollout(&meta(A, SHOP, T0 + 200_000)), [(1, linked(A, SHOP))]);
}

// ---- Through the watch ----

fn started() -> (Arc<SessionWatch>, mpsc::Receiver<(SessionId, Change)>) {
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    (watch::new(Box::new(move |id, c| drop(tx.lock().unwrap().send((id, c)))), Box::new(|_| true)), rx)
}

fn next(rx: &mpsc::Receiver<(SessionId, Change)>) -> (SessionId, Change) {
    rx.recv_timeout(Duration::from_secs(10)).expect("no link change in 10 s")
}

fn meta_line(id: &str, cwd: &str, at_ms: u64) -> String {
    let cwd = cwd.replace('\\', "\\\\");
    format!(r#"{{"timestamp":"{t}","type":"session_meta","payload":{{"session_id":"{id}","id":"{id}","timestamp":"{t}","cwd":"{cwd}","originator":"codex_cli_rs","cli_version":"0.170.0","source":"cli","model_provider":"openai"}}}}"#, t = clock::iso(at_ms))
}

fn tab(id: SessionId, cwd: &str) -> TabProcess {
    TabProcess { id, pid: 100 + id, proc_start: 1, spawned: Instant::now(), cwd: Some(cwd.into()) }
}

/// K1 and K7 live: a rollout in today's folder, then (`/new` past midnight) one in a day folder
/// made after the tab started: both found by the names-only watch.
#[test]
fn k7_a_rollout_in_a_new_day_folder_is_found() {
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let cwd = work.path().to_str().unwrap();
    std::fs::create_dir_all(home.path().join(r"sessions\2026\11\27")).unwrap();
    let (w, rx) = started();
    w.track(tab(1, cwd), home.path(), None);
    std::thread::sleep(Duration::from_millis(200));
    let now = clock::now_ms();
    std::fs::write(home.path().join(format!(r"sessions\2026\11\27\rollout-2026-11-27T23-59-58-{A}.jsonl")), meta_line(A, cwd, now) + "\n").unwrap();
    assert_eq!(next(&rx), (1, linked(A, cwd)));
    let day = home.path().join(r"sessions\2026\11\28");
    std::fs::create_dir_all(&day).unwrap();
    std::fs::write(day.join(format!("rollout-2026-11-28T00-00-03-{B}.jsonl")), meta_line(B, cwd, now + 5000) + "\n").unwrap();
    assert_eq!(next(&rx), (1, linked(B, cwd)), "the next day's folder");
    w.stop();
}

/// K9: a rollout made before its first line is whole (Codex creates, then writes) is read again
/// once, and links then.
#[test]
fn k9_a_torn_first_line_is_read_again_once() {
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let cwd = work.path().to_str().unwrap();
    let day = home.path().join(r"sessions\2026\11\27");
    std::fs::create_dir_all(&day).unwrap();
    let (w, rx) = started();
    w.track(tab(1, cwd), home.path(), None);
    std::thread::sleep(Duration::from_millis(200));
    let line = meta_line(A, cwd, clock::now_ms());
    let p = day.join(format!("rollout-2026-11-27T10-00-00-{A}.jsonl"));
    std::fs::write(&p, &line.as_bytes()[..50]).unwrap();
    // Its first read (torn) seen, it is completed before the retry's 50 ms: no notification comes
    // for a write (names only), so only the retry can link it.
    let deadline = Instant::now() + Duration::from_secs(10);
    while w.counts().0 == 0 {
        assert!(Instant::now() < deadline, "never read");
        std::thread::yield_now();
    }
    std::fs::OpenOptions::new().append(true).open(&p).and_then(|mut f| std::io::Write::write_all(&mut f, format!("{}\n", &line[50..]).as_bytes())).unwrap();
    assert_eq!(next(&rx), (1, linked(A, cwd)));
    assert_eq!(w.counts().0, 2, "read twice");
    // One that stays torn is read again once, then only at the next notification.
    let q = day.join(format!("rollout-2026-11-27T10-00-09-{B}.jsonl"));
    std::fs::write(&q, b"{\"timestamp\"").unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(w.counts().0, 4, "its first read and its one retry");
    std::fs::write(day.join("unrelated.txt"), b"").unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while w.counts().0 < 5 {
        assert!(Instant::now() < deadline, "not read again at the next notification");
        std::thread::sleep(Duration::from_millis(10));
    }
    w.stop();
}

/// P3: with the tab linked and Codex appending to its rollout (a turn), and a `sessions\` full of
/// other days' rollouts, nothing is read and no folder listed: writes don't wake the watch, and
/// older day folders are never listed.
#[test]
fn p3_a_linked_tab_costs_nothing_while_its_rollout_grows() {
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let cwd = work.path().to_str().unwrap();
    for d in ["20", "21", "22"] {
        let old = home.path().join(format!(r"sessions\2026\11\{d}"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join(format!("rollout-2026-11-{d}T08-00-00-{C}.jsonl")), meta_line(C, cwd, T0) + "\n").unwrap();
    }
    // The old day folders' write times are their making's: back-date them past the spawn.
    std::thread::sleep(Duration::from_millis(3000));
    let day = home.path().join(r"sessions\2026\11\27");
    std::fs::create_dir_all(&day).unwrap();
    let (w, rx) = started();
    w.track(tab(1, cwd), home.path(), None);
    std::thread::sleep(Duration::from_millis(200));
    let p = day.join(format!("rollout-2026-11-27T10-00-00-{A}.jsonl"));
    std::fs::write(&p, meta_line(A, cwd, clock::now_ms()) + "\n").unwrap();
    assert_eq!(next(&rx), (1, linked(A, cwd)));
    std::thread::sleep(Duration::from_millis(300));
    let (reads, scans) = w.counts();
    assert_eq!(reads, 1, "only the new rollout's first line was read");
    for i in 0..50 {
        std::fs::OpenOptions::new().append(true).open(&p).and_then(|mut f| std::io::Write::write_all(&mut f, format!("{{\"n\":{i}}}\n").as_bytes())).unwrap();
    }
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(w.counts(), (reads, scans), "appends woke the watch");
    assert!(scans <= 3, "{scans} folders listed: only today's");
    assert!(rx.try_recv().is_err());
    w.stop();
}
