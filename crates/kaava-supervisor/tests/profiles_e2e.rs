//! Launch profiles and the key store live (the adapters plan, Task B3; gates P2, P4, P5): the real
//! supervisor, the fake Claude (`kaava-test-fake-claude`, no real Claude and no provider call),
//! real PowerShell for the shell tabs, a scratch state folder and a scratch Claude folder.
//!
//! - **P5:** a key reaches only the environment of the tab whose profile names it; each tab's
//!   environment is exactly the user's plus its profile's diff; a project's default applies, and
//!   "Your environment" overrides it; Resume reuses the tab's profile; a deleted profile refuses
//!   Resume with `profile_gone` until the user picks another; a continued shell gets its profile
//!   again after a relaunch.
//! - **P2:** a profiled Claude tab still starts as `[claude]`, no argument.
//! - **P4:** a marker key, printed by the fake Claude and by a shell, and said by the fake into its
//!   own transcript, is in none of `state.db`, its `-wal` and `-shm`, `supervisor.log`, any saved
//!   screen or timeline frame **after unsealing**, any brief, or any reply after `secret_set`, as
//!   UTF-8, UTF-16LE or base64; through a relaunch.
mod common;

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, Endpoint, FEATURE_PROFILES, Profile, ProfileRefusal, ProfileVar, Program, ResumeMode, ResumeRefusal, SecretText, ServerMsg, SessionId, SessionInfo, TabProfile, TabRecord, YOUR_ENVIRONMENT, endpoint};

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const START: Duration = Duration::from_secs(15);

/// The planted key: in no file Kaava writes, whatever the tabs print.
const MARKER: &str = "sk-kaava-e2e-MARKER-7f3a9c21d4e8";

fn stop(state: &Path) -> std::process::Output {
    Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", state).env("KAAVA_TEST", "1").stdin(Stdio::null()).output().unwrap()
}

struct StopOnDrop(PathBuf);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = stop(&self.0);
    }
}

/// A scratch world: a state folder, a Claude folder, the fake copied beside its sidecars, and a
/// work folder.
struct World {
    _dir: tempfile::TempDir,
    state: PathBuf,
    claude: PathBuf,
    fake: PathBuf,
    work: PathBuf,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (state, claude, bin, work) = (dir.path().join("state"), dir.path().join("claude"), dir.path().join("bin"), dir.path().join("work"));
        for d in [&state, &claude, &bin, &work] {
            std::fs::create_dir_all(d).unwrap();
        }
        let fake = bin.join("claude.exe");
        std::fs::copy(FAKE, &fake).unwrap();
        std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
        std::fs::write(format!("{}.env-dump", fake.display()), "ANTHROPIC_AUTH_TOKEN\nANTHROPIC_BASE_URL\nAWS_REGION\n").unwrap();
        World { _dir: dir, state, claude, fake, work }
    }

    fn start(&self) -> (Child, Endpoint) {
        let log = std::fs::OpenOptions::new().create(true).append(true).open(self.state.join("supervisor.log")).unwrap();
        let mut child = Command::new(EXE)
            .arg("run")
            .env("KAAVA_STATE_DIR", &self.state)
            .env("KAAVA_TEST", "1")
            .env("KAAVA_CLAUDE_PATH", &self.fake)
            .env("KAAVA_CLAUDE_CONFIG_DIR", &self.claude)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .unwrap();
        let deadline = Instant::now() + START;
        loop {
            if let Some(ep) = endpoint::read_live(&self.state)
                && ep.pid == child.id()
            {
                return (child, ep);
            }
            assert!(child.try_wait().unwrap().is_none(), "the supervisor exited at start");
            assert!(Instant::now() < deadline, "no endpoint within {START:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn stop(&self, mut child: Child) {
        assert!(stop(&self.state).status.success());
        let deadline = Instant::now() + START;
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "the supervisor did not exit");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

async fn connect(ep: &Endpoint) -> Client {
    let mut c = Client::connect_raw(ep.port).await;
    c.send(&ClientMsg::Hello { token: ep.token.clone(), role: None }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Welcome { features, .. }) => assert!(features.iter().any(|f| f == FEATURE_PROFILES), "{features:?}"),
        other => panic!("expected welcome, got {other:?}"),
    }
    c
}

/// A reply to a profiles message, checked never to hold the marker in any form.
async fn reply(c: &mut Client, pred: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
    let m = c.expect(pred).await;
    assert_no_marker_in(serde_json::to_string(&m).unwrap().as_bytes(), "a reply to the client");
    m
}

async fn save(c: &mut Client, p: Profile) -> String {
    c.send(&ClientMsg::ProfileSave { profile: p }).await;
    match reply(c, |m| matches!(m, ServerMsg::ProfileSaved { .. } | ServerMsg::ProfileRefused { .. })).await {
        ServerMsg::ProfileSaved { id } => id,
        other => panic!("refused: {other:?}"),
    }
}

fn profile(name: &str, agent: &str, set: Vec<ProfileVar>, unset: &[&str]) -> Profile {
    Profile { id: String::new(), name: name.into(), agent: agent.into(), set, unset: unset.iter().map(|s| s.to_string()).collect(), used_by: 0, overridden: vec![] }
}

async fn spawn(c: &mut Client, program: Program, cwd: &Path, profile: Option<&str>) -> SessionInfo {
    c.send(&ClientMsg::Spawn { program, cwd: Some(cwd.to_string_lossy().into_owned()), cols: 120, rows: 30, profile: profile.map(str::to_owned) }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. } | ServerMsg::Error { .. })).await else { panic!("not spawned") };
    c.attach(session.session_id).await;
    session
}

