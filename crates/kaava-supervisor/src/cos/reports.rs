//! A lead's report file (`<goal>/reports/<lead>.jsonl`; the Chief of Staff plan, §3.4), read from
//! its last offset: only the bytes appended since (CS7), only whole lines. A file of
//! [`TAIL_FROM`] or more, read for the first time, is read from its last [`TAIL_BYTES`]. A line
//! that is not a JSON object with a `kind` is skipped and counted, never guessed. Lines are kept in
//! memory only (the newest [`MAX_RECENT_REPORTS`]), with the few figures the Effect line needs.
//!
//! **Lateness** ([`state_of`]) is computed when a message is built, against the time given, never
//! on a timer (CS5, CS10).

use std::{
    collections::{HashMap, VecDeque},
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use kaava_ipc::cos::{Criterion, LeadReport, LeadSpend, Leeway, MAX_OUTCOME_CHARS, MAX_RECENT_REPORTS, MAX_SPEND_MODELS, ModelCount, NotifiedTicket, NotifyHow, ReportKind, ReportLine, ReportState, SCORE_MAX, SCORE_MIN, Spawned, Spend, model_alias};
use serde_json::Value;

/// A file this large, read for the first time, is read from its last [`TAIL_BYTES`] only.
pub const TAIL_FROM: u64 = 4 << 20;
pub const TAIL_BYTES: u64 = 256 << 10;
/// The longest line read; a longer one is skipped and counted.
pub const LINE_MAX: usize = 64 << 10;
/// The most `decisions` and `spawned` entries kept from one line.
pub const DECISIONS_MAX: usize = 8;
pub const SPAWNED_MAX: usize = 16;
/// The most distinct spawns one file's tail keeps (Part S's spend; the oldest go first).
pub const SPAWNS_KEPT: usize = 1024;
/// The most spawn changes kept for the routing ledger between two builds.
pub const FRESH_MAX: usize = 256;

/// One report file, as read so far.
#[derive(Debug, Default, Clone)]
pub struct Tail {
    /// The bytes read up to (the next read starts here).
    pub offset: u64,
    /// A line not yet ended.
    carry: Vec<u8>,
    pub recent: VecDeque<ReportLine>,
    pub bad_lines: u32,
    pub last_at: Option<u64>,
    pub running: Option<u32>,
    pub out: Option<u32>,
    pub final_seen: bool,
    /// The newest line's kind and its `running` (whether work runs, as the lead last said).
    pub last_kind: Option<ReportKind>,
    /// Per ticket: its first `started` and its first `done` (Unix ms), for the Effect figures.
    pub started: HashMap<String, u64>,
    pub done: HashMap<String, u64>,
    /// Tokens: the newest `spend.tokens` the lead gave, and the sum of `spawned` tokens.
    pub spend_tokens: Option<u64>,
    pub spend_est: bool,
    pub spawned_tokens: u64,
    pub spawned_unknown: bool,
    /// Bytes read from the file over its life (CS7's counter).
    pub bytes_read: u64,
    /// The final line's time, once read.
    pub final_at: Option<u64>,
    /// Each distinct spawn (Part S, [`spawn_key`]): its newest entry, oldest spawn first.
    pub spawns: Vec<(String, Spawned)>,
    /// Spawns new or changed since the last [`Tail::take_fresh`], with their line's time: the
    /// routing ledger's feed (in memory; at most [`FRESH_MAX`]).
    fresh: Vec<(String, Option<u64>, Spawned)>,
}

impl Tail {
    /// Reads what was appended to `path` since the last read. A file shorter than the offset
    /// (replaced, cut) is read again from its start (or its tail), as a first read. A file that is
    /// not there leaves the tail as it is and says so (`false`).
    pub fn read(&mut self, path: &Path) -> bool {
        let Ok(mut f) = std::fs::File::open(path) else { return false };
        let Ok(len) = f.metadata().map(|m| m.len()) else { return false };
        if len < self.offset {
            *self = Tail { bytes_read: self.bytes_read, ..Tail::default() };
        }
        let mut skip_partial = false;
        if self.offset == 0 && len >= TAIL_FROM {
            self.offset = len - TAIL_BYTES;
            skip_partial = true;
        }
        if len == self.offset {
            return true;
        }
        if f.seek(SeekFrom::Start(self.offset)).is_err() {
            return true;
        }
        let mut buf = Vec::with_capacity((len - self.offset) as usize);
        if f.take(len - self.offset).read_to_end(&mut buf).is_err() {
            return true;
        }
        self.offset += buf.len() as u64;
        self.bytes_read += buf.len() as u64;
        let mut data = std::mem::take(&mut self.carry);
        data.extend_from_slice(&buf);
        let mut start = 0;
        if skip_partial {
            // The tail starts inside a line: up to its end is not a whole line.
            match memchr::memchr(b'\n', &data) {
                Some(i) => start = i + 1,
                None => return true,
            }
        }
        while let Some(i) = memchr::memchr(b'\n', &data[start..]) {
            let line = &data[start..start + i];
            start += i + 1;
            self.take_line(line);
        }
        let rest = &data[start..];
        if rest.len() > LINE_MAX {
            // A line that never ends within the cap: skipped, its rest ignored up to its end.
            self.bad_lines += 1;
        } else {
            self.carry = rest.to_vec();
        }
        true
    }

    fn take_line(&mut self, raw: &[u8]) {
        let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
        if raw.iter().all(u8::is_ascii_whitespace) {
            return;
        }
        if raw.len() > LINE_MAX {
            self.bad_lines += 1;
            return;
        }
        let Some(line) = parse_line(raw) else {
            self.bad_lines += 1;
            return;
        };
        if let Some(at) = line.at {
            self.last_at = Some(self.last_at.map_or(at, |l| l.max(at)));
            if let Some(t) = &line.ticket {
                match line.kind {
                    ReportKind::Started => _ = self.started.entry(t.clone()).or_insert(at),
                    ReportKind::Done => _ = self.done.entry(t.clone()).or_insert(at),
                    _ => {}
                }
            }
        }
        if line.running.is_some() || line.out.is_some() {
            self.running = line.running;
            self.out = line.out;
        }
        if line.kind == ReportKind::Final {
            self.final_seen = true;
            self.final_at = line.at.or(self.final_at);
        }
        if let Some(s) = &line.spend
            && let Some(t) = s.tokens
        {
            self.spend_tokens = Some(t);
            self.spend_est = s.est;
        }
        for (n, s) in line.spawned.iter().enumerate() {
            self.spawn(spawn_key(s, line.at, n), line.at, s);
        }
        self.last_kind = Some(line.kind);
        self.recent.push_back(line);
        while self.recent.len() > MAX_RECENT_REPORTS {
            self.recent.pop_front();
        }
    }

    /// Keeps spawn `s` under `key`: a new one, or its newer entry (an outcome come in); the token
    /// sum follows the newest entries.
    fn spawn(&mut self, key: String, at: Option<u64>, s: &Spawned) {
        match self.spawns.iter_mut().find(|(k, _)| *k == key) {
            Some((_, old)) if old == s => return,
            Some((_, old)) => *old = s.clone(),
            None => {
                if self.spawns.len() >= SPAWNS_KEPT {
                    self.spawns.remove(0);
                }
                self.spawns.push((key.clone(), s.clone()));
            }
        }
        if self.fresh.len() < FRESH_MAX {
            self.fresh.push((key, at, s.clone()));
        }
        self.spawned_tokens = self.spawns.iter().filter_map(|(_, s)| s.tokens).fold(0u64, u64::saturating_add);
        self.spawned_unknown = self.spawns.iter().any(|(_, s)| s.tokens.is_none());
    }

    /// The spawns new or changed since the last call (the routing ledger's feed).
    pub fn take_fresh(&mut self) -> Vec<(String, Option<u64>, Spawned)> {
        std::mem::take(&mut self.fresh)
    }

    /// The lead's spawns over its file (§S.4): none when it reported none.
    pub fn spend(&self) -> Option<LeadSpend> {
        if self.spawns.is_empty() {
            return None;
        }
        let mut models: Vec<ModelCount> = Vec::new();
        let mut sp = LeadSpend { agents: self.spawns.len() as u32, ..LeadSpend::default() };
        for (_, s) in &self.spawns {
            let m = match s.model.as_deref() {
                Some(m) => model_alias(m).unwrap_or("other"),
                None => "unknown",
            };
            if let Some(c) = models.iter_mut().find(|c| c.model == m) {
                c.n += 1;
            } else if models.len() < MAX_SPEND_MODELS {
                models.push(ModelCount { model: m.to_owned(), n: 1 });
            }
            let tag = outcome_tag(s.outcome.as_deref());
            match tag {
                "pass" => sp.passed += 1,
                "fail" => sp.failed += 1,
                _ => {}
            }
            if tag == "retried" || s.tries.is_some_and(|t| t >= 2) {
                sp.retried += 1;
            }
        }
        models.sort_by_key(|c| kaava_ipc::cos::SMART_MODELS.iter().position(|a| *a == c.model).unwrap_or(usize::MAX));
        sp.models = models;
        (sp.tokens, sp.est) = self.tokens();
        Some(sp)
    }

    /// Whether work runs, as the lead's newest line says: a `running` above 0, and no `final` since.
    pub fn says_running(&self) -> bool {
        self.last_kind != Some(ReportKind::Final) && self.running.is_some_and(|n| n > 0)
    }

    /// The lead's tokens: its own `spend` where it gave one, else the sum of its `spawned`; and
    /// whether that is an estimate (said so, or a part unknown).
    pub fn tokens(&self) -> (Option<u64>, bool) {
        match self.spend_tokens {
            Some(t) => (Some(t), self.spend_est),
            None if self.spawned_tokens > 0 => (Some(self.spawned_tokens), self.spawned_unknown),
            None => (None, true),
        }
    }
}

/// One line, or `None`: not a JSON object, or no `kind` string.
pub fn parse_line(raw: &[u8]) -> Option<ReportLine> {
    let v: Value = serde_json::from_slice(raw).ok()?;
    let o = v.as_object()?;
    let kind = kind_of(o.get("kind")?.as_str()?);
    let text = |v: Option<&Value>, max: usize| -> Option<String> { v.and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(|s| cap(s, max)) };
    let small = |v: Option<&Value>| text(v, 64).filter(|s| !s.contains(['\n', '\r']));
    let count = |v: Option<&Value>| v.and_then(Value::as_u64).map(|n| u32::try_from(n).unwrap_or(u32::MAX));
    let spawned = o
        .get("spawned")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_object)
                .take(SPAWNED_MAX)
                .map(|s| Spawned {
                    role: small(s.get("role")),
                    ticket: small(s.get("ticket")),
                    model: small(s.get("model")),
                    effort: small(s.get("effort")),
                    outcome: small(s.get("outcome")),
                    tries: count(s.get("tries")),
                    tokens: s.get("tokens").and_then(Value::as_u64),
                })
                .collect()
        })
        .unwrap_or_default();
    let spend = o.get("spend").and_then(Value::as_object).map(|s| Spend { tokens: s.get("tokens").and_then(Value::as_u64), est: s.get("est").and_then(Value::as_bool).unwrap_or(false) || s.get("tokens").and_then(Value::as_u64).is_none() });
    Some(ReportLine {
        at: o.get("at").and_then(Value::as_str).and_then(|s| crate::agents::clock::parse(s.trim())),
        kind,
        ticket: small(o.get("ticket")),
        outcome: text(o.get("outcome"), MAX_OUTCOME_CHARS),
        decisions: o.get("decisions").and_then(Value::as_array).map(|a| a.iter().filter_map(|d| text(Some(d), MAX_OUTCOME_CHARS)).take(DECISIONS_MAX).collect()).unwrap_or_default(),
        running: count(o.get("running")),
        out: count(o.get("out")),
        spawned,
        spend,
        id: small(o.get("id")),
        ack: o.get("ack").and_then(Value::as_bool).unwrap_or(false),
        mismatch: false,
        // The change-request kinds' own fields (their plan, §3.4; "Decided 2026-11-29").
        change: small(o.get("change")).filter(|c| crate::build_plan::change_id(c)),
        rev: crate::build_plan::rev_of(o.get("rev")),
        reopened: ids(o.get("reopened")),
        added: ids(o.get("added")),
        cancelled: ids(o.get("cancelled")),
        resplit: o
            .get("resplit")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|r| Some(kaava_ipc::plan::Resplit { from: small(r.get("from"))?, into: ids(r.get("into")) })).take(IDS_MAX).collect())
            .unwrap_or_default(),
        unaffected: count(o.get("unaffected")),
        design_pass: o.get("design_pass").and_then(Value::as_bool).unwrap_or(false),
        tickets: o
            .get("tickets")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|t| {
                        let how = serde_json::from_value::<NotifyHow>(t.get("how")?.clone()).ok()?;
                        Some(NotifiedTicket { ticket: small(t.get("ticket"))?, how })
                    })
                    .take(IDS_MAX)
                    .collect()
            })
            .unwrap_or_default(),
        sections: o.get("sections").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| small(Some(x))).take(SECTIONS_MAX).collect()).unwrap_or_default(),
        screen: small(o.get("screen")),
        mockup: text(o.get("mockup"), 400).filter(|s| !s.contains(['\n', '\r'])),
        criteria: criteria(o.get("criteria")),
        gaps: o.get("gaps").and_then(Value::as_array).map(|a| a.iter().filter_map(|g| text(Some(g), MAX_OUTCOME_CHARS)).take(GAPS_MAX).collect()).unwrap_or_default(),
    })
}

