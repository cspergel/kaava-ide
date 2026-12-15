//! The Spy model's matrix (the Spy plan, Task 3, gate A4): S1-S15 over the fixtures and synthetic
//! records, with a fake clock. 0 wrong children, 0 wrong states: `unknown` is the only allowed
//! failure. The cases marked e2e there also run live in `claude_spy_e2e.rs`.
use std::{
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use kaava_ipc::{ChildState, SpyState};
use kaava_supervisor::agents::claude::{
    clock, folder,
    spy::{DETAIL, MetaRead, Spy, parse_meta},
    spy_watch::Reader,
    tail::{self, Event},
};

const G: &str = "12defb8e-6b59-489a-a48b-d928938494d6";
const A: &str = "475f712f-ca6b-429a-b5e9-acf779222fa9";
const P: &str = "917e8226-72f4-4aad-be86-7c89bcfddeec";
/// The synthetic fixtures of the Spy plan's Task 1.
const F: &str = "5a1d3c2e-0b7f-4c3a-9e21-6f4d8b2a1c90";
/// The worktree fixture's background subagent.
const AGENT: &str = "a8f8f27e2f359095d";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions").join(name)).unwrap()
}

fn meta_fixture() -> MetaRead {
    parse_meta(&fixture("subagent.meta.json"))
}

/// The fixture's meta file as it was while its subagent ran (no `finished` yet).
fn meta_running() -> MetaRead {
    let text = String::from_utf8(fixture("subagent.meta.json")).unwrap().replace(", \"finished\": true", "");
    assert!(!text.contains("finished"));
    parse_meta(text.as_bytes())
}

fn state_of(s: &SpyState, id: &str) -> ChildState {
    s.children.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("no child {id}: {:?}", s.children)).state
}

/// The lead's events from the worktree fixture, split at its `<task-notification>`.
fn worktree_lead() -> (Vec<Event>, Vec<Event>) {
    let ev = tail::events(&fixture("worktree-subagent-compact-relocated.jsonl"), G);
    let at = ev.iter().position(|e| matches!(e, Event::TaskNotification { .. })).expect("a notification");
    (ev[..at].to_vec(), ev[at..].to_vec())
}

fn rec(kind: &str, session: &str, body: &str) -> String {
    format!("{{\"type\":\"{kind}\",\"sessionId\":\"{session}\",\"isSidechain\":false,\"timestamp\":\"2026-11-25T04:05:00.000Z\",{body}}}\n")
}

fn tool_use(session: &str, id: &str, name: &str, input: &str) -> String {
    rec("assistant", session, &format!("\"message\":{{\"content\":[{{\"type\":\"tool_use\",\"id\":\"{id}\",\"name\":\"{name}\",\"input\":{input}}}]}}"))
}

fn tool_result(session: &str, id: &str, is_error: bool, tur: &str) -> String {
    rec("user", session, &format!("\"message\":{{\"content\":[{{\"type\":\"tool_result\",\"tool_use_id\":\"{id}\",\"is_error\":{is_error},\"content\":\"x\"}}]}},\"toolUseResult\":{tur}"))
}

fn note(session: &str, agent: &str, status: &str) -> String {
    let text = format!("<task-notification>\n<task-id>{agent}</task-id>\n<tool-use-id>toolu_{agent}</tool-use-id>\n<status>{status}</status>\n<summary>s</summary>\n</task-notification>");
    rec("user", session, &format!("\"message\":{{\"role\":\"user\",\"content\":{}}}", serde_json::to_string(&text).unwrap()))
}

fn events(lines: &[String]) -> Vec<Event> {
    tail::events(lines.concat().as_bytes(), G)
}

/// A background launch of `agent` in the lead.
fn launch(agent: &str, desc: &str) -> Vec<String> {
    vec![
        tool_use(G, &format!("toolu_{agent}"), "Agent", &format!("{{\"description\":\"{desc}\",\"subagent_type\":\"general-purpose\",\"prompt\":\"p\"}}")),
        tool_result(G, &format!("toolu_{agent}"), false, &format!("{{\"isAsync\":true,\"status\":\"async_launched\",\"agentId\":\"{agent}\",\"description\":\"{desc}\"}}")),
    ]
}

fn meta(agent: &str, extra: &str) -> MetaRead {
    parse_meta(format!("{{\"agentType\":\"general-purpose\",\"description\":\"Work {agent}\",\"toolUseId\":\"toolu_{agent}\",\"spawnDepth\":1,\"model\":\"m\"{extra}}}").as_bytes())
}

/// S1: a background subagent is Working from its launch, Done at the notification or the meta's
/// `finished`, whichever first; its name is its description, its start its call's time.
/// A shell call of the lead's run in the background, launched (its result names the task).
fn background(id: &str, input: &str, task: &str) -> Vec<String> {
    vec![tool_use(G, id, "Bash", input), tool_result(G, id, false, &format!("{{\"stdout\":\"\",\"stderr\":\"\",\"interrupted\":false,\"backgroundTaskId\":\"{task}\"}}"))]
}