/// The rest of the line of session `id`'s output after the last `prefix`.
async fn line_after(c: &mut Client, id: SessionId, prefix: &str) -> String {
    if !c.output(id).contains(prefix) {
        c.output_until(id, prefix).await;
    }
    while !c.output(id).rsplit(prefix).next().is_some_and(|rest| rest.contains('\n')) {
        c.output_until(id, "\n").await;
    }
    let out = c.output(id).to_owned();
    let at = out.rfind(prefix).unwrap() + prefix.len();
    out[at..].split(['\r', '\n']).next().unwrap().to_owned()
}

/// What the fake Claude printed of its environment: every name it got, and the dumped variables.
struct Env {
    names: Vec<String>,
    token: String,
    url: String,
    region: String,
}

async fn env_of(c: &mut Client, id: SessionId) -> Env {
    c.output_until(id, "fake-claude ready ").await;
    let names = line_after(c, id, "fake-claude env-names: ").await.split(',').map(str::to_owned).collect();
    Env {
        names,
        token: line_after(c, id, "fake-claude env-var ANTHROPIC_AUTH_TOKEN").await,
        url: line_after(c, id, "fake-claude env-var ANTHROPIC_BASE_URL").await,
        region: line_after(c, id, "fake-claude env-var AWS_REGION").await,
    }
}

fn forms(s: &str) -> Vec<(&'static str, Vec<u8>)> {
    use base64_like::encode;
    vec![("UTF-8", s.as_bytes().to_vec()), ("UTF-16LE", s.encode_utf16().flat_map(u16::to_le_bytes).collect()), ("base64", encode(s.as_bytes()).into_bytes())]
}