/// The most ids a change-request line's list keeps (as the plan's `changes`), the most `sections`,
/// `gaps` and judged criteria.
pub const IDS_MAX: usize = kaava_ipc::plan::V2_CHANGE_IDS_MAX;
pub const SECTIONS_MAX: usize = 16;
pub const GAPS_MAX: usize = 16;
pub const CRITERIA_MAX: usize = 12;

/// A list of ids (each one line, at most 64 characters), at most [`IDS_MAX`].
fn ids(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty() && s.chars().count() <= 64 && !s.contains(['\n', '\r'])).map(str::to_owned).take(IDS_MAX).collect())
        .unwrap_or_default()
}

/// Judged criteria ("Decided 2026-11-29"): each a name and a whole score from 1 to 5 with its
/// reason. One outside that, or with no name, is left out, never clamped; at most [`CRITERIA_MAX`].
pub fn criteria(v: Option<&Value>) -> Vec<Criterion> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|c| {
                    let name = c.get("name")?.as_str()?.trim();
                    let score = c.get("score")?.as_u64()?;
                    if name.is_empty() || name.chars().count() > 64 || !(u64::from(SCORE_MIN)..=u64::from(SCORE_MAX)).contains(&score) {
                        return None;
                    }
                    let reason = c.get("reason").and_then(Value::as_str).map(str::trim).filter(|r| !r.is_empty()).map(|r| cap(r, MAX_OUTCOME_CHARS));
                    Some(Criterion { name: name.to_owned(), score: score as u8, reason })
                })
                .take(CRITERIA_MAX)
                .collect()
        })
        .unwrap_or_default()
}

