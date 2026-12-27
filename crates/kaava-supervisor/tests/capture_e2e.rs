//! Capture with a stand-in `msedge.exe` (docs/plans/2026-11-29-change-requests-and-mockups.md,
//! §3.7; CM7, CM8): never a real browser, never a window. One process per click, gone in time, its
//! profile folder deleted; a refused target starts nothing; a missing Edge says so; the capture
//! sealed in Kaava's data folder (no plaintext of the page outside the inbox); a connection outside
//! 127.0.0.1 kills it, keeps nothing and turns Capture off; Hand to the lead stages a plain copy.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
    time::{Duration, Instant},
};

use base64::Engine as _;
use kaava_ipc::{
    ServerMsg,
    mockups::{CAPTURE_TIMEOUT_MS, CaptureRefusal, CaptureTarget},
};
use kaava_supervisor::{mockups::Hub, state::Store};

struct Fx {
    dir: tempfile::TempDir,
    hub: Arc<Hub>,
    store: Arc<Store>,
    clock: Arc<AtomicI64>,
    project: PathBuf,
    edge: PathBuf,
}

/// A data folder, a project with an HTML page, and the stand-in copied as `msedge.exe` in a folder
/// of its own (its log and mode beside it).
fn fx(mode: &str, timeout_ms: u64) -> Fx {
    let dir = tempfile::tempdir().unwrap();
    let (state, project, edge_dir) = (dir.path().join("state"), dir.path().join("proj"), dir.path().join("edge"));
    for d in [&state, &project, &edge_dir] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(project.join("page.html"), "<html>x</html>").unwrap();
    let edge = edge_dir.join("msedge.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_kaava-test-fake-edge"), &edge).unwrap();
    std::fs::write(edge_dir.join("fake-edge.mode"), mode).unwrap();
    let clock = Arc::new(AtomicI64::new(1_795_966_200_000));
    let c = Arc::clone(&clock);
    let store = Arc::new(Store::open_with(&state, Arc::new(move || c.load(Ordering::SeqCst))).unwrap());
    let hub = Hub::new(Arc::clone(&store)).unwrap();
    hub.use_edge_for_tests(Some(edge.clone()), timeout_ms);
    Fx { dir, hub, store, clock, project, edge }
}

impl Fx {
    fn p(&self) -> String {
        self.project.to_string_lossy().into_owned()
    }
    fn log(&self) -> String {
        std::fs::read_to_string(self.edge.with_file_name("fake-edge.log")).unwrap_or_default()
    }
    fn capture(&self, t: CaptureTarget) -> ServerMsg {
        self.hub.capture(&self.p(), &t, 1440, 900, Some("settings"), None)
    }
}

fn url(u: &str) -> CaptureTarget {
    CaptureTarget::Url(u.into())
}

fn refusal(m: &ServerMsg) -> Option<CaptureRefusal> {
    let ServerMsg::Captured { refused, .. } = m else { panic!("{m:?}") };
    *refused
}

fn files(d: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else {
            out.push(p);
        }
    }
}