/// Standard base64, enough to look for a marker encoded that way.
mod base64_like {
    pub fn encode(b: &[u8]) -> String {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for c in b.chunks(3) {
            let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
            for i in 0..4 {
                if i <= c.len() {
                    out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }
}

fn assert_no_marker_in(bytes: &[u8], what: &str) {
    // The marker's base64 depends on its alignment; its first 24 bytes encode the same at offset 0.
    for (form, needle) in forms(MARKER) {
        let needle = if form == "base64" { needle[..24].to_vec() } else { needle };
        assert!(!bytes.windows(needle.len()).any(|w| w == needle.as_slice()), "the key is in {what} as {form}");
    }
}

/// P4's scan: the files Kaava writes, and every saved screen and timeline frame, unsealed.
fn assert_kaava_keeps_no_key(w: &World, keys: &[String]) {
    for f in ["state.db", "state.db-wal", "state.db-shm", "supervisor.log"] {
        let bytes = std::fs::read(w.state.join(f)).unwrap_or_default();
        assert_no_marker_in(&bytes, f);
    }
    // Unsealed, as Kaava itself opens them (the state folder's own day keys).
    let store = kaava_supervisor::state::Store::open(&w.state).unwrap();
    let keys = keys.to_vec();
    let (screens, frames) = store
        .exec(move |db| {
            let (mut screens, mut frames) = (0, 0);
            for k in &keys {
                if let Ok(Some(s)) = kaava_supervisor::state::snapshots::load(db, k) {
                    assert_no_marker_in(&s.stream, "a saved screen, unsealed");
                    screens += 1;
                }
                for row in kaava_supervisor::timeline::store::list(db, k)? {
                    if let Ok(Some(f)) = kaava_supervisor::timeline::store::load(db, k, row.seq) {
                        let text: String = f.lines.iter().flatten().map(|r| r.text.as_str()).collect();
                        assert_no_marker_in(text.as_bytes(), "a timeline frame, unsealed");
                        frames += 1;
                    }
                }
                if let Some((brief, _)) = kaava_supervisor::state::records::brief_kept(db, k)? {
                    assert_no_marker_in(&brief, "a kept brief, unsealed");
                }
            }
            Ok((screens, frames))
        })
        .unwrap();
    assert!(screens >= 2, "the scan looked at {screens} saved screens");
    assert!(frames >= 1, "the scan looked at {frames} timeline frames");
    drop(store);
}

#[tokio::test(flavor = "multi_thread")]
async fn p5_p4_p2_a_key_reaches_only_its_tab_and_nothing_kaava_keeps_holds_it() {
    let w = World::new();
    let _stop = StopOnDrop(w.state.clone());
    let (child, ep) = w.start();
    let mut c = connect(&ep).await;
    c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::State { .. })).await;

    // The key, set once; the reply is its id and name only.
    c.send(&ClientMsg::SecretSet { name: "OpenRouter key".into(), value: SecretText::new(MARKER.into()) }).await;
    let ServerMsg::SecretSaved { secret } = reply(&mut c, |m| matches!(m, ServerMsg::SecretSaved { .. })).await else { unreachable!() };
    reply(&mut c, |m| matches!(m, ServerMsg::Profiles { .. })).await;
    let openrouter = save(&mut c, profile("OpenRouter", "claude", vec![ProfileVar::plain("ANTHROPIC_BASE_URL", "https://openrouter.ai/api"), ProfileVar::secret("ANTHROPIC_AUTH_TOKEN", secret.id)], &["ANTHROPIC_API_KEY"])).await;
    let aws = save(&mut c, profile("AWS", "shell", vec![ProfileVar::plain("AWS_REGION", "eu-west-9")], &[])).await;
    // A base URL to another host without a token is refused (AC §3.1), naming no value.
    c.send(&ClientMsg::ProfileSave { profile: profile("Bad", "claude", vec![ProfileVar::plain("ANTHROPIC_BASE_URL", "https://gw.example")], &[]) }).await;
    let r = reply(&mut c, |m| matches!(m, ServerMsg::ProfileSaved { .. } | ServerMsg::ProfileRefused { .. })).await;
    assert!(matches!(r, ServerMsg::ProfileRefused { reason: ProfileRefusal::SignInToHost, .. }), "{r:?}");

    // P5: three Claude tabs, profile A, profile B, none.
    let a = spawn(&mut c, Program::Claude, &w.work, Some(&openrouter)).await;
    let b = spawn(&mut c, Program::Claude, &w.work, Some(&aws)).await;
    let d = spawn(&mut c, Program::Claude, &w.work, None).await;
    assert_eq!(a.profile, Some(TabProfile { id: openrouter.clone(), name: "OpenRouter".into() }));
    assert_eq!((b.profile.as_ref().map(|p| p.name.as_str()), d.profile.as_ref()), (Some("AWS"), None));
    let (ea, eb, ed) = (env_of(&mut c, a.session_id).await, env_of(&mut c, b.session_id).await, env_of(&mut c, d.session_id).await);
    assert_eq!(ea.token, format!("={MARKER}|"), "the key did not reach its own tab");
    assert_ne!(eb.token, format!("={MARKER}|"), "the key reached another profile's tab");
    assert_ne!(ed.token, format!("={MARKER}|"), "the key reached a tab with no profile");
    assert_eq!((ea.url.as_str(), eb.region.as_str()), ("=https://openrouter.ai/api|", "=eu-west-9|"));
    assert_ne!(ed.region, "=eu-west-9|");
    // Each environment is exactly the user's (tab D's) plus its own profile's diff, names aside.
    let fold = |v: &[String]| -> Vec<String> { v.iter().map(|n| n.to_ascii_lowercase()).collect() };
    let mut want_a: Vec<String> = fold(&ed.names).into_iter().filter(|n| n != "anthropic_api_key" && n != "anthropic_base_url" && n != "anthropic_auth_token").collect();
    want_a.extend(["anthropic_base_url".to_owned(), "anthropic_auth_token".to_owned()]);
    let mut want_b: Vec<String> = fold(&ed.names).into_iter().filter(|n| n != "aws_region").collect();
    want_b.push("aws_region".into());
    for v in [&mut want_a, &mut want_b] {
        v.sort();
    }
    let sorted = |v: &[String]| {
        let mut f = fold(v);
        f.sort();
        f
    };
    assert_eq!(sorted(&ea.names), want_a, "profile A's tab: not the user's environment plus A's diff");
    assert_eq!(sorted(&eb.names), want_b, "profile B's tab: not the user's environment plus B's diff");
    // P2: a profiled Claude tab still starts exactly as typed, no argument.
    for s in [&a, &b] {
        let argv = line_after(&mut c, s.session_id, "fake-claude argv: ").await;
        assert!(argv.starts_with('[') && !argv.contains("\", \""), "a profiled tab got arguments: {argv}");
    }
    // "Your environment" is today's environment exactly: the same hash as a tab with no profile.
    let y = spawn(&mut c, Program::Claude, &w.work, Some(YOUR_ENVIRONMENT)).await;
    assert_eq!(line_after(&mut c, y.session_id, "fake-claude env: ").await, line_after(&mut c, d.session_id, "fake-claude env: ").await);

    // A project's default applies to a new tab there, and "Your environment" overrides it.
    let shop = w.work.join("shop");
    std::fs::create_dir_all(&shop).unwrap();
    c.send(&ClientMsg::ProjectProfile { project: shop.to_string_lossy().into_owned(), profile_id: Some(aws.clone()) }).await;
    reply(&mut c, |m| matches!(m, ServerMsg::Profiles { .. })).await;
    let p = spawn(&mut c, Program::Claude, &shop, None).await;
    assert_eq!(env_of(&mut c, p.session_id).await.region, "=eu-west-9|");
    let q = spawn(&mut c, Program::Claude, &shop, Some(YOUR_ENVIRONMENT)).await;
    assert_ne!(env_of(&mut c, q.session_id).await.region, "=eu-west-9|");

    // A shell with the key's profile prints it (as `env` would).
    let sh = spawn(&mut c, Program::Shell, &w.work, Some(&openrouter)).await;
    c.input(sh.session_id, "Write-Output (\"shell-env \" + $env:ANTHROPIC_AUTH_TOKEN + \" end\")\r").await;
    c.output_until(sh.session_id, &format!("shell-env {MARKER} end")).await;
    let shell_key = sh.key.clone().unwrap();
    c.send(&ClientMsg::SaveLayout { client: "desktop".into(), tabs: vec![TabRecord { position: 0, session_key: shell_key.clone(), project: None }], layout: serde_json::json!({"preset": "focus"}) }).await;

    // The agent says its key into its own transcript; Kaava's brief of it masks it.
    c.input(a.session_id, "prompt\r").await;
    c.input(a.session_id, "say-env ANTHROPIC_AUTH_TOKEN\r").await;
    c.output_until(a.session_id, "fake-claude said-env").await;
    c.send(&ClientMsg::Brief { session_id: a.session_id }).await;
    let brief = reply(&mut c, |m| matches!(m, ServerMsg::Brief { .. } | ServerMsg::Error { .. })).await;
    let ServerMsg::Brief { brief, .. } = brief else { panic!("{brief:?}") };
    assert!(brief.last_reply.as_deref().is_some_and(|r| r.starts_with("the token is \u{2022}")), "{:?}", brief.last_reply);

    // Screens saved now (the key on them), then tab A ends.
    tokio::time::sleep(Duration::from_millis(600)).await;
    c.send(&ClientMsg::Flush).await;
    c.expect(|m| matches!(m, ServerMsg::Flushed)).await;
    c.input(a.session_id, "exit\r").await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == a.session_id)).await;
    // The brief of the ended tab, built again: masked with its profile's key unsealed again.
    c.input(d.session_id, "exit\r").await;
    c.send(&ClientMsg::Brief { session_id: a.session_id }).await;
    let ServerMsg::Brief { brief, .. } = reply(&mut c, |m| matches!(m, ServerMsg::Brief { .. })).await else { unreachable!() };
    assert!(brief.last_reply.as_deref().is_some_and(|r| !r.contains(MARKER)));

    // Resume reuses the tab's profile (AP7).
    c.send(&ClientMsg::ResumeAgent { session_id: a.session_id, mode: ResumeMode::Resume, folder: None, profile: None, conversation: None }).await;
    let ServerMsg::Resumed { session: ra, .. } = c.expect(|m| matches!(m, ServerMsg::Resumed { .. } | ServerMsg::ResumeRefused { .. } | ServerMsg::Error { .. })).await else { panic!("not resumed") };
    c.attach(ra.session_id).await;
    assert_eq!(ra.profile.as_ref().map(|p| p.id.as_str()), Some(openrouter.as_str()));
    assert_eq!(env_of(&mut c, ra.session_id).await.token, format!("={MARKER}|"), "Resume lost the tab's profile");
    let argv = line_after(&mut c, ra.session_id, "fake-claude argv: ").await;
    assert!(argv.contains("\"--resume\"") && !argv.contains("--continue"), "{argv}");
    c.input(ra.session_id, "exit\r").await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == ra.session_id)).await;

    // Its profile deleted: Resume is refused `profile_gone` until the user picks another.
    c.send(&ClientMsg::ProfileDelete { id: openrouter.clone() }).await;
    reply(&mut c, |m| matches!(m, ServerMsg::Profiles { .. })).await;
    c.send(&ClientMsg::ResumeCheck { session_id: a.session_id }).await;
    let r = c.expect(|m| matches!(m, ServerMsg::ResumeRefused { .. } | ServerMsg::ResumeReady { .. })).await;
    assert_eq!(r, ServerMsg::ResumeRefused { session_id: a.session_id, reason: ResumeRefusal::ProfileGone, live_session: None, folder: None });
    c.send(&ClientMsg::ResumeAgent { session_id: a.session_id, mode: ResumeMode::Resume, folder: None, profile: None, conversation: None }).await;
    let r = c.expect(|m| matches!(m, ServerMsg::Resumed { .. } | ServerMsg::ResumeRefused { .. })).await;
    assert!(matches!(r, ServerMsg::ResumeRefused { reason: ResumeRefusal::ProfileGone, .. }), "{r:?}");
    c.send(&ClientMsg::ResumeAgent { session_id: a.session_id, mode: ResumeMode::Resume, folder: None, profile: Some(YOUR_ENVIRONMENT.into()), conversation: None }).await;
    let ServerMsg::Resumed { session: rb, .. } = c.expect(|m| matches!(m, ServerMsg::Resumed { .. } | ServerMsg::ResumeRefused { .. })).await else { panic!("not resumed") };
    c.attach(rb.session_id).await;
    assert_eq!(rb.profile, None);
    assert_ne!(env_of(&mut c, rb.session_id).await.token, format!("={MARKER}|"));

    let keys: Vec<String> = [&a, &b, &d, &sh].iter().filter_map(|s| s.key.clone()).collect();
    c.close().await;
    w.stop(child);
    assert_kaava_keeps_no_key(&w, &keys);
    let _ = &w.claude;
}

