//! Codex runs that Claude sends out (2026-12-29): OpenAI's Codex plugin for Claude Code
//! (`codex@openai-codex`, 1.0.4) keeps each run in files of its own; read here, never written.
//!
//! - **Where:** `<Claude's folder>\plugins\data\codex-openai-codex\state\<project>-<hash>\`:
//!   `state.json` lists the runs (`jobs`), each with the Claude conversation that sent it
//!   (`sessionId`), its `status` and `phase`; `jobs\<id>.json` keeps what was asked, `jobs\<id>.log`
//!   what it did, a line at a time.
//! - **When:** one change notification on `state\`, held while a Claude tab is linked. A wake looks at
//!   each `state.json`'s time and size and reads only one that changed; no run, no wake.
//! - **Its state** is what the file says; "running" whose process is gone is `lost`.
//! - **Its conversation** is told only when its rollout is there: a review's is never kept
//!   (`ephemeral`), so it can't be continued.

use std::{
    collections::HashMap,
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant, SystemTime},
};

use kaava_ipc::{ChildState, SentRun, SessionId, SpyState, TalkItem, TalkState};
use serde_json::Value;

use crate::{
    agents::{clock, record::cap_line},
    dir_watch::DirWatch,
};

/// The plugin's folder of runs, in Claude's.
const STATE: [&str; 4] = ["plugins", "data", "codex-openai-codex", "state"];
/// A look without a notification: a run whose process died writes nothing.
const FALLBACK: Duration = Duration::from_secs(30);
const DEGRADED: Duration = Duration::from_secs(5);
/// The most runs told of one conversation (the newest).
pub const RUNS_MAX: usize = 8;
/// The most of a log read (its end).
const LOG_MAX: u64 = 2 << 20;
const FILE_MAX: u64 = 8 << 20;
/// How long a conversation that was not found is taken as not kept: its file may only be late, or the
/// folder unreadable for a moment (found 2026-12-29: "Continue" then never came).
const KEPT_AGAIN: Duration = Duration::from_secs(25);

/// Which finished tasks' conversations were kept, by id: found once is enough; `Err`: not found then.
type Kept = HashMap<String, Result<(), Instant>>;

/// Told each tab whose runs changed.
pub type Changed = Box<dyn Fn(SessionId) + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
struct Run {
    /// The Claude conversation that sent it.
    from: String,
    /// Its project's folder of runs.
    dir: PathBuf,
    pid: Option<u32>,
    thread: Option<String>,
    run: SentRun,
}

#[derive(Default)]
struct Home {
    watch: Option<DirWatch>,
    /// Each `state.json` as last read.
    files: HashMap<PathBuf, ((SystemTime, u64), Vec<Run>)>,
}

#[derive(Default)]
struct State {
    /// Each Claude tab: Claude's folder, and its conversation once linked.
    tabs: HashMap<SessionId, (PathBuf, String)>,
    homes: HashMap<PathBuf, Home>,
    /// What was last told of each tab.
    told: HashMap<SessionId, Vec<SentRun>>,
}

pub struct SentRuns {
    me: Weak<Self>,
    state: Mutex<State>,
    /// Held by the one look under way: files are read under this, never under `state`, which callers
    /// that must not wait take.
    kept: Mutex<Kept>,
    /// Codex's folder, for its rollouts.
    codex: Option<PathBuf>,
    changed: Changed,
}

impl SentRuns {
    pub fn new(codex: Option<PathBuf>, changed: Changed) -> Arc<Self> {
        Arc::new_cyclic(|me| Self { me: me.clone(), state: Mutex::default(), kept: Mutex::default(), codex, changed })
    }

    /// Tab `id` runs a Claude whose folder is `claude`.
    pub fn claude_tab(&self, id: SessionId, claude: &Path) {
        self.state.lock().unwrap().tabs.insert(id, (claude.to_path_buf(), String::new()));
    }

    /// Claude tab `id` is linked to conversation `conv` (no Claude's: nothing). Looked at on a thread
    /// of its own: a caller may hold locks that telling takes.
    pub fn linked(&self, id: SessionId, conv: &str) {
        let claude = {
            let mut s = self.state.lock().unwrap();
            let Some((claude, was)) = s.tabs.get_mut(&id) else { return };
            conv.clone_into(was);
            claude.clone()
        };
        let me = self.me.clone();
        let _ = std::thread::Builder::new().name("sent-runs".into()).spawn(move || {
            if let Some(me) = me.upgrade() {
                me.look(&claude);
            }
        });
    }