/// A spawn's identity: its ticket, role, model, effort and try, so a lead that names the same
/// spawn in its `started` and its `done` line counts it once. One with no ticket is its line's own
/// (its time and place in the line): two scouts on one model stay two.
pub fn spawn_key(s: &Spawned, at: Option<u64>, n: usize) -> String {
    let f = |v: &Option<String>| v.as_deref().unwrap_or("").to_ascii_lowercase();
    let model = s.model.as_deref().map(|m| model_alias(m).map_or_else(|| m.to_ascii_lowercase(), str::to_owned)).unwrap_or_default();
    let who = match &s.ticket {
        Some(t) => t.to_ascii_lowercase(),
        None => format!("@{}#{n}", at.unwrap_or(0)),
    };
    format!("{who}|{}|{model}|{}|{}", f(&s.role), f(&s.effort), s.tries.unwrap_or(1))
}

/// An outcome as one of the ledger's tags: `pass`, `fail`, `retried`, or `other` (none, or a word
/// this build doesn't know).
pub fn outcome_tag(o: Option<&str>) -> &'static str {
    match o.map(|o| o.trim().to_ascii_lowercase()).as_deref() {
        Some("pass" | "passed" | "ok" | "done" | "success") => "pass",
        Some("fail" | "failed" | "error") => "fail",
        Some("retried" | "retry") => "retried",
        _ => "other",
    }
}