/// CM8 and CM7: a capture of a loopback URL is one headless process with every outside host
/// mapped to nothing and a fresh profile, gone once done with its profile folder; the image is
/// sealed (its marker in no file of Kaava's data folder), opened by `image_read` of `capture:<id>`
/// for this project only.
#[test]
fn a_capture_is_one_hidden_process_and_sealed() {
    let f = fx("ok", CAPTURE_TIMEOUT_MS);
    assert_eq!(CAPTURE_TIMEOUT_MS, 20_000);
    let m = f.capture(url("http://localhost:5173/settings"));
    let ServerMsg::Captured { id: Some(id), w: Some(1440), h: Some(900), screen: Some(screen), refused: None, at: Some(_), .. } = &m else { panic!("{m:?}") };
    assert_eq!(screen, "settings");
    assert_eq!(f.hub.capture_counts(), (1, 0), "one process, none left");
    let log = f.log();
    assert_eq!(log.lines().count(), 1, "{log}");
    for want in ["--headless", "profile_there=true", "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1", "--window-size=1440,900", "--disable-background-networking", "http://localhost:5173/settings"] {
        assert!(log.contains(want), "{want}: {log}");
    }
    // Its profile and plain image are gone; one sealed file is kept, with no plaintext.
    let mut all = Vec::new();
    files(f.hub.data(), &mut all);
    let caps: Vec<&PathBuf> = all.iter().filter(|p| p.to_string_lossy().contains("captures")).collect();
    assert_eq!(caps.len(), 1, "{caps:?}");
    assert!(caps[0].to_string_lossy().ends_with(".sealed"));
    f.store.close().unwrap();
    for p in &all {
        let b = std::fs::read(p).unwrap();
        assert!(!b.windows(20).any(|w| w == b"MARKER-captured-page"), "plaintext in {}", p.display());
    }
    // Opened for its project; another project's read is refused. Reopened on the test's own clock:
    // at the real time the capture is long past its 7 days, and the open deletes it.
    let c = Arc::clone(&f.clock);
    let again = Store::open_with(&f.dir.path().join("state"), Arc::new(move || c.load(Ordering::SeqCst))).unwrap();
    let f2 = Fx { store: Arc::new(again), ..f };
    let hub = Hub::new(Arc::clone(&f2.store)).unwrap();
    let roots = kaava_supervisor::mockups::image::Roots { read_root: &f2.project, folder: "docs/cos" };
    let ServerMsg::Image { data: Some(d), mime, refused: None, .. } = hub.image_read(&f2.p(), &format!("capture:{id}"), &roots) else { panic!() };
    assert_eq!(mime.as_deref(), Some("image/png"));
    assert!(base64::engine::general_purpose::STANDARD.decode(d).unwrap().windows(20).any(|w| w == b"MARKER-captured-page"));
    let ServerMsg::Image { refused, .. } = hub.image_read("C:\\Other", &format!("capture:{id}"), &roots) else { panic!() };
    assert!(refused.is_some(), "another project's capture");
    // Hand to the lead: a plain copy in the inbox.
    let ServerMsg::InboxStaged { path: Some(staged), name, refused: None, .. } = hub.capture_hand(id).unwrap() else { panic!() };
    assert!(name.starts_with("capture-cap-") && std::fs::read(&staged).unwrap().windows(20).any(|w| w == b"MARKER-captured-page"));
}

/// A refused target starts nothing (CM8): another host, a look-alike, a file outside the project,
/// a file of another type; a missing Edge says so.
#[test]
fn a_refused_capture_starts_nothing() {
    let f = fx("ok", CAPTURE_TIMEOUT_MS);
    for u in ["http://example.com/", "http://localhost.example.com/", "http://user@localhost/", "http://192.168.1.2:5173/", "file:///C:/x.html"] {
        assert_eq!(refusal(&f.capture(url(u))), Some(CaptureRefusal::NotLocal), "{u}");
    }
    let outside = f.dir.path().join("outside.html");
    std::fs::write(&outside, "<html>").unwrap();
    std::fs::write(f.project.join("notes.txt"), "x").unwrap();
    for t in [outside.clone(), f.project.join("..").join("outside.html"), f.project.join("notes.txt"), f.project.join("none.html"), PathBuf::from("page.html")] {
        assert_eq!(refusal(&f.capture(CaptureTarget::File(t.to_string_lossy().into_owned()))), Some(CaptureRefusal::OutsideProject), "{t:?}");
    }
    assert_eq!(f.hub.capture_counts().0, 0, "nothing started");
    assert!(f.log().is_empty());
    // A file of the project is captured, as a file: URL.
    let m = f.capture(CaptureTarget::File(f.project.join("page.html").to_string_lossy().into_owned()));
    assert_eq!(refusal(&m), None, "{m:?}");
    assert!(f.log().contains("file:///"), "{}", f.log());
    // No Edge.
    f.hub.use_edge_for_tests(None, CAPTURE_TIMEOUT_MS);
    assert_eq!(refusal(&f.capture(url("http://localhost:5173/"))), Some(CaptureRefusal::NoEdge));
    f.hub.use_edge_for_tests(Some(f.dir.path().join("no-such").join("msedge.exe")), CAPTURE_TIMEOUT_MS);
    assert_eq!(refusal(&f.capture(url("http://localhost:5173/"))), Some(CaptureRefusal::NoEdge));
    // The origin's OK: this PC's only.
    f.hub.capture_allow(&f.p(), "http://localhost:5173").unwrap();
    assert!(f.hub.capture_allow(&f.p(), "http://example.com").is_err() && f.hub.capture_allow(&f.p(), "http://localhost:5173/settings").is_err());
}