    pub fn ended(&self, id: SessionId) {
        let gone = {
            let mut s = self.state.lock().unwrap();
            s.told.remove(&id);
            let Some((home, _)) = s.tabs.remove(&id) else { return };
            if s.tabs.values().any(|(h, _)| *h == home) { None } else { s.homes.remove(&home) }
        };
        // A watch's end waits for its thread, which may be telling, and so waiting for a lock the
        // caller holds: ended on a thread of its own.
        if let Some(gone) = gone {
            let _ = std::thread::Builder::new().name("sent-runs-end".into()).spawn(move || drop(gone));
        }
    }

    /// Reads what changed under `claude`'s runs, and tells the tabs it concerns.
    fn look(&self, claude: &Path) {
        let root = STATE.iter().fold(claude.to_path_buf(), |p, s| p.join(s));
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let known: HashMap<PathBuf, (SystemTime, u64)> = {
            let mut s = self.state.lock().unwrap();
            if !s.tabs.values().any(|(h, _)| h == claude) {
                return;
            }
            let home = s.homes.entry(claude.to_path_buf()).or_default();
            // Not there until the plugin first runs: tried again at each link, and as Claude goes on
            // ([`Self::decorate`]).
            if home.watch.is_none() && root.is_dir() {
                let (me, at) = (self.me.clone(), claude.to_path_buf());
                home.watch = DirWatch::start_tree(&root, FALLBACK, DEGRADED, move || {
                    if let Some(me) = me.upgrade() {
                        me.look(&at);
                    }
                })
                .ok();
            }
            home.files.iter().map(|(d, (mark, _))| (d.clone(), *mark)).collect()
        };
        let dirs: Vec<PathBuf> = fs::read_dir(&root).into_iter().flatten().flatten().map(|e| e.path()).collect();
        let mut fresh = Vec::new();
        for dir in &dirs {
            let file = dir.join("state.json");
            let Some(mark) = fs::metadata(&file).ok().and_then(|m| Some((m.modified().ok()?, m.len()))) else { continue };
            if known.get(dir) == Some(&mark) {
                continue;
            }
            // Torn (it is rewritten in place): what was known stays, and the write's end wakes this again.
            let Some(runs) = read_whole(&file).and_then(|b| runs(&b, dir)) else { continue };
            fresh.push((dir.clone(), (mark, runs)));
        }
        let (all, tabs) = {
            let mut s = self.state.lock().unwrap();
            // Its last tab may have ended meanwhile.
            let Some(home) = s.homes.get_mut(claude) else { return };
            home.files.retain(|p, _| dirs.contains(p));
            home.files.extend(fresh);
            let all: Vec<Run> = home.files.values().flat_map(|(_, r)| r.iter().cloned()).collect();
            let tabs: Vec<(SessionId, String)> = s.tabs.iter().filter(|(_, (h, _))| h == claude).map(|(id, (_, c))| (*id, c.clone())).collect();
            (all, tabs)
        };
        let now: Vec<(SessionId, String, Vec<SentRun>)> = tabs.into_iter().map(|(id, conv)| (id, conv.clone(), self.of(&all, &conv, &mut kept))).collect();
        let mut tell = Vec::new();
        {
            let mut s = self.state.lock().unwrap();
            for (id, conv, now) in now {
                // Another conversation since, or ended: its own look tells.
                if s.tabs.get(&id).is_none_or(|(_, c)| *c != conv) {
                    continue;
                }
                if s.told.get(&id).map_or(!now.is_empty(), |was| *was != now) {
                    s.told.insert(id, now);
                    tell.push(id);
                }
            }
        }
        drop(kept);
        for id in tell {
            (self.changed)(id);
        }
    }