/// A kind word; any other is [`ReportKind::Other`].
pub fn kind_of(s: &str) -> ReportKind {
    serde_json::from_value(Value::String(s.trim().to_owned())).unwrap_or(ReportKind::Other)
}

fn cap(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_owned(),
    }
}

/// A lead's tab, as Kaava knows it (from the session manager).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabState {
    Working,
    /// Idle or waiting for the user.
    Idle,
    Ended,
}

/// What a lead's report state is computed from (see [`state_of`]).
#[derive(Debug, Clone, Copy)]
pub struct Facts {
    /// Now (Unix ms): the message's build time.
    pub now: u64,
    /// The heartbeat, in minutes.
    pub heartbeat_min: u32,
    /// The lead's tab, when the client named one.
    pub tab: Option<TabState>,
    /// The plan has tickets of this lead `working` (or `needs_you`).
    pub tickets_working: bool,
}

/// The report state (§2.4): `ended_no_final` only from the tab's state; `late` exactly at twice the
/// heartbeat with no line while work runs (the tab Working, its tickets working, or its last line
/// says so), never while nothing runs; `none` with no line yet.
pub fn state_of(tail: Option<&Tail>, f: Facts) -> ReportState {
    let final_seen = tail.is_some_and(|t| t.final_seen);
    if matches!(f.tab, Some(TabState::Ended | TabState::Idle)) && f.tickets_working && !final_seen {
        return ReportState::EndedNoFinal;
    }
    let Some(t) = tail.filter(|t| !t.recent.is_empty() || t.last_at.is_some()) else { return ReportState::NoReports };
    let running = f.tab == Some(TabState::Working) || f.tickets_working || t.says_running();
    let late_after = 2 * u64::from(f.heartbeat_min.max(kaava_ipc::cos::HEARTBEAT_MIN_MINUTES)) * 60_000;
    match t.last_at {
        Some(at) if running && f.now.saturating_sub(at) >= late_after => ReportState::Late,
        // A line with no time, while work runs, can't be shown fresh by its time: it is late.
        None if running => ReportState::Late,
        _ => ReportState::Fresh,
    }
}