/// P5 and P4 through a relaunch: a shell continued after a relaunch gets its profile again by id
/// (and its key with it); nothing kept holds the key before or after.
#[tokio::test(flavor = "multi_thread")]
async fn a_continued_shell_gets_its_profile_again_after_a_relaunch() {
    let w = World::new();
    let _stop = StopOnDrop(w.state.clone());
    let (child, ep) = w.start();
    let mut c = connect(&ep).await;
    c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::State { .. })).await;
    c.send(&ClientMsg::SecretSet { name: "Shell key".into(), value: SecretText::new(MARKER.into()) }).await;
    let ServerMsg::SecretSaved { secret } = reply(&mut c, |m| matches!(m, ServerMsg::SecretSaved { .. })).await else { unreachable!() };
    let id = save(&mut c, profile("Shell key", "shell", vec![ProfileVar::secret("KAAVATEST_SHELL_KEY", secret.id)], &[])).await;
    let sh = spawn(&mut c, Program::Shell, &w.work, Some(&id)).await;
    let key = sh.key.clone().unwrap();
    c.send(&ClientMsg::SaveLayout { client: "desktop".into(), tabs: vec![TabRecord { position: 0, session_key: key.clone(), project: None }], layout: serde_json::json!({"preset": "focus"}) }).await;
    c.input(sh.session_id, "Write-Output (\"before \" + $env:KAAVATEST_SHELL_KEY + \" end\")\r").await;
    c.output_until(sh.session_id, &format!("before {MARKER} end")).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    c.send(&ClientMsg::Flush).await;
    c.expect(|m| matches!(m, ServerMsg::Flushed)).await;
    c.close().await;
    w.stop(child);

    let (child, ep) = w.start();
    let mut c = connect(&ep).await;
    c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::State { .. })).await;
    c.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    let r = sessions.into_iter().find(|s| s.key.as_deref() == Some(key.as_str())).expect("restored");
    assert_eq!(r.profile.as_ref().map(|p| p.id.as_str()), Some(id.as_str()), "the restored tab forgot its profile");
    c.send(&ClientMsg::Reopen { session_id: r.session_id }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. } | ServerMsg::Error { .. })).await else { panic!("not continued") };
    assert_eq!(session.profile.as_ref().map(|p| p.id.as_str()), Some(id.as_str()));
    c.attach(session.session_id).await;
    c.input(session.session_id, "Write-Output (\"after \" + $env:KAAVATEST_SHELL_KEY + \" end\")\r").await;
    c.output_until(session.session_id, &format!("after {MARKER} end")).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    c.send(&ClientMsg::Flush).await;
    c.expect(|m| matches!(m, ServerMsg::Flushed)).await;
    c.close().await;
    w.stop(child);
    for f in ["state.db", "state.db-wal", "state.db-shm", "supervisor.log"] {
        assert_no_marker_in(&std::fs::read(w.state.join(f)).unwrap_or_default(), f);
    }
    let store = kaava_supervisor::state::Store::open(&w.state).unwrap();
    let screen = store.exec(move |db| Ok(kaava_supervisor::state::snapshots::load(db, &key).ok().flatten())).unwrap().expect("its screen was saved");
    let text = String::from_utf8_lossy(&screen.stream);
    assert_no_marker_in(&screen.stream, "the continued shell's saved screen");
    assert!(text.contains("before \u{2022}") && text.contains("after \u{2022}"), "the scan saw no masked key: {text}");
}