    /// Conversation `conv`'s runs, oldest first, as they are now.
    fn of(&self, all: &[Run], conv: &str, kept: &mut Kept) -> Vec<SentRun> {
        let mut mine: Vec<&Run> = all.iter().filter(|r| !conv.is_empty() && r.from == conv).collect();
        mine.sort_by_key(|r| r.run.started_at);
        mine.drain(..mine.len().saturating_sub(RUNS_MAX));
        mine.into_iter()
            .map(|r| {
                let mut run = r.run.clone();
                if run.state == ChildState::Working && r.pid.is_some_and(|p| kaava_ipc::endpoint::process_started(p).is_none()) {
                    run.state = ChildState::Lost;
                }
                // While it works, its conversation is the plugin's to write.
                let over = !run.review && run.state != ChildState::Working;
                run.conversation = r.thread.clone().filter(|t| over && self.is_kept(t, kept));
                run
            })
            .collect()
    }

    fn is_kept(&self, thread: &str, kept: &mut Kept) -> bool {
        match kept.get(thread) {
            Some(Ok(())) => return true,
            Some(Err(at)) if at.elapsed() < KEPT_AGAIN => return false,
            _ => {}
        }
        let found = self.codex.as_deref().is_some_and(|c| super::rollout::find(c, thread).is_some());
        kept.insert(thread.to_owned(), if found { Ok(()) } else { Err(Instant::now()) });
        found
    }

    /// Tab `id`'s state with the runs its Claude sent; `None`: none.
    pub fn decorate(&self, id: SessionId, s: &SpyState) -> Option<SpyState> {
        let (sent, late) = {
            let st = self.state.lock().unwrap();
            // The plugin's first run ever made its folder after this tab was linked: watched from here on.
            let late = st.tabs.get(&id).filter(|(home, conv)| !conv.is_empty() && st.homes.get(home).is_none_or(|h| h.watch.is_none())).filter(|(home, _)| STATE.iter().fold(home.clone(), |p, s| p.join(s)).is_dir()).map(|(_, conv)| conv.clone());
            (st.told.get(&id).filter(|r| !r.is_empty()).cloned(), late)
        };
        if let Some(conv) = late {
            self.linked(id, &conv);
        }
        let sent = sent?;
        Some(SpyState { sent, ..s.clone() })
    }

    /// What run `run` of tab `id` did, from its log, whole each time; nothing new since byte `from`:
    /// no items.
    pub fn talk(&self, id: SessionId, run: &str, from: Option<u64>) -> Option<kaava_ipc::RemoteTalk> {
        let (dir, now) = {
            let s = self.state.lock().unwrap();
            let (home, conv) = s.tabs.get(&id)?;
            let r = s.homes.get(home)?.files.values().flat_map(|(_, r)| r).find(|r| r.run.id == run && r.from == *conv)?;
            (r.dir.clone(), r.run.clone())
        };
        let mut f = fs::File::open(dir.join("jobs").join(format!("{run}.log"))).ok()?;
        let len = f.metadata().ok()?.len();
        let done = now.state != ChildState::Working;
        // A run's end closes what was open: told once more, whole.
        if from == Some(len) && !done {
            return Some(kaava_ipc::RemoteTalk { conv: run.to_owned(), from: len, to: len, items: Vec::new(), more: false });
        }
        let start = len.saturating_sub(LOG_MAX);
        f.seek(SeekFrom::Start(start)).ok()?;
        let mut bytes = Vec::new();
        f.take(LOG_MAX).read_to_end(&mut bytes).ok()?;
        let mut items = vec![TalkItem::You { text: now.label, at: Some(now.started_at).filter(|t| *t > 0), mid: false }];
        items.extend(log_items(&String::from_utf8_lossy(&bytes), done, now.review));
        Some(kaava_ipc::RemoteTalk { conv: run.to_owned(), from: 0, to: len, items, more: start > 0 })
    }
}

/// A file of the plugin's, whole; `None` over [`FILE_MAX`].
fn read_whole(p: &Path) -> Option<Vec<u8>> {
    let mut b = Vec::new();
    fs::File::open(p).ok()?.take(FILE_MAX + 1).read_to_end(&mut b).ok()?;
    (b.len() as u64 <= FILE_MAX).then_some(b)
}

fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// The runs a `state.json` lists that a Claude conversation sent; `None`: not one.
fn runs(bytes: &[u8], dir: &Path) -> Option<Vec<Run>> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    let text = |j: &Value, k: &str| j.get(k).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
    let time = |j: &Value, k: &str| text(j, k).and_then(|t| clock::parse(&t));
    let list = v.get("jobs")?.as_array()?;
    Some(
        list.iter()
            .filter_map(|j| {
                let id = text(j, "id").filter(|i| id_ok(i))?;
                let phase = text(j, "phase");
                let state = match text(j, "status")?.as_str() {
                    "queued" | "running" => ChildState::Working,
                    "completed" => ChildState::Done,
                    "failed" | "cancelled" => ChildState::Failed,
                    _ => ChildState::Unknown,
                };
                let said = text(j, "summary");
                // Its end puts the answer's first line where what was asked was: its own file keeps that.
                let asked = match state {
                    ChildState::Working => said.clone(),
                    _ => read_whole(&dir.join("jobs").join(format!("{id}.json"))).and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|j| text(&j, "summary")),
                };
                let label = asked.or_else(|| text(j, "title")).unwrap_or_else(|| "Codex".into());
                let review = text(j, "jobClass").as_deref() == Some("review");
                Some(Run {
                    from: text(j, "sessionId")?,
                    dir: dir.to_path_buf(),
                    pid: j.get("pid").and_then(Value::as_u64).and_then(|p| u32::try_from(p).ok()),
                    thread: text(j, "threadId"),
                    run: SentRun {
                        id,
                        agent: "codex".into(),
                        label: cap_line(&label),
                        review,
                        state,
                        phase,
                        started_at: time(j, "startedAt").or_else(|| time(j, "createdAt")).unwrap_or(0),
                        finished_at: time(j, "completedAt"),
                        folder: text(j, "workspaceRoot"),
                        conversation: None,
                    },
                })
            })
            .collect(),
    )
}

/// A log line's time and words: `[2026-12-29T05:40:08.265Z] Turn completed.`
fn stamped(line: &str) -> Option<(u64, &str)> {
    let (at, words) = line.strip_prefix('[')?.split_once("] ")?;
    Some((clock::parse(at)?, words.trim_end()))
}

/// A log as a conversation: commands and calls as steps, messages and reviews as what was said. A line
/// no rule here names is left out. `done`: the run is over, so nothing is still open. `review`: its answer
/// is JSON first, then said in words; an ordinary task's JSON is what it was asked for.
fn log_items(log: &str, done: bool, review: bool) -> Vec<TalkItem> {
    let mut out: Vec<TalkItem> = Vec::new();
    // Steps not ended yet: what the line of its end names, and its id.
    let mut open: Vec<(String, String)> = Vec::new();
    let mut n = 0;
    // A review's JSON, until its words come.
    let mut unsaid: Option<TalkItem> = None;
    let mut lines = log.lines().peekable();
    while let Some(line) = lines.next() {
        let Some((at, words)) = stamped(line) else { continue };
        let mut begin = |tool: &str, what: &str, key: String, out: &mut Vec<TalkItem>| {
            n += 1;
            out.push(TalkItem::Did { id: format!("s{n}"), tool: tool.into(), what: Some(what.into()), about: None, at: Some(at) });
            open.push((key, format!("s{n}")));
        };
        if matches!(words, "Assistant message" | "Review output" | "Final output" | "Reasoning summary") || words.starts_with("Subagent ") && (words.ends_with(" message") || words.ends_with(" reasoning summary")) {
            let mut body = String::new();
            while let Some(l) = lines.next_if(|l| stamped(l).is_none()) {
                body.push_str(l);
                body.push('\n');
            }
            let body = body.trim();
            // A task's final output is its last message again.
            let json = review && body.starts_with('{') && serde_json::from_str::<Value>(body).is_ok();
            let again = out.iter().rev().find_map(|i| if let TalkItem::Said { text, .. } = i { Some(text == body) } else { None }) == Some(true);
            if json {
                unsaid = Some(TalkItem::Said { text: body.to_owned(), at: Some(at) });
            }
            if body.is_empty() || json || again {
                continue;
            }
            let text = body.to_owned();
            out.push(if words.ends_with("summary") || words.starts_with("Subagent ") { TalkItem::Noted { text, at: Some(at) } } else { TalkItem::Said { text, at: Some(at) } });
        } else if let Some(c) = words.strip_prefix("Running command: ") {
            begin("Bash", c, c.into(), &mut out);
        } else if let Some(k) = words.strip_prefix("Applying ").and_then(|w| w.strip_suffix(" file change(s).")) {
            begin("Edit", &format!("{k} file{}", if k == "1" { "" } else { "s" }), "\0files".into(), &mut out);
        } else if let Some(t) = words.strip_prefix("Calling ").or_else(|| words.strip_prefix("Running tool: ")).and_then(|w| w.strip_suffix('.')) {
            begin(t, t, t.into(), &mut out);
        } else if let Some(q) = words.strip_prefix("Searching: ") {
            begin("WebSearch", q, "\0search".into(), &mut out);
            // Its end is never told.
            end(&mut open, "\0search", true, &mut out);
        } else if let Some((how, rest)) = words.strip_prefix("Command ").and_then(|w| w.split_once(": ")) {
            let (what, exit) = rest.rsplit_once(" (exit ").unwrap_or((rest, "0)"));
            end(&mut open, what, how == "completed" && exit == "0)", &mut out);
        } else if let Some(how) = words.strip_prefix("File changes ") {
            end(&mut open, "\0files", how == "completed.", &mut out);
        } else if let Some((t, how)) = words.strip_prefix("Tool ").and_then(|w| w.rsplit_once(' ')) {
            end(&mut open, t, how == "completed.", &mut out);
        } else if words.starts_with("Codex error: ") {
            out.push(TalkItem::Said { text: words.into(), at: Some(at) });
        }
    }
    if done {
        // Its words never came: better its JSON than no answer.
        out.extend(unsaid.filter(|_| !out.iter().any(|i| matches!(i, TalkItem::Said { .. }))));
        out.extend(open.into_iter().map(|(_, id)| TalkItem::Ended { id, state: TalkState::Done }));
    }
    out
}