/// CM8: an Edge that never finishes is killed at the timeout (the test's 1.5 s for the plan's
/// 20 s), with nothing kept and nothing left running; one that writes no image keeps nothing.
#[test]
fn a_capture_is_bounded_in_time() {
    let f = fx("hang", 1500);
    let t = Instant::now();
    assert_eq!(refusal(&f.capture(url("http://127.0.0.1:9/"))), Some(CaptureRefusal::TimedOut));
    let took = t.elapsed();
    assert!(took >= Duration::from_millis(1500) && took < Duration::from_secs(10), "{took:?}");
    assert_eq!(f.hub.capture_counts(), (1, 0));
    let pid: u32 = f.log().split_whitespace().nth(1).unwrap().parse().unwrap();
    assert!(!alive(pid), "the stand-in outlived its kill");
    std::fs::write(f.edge.with_file_name("fake-edge.mode"), "noimage").unwrap();
    assert_eq!(refusal(&f.capture(url("http://[::1]:9/"))), Some(CaptureRefusal::Failed));
    let mut all = Vec::new();
    files(&f.hub.data().join("captures"), &mut all);
    assert!(all.is_empty(), "nothing kept, the profiles gone: {all:?}");
}

/// CM7: a capture whose process connects to anything but 127.0.0.1 (here 127.0.0.2, a loopback
/// address the host rules don't allow) is killed, keeps nothing, and Capture is off from then on:
/// the next click starts nothing. A connection to 127.0.0.1 is fine.
#[test]
fn an_outside_connection_turns_capture_off() {
    let inside = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let f = fx(&format!("connect {}", inside.local_addr().unwrap()), CAPTURE_TIMEOUT_MS);
    assert_eq!(refusal(&f.capture(url("http://localhost:5173/"))), None, "127.0.0.1 is this PC's own page");
    let outside = std::net::TcpListener::bind("127.0.0.2:0").expect("127.0.0.2 binds on Windows");
    std::fs::write(f.edge.with_file_name("fake-edge.mode"), format!("connect {}", outside.local_addr().unwrap())).unwrap();
    assert_eq!(refusal(&f.capture(url("http://localhost:5173/"))), Some(CaptureRefusal::Failed));
    assert!(f.hub.capture_off());
    let started = f.hub.capture_counts().0;
    assert_eq!(refusal(&f.capture(url("http://localhost:5173/"))), Some(CaptureRefusal::Failed));
    assert_eq!(f.hub.capture_counts().0, started, "off: nothing started");
    let mut all = Vec::new();
    files(&f.hub.data().join("captures"), &mut all);
    assert_eq!(all.len(), 1, "only the first capture is kept: {all:?}");
}

/// §3.7: at most 64 MiB of captures a project, the oldest first out.
#[test]
fn a_project_keeps_at_most_64_mib_of_captures() {
    let f = fx("big 34000000", CAPTURE_TIMEOUT_MS);
    let id = |m: ServerMsg| match m {
        ServerMsg::Captured { id: Some(id), .. } => id,
        m => panic!("{m:?}"),
    };
    let first = id(f.capture(url("http://localhost:5173/")));
    f.clock.fetch_add(1000, Ordering::SeqCst);
    let second = id(f.capture(url("http://localhost:5173/")));
    let mut all = Vec::new();
    files(&f.hub.data().join("captures"), &mut all);
    let names: Vec<String> = all.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, [format!("{second}.sealed")], "{first} went first");
}

/// §3.7: captures go after 7 days (the boundary exclusive) and by Clear all.
#[test]
fn captures_expire_and_clear() {
    let f = fx("ok", CAPTURE_TIMEOUT_MS);
    assert_eq!(refusal(&f.capture(url("http://localhost:5173/"))), None);
    let data = f.hub.data().to_path_buf();
    let run = |d: PathBuf| f.store.exec(move |db| kaava_supervisor::mockups::capture::expire(db, &d)).unwrap();
    f.clock.fetch_add(7 * 86_400_000, Ordering::SeqCst);
    assert_eq!(run(data.clone()), 0);
    f.clock.fetch_add(1, Ordering::SeqCst);
    assert_eq!(run(data.clone()), 1);
    let mut all = Vec::new();
    files(&data.join("captures"), &mut all);
    assert!(all.is_empty());
    assert_eq!(refusal(&f.capture(url("http://localhost:5173/"))), None);
    f.store.exec(kaava_supervisor::state::expiry::clear_all).unwrap();
    assert!(!data.join("captures").exists());
}

fn alive(pid: u32) -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, STILL_ACTIVE},
        System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    };
    // SAFETY: a query-only handle, closed at once.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code) != 0;
        CloseHandle(h);
        ok && code == STILL_ACTIVE as u32
    }
}