/// A `<task-notification>` naming task `task` and call `call`.
fn task_note(task: &str, call: &str, status: &str) -> String {
    let text = format!("<task-notification>\n<task-id>{task}</task-id>\n<tool-use-id>{call}</tool-use-id>\n<status>{status}</status>\n<summary>s</summary>\n</task-notification>");
    rec("queue-operation", G, &format!("\"operation\":\"enqueue\",\"content\":{}", serde_json::to_string(&text).unwrap()))
}

fn jobs(s: &SpyState) -> Vec<(&str, &str, &str)> {
    s.jobs.iter().map(|j| (j.id.as_str(), j.tool.as_str(), j.label.as_str())).collect()
}

/// A shell the lead runs in the background is a job from its launch to its notification (naming
/// its task or only its call), labelled by its description, else its command's first line; the
/// session's end ends every one. A foreground shell, a background launch that failed, and a
/// background agent (a child) are no job.
#[test]
fn a_background_shell_is_a_job_until_its_notification() {
    let mut lines = background("toolu_b1", r#"{"command":"cargo build --release\nsecret second line","description":"Build the installer","run_in_background":true}"#, "bt1");
    lines.extend(background("toolu_b2", r#"{"command":"pnpm test","run_in_background":true}"#, "bt2"));
    lines.extend(background("toolu_b3", r#"{"command":"npm run dev","run_in_background":true}"#, "bt3"));
    lines.push(tool_use(G, "toolu_f", "Bash", r#"{"command":"ls"}"#));
    lines.push(tool_result(G, "toolu_f", false, r#"{"stdout":"x","stderr":"","interrupted":false}"#));
    lines.push(tool_use(G, "toolu_e", "Bash", r#"{"command":"bad","run_in_background":true}"#));
    lines.push(tool_result(G, "toolu_e", true, r#"{"stdout":"","stderr":"no","interrupted":false}"#));
    lines.extend(launch("a1b2c3", "An agent"));
    let mut spy = Spy::new(None);
    spy.lead(&events(&lines));
    let s = spy.state();
    assert_eq!(jobs(&s), [("bt1", "Bash", "Build the installer"), ("bt2", "Bash", "pnpm test"), ("bt3", "Bash", "npm run dev")]);
    assert!(s.jobs.iter().all(|j| j.started_at > 0), "each from its launch's time");
    assert_eq!(s.children.len(), 1, "the agent is a child, not a job");
    assert!(!serde_json::to_string(&s).unwrap().contains("secret"), "a command's first line only");
    assert_eq!(spy.current().jobs, s.jobs, "the kept state has them too");
    // bt1 ends by its task, bt2 by its call alone (another task id), a notification for no job
    // changes nothing.
    spy.lead(&events(&[task_note("bt1", "toolu_x", "completed"), task_note("zz9", "toolu_b2", "failed"), task_note("nope", "toolu_nope", "completed")]));
    assert_eq!(jobs(&spy.state()), [("bt3", "Bash", "npm run dev")]);
    assert_eq!(jobs(spy.current()), [("bt3", "Bash", "npm run dev")]);
    // The session ends: its shells end with it.
    spy.ended(1_800_000_000_000);
    assert!(spy.state().jobs.is_empty());
    assert!(spy.current().jobs.is_empty());
}

/// The lead's transcript read again from its start rebuilds its jobs from it (none kept twice).
#[test]
fn a_reread_transcript_rebuilds_its_jobs() {
    let lines = background("toolu_b1", r#"{"command":"cargo test","run_in_background":true}"#, "bt1");
    let mut spy = Spy::new(None);
    spy.lead(&events(&lines));
    spy.lead_restarted();
    assert!(spy.state().jobs.is_empty());
    spy.lead(&events(&lines));
    assert_eq!(jobs(&spy.state()), [("bt1", "Bash", "cargo test")]);
}

#[test]
fn s1_a_background_subagent_from_launch_to_done() {
    let (before, after) = worktree_lead();
    // The notification first.
    let mut s = Spy::new(None);
    s.lead(&before);
    let st = s.state();
    assert_eq!(state_of(&st, AGENT), ChildState::Working, "from its launch, before its meta file");
    let c = &st.children[0];
    assert_eq!((c.name.as_str(), c.started_at, c.depth), ("Answer 2+2 in one word", clock::parse("2026-11-25T04:05:41.470Z").unwrap(), 1));
    s.meta(AGENT, meta_running(), None);
    assert_eq!(state_of(&s.state(), AGENT), ChildState::Working);
    s.lead(&after);
    assert_eq!(state_of(&s.state(), AGENT), ChildState::Done, "the notification ends it (the meta still says nothing)");
    // The meta's finished first.
    let mut s = Spy::new(None);
    s.lead(&before);
    s.meta(AGENT, meta_fixture(), Some(1));
    assert_eq!(state_of(&s.state(), AGENT), ChildState::Done, "the meta's finished ends it");
    s.lead(&after);
    assert_eq!(state_of(&s.state(), AGENT), ChildState::Done);
    assert_eq!(s.state().children.len(), 1, "the launch, the meta and the notification are one child");
}

/// A row says what each agent does: its job (the meta's `description`), its goal (its call's
/// prompt, first sentence), its model and its effort (the meta's, as Claude Code 2.1.330 records
/// them: `model` asked for, else `pickedEffortModel`).
#[test]
fn a_row_has_its_job_goal_model_and_effort() {
    let prompt = "Build a real exoplanet preset set for the cascade (every number labelled). Read the README first.\\n\\n## Read\\n- the presets";
    let lead = events(&[
        tool_use(G, "toolu_x1", "Agent", &format!("{{\"description\":\"Real exoplanet presets\",\"subagent_type\":\"general-purpose\",\"prompt\":\"{prompt}\"}}")),
        tool_result(G, "toolu_x1", false, "{\"isAsync\":true,\"status\":\"async_launched\",\"agentId\":\"x1\",\"description\":\"Real exoplanet presets\"}"),
    ]);
    let mut s = Spy::new(None);
    s.lead(&lead);
    s.meta("x1", parse_meta(br#"{"agentType":"general-purpose","description":"Real exoplanet presets from archive","toolUseId":"toolu_x1","spawnDepth":1,"model":"sonnet","effort":"medium","pickedEffortModel":"claude-opus-5-5"}"#), None);
    let c = s.state().children[0].clone();
    assert_eq!(c.name, "Real exoplanet presets from archive");
    assert_eq!(c.goal.as_deref(), Some("Build a real exoplanet preset set for the cascade (every number labelled)."));
    assert_eq!((c.model.as_deref(), c.effort.as_deref()), (Some("sonnet"), Some("medium")));
    // Claude Code 2.1.330's own shape for it (the fixture): the alias asked for, and the effort.
    s.meta("x1", parse_meta(&fixture("subagent-effort.meta.json")), None);
    let c = s.state().children[0].clone();
    assert_eq!((c.model.as_deref(), c.effort.as_deref()), (Some("sonnet"), Some("medium")));
    // No `model` asked for: the one Claude picked; no `effort`: none (never a guess).
    s.meta("x1", parse_meta(br#"{"description":"d","toolUseId":"toolu_x1","spawnDepth":1,"pickedEffortModel":"claude-opus-5-5"}"#), None);
    let c = s.state().children[0].clone();
    assert_eq!((c.model.as_deref(), c.effort), (Some("claude-opus-5-5"), None));
    assert_eq!(c.goal.as_deref(), Some("Build a real exoplanet preset set for the cascade (every number labelled)."), "the goal is its call's");
}

/// S2: a foreground subagent: Working from its meta file, Done at the lead's result of its call.
#[test]
fn s2_a_foreground_subagent_is_done_at_its_result() {
    let lead = tail::events(&fixture("subagent-foreground.jsonl"), F);
    let result_at = lead.iter().position(|e| matches!(e, Event::ToolResult { agent: Some(_), .. })).expect("the foreground call's result names its agent");
    let Event::ToolResult { agent: Some((agent, _)), .. } = &lead[result_at] else { unreachable!() };
    let agent = agent.clone();
    let mut s = Spy::new(None);
    s.lead(&lead[..result_at]);
    assert!(s.state().children.is_empty(), "no child before its meta file: the lead's call is its tool now");
    assert_eq!(s.state().lead.tool.as_ref().map(|t| t.name.as_str()), Some("Agent"));
    s.meta(&agent, meta(&agent, ",\"requestShape\":\"foreground\""), Some(1));
    assert_eq!(state_of(&s.state(), &agent), ChildState::Working);
    s.lead(&lead[result_at..]);
    let st = s.state();
    assert_eq!(state_of(&st, &agent), ChildState::Done);
    assert_eq!(st.lead.tool, None, "the call answered");
    // The fixture's background one ends "killed" (as a queued command and its queue entry): failed.
    // A notification only quoted in a prompt is nothing: no child, no end.
    assert_eq!(state_of(&st, "bmadeup0000000002"), ChildState::Failed);
    assert_eq!(st.children.len(), 2, "{:?}", st.children);
}

/// Task 1's shapes: a background task's end comes as a queued command (`attachment`) and a queue
/// entry as well as a user record; a background shell's end (no such child) never makes a child.
#[test]
fn a_notification_from_any_of_its_records_ends_only_a_known_child() {
    let ev = tail::events(&fixture("subagent-foreground.jsonl"), F);
    let notes: Vec<_> = ev.iter().filter_map(|e| if let Event::TaskNotification { task_id, status, .. } = e { Some((task_id.as_str(), status.as_deref())) } else { None }).collect();
    assert_eq!(notes, [("bmadeup0000000002", Some("killed")), ("bmadeup0000000002", Some("killed"))], "the queue entry and the queued command; the quoted one is not one");
    let mut s = Spy::new(None);
    s.lead(&events(&[note(G, "shell123", "completed")]));
    assert!(s.state().children.is_empty(), "a background shell's end made a child");
}

/// S3: a subagent that fails: its notification says so, or its call's result is an error.
#[test]
fn s3_a_failed_subagent_is_failed() {
    let mut s = Spy::new(None);
    s.lead(&events(&launch("b1", "Break")));
    s.meta("b1", meta("b1", ",\"finished\":true"), Some(5));
    assert_eq!(state_of(&s.state(), "b1"), ChildState::Done, "finished, not yet told how");
    s.lead(&events(&[note(G, "b1", "failed")]));
    assert_eq!(state_of(&s.state(), "b1"), ChildState::Failed);
    // A foreground call answered with an error.
    let mut s = Spy::new(None);
    s.lead(&events(&[tool_use(G, "toolu_f1", "Agent", "{\"description\":\"Fails\",\"subagent_type\":\"x\"}")]));
    s.meta("f1", meta("f1", ""), None);
    s.lead(&events(&[tool_result(G, "toolu_f1", true, "{\"status\":\"error\",\"agentId\":\"f1\"}")]));
    assert_eq!(state_of(&s.state(), "f1"), ChildState::Failed);
    // A status Kaava doesn't know: unknown, never a guess.
    let mut s = Spy::new(None);
    s.lead(&events(&launch("u1", "Odd")));
    s.lead(&events(&[note(G, "u1", "hibernating")]));
    assert_eq!(state_of(&s.state(), "u1"), ChildState::Unknown);
}

/// S4: the process ends while a subagent runs: Lost; a finished one stays Done.
#[test]
fn s4_a_subagent_running_at_the_end_is_lost() {
    let mut s = Spy::new(None);
    s.lead(&events(&[launch("r1", "Run"), launch("d1", "Done one")].concat()));
    s.meta("r1", meta("r1", ""), Some(1));
    s.meta("d1", meta("d1", ",\"finished\":true"), Some(1));
    s.ended(9_000);
    let st = s.state();
    assert_eq!((state_of(&st, "r1"), state_of(&st, "d1")), (ChildState::Lost, ChildState::Done));
    assert_eq!(st.children.iter().find(|c| c.id == "r1").unwrap().finished_at, Some(9_000));
}

/// S5: a subagent's own subagent is listed under its parent, at depth 2.
#[test]
fn s5_a_nested_subagent_is_under_its_parent() {
    let mut s = Spy::new(None);
    let at = |t: &str| clock::parse(&format!("2026-11-25T{t}.000Z"));
    s.lead(&events(&[launch("p1", "Parent"), launch("q1", "Sibling")].concat()));
    s.meta("p1", meta("p1", ""), at("04:05:01"));
    s.meta("q1", meta("q1", ""), at("04:05:02"));
    s.meta("k1", meta("k1", ",\"spawnDepth\":2,\"parentAgentId\":\"p1\""), at("04:06:00"));
    let st = s.state();
    let kid = st.children.iter().find(|c| c.id == "k1").unwrap();
    assert_eq!((kid.depth, kid.parent.as_deref()), (2, Some("p1")));
    let order: Vec<&str> = st.children.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(order, ["p1", "k1", "q1"], "under its parent, though launched after its parent's sibling");
    assert_eq!(st.children[0].depth, 1);
}

/// A scratch Claude folder with conversation `conv`'s transcript in the project folder of `cwd`.
struct Scratch {
    _dir: tempfile::TempDir,
    claude: PathBuf,
    cwd: String,
}

impl Scratch {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let claude = dir.path().join("claude");
        let cwd = dir.path().join("work").to_string_lossy().into_owned();
        std::fs::create_dir_all(claude.join("projects").join(folder::encode(&cwd))).unwrap();
        Scratch { _dir: dir, claude, cwd }
    }

    fn project(&self) -> PathBuf {
        self.claude.join("projects").join(folder::encode(&self.cwd))
    }

    fn lead(&self, conv: &str) -> PathBuf {
        self.project().join(format!("{conv}.jsonl"))
    }

    fn subagents(&self, conv: &str) -> PathBuf {
        let d = self.project().join(conv).join("subagents");
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn reader(&self, conv: &str, start: Option<u64>) -> Reader {
        Reader::new(&self.claude, conv, Some(self.cwd.clone()), start)
    }
}

fn append(path: &Path, text: &str) {
    std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap().write_all(text.as_bytes()).unwrap();
}

/// S6: Kaava starts watching mid-session: a 64 MiB transcript whose launches are all before the
/// last 8 MiB, 5 finished subagents and 1 running: all 6 from the meta files, activity only for
/// the running one, and at most the last 8 MiB of the transcript read.
#[test]
fn s6_watching_late_finds_every_child_from_the_meta_files() {
    let w = Scratch::new();
    let lead = w.lead(G);
    let mut text: String = (0..6).flat_map(|i| launch(&format!("c{i}"), &format!("Job {i}"))).collect();
    let filler = format!("{{\"type\":\"progress\",\"sessionId\":\"{G}\",\"data\":\"{}\"}}\n", "x".repeat(1000));
    while text.len() < 64 << 20 {
        text.push_str(&filler);
    }
    std::fs::write(&lead, &text).unwrap();
    let subs = w.subagents(G);
    for i in 0..6 {
        let finished = if i < 5 { ",\"finished\":true" } else { "" };
        std::fs::write(subs.join(format!("agent-c{i}.meta.json")), format!("{{\"agentType\":\"general-purpose\",\"description\":\"Job {i}\",\"toolUseId\":\"toolu_c{i}\",\"spawnDepth\":1{finished}}}")).unwrap();
    }
    std::fs::write(subs.join("agent-c5.jsonl"), format!("{}{}", tool_use(G, "t1", "Read", "{\"file_path\":\"C:\\\\w\\\\a.ts\"}"), tool_use(G, "t2", "Edit", "{\"file_path\":\"C:\\\\w\\\\b.ts\"}"))).unwrap();
    let mut r = w.reader(G, None);
    r.refresh();
    let st = r.spy.state();
    assert_eq!(st.children.len(), 6, "{:?}", st.children);
    for i in 0..5 {
        let c = st.children.iter().find(|c| c.id == format!("c{i}")).unwrap();
        assert_eq!((c.state, c.tools, c.name.clone()), (ChildState::Done, 0, format!("Job {i}")));
    }
    let running = st.children.iter().find(|c| c.id == "c5").unwrap();
    assert_eq!((running.state, running.tools), (ChildState::Working, 2));
    assert_eq!(running.last_tool.as_ref().and_then(|t| t.target.as_deref()), Some("C:\\w\\b.ts"));
    assert!(r.reads() <= 8, "{} files opened", r.reads());
}

/// S7: `/clear` while a subagent runs: the new conversation starts with no children, and the old
/// one's are not shown under it (the watch makes a new Spy for the new id; the new file's
/// records are its own).
#[test]
fn s7_a_new_conversation_starts_with_no_children() {
    let w = Scratch::new();
    append(&w.lead(A), &launch("o1", "Old work").iter().map(|l| l.replace(G, A)).collect::<String>());
    std::fs::write(w.subagents(A).join("agent-o1.meta.json"), b"{\"description\":\"Old work\",\"toolUseId\":\"toolu_o1\",\"spawnDepth\":1}").unwrap();
    let mut old = w.reader(A, None);
    old.refresh();
    assert_eq!(old.spy.state().children.len(), 1);
    // The new id's file: /clear's own records, `derived-from` naming the old one.
    append(&w.lead(G), &rec("user", G, "\"message\":{\"role\":\"user\",\"content\":\"<command-name>/clear</command-name>\"}"));
    append(&w.lead(G), &format!("{{\"type\":\"derived-from\",\"sessionId\":\"{G}\",\"sessions\":[{{\"type\":\"claude_code_session\",\"id\":\"{A}\",\"via\":\"clear\"}}]}}\n"));
    let mut new = w.reader(G, None);
    new.refresh();
    assert!(new.spy.state().children.is_empty(), "{:?}", new.spy.state().children);
    // Even the old file's records, read as the new conversation's, are not its children.
    assert!(tail::events(&std::fs::read(w.lead(A)).unwrap(), G).is_empty());
}

/// S8: a resumed conversation: its earlier process's unfinished subagents are Lost, none Working.
#[test]
fn s8_a_resumed_conversations_earlier_subagents_are_lost() {
    let mut s = Spy::new(Some(clock::parse("2026-11-25T05:00:00.000Z").unwrap()));
    // The earlier process launched it at 04:05 (the records' times) and wrote its meta then.
    s.lead(&events(&launch("e1", "Earlier work")));
    s.lead(&tail::events(&fixture("resumed-after-kill.jsonl"), A).into_iter().collect::<Vec<_>>());
    s.meta("e1", meta("e1", ""), clock::parse("2026-11-25T04:05:30.000Z"));
    assert_eq!(state_of(&s.state(), "e1"), ChildState::Lost);
    // One this process launched (its meta written after the start) is working.
    s.meta("n1", meta("n1", ""), clock::parse("2026-11-25T05:00:10.000Z"));
    assert_eq!(state_of(&s.state(), "n1"), ChildState::Working);
    assert!(!s.state().children.iter().any(|c| c.id == "e1" && c.state == ChildState::Working));
}

/// S9: a compaction while a subagent runs changes nothing.
#[test]
fn s9_a_compaction_changes_nothing() {
    let mut s = Spy::new(None);
    s.lead(&events(&launch("k1", "Keep going")));
    s.meta("k1", meta("k1", ""), Some(1));
    let before = s.state();
    let compact = format!("{{\"type\":\"system\",\"subtype\":\"compact_boundary\",\"sessionId\":\"{G}\",\"parentUuid\":null,\"timestamp\":\"2026-11-25T04:07:21.085Z\",\"compactMetadata\":{{\"trigger\":\"auto\"}}}}\n");
    let ev = tail::events(compact.as_bytes(), G);
    assert!(matches!(ev[..], [Event::Compacted { .. }]));
    s.lead(&ev);
    assert_eq!(s.state(), before);
}

/// S10: a worktree-isolated subagent shows its branch.
#[test]
fn s10_a_worktree_subagent_shows_its_branch() {
    let mut s = Spy::new(None);
    s.meta("w1", meta("w1", ",\"worktreePath\":\"C:\\\\r\\\\.claude\\\\worktrees\\\\agent-w1\",\"worktreeBranch\":\"worktree-agent-w1\""), Some(1));
    assert_eq!(s.state().children[0].branch.as_deref(), Some("worktree-agent-w1"));
}

/// S11: the plugin's SDK transcripts in the same project folder (`agent-<hex>.jsonl` and a UUID
/// file of another session) are never children: children come only from the linked session's own
/// `subagents/` folder.
#[test]
fn s11_the_plugins_transcripts_are_never_children() {
    let w = Scratch::new();
    append(&w.lead(G), &tool_use(G, "t1", "Read", "{\"file_path\":\"a\"}"));
    for i in 0..5 {
        std::fs::write(w.project().join(format!("agent-{i:07x}.jsonl")), fixture("plugin-sdk-noise.jsonl")).unwrap();
    }
    std::fs::write(w.project().join("ff2a0f5f-7243-4497-aea1-9e06b7773326.jsonl"), fixture("plugin-sdk-noise.jsonl")).unwrap();
    let mut r = w.reader(G, None);
    r.refresh();
    let st = r.spy.state();
    assert!(st.children.is_empty(), "{:?}", st.children);
    assert_eq!(st.lead.tools, 1);
}

/// S12: a meta file half written (its `.tmp` before the rename) is not read; a meta file that is
/// not JSON makes its child Unknown, never a guess.
#[test]
fn s12_a_half_written_or_bad_meta_file() {
    let w = Scratch::new();
    append(&w.lead(G), &tool_use(G, "t1", "Read", "{\"file_path\":\"a\"}"));
    let subs = w.subagents(G);
    std::fs::write(subs.join("agent-h1.meta.json.tmp"), b"{\"description\":\"Half").unwrap();
    let mut r = w.reader(G, None);
    r.refresh();
    assert!(r.spy.state().children.is_empty(), "a .tmp was read");
    std::fs::write(subs.join("agent-h1.meta.json"), b"not json at all").unwrap();
    r.refresh();
    let st = r.spy.state();
    assert_eq!((st.children.len(), st.children[0].state), (1, ChildState::Unknown));
    // Renamed whole: known.
    std::fs::write(subs.join("agent-h1.meta.json"), b"{\"description\":\"Whole now\",\"toolUseId\":\"toolu_h1\",\"spawnDepth\":1}").unwrap();
    // Its write time may be within the same tick: make it differ.
    std::fs::File::options().write(true).open(subs.join("agent-h1.meta.json")).unwrap().set_modified(SystemTime::now() + Duration::from_secs(2)).unwrap();
    r.refresh();
    let st = r.spy.state();
    assert_eq!((st.children[0].state, st.children[0].name.as_str()), (ChildState::Working, "Whole now"));
    assert_eq!(parse_meta(b"[1,2]"), MetaRead::Bad);
}

/// S13: a lead call waiting on permission: the pid file's `waitingFor` on the tool now, gone once
/// answered.
#[test]
fn s13_a_call_waiting_on_permission() {
    let ev = tail::events(&fixture("permission-denied.jsonl"), P);
    let answered = ev.iter().position(|e| matches!(e, Event::ToolResult { .. })).unwrap();
    let mut s = Spy::new(None);
    s.lead(&ev[..answered]);
    assert!(s.waiting(Some("permission prompt".into())));
    assert!(!s.waiting(Some("permission prompt".into())), "unchanged");
    let tool = s.state().lead.tool.expect("the Write waits");
    assert_eq!((tool.name.as_str(), tool.waiting.as_deref()), ("Write", Some("permission prompt")));
    assert!(tool.target.as_deref().is_some_and(|t| t.ends_with("perm.txt")));
    s.waiting(None);
    assert_eq!(s.state().lead.tool.unwrap().waiting, None, "not waiting: nothing said");
    s.lead(&ev[answered..]);
    assert_eq!(s.state().lead.tool, None);
    assert_eq!(s.state().lead.tools, 1);
}

/// S14: 200 subagents: 64 in detail, the oldest finished folded into counts.
#[test]
fn s14_two_hundred_subagents_fold() {
    let mut s = Spy::new(None);
    for i in 0..200u64 {
        let extra = match i % 10 {
            0 => "",
            _ => ",\"finished\":true",
        };
        s.meta(&format!("m{i:03}"), meta(&format!("m{i:03}"), extra), Some(1000 + i));
    }
    // 20 failed by their notification.
    s.lead(&events(&(0..200).filter(|i| i % 10 == 1).map(|i| note(G, &format!("m{i:03}"), "failed")).collect::<Vec<_>>()));
    let st = s.state();
    assert_eq!(st.children.len(), DETAIL);
    let f = st.folded;
    assert_eq!(f.done + f.failed + f.lost, 200 - DETAIL as u32);
    assert_eq!(st.children.iter().filter(|c| c.state == ChildState::Working).count(), 20, "every working one stays in detail");
    // The ones kept are the newest finished.
    let kept_done: Vec<&str> = st.children.iter().filter(|c| c.state != ChildState::Working).map(|c| c.id.as_str()).collect();
    assert!(kept_done.iter().all(|id| id[1..].parse::<u32>().unwrap() >= 200 - 64 - 20), "{kept_done:?}");
}

/// S15: a `TodoWrite` with 3 of 7 completed: plan 3 of 7; none without a todo record.
#[test]
fn s15_the_plan_from_the_latest_todo_list() {
    let items = |done: usize| (0..7).map(|i| format!("{{\"content\":\"t{i}\",\"status\":\"{}\",\"activeForm\":\"a\"}}", if i < done { "completed" } else { "pending" })).collect::<Vec<_>>().join(",");
    let mut s = Spy::new(None);
    s.lead(&events(&[tool_use(G, "t1", "Read", "{\"file_path\":\"a\"}")]));
    assert_eq!(s.state().plan, None, "no todo record: no plan");
    s.lead(&events(&[tool_use(G, "t2", "TodoWrite", &format!("{{\"todos\":[{}]}}", items(1)))]));
    s.lead(&events(&[tool_use(G, "t3", "TodoWrite", &format!("{{\"todos\":[{}]}}", items(3)))]));
    let p = s.state().plan.unwrap();
    assert_eq!((p.done, p.total), (3, 7));
    // An empty list is no plan.
    s.lead(&events(&[tool_use(G, "t4", "TodoWrite", "{\"todos\":[]}")]));
    assert_eq!(s.state().plan, None);
}

/// D4: what the Spy keeps of a call is its tool's name and the first line of its command, 80
/// characters at most: nothing of its output, nothing past the first line.
#[test]
fn d4_a_call_keeps_its_first_line_only() {
    let long = format!("cargo test {}\nsecond line with a secret", "x".repeat(200));
    let mut s = Spy::new(None);
    s.lead(&events(&[tool_use(G, "t1", "Bash", &format!("{{\"command\":{}}}", serde_json::to_string(&long).unwrap()))]));
    let t = s.state().lead.tool.unwrap().target.unwrap();
    assert_eq!(t.chars().count(), 80);
    assert!(!t.contains("secret") && t.starts_with("cargo test "));
}

/// A worktree's exit while watched: the transcript and its folder move to the main checkout's
/// project folder (the same file); the reader finds it by its id and reads on from where it was.
#[test]
fn a_moved_transcript_is_followed_by_its_id() {
    let w = Scratch::new();
    append(&w.lead(G), &launch("m1", "Moving").concat());
    std::fs::write(w.subagents(G).join("agent-m1.meta.json"), b"{\"description\":\"Moving\",\"toolUseId\":\"toolu_m1\",\"spawnDepth\":1}").unwrap();
    let mut r = w.reader(G, None);
    r.refresh();
    assert_eq!((r.spy.state().lead.tools, r.spy.state().children.len()), (1, 1));
    let main = w.claude.join("projects").join(folder::encode("C:\\elsewhere\\main"));
    std::fs::create_dir_all(&main).unwrap();
    std::fs::rename(w.lead(G), main.join(format!("{G}.jsonl"))).unwrap();
    std::fs::rename(w.project().join(G), main.join(G)).unwrap();
    append(&main.join(format!("{G}.jsonl")), &tool_use(G, "t9", "Read", "{\"file_path\":\"after.ts\"}"));
    r.refresh();
    let st = r.spy.state();
    assert_eq!(st.lead.tools, 2, "the move read anew, or not followed");
    assert_eq!(st.children.len(), 1);
    assert!(r.transcript().is_some_and(|p| p.starts_with(&main)));
}

/// What the Spy sends holds nothing of a transcript but tool names, the first lines of commands
/// and paths, subagents' descriptions and types: never a tool's output, a prompt, a reply or a
/// thought (the plan's D4, as the brief's E9).
#[test]
fn nothing_of_a_transcript_but_names_and_first_lines_is_sent() {
    for (name, id) in [("worktree-subagent-compact-relocated.jsonl", G), ("permission-denied.jsonl", P), ("resumed-after-kill.jsonl", A), ("clear-then-killed-mid-tool.jsonl", A)] {
        let mut s = Spy::new(None);
        s.lead(&tail::events(&fixture(name), id));
        s.meta(AGENT, meta_fixture(), Some(1));
        let sent = serde_json::to_string(&s.state()).unwrap();
        for line in String::from_utf8(fixture(name)).unwrap().lines() {
            let Ok(r) = serde_json::from_str::<serde_json::Value>(line) else { continue };
            let mut texts = Vec::new();
            if let Some(serde_json::Value::Array(blocks)) = r.get("message").and_then(|m| m.get("content")) {
                for b in blocks {
                    for k in ["text", "thinking", "content"] {
                        if let Some(t) = b.get(k).and_then(|v| v.as_str()) {
                            texts.push(t.to_owned());
                        }
                    }
                }
            }
            if let Some(t) = r.get("message").and_then(|m| m.get("content")).and_then(|v| v.as_str()) {
                texts.push(t.to_owned());
            }
            for t in texts.iter().filter(|t| t.chars().count() >= 16) {
                assert!(!sent.contains(t.as_str()), "{name}: sent {t:?}");
            }
        }
    }
}
/// A notification with nothing of this conversation changed (the plugin's churn in the same
/// folder) opens no file: each file is read only when its size or write time changed.
#[test]
fn a_refresh_with_nothing_changed_reads_nothing() {
    let w = Scratch::new();
    append(&w.lead(G), &launch("r1", "Read once").concat());
    let subs = w.subagents(G);
    std::fs::write(subs.join("agent-r1.meta.json"), b"{\"description\":\"Read once\",\"toolUseId\":\"toolu_r1\",\"spawnDepth\":1}").unwrap();
    std::fs::write(subs.join("agent-r1.jsonl"), tool_use(G, "t1", "Read", "{\"file_path\":\"a\"}")).unwrap();
    let mut r = w.reader(G, None);
    r.refresh();
    let opened = r.reads();
    assert_eq!(opened, 3, "the transcript, the meta file and the child's transcript");
    for i in 0..5 {
        std::fs::write(w.project().join(format!("agent-{i:07x}.jsonl")), fixture("plugin-sdk-noise.jsonl")).unwrap();
        r.refresh();
    }
    assert_eq!(r.reads(), opened, "a file read again with nothing changed");
    append(&subs.join("agent-r1.jsonl"), &tool_use(G, "t2", "Edit", "{\"file_path\":\"b\"}"));
    r.refresh();
    assert_eq!(r.reads(), opened + 1, "only the file that changed");
    assert_eq!(r.spy.state().children[0].tools, 2);
}

/// SM1: the state a pass sends is kept and brought up to date by the children that changed
/// (`Spy::current`), and is at every step the state built whole (`Spy::state`): launches, meta
/// files, calls, nesting, ends by notification, by meta and by error, a child known late, more than
/// [`DETAIL`] children folding, a restart of the lead's transcript and the session's end.
#[test]
fn the_kept_state_is_the_whole_state_after_every_change() {
    let mut s = Spy::new(Some(500));
    let check = |s: &mut Spy, step: &str| {
        let kept = s.current().clone();
        assert_eq!(kept, s.state(), "after {step}");
    };
    check(&mut s, "nothing");
    s.lead(&events(&(0..6).flat_map(|i| launch(&format!("c{i}"), &format!("Job {i}"))).collect::<Vec<_>>()));
    check(&mut s, "six launches");
    for i in 0..6u64 {
        s.meta(&format!("c{i}"), meta(&format!("c{i}"), ""), Some(1000 + i));
    }
    check(&mut s, "their meta files");
    let call = |id: &str, name: &str| events(&[tool_use(G, id, name, "{\"file_path\":\"C:\\\\w\\\\a.ts\"}")]);
    s.child("c2", &call("c2-1", "Read"), Some(2000));
    check(&mut s, "one child's call");
    s.child("c2", &call("c2-2", "Edit"), Some(2100));
    s.child("c4", &call("c4-1", "Write"), Some(2200));
    check(&mut s, "two children's calls between two passes");
    check(&mut s, "nothing new");
    s.meta("n1", meta("n1", ",\"spawnDepth\":2,\"parentAgentId\":\"c1\""), Some(2300));
    check(&mut s, "a nested child known from its meta file alone");
    s.child("n1", &call("n1-1", "Read"), Some(2400));
    check(&mut s, "the nested child's call");
    s.lead(&events(&[note(G, "c3", "completed")]));
    check(&mut s, "one ended by its notification");
    s.meta("c5", meta("c5", ",\"finished\":true"), Some(2500));
    check(&mut s, "one finished by its meta file");
    s.lead(&events(&[note(G, "c0", "failed")]));
    check(&mut s, "one failed");
    s.waiting(Some("permission prompt".into()));
    s.lead(&events(&[tool_use(G, "l1", "Bash", "{\"command\":\"cargo test\"}")]));
    check(&mut s, "the lead's call, waiting");
    s.child_restarted("c2");
    check(&mut s, "a child's transcript read again from its start");
    // Past DETAIL: the oldest finished fold, and a change of a folded or a listed one.
    for i in 0..70u64 {
        let extra = if i % 3 == 0 { "" } else { ",\"finished\":true" };
        s.meta(&format!("m{i:02}"), meta(&format!("m{i:02}"), extra), Some(3000 + i));
    }
    check(&mut s, "seventy more, folding");
    s.meta("m03", meta("m03", ",\"finished\":true"), Some(4000));
    check(&mut s, "a listed one finishing past DETAIL");
    s.child("m01", &call("m01-1", "Read"), Some(4100));
    check(&mut s, "a folded one's call");
    s.child("m00", &call("m00-1", "Read"), Some(4200));
    check(&mut s, "a working one's call past DETAIL");
    s.lead_restarted();
    check(&mut s, "the lead's transcript read again from its start");
    s.ended(5000);
    check(&mut s, "the session's end");
}

/// SM1 (`smart40`'s supervisor +0.15 over `smart4`, its wakeups level): one child's call among 40
/// builds that child's row again, not 40 rows and the whole state; the same for 4 children; with
/// nothing new, no row. A new child, or one that moves, builds the state whole.
#[test]
fn one_childs_call_among_40_builds_its_row_only() {
    for n in [4u64, 40] {
        let mut s = Spy::new(None);
        s.lead(&events(&(0..n).flat_map(|i| launch(&format!("c{i:02}"), &format!("Job {i}"))).collect::<Vec<_>>()));
        for i in 0..n {
            s.meta(&format!("c{i:02}"), meta(&format!("c{i:02}"), ""), Some(1000 + i));
        }
        assert_eq!(s.current().children.len(), n as usize);
        let (rows, whole) = (s.rows_built(), s.full_builds());
        let version = s.version();
        s.child("c03", &events(&[tool_use(G, "c03-1", "Read", "{\"file_path\":\"a\"}")]), Some(2000));
        assert_ne!(s.version(), version, "a call is a change");
        let kept = s.current().clone();
        assert_eq!(kept, s.state());
        assert_eq!((s.rows_built() - rows, s.full_builds() - whole), (1, 0), "{n} children: the changed one's row only");
        let version = s.version();
        let _ = s.current();
        assert_eq!((s.rows_built() - rows, s.full_builds() - whole, s.version()), (1, 0, version), "{n} children: nothing new, nothing built");
        s.meta("z9", meta("z9", ""), Some(3000));
        assert_eq!(s.current().children.len(), n as usize + 1);
        assert_eq!(s.full_builds() - whole, 1, "a new child: the whole state");
    }
}