/// The oldest open step named `key` ended.
fn end(open: &mut Vec<(String, String)>, key: &str, ok: bool, out: &mut Vec<TalkItem>) {
    if let Some(i) = open.iter().position(|(k, _)| k == key) {
        out.push(TalkItem::Ended { id: open.remove(i).1, state: if ok { TalkState::Done } else { TalkState::Failed } });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    const LOG: &str = "[2026-12-29T05:00:00.000Z] Starting Codex Task.\n[2026-12-29T05:00:01.000Z] Running command: npm test\n[2026-12-29T05:00:02.000Z] Running command: rg \"a: b\" src\n[2026-12-29T05:00:03.000Z] Command failed: npm test (exit 1)\n[2026-12-29T05:00:04.000Z] Assistant message captured: One fails.\n\n[2026-12-29T05:00:04.000Z] Assistant message\nOne fails.\n\n- [x] a list\n[2026-12-29T05:00:05.000Z] Applying 2 file change(s).\n[2026-12-29T05:00:06.000Z] File changes completed.\n[2026-12-29T05:00:07.000Z] Turn completed.\n\n[2026-12-29T05:00:08.000Z] Final output\nOne fails.\n\n- [x] a list\n";

    fn ends(items: &[TalkItem]) -> Vec<(String, TalkState)> {
        items.iter().filter_map(|i| if let TalkItem::Ended { id, state } = i { Some((id.clone(), *state)) } else { None }).collect()
    }

    #[test]
    fn a_log_is_told_as_steps_and_messages() {
        let items = log_items(LOG, false, false);
        let did: Vec<_> = items.iter().filter_map(|i| if let TalkItem::Did { id, tool, what, .. } = i { Some((id.as_str(), tool.as_str(), what.as_deref().unwrap())) } else { None }).collect();
        assert_eq!(did, [("s1", "Bash", "npm test"), ("s2", "Bash", "rg \"a: b\" src"), ("s3", "Edit", "2 files")]);
        assert_eq!(ends(&items), [("s1".into(), TalkState::Failed), ("s3".into(), TalkState::Done)], "the search still runs");
        let said: Vec<_> = items.iter().filter_map(|i| if let TalkItem::Said { text, .. } = i { Some(text.as_str()) } else { None }).collect();
        assert_eq!(said, ["One fails.\n\n- [x] a list"], "its last message is not said twice");
        assert_eq!(ends(&log_items(LOG, true, false)).last(), Some(&("s2".into(), TalkState::Done)), "a run that is over has nothing open");
    }

    #[test]
    fn a_reviews_json_is_left_out_for_its_words() {
        let log = "[2026-12-29T05:00:04.000Z] Assistant message\n{\"verdict\":\"ok\"}\n\n[2026-12-29T05:00:05.000Z] Final output\n# Review\nNothing found.\n";
        assert_eq!(log_items(log, true, true), [TalkItem::Said { text: "# Review\nNothing found.".into(), at: clock::parse("2026-12-29T05:00:05.000Z") }]);
        // Cut short before its words: its JSON, once it is over.
        let cut = log.split("\n\n").next().unwrap();
        let json = TalkItem::Said { text: "{\"verdict\":\"ok\"}".into(), at: clock::parse("2026-12-29T05:00:04.000Z") };
        assert_eq!((log_items(cut, false, true), log_items(cut, true, true)), (vec![], vec![json.clone()]));
        // 2026-12-29, must fail: a task asked for JSON showed no answer at all.
        assert_eq!(log_items(cut, true, false), [json]);
    }

    /// 2026-12-29, must fail: a conversation not there at the first look could never be continued; and a
    /// run's file of any size was read whole.
    #[test]
    fn a_conversation_found_late_is_found_and_a_huge_file_is_not_read() {
        let codex = scratch("late");
        let r = SentRuns::new(Some(codex.clone()), Box::new(|_| {}));
        let thread = "01900000-0000-7000-8000-000000000003";
        let mut kept = Kept::new();
        assert!(!r.is_kept(thread, &mut kept));
        let day = codex.join("sessions").join("2026").join("12").join("29");
        fs::create_dir_all(&day).unwrap();
        fs::write(day.join(format!("rollout-2026-12-29T05-00-00-{thread}.jsonl")), "{}\n").unwrap();
        assert!(!r.is_kept(thread, &mut kept), "not looked for at every wake");
        kept.insert(thread.into(), Err(Instant::now().checked_sub(KEPT_AGAIN).unwrap()));
        assert!(r.is_kept(thread, &mut kept));

        let big = codex.join("big.json");
        fs::File::create(&big).unwrap().set_len(FILE_MAX).unwrap();
        assert_eq!(read_whole(&big).map(|b| b.len() as u64), Some(FILE_MAX));
        fs::File::create(&big).unwrap().set_len(FILE_MAX + 1).unwrap();
        assert_eq!(read_whole(&big), None);
        let _ = fs::remove_dir_all(&codex);
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kaava-sent-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn job(id: &str, conv: &str, status: &str, more: Value) -> Value {
        let mut j = serde_json::json!({"id": id, "sessionId": conv, "status": status, "phase": "running", "jobClass": "task", "title": "Codex Task", "summary": "Fix the price", "startedAt": "2026-12-29T05:00:00.000Z"});
        j.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        j
    }

    fn write(dir: &Path, jobs: &[Value]) {
        fs::create_dir_all(dir.join("jobs")).unwrap();
        fs::write(dir.join("state.json"), serde_json::to_vec(&serde_json::json!({"version": 1, "jobs": jobs})).unwrap()).unwrap();
    }

    fn sent(r: &SentRuns, id: SessionId) -> Vec<SentRun> {
        r.decorate(id, &SpyState::default()).map(|s| s.sent).unwrap_or_default()
    }

    /// A run is told to the tab whose Claude sent it and to no other, as it goes, by the file's change.
    #[test]
    fn a_run_is_told_to_the_claude_that_sent_it_as_it_goes() {
        let (claude, codex) = (scratch("claude"), scratch("codex"));
        let dir = STATE.iter().fold(claude.clone(), |p, s| p.join(s)).join("shop-1");
        let me = u64::from(std::process::id());
        write(&dir, &[job("task-1", "c1", "running", serde_json::json!({"pid": me})), job("task-0", "other", "running", serde_json::json!({"pid": me})), job("../x", "c1", "running", serde_json::json!({}))]);
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let r = SentRuns::new(Some(codex.clone()), Box::new(move |id| tx.lock().unwrap().send(id).unwrap()));
        for (id, conv) in [(1, "c1"), (2, "c2")] {
            r.claude_tab(id, &claude);
            r.linked(id, conv);
        }
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(1));
        let now = sent(&r, 1);
        assert_eq!(now.iter().map(|x| (x.id.as_str(), x.label.as_str(), x.state)).collect::<Vec<_>>(), [("task-1", "Fix the price", ChildState::Working)]);
        assert!(sent(&r, 2).is_empty(), "another Claude's tab hears nothing");

        // Its end: what was asked stays its name, and its conversation is there to continue.
        let day = codex.join("sessions").join("2026").join("12").join("29");
        fs::create_dir_all(&day).unwrap();
        let thread = "01900000-0000-7000-8000-000000000001";
        fs::write(day.join(format!("rollout-2026-12-29T05-00-00-{thread}.jsonl")), "{}\n").unwrap();
        fs::write(dir.join("jobs").join("task-1.json"), r#"{"summary":"Fix the price"}"#).unwrap();
        fs::write(dir.join("jobs").join("task-1.log"), LOG).unwrap();
        write(&dir, &[job("task-1", "c1", "completed", serde_json::json!({"summary": "Done: it was a rounding error.", "phase": "done", "threadId": thread, "completedAt": "2026-12-29T05:01:00.000Z"}))]);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(1), "by the change alone");
        let now = sent(&r, 1).remove(0);
        assert_eq!((now.label.as_str(), now.state, now.conversation.as_deref()), ("Fix the price", ChildState::Done, Some(thread)));
        assert_eq!(now.finished_at, clock::parse("2026-12-29T05:01:00.000Z"));

        // What it did, for its tab only.
        let t = r.talk(1, "task-1", None).unwrap();
        assert!(matches!(&t.items[0], TalkItem::You { text, .. } if text == "Fix the price"));
        assert_eq!((t.from, t.to), (0, LOG.len() as u64));
        assert!(r.talk(2, "task-1", None).is_none());
        r.ended(1);
        assert!(sent(&r, 1).is_empty());
        r.ended(2);
        let _ = (fs::remove_dir_all(&claude), fs::remove_dir_all(&codex));
    }

    /// Must fail: the plugin's first run ever, in a tab linked before its folder was there, would never show.
    #[test]
    fn the_first_run_ever_is_found_as_claude_goes_on() {
        let claude = scratch("first");
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let r = SentRuns::new(None, Box::new(move |id| tx.lock().unwrap().send(id).unwrap()));
        r.claude_tab(1, &claude);
        r.linked(1, "c1");
        assert!(rx.recv_timeout(Duration::from_millis(400)).is_err());
        let dir = STATE.iter().fold(claude.clone(), |p, s| p.join(s)).join("shop-1");
        write(&dir, &[job("task-1", "c1", "running", serde_json::json!({"pid": std::process::id()}))]);
        assert!(sent(&r, 1).is_empty());
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(1));
        assert_eq!(sent(&r, 1).len(), 1);
        r.ended(1);
        let _ = fs::remove_dir_all(&claude);
    }

    /// Must fail: a run whose process is gone would be "working" for good; a review with no rollout
    /// would offer a conversation that can't be opened.
    #[test]
    fn a_run_whose_process_is_gone_is_lost_and_a_review_has_nothing_to_continue() {
        let dir = PathBuf::from("x");
        let list = [job("t-1", "c", "running", serde_json::json!({"pid": u32::MAX - 1})), job("r-1", "c", "completed", serde_json::json!({"jobClass": "review", "threadId": "01900000-0000-7000-8000-000000000002"})), job("t-2", "c", "cancelled", serde_json::json!({}))];
        let all = runs(&serde_json::to_vec(&serde_json::json!({ "jobs": list })).unwrap(), &dir).unwrap();
        let r = SentRuns::new(Some(std::env::temp_dir()), Box::new(|_| {}));
        let got: Vec<_> = r.of(&all, "c", &mut HashMap::new()).into_iter().map(|x| (x.state, x.review, x.conversation)).collect();
        assert_eq!(got, [(ChildState::Lost, false, None), (ChildState::Done, true, None), (ChildState::Failed, false, None)]);
        assert_eq!(runs(b"{\"jobs\": [", &dir), None, "torn");
    }
}