/// The wire's report: the newest lines, each marked when it waits at `leeway` (by its kind, and a
/// `change_plan` by what it says against `plan`: [`Leeway::waits_line`]) and it didn't. A line
/// that repeats the id of an earlier line that waited is that line's answer, not a mismatch.
pub fn report(lead: &str, file: Option<String>, tail: Option<&Tail>, state: ReportState, leeway: Leeway, plan: Option<&kaava_ipc::plan::BuildPlan>) -> LeadReport {
    let Some(t) = tail else {
        return LeadReport { lead: lead.to_owned(), file, last_at: None, state, running: None, out: None, final_seen: false, recent: vec![], bad_lines: 0, spend: None };
    };
    let mut asked: Vec<String> = Vec::new();
    let mut recent = Vec::with_capacity(t.recent.len());
    for l in &t.recent {
        let mut l = l.clone();
        let answer = l.id.as_ref().is_some_and(|id| asked.contains(id));
        l.mismatch = !l.ack && !answer && leeway.waits_line(&l, plan);
        if l.ack
            && let Some(id) = &l.id
        {
            asked.push(id.clone());
        }
        recent.push(l);
    }
    LeadReport { lead: lead.to_owned(), file, last_at: t.last_at, state, running: t.running, out: t.out, final_seen: t.final_seen, recent, bad_lines: t.bad_lines, spend: t.spend() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const AT: &str = "2026-11-28T14:02:11Z";
    const AT_MS: u64 = 1_795_874_531_000;

    fn line(kind: &str, extra: &str) -> String {
        format!(r#"{{"v":1,"at":"{AT}","lead":"kaava-supervisor-lead","kind":"{kind}"{extra}}}"#)
    }

    fn append(p: &Path, s: &str) {
        std::fs::OpenOptions::new().create(true).append(true).open(p).unwrap().write_all(s.as_bytes()).unwrap();
    }

    #[test]
    fn the_plans_sample_line_reads_whole() {
        let raw = r#"{"v":1,"at":"2026-11-28T14:02:11Z","lead":"kaava-supervisor-lead","kind":"done","ticket":"T02","outcome":"Merged a1b2c3d; 6 tests added, all pass.","decisions":["T07 needs a migration: OK?"],"running":2,"out":5,"spawned":[{"role":"implementer","ticket":"T02","model":"opus","effort":"medium","outcome":"pass","tries":1,"tokens":null}],"spend":{"tokens":null,"est":true}}"#;
        let l = parse_line(raw.as_bytes()).unwrap();
        assert_eq!((l.at, l.kind, l.ticket.as_deref(), l.running, l.out), (Some(AT_MS), ReportKind::Done, Some("T02"), Some(2), Some(5)));
        assert_eq!(l.decisions, ["T07 needs a migration: OK?"]);
        assert_eq!(l.spawned[0], Spawned { role: Some("implementer".into()), ticket: Some("T02".into()), model: Some("opus".into()), effort: Some("medium".into()), outcome: Some("pass".into()), tries: Some(1), tokens: None });
        assert_eq!(l.spend, Some(Spend { tokens: None, est: true }));
        assert!(!l.ack && !l.mismatch);
    }

    /// CS4: never a panic, nothing invented: a line that is no object or has no kind is none; an
    /// unknown kind is `other`; a long outcome is capped; a bad time is no time.
    #[test]
    fn a_bad_line_is_none_and_an_odd_one_reads_as_what_it_says() {
        for bad in ["", "[]", "{}", "{\"kind\": 3}", "not json", "{\"kind\": \"done\"", "\"done\""] {
            assert!(parse_line(bad.as_bytes()).is_none(), "{bad}");
        }
        assert_eq!(parse_line(br#"{"kind":"celebrate"}"#).unwrap().kind, ReportKind::Other);
        let long = format!(r#"{{"kind":"done","outcome":"{}","at":"yesterday"}}"#, "x".repeat(900));
        let l = parse_line(long.as_bytes()).unwrap();
        assert_eq!(l.outcome.unwrap().chars().count(), MAX_OUTCOME_CHARS + 1);
        assert_eq!(l.at, None);
        assert_eq!(parse_line(br#"{"kind":"done","running":-1,"out":"5"}"#).unwrap().running, None);
    }

    /// CS7: an append reads only the new bytes; a line not yet ended waits; a cut file is read again.
    #[test]
    fn an_append_reads_only_what_was_appended_and_whole_lines_only() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("lead.jsonl");
        let mut t = Tail::default();
        assert!(!t.read(&p), "no file yet");
        let first = format!("{}\n", line("started", r#","ticket":"T02","running":1"#));
        append(&p, &first);
        assert!(t.read(&p));
        assert_eq!((t.recent.len(), t.bytes_read), (1, first.len() as u64));
        // Half a line: not read as a line yet.
        let second = line("done", r#","ticket":"T02","running":0"#);
        append(&p, &second[..20]);
        t.read(&p);
        assert_eq!(t.recent.len(), 1);
        append(&p, &format!("{}\n", &second[20..]));
        t.read(&p);
        assert_eq!(t.recent.len(), 2);
        assert_eq!(t.bytes_read, (first.len() + second.len() + 1) as u64, "each byte read once");
        let before = t.bytes_read;
        t.read(&p);
        assert_eq!(t.bytes_read, before, "nothing appended, nothing read");
        assert_eq!((t.started.get("T02"), t.done.get("T02")), (Some(&AT_MS), Some(&AT_MS)));
        // Replaced by a shorter file: read again from its start.
        std::fs::write(&p, format!("{}\nnot json\n", line("heartbeat", ""))).unwrap();
        t.read(&p);
        assert_eq!((t.recent.len(), t.bad_lines), (1, 1));
    }

    /// A file of 4 MiB or more is read from its last 256 KiB, the first partial line skipped.
    #[test]
    fn a_large_file_is_read_from_its_tail() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("lead.jsonl");
        let one = format!("{}\n", line("heartbeat", r#","running":1"#));
        let n = (TAIL_FROM as usize / one.len()) + 1;
        std::fs::write(&p, one.repeat(n)).unwrap();
        let mut t = Tail::default();
        t.read(&p);
        assert!(t.bytes_read <= TAIL_BYTES, "{}", t.bytes_read);
        assert_eq!(t.bad_lines, 0, "the cut line was skipped, not counted");
        assert_eq!(t.recent.len(), MAX_RECENT_REPORTS);
    }

    fn tail_at(at: u64, running: u32) -> Tail {
        let mut t = Tail::default();
        t.take_line(format!(r#"{{"kind":"heartbeat","at":"{}","running":{running}}}"#, crate::agents::clock::iso(at)).as_bytes());
        t
    }

    /// CS10: late exactly at 2N while work runs, never while nothing runs; ended only from the tab.
    #[test]
    fn lateness_is_exact_and_honest() {
        let n = 10;
        let at = 1_795_700_000_000;
        let facts = |now, tab, working| Facts { now, heartbeat_min: n, tab, tickets_working: working };
        let t = tail_at(at, 2);
        let two_n = 2 * 10 * 60_000;
        assert_eq!(state_of(Some(&t), facts(at + two_n - 1, None, false)), ReportState::Fresh);
        assert_eq!(state_of(Some(&t), facts(at + two_n, None, false)), ReportState::Late, "its last line says 2 running");
        let idle = tail_at(at, 0);
        assert_eq!(state_of(Some(&idle), facts(at + 10 * two_n, None, false)), ReportState::Fresh, "nothing runs: never late");
        assert_eq!(state_of(Some(&idle), facts(at + two_n, Some(TabState::Working), false)), ReportState::Late, "its tab works");
        assert_eq!(state_of(Some(&idle), facts(at + two_n, None, true)), ReportState::Late, "its tickets work");
        assert_eq!(state_of(None, facts(at, None, true)), ReportState::NoReports);
        assert_eq!(state_of(None, facts(at, Some(TabState::Ended), true)), ReportState::EndedNoFinal);
        assert_eq!(state_of(Some(&idle), facts(at, Some(TabState::Idle), false)), ReportState::Fresh, "idle with nothing working is no end");
        let mut done = tail_at(at, 0);
        done.take_line(br#"{"kind":"final"}"#);
        assert_eq!(state_of(Some(&done), facts(at, Some(TabState::Ended), true)), ReportState::Fresh, "a final line was written");
        // The heartbeat's floor: 5 minutes.
        assert_eq!(state_of(Some(&t), Facts { now: at + 2 * 5 * 60_000, heartbeat_min: 1, tab: None, tickets_working: false }), ReportState::Late);
        assert_eq!(state_of(Some(&t), Facts { now: at + 2 * 5 * 60_000 - 1, heartbeat_min: 1, tab: None, tickets_working: false }), ReportState::Fresh);
    }

    /// CS13: a line whose kind waits at the level and has no `ack` is a mismatch; one with `ack`
    /// is no mismatch; a kind that doesn't wait is none.
    #[test]
    fn a_line_that_went_ahead_without_the_acknowledge_is_a_mismatch() {
        let mut t = Tail::default();
        for l in [r#"{"kind":"replan","id":"R12"}"#, r#"{"kind":"replan","id":"R13","ack":true}"#, r#"{"kind":"done"}"#, r#"{"kind":"budget","id":"R14"}"#] {
            t.take_line(l.as_bytes());
        }
        let marks = |lv| report("l", None, Some(&t), ReportState::Fresh, lv, None).recent.iter().map(|l| l.mismatch).collect::<Vec<_>>();
        assert_eq!(marks(Leeway::Ask), [true, false, false, true]);
        assert_eq!(marks(Leeway::Plan), [false, false, false, true], "a replan goes ahead at Plan, then go");
        assert_eq!(marks(Leeway::Goal), [false, false, false, true], "budget always waits");
    }

    /// Part S, §S.4: the spend is each distinct spawn once (a lead naming the same spawn in its
    /// `started` and its `done` line counts it once, its newest outcome and tokens winning), by
    /// model alias, cheapest first; two spawns with no ticket in one line stay two; a retry is
    /// counted; tokens are an estimate while one is missing; the ledger is fed each change once.
    #[test]
    fn the_spend_counts_each_spawn_once_with_its_newest_entry() {
        let mut t = Tail::default();
        assert!(t.spend().is_none(), "no spawns: no spend");
        let sp = |extra: &str| format!(r#"{{"kind":"started","at":"{AT}","spawned":[{extra}]}}"#);
        t.take_line(sp(r#"{"role":"implementer","ticket":"T02","model":"claude-haiku-4-5","effort":"low","tries":1}"#).as_bytes());
        t.take_line(sp(r#"{"role":"implementer","ticket":"T02","model":"haiku","effort":"low","tries":1,"outcome":"fail","tokens":30000}"#).as_bytes());
        t.take_line(sp(r#"{"role":"implementer","ticket":"T02","model":"sonnet","effort":"medium","tries":2,"outcome":"pass","tokens":50000}"#).as_bytes());
        t.take_line(sp(r#"{"role":"scout","model":"haiku","effort":"low","outcome":"pass","tokens":1000},{"role":"scout","model":"haiku","effort":"low","outcome":"pass","tokens":1000}"#).as_bytes());
        let s = t.spend().unwrap();
        assert_eq!(s.agents, 4, "T02 on haiku once, T02's retry on sonnet, two scouts: {s:?}");
        assert_eq!(s.models, [ModelCount { model: "haiku".into(), n: 3 }, ModelCount { model: "sonnet".into(), n: 1 }]);
        assert_eq!((s.passed, s.failed, s.retried), (3, 1, 1));
        assert_eq!((s.tokens, s.est), (Some(82_000), false), "the newest entries' tokens");
        let fresh = t.take_fresh();
        assert_eq!(fresh.len(), 5, "the first entry, its outcome, the retry, two scouts");
        assert!(t.take_fresh().is_empty(), "taken once");
        // The same line read again (a cut file read anew is a new tail): no change, no feed.
        t.take_line(sp(r#"{"role":"implementer","ticket":"T02","model":"sonnet","effort":"medium","tries":2,"outcome":"pass","tokens":50000}"#).as_bytes());
        assert!(t.take_fresh().is_empty() && t.spend().unwrap().agents == 4);
        // A spawn with no tokens: the sum is an estimate; the lead's own spend wins when given.
        t.take_line(sp(r#"{"role":"implementer","ticket":"T03","model":"opus","effort":"high"}"#).as_bytes());
        assert!(t.spend().unwrap().est);
        t.take_line(br#"{"kind":"heartbeat","spend":{"tokens":410000,"est":true}}"#);
        assert_eq!((t.spend().unwrap().tokens, t.spend().unwrap().est), (Some(410_000), true));
        // On the wire, with the report.
        assert_eq!(report("l", None, Some(&t), ReportState::Fresh, Leeway::Ask, None).spend.unwrap().agents, 5);
    }

    /// CM-A7: the change-request kinds and their fields, read from the contract's report lines
    /// (`cos_change_reports.jsonl`) as `cos_change_msgs.json` shows them; a feasibility line's
    /// criteria and gaps too ("Decided 2026-11-29").
    #[test]
    fn the_change_kinds_are_read_as_the_contract_says() {
        let lines: Vec<ReportLine> = include_str!("../../../kaava-ipc/fixtures/cos_change_reports.jsonl").lines().map(|l| parse_line(l.as_bytes()).unwrap()).collect();
        let kinds: Vec<ReportKind> = lines.iter().map(|l| l.kind).collect();
        use ReportKind as K;
        assert_eq!(kinds, [K::ChangePlan, K::ChangeNotified, K::Rescout, K::ChangeApplied, K::ChangePlan, K::LookQuestion, K::Feasibility]);
        let msgs: Value = serde_json::from_str(include_str!("../../../kaava-ipc/fixtures/cos_change_msgs.json")).unwrap();
        let cos = &msgs["server"].as_array().unwrap().iter().find(|m| m["name"] == "cos_changes").unwrap()["json"]["cos"];
        let reports = cos["goals"][0]["reports"].as_array().unwrap();
        let want: Vec<&Value> = reports.iter().flat_map(|r| r["recent"].as_array().unwrap()).collect();
        // The fixture's lines are in the same order as the file's (the lead's five, then the UI lead's two).
        for (got, want) in lines.iter().zip(want) {
            let mut g = serde_json::to_value(got).unwrap();
            // The wire's `at` is the contract's own made-up figure; the rest is compared whole.
            g.as_object_mut().unwrap().remove("at");
            let mut w = want.clone();
            w.as_object_mut().unwrap().remove("at");
            assert_eq!(g, w);
        }
        assert_eq!((lines[0].unaffected, lines[0].rev, lines[4].design_pass), (Some(9), Some(2), true));
        assert_eq!(lines[6].criteria.len(), 5);
    }

    /// CM4: the change fields refuse what they can't be: a change id that isn't `C<n>`, a `how`
    /// word not known (shown unknown, never guessed), a ticket with no id (left out), a score outside 1-5 or not whole (left
    /// out, never clamped), a criterion with no name; lists capped.
    #[test]
    fn the_change_fields_never_guess() {
        let many: Vec<String> = (0..80).map(|i| format!("\"T{i}\"")).collect();
        let l = parse_line(
            format!(
                r#"{{"kind":"change_notified","change":"X1","rev":0,"added":[{}],"tickets":[{{"ticket":"T1","how":"paused"}},{{"ticket":"T2","how":"stopped"}},{{"how":"finishing"}}],
                "criteria":[{{"name":"a","score":0}},{{"name":"b","score":6}},{{"name":"c","score":2.5}},{{"name":"","score":3}},{{"name":"d","score":1}},{{"name":"e","score":5,"reason":"  "}}]}}"#,
                many.join(",")
            )
            .as_bytes(),
        )
        .unwrap();
        assert_eq!((l.change, l.rev, l.added.len()), (None, None, IDS_MAX));
        assert_eq!(l.tickets, [NotifiedTicket { ticket: "T1".into(), how: NotifyHow::Unknown }, NotifiedTicket { ticket: "T2".into(), how: NotifyHow::Stopped }], "an unknown word is unknown; no ticket, left out");
        assert_eq!(l.criteria.iter().map(|c| (c.name.as_str(), c.score, c.reason.is_some())).collect::<Vec<_>>(), [("d", 1, false), ("e", 5, false)]);
    }

    /// CM11 on the wire: at Plan, then go, a `change_plan` that cancels a ticket and went ahead
    /// without `ack` is a mismatch, one that only adds isn't; at Ask both are; a `look_question`
    /// without `ack` is one at every level; and a later line repeating a waiting line's id is its
    /// answer, never a mismatch.
    #[test]
    fn a_change_plan_that_should_have_waited_is_a_mismatch() {
        let mut t = Tail::default();
        for l in [
            r#"{"kind":"change_plan","id":"C1","cancelled":["T07"]}"#,
            r#"{"kind":"change_plan","id":"C2","added":["T09"]}"#,
            r#"{"kind":"change_plan","id":"C3","cancelled":["T08"],"ack":true}"#,
            r#"{"kind":"change_plan","id":"C3","outcome":"acknowledged; going on"}"#,
            r#"{"kind":"look_question","id":"Q1","screen":"themes"}"#,
        ] {
            t.take_line(l.as_bytes());
        }
        let marks = |lv| report("l", None, Some(&t), ReportState::Fresh, lv, None).recent.iter().map(|l| l.mismatch).collect::<Vec<_>>();
        assert_eq!(marks(Leeway::Ask), [true, true, false, false, true]);
        assert_eq!(marks(Leeway::Plan), [true, false, false, false, true]);
        assert_eq!(marks(Leeway::Goal), [false, false, false, false, true]);
    }
}
