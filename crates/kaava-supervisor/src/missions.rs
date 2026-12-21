//! Missions (kaava-native `docs/PLAN-next-stretch.md`, Step 2): a lead's turns grouped by goal.
//!
//! [`MissionBook`] is pure: no socket, no clock, no process. The hub feeds it the lead's hook events
//! (a prompt, an agent started, the turn's end) and the time, and acts on what it returns
//! ([`Effect`]): tell the clients, or ask the model for a title.
//!
//! - **A turn becomes a mission** when it starts an agent, runs past [`LONG_MS`], or the user pins
//!   it. Any other turn joins the tab's mission (or none, before the tab has one).
//! - **With the model** ([`MissionBook::model`] on): a qualifying turn is a new mission at once,
//!   named from what is known (plan, branch, the prompt's first line), and [`Effect::Name`] asks
//!   the model for a title and whether it is the tab's previous goal again; [`MissionBook::named`]
//!   then renames it, or folds it back into the previous one.
//! - **Without it:** a qualifying turn joins the tab's previous mission if that one was active in
//!   the last [`JOIN_MS`] on the same branch, otherwise it is a new one.
//! - **The prompt's text** is held only while its turn is open and until the model has answered;
//!   only titles are kept.
use std::collections::{BTreeMap, HashMap};

use kaava_ipc::SessionId;

pub type MissionId = u32;

/// A turn open this long is a mission.
pub const LONG_MS: u64 = 3 * 60 * 1000;
/// Without the model, a qualifying turn joins the previous mission if it was active this recently.
pub const JOIN_MS: u64 = 30 * 60 * 1000;
/// Missions remembered; the oldest by last activity goes first.
pub const MISSIONS_MAX: usize = 200;
/// A title's characters at most.
pub const TITLE_MAX: usize = 60;
/// The prompt's bytes kept for the model, at most.
pub const PROMPT_MAX: usize = 2000;
/// A mission's Claude conversations remembered, at most (the newest kept).
pub const CONVS_MAX: usize = 16;

/// Where a mission's title came from, weakest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TitleFrom {
    Prompt,
    Branch,
    Plan,
    Model,
    User,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mission {
    pub id: MissionId,
    pub title: String,
    pub title_from: TitleFrom,
    /// The tabs whose turns are in it, in the order they joined.
    pub leads: Vec<SessionId>,
    pub started_at: u64,
    pub last_at: u64,
    pub turns: u32,
    pub agents: u32,
    /// The model was asked and has not answered.
    pub naming: bool,
    branch: Option<String>,
    /// The Claude conversations whose turns are in it, the newest last ([`CONVS_MAX`] at most):
    /// how a tab resumed after a restart (a new session id, the same conversation) finds it again.
    convs: Vec<String>,
}

impl Mission {
    /// A mission read back from the store (`mission_store`): no leads (the sessions it had are
    /// gone with the supervisor that ran them), not naming.
    #[allow(clippy::too_many_arguments)]
    pub fn restored(id: MissionId, title: String, title_from: TitleFrom, started_at: u64, last_at: u64, turns: u32, agents: u32, branch: Option<String>) -> Self {
        Mission { id, title, title_from, leads: Vec::new(), started_at, last_at, turns, agents, naming: false, branch, convs: Vec::new() }
    }

    /// With the conversations it had (the store's).
    pub fn with_convs(mut self, convs: Vec<String>) -> Self {
        for c in convs {
            self.add_conv(&c);
        }
        self
    }

    pub fn branch(&self) -> Option<&str> {
        self.branch.as_deref()
    }

    pub fn convs(&self) -> &[String] {
        &self.convs
    }

    /// `c` is one of its conversations (the newest). False if it was already the newest.
    fn add_conv(&mut self, c: &str) -> bool {
        if self.convs.last().is_some_and(|l| l == c) {
            return false;
        }
        self.convs.retain(|x| x != c);
        self.convs.push(c.to_string());
        let over = self.convs.len().saturating_sub(CONVS_MAX);
        self.convs.drain(..over);
        true
    }
}

impl TitleFrom {
    /// Its word in the store.
    pub fn word(self) -> &'static str {
        match self {
            TitleFrom::Prompt => "prompt",
            TitleFrom::Branch => "branch",
            TitleFrom::Plan => "plan",
            TitleFrom::Model => "model",
            TitleFrom::User => "user",
        }
    }

    pub fn from_word(w: &str) -> Option<Self> {
        Some(match w {
            "prompt" => TitleFrom::Prompt,
            "branch" => TitleFrom::Branch,
            "plan" => TitleFrom::Plan,
            "model" => TitleFrom::Model,
            "user" => TitleFrom::User,
            _ => return None,
        })
    }
}

/// What the hub does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// The mission is new or changed: send it.
    Changed(MissionId),
    /// The mission is gone (merged into another, or dropped): send its removal.
    Removed(MissionId),
    /// Ask the model for a title for `mission` from `prompt`; with `before`, also whether it is
    /// the same goal as that mission (its id and title).
    Name { mission: MissionId, prompt: Box<str>, before: Option<(MissionId, String)> },
}

/// The model's answer for an [`Effect::Name`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub title: Option<String>,
    /// The same goal as the mission before it.
    pub same: bool,
}

#[derive(Debug, Clone, Default)]
struct Turn {
    at: u64,
    prompt: Option<Box<str>>,
    /// Decided: the turn is a mission (new or joined), or joined the tab's mission.
    placed: bool,
    /// This turn started the tab's mission (not joined one).
    own: bool,
    pinned: bool,
}

#[derive(Debug, Clone, Default)]
struct Tab {
    mission: Option<MissionId>,
    turn: Option<Turn>,
    /// Its Claude conversation now (its events' `session_id`).
    conv: Option<String>,
    branch: Option<String>,
    plan: Option<String>,
}

#[derive(Debug, Default)]
pub struct MissionBook {
    /// Name missions with the model (the setting "Name missions with Claude Haiku").
    pub model: bool,
    missions: BTreeMap<MissionId, Mission>,
    tabs: HashMap<SessionId, Tab>,
    next: MissionId,
    /// Prompts held for the model's answer, by mission.
    held: HashMap<MissionId, MissionId>,
}

impl MissionBook {
    pub fn new(model: bool) -> Self {
        Self { model, ..Default::default() }
    }

    pub fn get(&self, id: MissionId) -> Option<&Mission> {
        self.missions.get(&id)
    }

    /// The missions kept from an earlier run, before any event: listed as they were, ids going on
    /// from the highest. Nothing joins them by tab (none has leads); a turn joins one only as any
    /// turn joins a mission before it of its own tab, so none does until it is in use again.
    pub fn restore(&mut self, kept: Vec<Mission>) {
        for m in kept {
            self.next = self.next.max(m.id);
            self.missions.insert(m.id, m);
        }
    }

    /// Every mission, newest activity first.
    pub fn list(&self) -> Vec<&Mission> {
        let mut v: Vec<_> = self.missions.values().collect();
        v.sort_by(|a, b| b.last_at.cmp(&a.last_at).then(b.id.cmp(&a.id)));
        v
    }

    /// The tab's mission now.
    pub fn of_tab(&self, tab: SessionId) -> Option<MissionId> {
        self.tabs.get(&tab).and_then(|t| t.mission)
    }

    /// What the tab works in: its branch and its plan file's title, for names without the model.
    pub fn context(&mut self, tab: SessionId, branch: Option<String>, plan: Option<String>) {
        let t = self.tabs.entry(tab).or_default();
        t.branch = branch.filter(|b| !b.is_empty());
        t.plan = plan.filter(|p| !p.is_empty());
    }

    /// Tab `tab`'s events name Claude conversation `conv`. A tab with no mission whose
    /// conversation is one of a mission's (it was resumed: after a restart, or reopened) is in
    /// that mission again, the latest active if more than one; a tab in a mission adds `conv` to it.
    pub fn conversation(&mut self, tab: SessionId, conv: &str) -> Vec<Effect> {
        if conv.is_empty() {
            return Vec::new();
        }
        let t = self.tabs.entry(tab).or_default();
        t.conv = Some(conv.to_string());
        if let Some(id) = t.mission {
            let added = self.missions.get_mut(&id).is_some_and(|m| m.add_conv(conv));
            return if added { vec![Effect::Changed(id)] } else { Vec::new() };
        }
        let Some(id) = self.missions.values().filter(|m| m.convs.iter().any(|c| c == conv)).max_by_key(|m| (m.last_at, m.id)).map(|m| m.id) else { return Vec::new() };
        t.mission = Some(id);
        let m = self.missions.get_mut(&id).expect("found above");
        if !m.leads.contains(&tab) {
            m.leads.push(tab);
        }
        vec![Effect::Changed(id)]
    }

    /// The lead sent a prompt: a turn opens.
    pub fn prompt(&mut self, tab: SessionId, text: &str, now: u64) -> Vec<Effect> {
        let fx = self.stop(tab, now);
        let t = self.tabs.entry(tab).or_default();
        t.turn = Some(Turn { at: now, prompt: Some(cut(text.trim(), PROMPT_MAX).into()), ..Default::default() });
        fx
    }

    /// The lead started an agent: its turn is a mission.
    pub fn agent_started(&mut self, tab: SessionId, now: u64) -> Vec<Effect> {
        let mut fx = self.qualify(tab, now, false);
        if let Some(id) = self.of_tab(tab)
            && let Some(m) = self.missions.get_mut(&id)
        {
            m.agents += 1;
            m.last_at = m.last_at.max(now);
            if !fx.contains(&Effect::Changed(id)) {
                fx.push(Effect::Changed(id));
            }
        }
        fx
    }

    /// The user pinned the tab's open turn: it is its own mission.
    pub fn pin(&mut self, tab: SessionId, now: u64) -> Vec<Effect> {
        self.qualify(tab, now, true)
    }

    /// Turns open past [`LONG_MS`] become missions.
    pub fn tick(&mut self, now: u64) -> Vec<Effect> {
        let due: Vec<SessionId> = self
            .tabs
            .iter()
            .filter(|(_, t)| t.turn.as_ref().is_some_and(|u| !u.placed && now.saturating_sub(u.at) >= LONG_MS))
            .map(|(k, _)| *k)
            .collect();
        let mut fx = Vec::new();
        for tab in due {
            fx.extend(self.qualify(tab, now, false));
        }
        fx
    }

    /// The lead's turn ended. A turn that never qualified joins the tab's mission.
    pub fn stop(&mut self, tab: SessionId, now: u64) -> Vec<Effect> {
        let Some(t) = self.tabs.get_mut(&tab) else { return Vec::new() };
        let Some(turn) = t.turn.take() else { return Vec::new() };
        if turn.placed {
            return Vec::new();
        }
        match t.mission.and_then(|id| self.missions.get_mut(&id)) {
            Some(m) => {
                m.turns += 1;
                m.last_at = m.last_at.max(now);
                vec![Effect::Changed(m.id)]
            }
            None => Vec::new(),
        }
    }

    /// The model answered for `mission`.
    pub fn named(&mut self, mission: MissionId, v: Verdict) -> Vec<Effect> {
        let before = self.held.remove(&mission);
        let Some(m) = self.missions.get_mut(&mission) else { return Vec::new() };
        m.naming = false;
        let pinned = self.tabs.values().any(|t| t.mission == Some(mission) && t.turn.as_ref().is_some_and(|u| u.pinned));
        if v.same
            && !pinned
            && let Some(into) = before.filter(|b| self.missions.contains_key(b))
        {
            return self.merge(mission, into);
        }
        let m = self.missions.get_mut(&mission).expect("checked above");
        if let Some(title) = v.title.map(|s| tidy(&s)).filter(|s| !s.is_empty())
            && m.title_from < TitleFrom::Model
        {
            m.title = title;
            m.title_from = TitleFrom::Model;
        }
        self.drop_prompt(mission);
        vec![Effect::Changed(mission)]
    }

    /// The model could not answer: the mission keeps the name it has.
    pub fn name_failed(&mut self, mission: MissionId) -> Vec<Effect> {
        self.held.remove(&mission);
        self.drop_prompt(mission);
        match self.missions.get_mut(&mission) {
            Some(m) if m.naming => {
                m.naming = false;
                vec![Effect::Changed(mission)]
            }
            _ => Vec::new(),
        }
    }

    /// The user's own name.
    pub fn rename(&mut self, id: MissionId, title: &str) -> Vec<Effect> {
        let title = tidy(title);
        match self.missions.get_mut(&id) {
            Some(m) if !title.is_empty() => {
                m.title = title;
                m.title_from = TitleFrom::User;
                vec![Effect::Changed(id)]
            }
            _ => Vec::new(),
        }
    }

    /// `from` joins `into`: its leads, turns and agents; `into` keeps its title unless `from`'s is
    /// the user's own and `into`'s is not.
    pub fn merge(&mut self, from: MissionId, into: MissionId) -> Vec<Effect> {
        if from == into || !self.missions.contains_key(&into) {
            return Vec::new();
        }
        let Some(f) = self.missions.remove(&from) else { return Vec::new() };
        self.held.remove(&from);
        let m = self.missions.get_mut(&into).expect("checked above");
        for l in f.leads {
            if !m.leads.contains(&l) {
                m.leads.push(l);
            }
        }
        for c in &f.convs {
            if !m.convs.contains(c) {
                m.add_conv(c);
            }
        }
        m.turns += f.turns;
        m.agents += f.agents;
        m.started_at = m.started_at.min(f.started_at);
        m.last_at = m.last_at.max(f.last_at);
        if f.title_from == TitleFrom::User && m.title_from != TitleFrom::User {
            m.title = f.title;
            m.title_from = TitleFrom::User;
        }
        for t in self.tabs.values_mut() {
            if t.mission == Some(from) {
                t.mission = Some(into);
            }
        }
        for b in self.held.values_mut() {
            if *b == from {
                *b = into;
            }
        }
        vec![Effect::Removed(from), Effect::Changed(into)]
    }

    /// "New mission from here": the tab's open turn (or its next one) starts its own mission.
    pub fn split_here(&mut self, tab: SessionId, now: u64) -> Vec<Effect> {
        let t = self.tabs.entry(tab).or_default();
        match &mut t.turn {
            // Its own mission already.
            Some(u) if u.placed && u.own => {
                u.pinned = true;
                Vec::new()
            }
            // Joined the one before: a new one from this turn on.
            Some(u) if u.placed => {
                u.pinned = true;
                let before = t.mission;
                self.new_mission(tab, now, before)
            }
            _ => self.qualify(tab, now, true),
        }
    }

    /// The tab is gone: it leaves its missions' open state (the missions stay).
    pub fn tab_gone(&mut self, tab: SessionId) {
        if let Some(t) = self.tabs.remove(&tab)
            && let Some(id) = t.mission
        {
            self.drop_prompt(id);
        }
    }

    fn qualify(&mut self, tab: SessionId, now: u64, pin: bool) -> Vec<Effect> {
        let t = self.tabs.entry(tab).or_default();
        let turn = t.turn.get_or_insert_with(|| Turn { at: now, ..Default::default() });
        if pin {
            turn.pinned = true;
        }
        if turn.placed && !pin {
            return Vec::new();
        }
        if turn.placed && pin {
            return self.split_here(tab, now);
        }
        turn.placed = true;
        let before = t.mission;
        let pinned = turn.pinned;
        if !self.model
            && !pinned
            && let Some(b) = before
            && let Some(m) = self.missions.get_mut(&b)
            && now.saturating_sub(m.last_at) <= JOIN_MS
            && m.branch == t.branch
        {
            m.turns += 1;
            m.last_at = m.last_at.max(now);
            return vec![Effect::Changed(b)];
        }
        self.new_mission(tab, now, before)
    }

    fn new_mission(&mut self, tab: SessionId, now: u64, before: Option<MissionId>) -> Vec<Effect> {
        self.next += 1;
        let id = self.next;
        let t = self.tabs.entry(tab).or_default();
        let turn = t.turn.get_or_insert_with(|| Turn { at: now, ..Default::default() });
        turn.placed = true;
        turn.own = true;
        let prompt = turn.prompt.clone();
        let (title, title_from) = if let Some(p) = &t.plan {
            (tidy(p), TitleFrom::Plan)
        } else if let Some(b) = &t.branch {
            (tidy(b), TitleFrom::Branch)
        } else {
            (tidy(prompt.as_deref().and_then(|p| p.lines().map(str::trim).find(|l| !l.is_empty())).unwrap_or("Mission")), TitleFrom::Prompt)
        };
        let naming = self.model && prompt.is_some();
        let convs = t.conv.iter().cloned().collect();
        let m = Mission { id, title, title_from, leads: vec![tab], started_at: turn.at, last_at: now, turns: 1, agents: 0, naming, branch: t.branch.clone(), convs };
        t.mission = Some(id);
        self.missions.insert(id, m);
        let mut fx = vec![Effect::Changed(id)];
        if naming {
            let before = before.and_then(|b| self.missions.get(&b).map(|m| (b, m.title.clone())));
            if let Some((b, _)) = &before {
                self.held.insert(id, *b);
            }
            fx.push(Effect::Name { mission: id, prompt: prompt.expect("naming needs it"), before });
        } else {
            self.drop_prompt(id);
        }
        fx.extend(self.trim());
        fx
    }

    /// Forgets the prompt text of the turn in `mission`'s tabs.
    /// Only a turn placed in it: a newer turn of the same tab, not yet a mission, keeps its own
    /// (its mission is named from it).
    fn drop_prompt(&mut self, mission: MissionId) {
        for t in self.tabs.values_mut() {
            if t.mission == Some(mission)
                && let Some(u) = &mut t.turn
                && u.placed
            {
                u.prompt = None;
            }
        }
    }

    fn trim(&mut self) -> Vec<Effect> {
        let mut fx = Vec::new();
        while self.missions.len() > MISSIONS_MAX {
            let in_use: Vec<MissionId> = self.tabs.values().filter_map(|t| t.mission).collect();
            let Some(old) = self.missions.values().filter(|m| !in_use.contains(&m.id)).min_by_key(|m| (m.last_at, m.id)).map(|m| m.id) else { break };
            self.missions.remove(&old);
            self.held.remove(&old);
            fx.push(Effect::Removed(old));
        }
        fx
    }
}

/// One line, at most [`TITLE_MAX`] characters ("…" when cut).
fn tidy(s: &str) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let one = one.trim_matches(|c: char| c == '"' || c == '\'' || c == '`' || c == '.' || c == '#' || c.is_whitespace());
    if one.chars().count() <= TITLE_MAX {
        return one.to_string();
    }
    let mut out: String = one.chars().take(TITLE_MAX - 1).collect();
    out = out.trim_end().to_string();
    out.push('…');
    out
}

fn cut(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut i = max;
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    &s[..i]
}

#[cfg(test)]
mod tests {
    use super::*;

    type Asked = (MissionId, String, Option<(MissionId, String)>);

    fn named(fx: &[Effect]) -> Option<Asked> {
        fx.iter().find_map(|e| match e {
            Effect::Name { mission, prompt, before } => Some((*mission, prompt.to_string(), before.clone())),
            _ => None,
        })
    }

    /// The title for one mission arriving after the tab's next prompt (that turn not yet a
    /// mission) leaves the next prompt alone: its mission is named from it (seen in the window
    /// check: the twentieth mission came out "Mission", unnamed).
    #[test]
    fn a_late_title_never_takes_the_next_turns_prompt() {
        let mut b = MissionBook::new(true);
        b.prompt(1, "Fix the login loop", 0);
        let first = named(&b.agent_started(1, 10)).expect("named").0;
        b.prompt(1, "Write the release notes", 20);
        b.named(first, Verdict { title: Some("Login loop".into()), same: false });
        let (second, prompt, _) = named(&b.agent_started(1, 30)).expect("the second turn is named from its prompt");
        assert_eq!(prompt, "Write the release notes");
        assert_eq!(b.get(second).map(|m| m.title.as_str()), Some("Write the release notes"));
    }

    /// 2026-12-21 (the Missions gap): a tab resumed after a restart has a new session id but the
    /// same conversation: it is in its mission again (kept with its conversations), and its next
    /// turn joins it; a conversation no mission has stays out; a reopened tab within one run too.
    #[test]
    fn a_resumed_tab_is_in_its_mission_again_by_its_conversation() {
        let mut b = MissionBook::new(false);
        b.conversation(1, "conv-a");
        b.prompt(1, "build missions", 0);
        b.agent_started(1, 10);
        let id = b.of_tab(1).unwrap();
        b.conversation(2, "conv-b");
        b.prompt(2, "other work", 20);
        b.agent_started(2, 30);
        let other = b.of_tab(2).unwrap();
        assert_eq!(b.get(id).unwrap().convs(), ["conv-a"]);
        // The supervisor restarts: the missions come back from the store, with no leads.
        let kept: Vec<Mission> = b.list().into_iter().map(|m| Mission::restored(m.id, m.title.clone(), m.title_from, m.started_at, m.last_at, m.turns, m.agents, None).with_convs(m.convs().to_vec())).collect();
        let mut b = MissionBook::new(false);
        b.restore(kept);
        // Tab 7 resumes conv-a: in mission `id` again, at once (its SessionStart).
        assert_eq!(b.conversation(7, "conv-a"), [Effect::Changed(id)]);
        assert_eq!(b.of_tab(7), Some(id));
        assert_eq!(b.get(id).unwrap().leads, [7]);
        assert!(b.conversation(7, "conv-a").is_empty(), "told once");
        // Its next turn joins it (not a new mission).
        b.prompt(7, "and the agents card", 40);
        b.stop(7, 50);
        assert_eq!(b.get(id).unwrap().turns, 2);
        // A conversation no mission has: no mission.
        assert!(b.conversation(8, "conv-new").is_empty());
        assert_eq!(b.of_tab(8), None);
        assert_eq!(b.of_tab(9), None);
        b.conversation(9, "conv-b");
        assert_eq!(b.of_tab(9), Some(other));
    }

    /// The latest active mission of a conversation wins (a split leaves it in both); a merge keeps
    /// both missions' conversations; at most [`CONVS_MAX`], the oldest going first.
    #[test]
    fn a_conversation_in_two_missions_rejoins_the_latest_and_merges_keep_both() {
        let mut b = MissionBook::new(false);
        b.conversation(1, "c");
        b.prompt(1, "first goal", 0);
        b.agent_started(1, 10);
        let first = b.of_tab(1).unwrap();
        b.stop(1, 20);
        b.prompt(1, "second goal", 30);
        b.split_here(1, 30);
        b.conversation(1, "c");
        let second = b.of_tab(1).unwrap();
        assert_ne!(first, second);
        assert!(b.get(first).unwrap().convs().contains(&"c".to_string()) && b.get(second).unwrap().convs().contains(&"c".to_string()));
        b.tab_gone(1);
        b.conversation(2, "c");
        assert_eq!(b.of_tab(2), Some(second), "the latest active");
        b.conversation(3, "d");
        b.prompt(3, "third", 40);
        b.agent_started(3, 50);
        let third = b.of_tab(3).unwrap();
        b.merge(third, second);
        assert_eq!(b.get(second).unwrap().convs(), ["c", "d"]);
        let mut m = b.get(second).unwrap().clone();
        for i in 0..CONVS_MAX {
            m.add_conv(&format!("x{i}"));
        }
        assert_eq!(m.convs().len(), CONVS_MAX);
        assert_eq!(m.convs().first().map(String::as_str), Some("x0"));
    }

    #[test]
    fn a_short_reply_never_makes_a_mission() {
        let mut b = MissionBook::new(true);
        b.prompt(1, "yes", 0);
        b.stop(1, 5_000);
        b.prompt(1, "push it", 10_000);
        b.stop(1, 20_000);
        assert!(b.list().is_empty());
        assert_eq!(b.of_tab(1), None);
    }

    #[test]
    fn an_agent_start_makes_one_and_asks_the_model_with_the_prompt() {
        let mut b = MissionBook::new(true);
        b.prompt(1, "\n  Add resume after Windows restarts\nwith a bar", 0);
        let fx = b.agent_started(1, 1_000);
        let (id, prompt, before) = named(&fx).expect("the model is asked");
        assert!(prompt.starts_with("Add resume after Windows restarts"));
        assert_eq!(before, None);
        let m = b.get(id).unwrap();
        assert_eq!((m.title.as_str(), m.title_from, m.agents, m.naming), ("Add resume after Windows restarts", TitleFrom::Prompt, 1, true));
        // A second agent in the same turn: no second mission, no second ask.
        let fx = b.agent_started(1, 2_000);
        assert!(named(&fx).is_none());
        assert_eq!(b.list().len(), 1);
        assert_eq!(b.get(id).unwrap().agents, 2);
    }

    #[test]
    fn a_turn_past_three_minutes_is_one_and_not_a_minute_before() {
        let mut b = MissionBook::new(false);
        b.prompt(1, "refactor the parser", 0);
        assert!(b.tick(LONG_MS - 1).is_empty());
        assert!(b.list().is_empty());
        let fx = b.tick(LONG_MS);
        assert!(matches!(fx.as_slice(), [Effect::Changed(_)]));
        assert_eq!(b.list().len(), 1);
        assert!(b.tick(LONG_MS * 2).is_empty(), "a placed turn qualifies once");
    }

    #[test]
    fn short_turns_after_a_mission_join_it() {
        let mut b = MissionBook::new(false);
        b.prompt(1, "build missions", 0);
        b.agent_started(1, 10);
        b.stop(1, 100);
        let id = b.of_tab(1).unwrap();
        b.prompt(1, "looks good", 200);
        b.stop(1, 300);
        let m = b.get(id).unwrap();
        assert_eq!((m.turns, m.last_at), (2, 300));
    }

    #[test]
    fn the_model_says_same_goal_and_the_new_mission_folds_back() {
        let mut b = MissionBook::new(true);
        b.prompt(1, "build missions", 0);
        let first = named(&b.agent_started(1, 10)).unwrap().0;
        b.named(first, Verdict { title: Some("Build missions".into()), same: false });
        b.stop(1, 100);
        b.prompt(1, "now the sidebar part, use an agent", 200);
        let (second, _, before) = named(&b.agent_started(1, 210)).unwrap();
        assert_eq!(before, Some((first, "Build missions".to_string())));
        let fx = b.named(second, Verdict { title: Some("Missions sidebar".into()), same: true });
        assert_eq!(fx, vec![Effect::Removed(second), Effect::Changed(first)]);
        assert_eq!(b.list().len(), 1);
        let m = b.get(first).unwrap();
        assert_eq!((m.title.as_str(), m.turns, m.agents), ("Build missions", 2, 2));
        assert_eq!(b.of_tab(1), Some(first));
    }

    #[test]
    fn the_model_says_new_goal_and_it_stays_with_the_models_title() {
        let mut b = MissionBook::new(true);
        b.prompt(1, "build missions", 0);
        let first = named(&b.agent_started(1, 10)).unwrap().0;
        b.named(first, Verdict { title: Some("\"Build missions.\"".into()), same: false });
        assert_eq!(b.get(first).unwrap().title, "Build missions");
        b.stop(1, 100);
        b.prompt(1, "fix the installer's size", 200);
        let second = named(&b.agent_started(1, 210)).unwrap().0;
        b.named(second, Verdict { title: Some("Shrink the installer".into()), same: false });
        assert_eq!(b.list().len(), 2);
        assert_eq!(b.get(second).unwrap().title_from, TitleFrom::Model);
        assert!(!b.get(second).unwrap().naming);
    }

    #[test]
    fn a_pinned_turn_stays_its_own_even_if_the_model_says_same() {
        let mut b = MissionBook::new(true);
        b.prompt(1, "a", 0);
        let first = named(&b.agent_started(1, 10)).unwrap().0;
        b.named(first, Verdict { title: None, same: false });
        b.stop(1, 20);
        b.prompt(1, "b", 30);
        let (second, _, _) = named(&b.pin(1, 40)).unwrap();
        b.named(second, Verdict { title: None, same: true });
        assert_eq!(b.list().len(), 2);
    }

    #[test]
    fn without_the_model_a_new_branch_or_a_long_gap_is_a_new_mission() {
        let mut b = MissionBook::new(false);
        b.context(1, Some("missions".into()), None);
        b.prompt(1, "x", 0);
        b.agent_started(1, 10);
        b.stop(1, 20);
        let first = b.of_tab(1).unwrap();
        assert_eq!(b.get(first).unwrap().title, "missions");
        // The same branch, soon after: joins.
        b.prompt(1, "y", 1_000);
        b.agent_started(1, 1_010);
        b.stop(1, 1_020);
        assert_eq!((b.list().len(), b.get(first).unwrap().turns), (1, 2));
        // A long gap: new.
        b.prompt(1, "z", 1_020 + JOIN_MS + 1);
        b.agent_started(1, 1_020 + JOIN_MS + 2);
        assert_eq!(b.list().len(), 2);
        b.stop(1, 1_020 + JOIN_MS + 3);
        // Another branch, at once: new.
        b.context(1, Some("installer".into()), None);
        b.prompt(1, "w", 1_020 + JOIN_MS + 4);
        b.agent_started(1, 1_020 + JOIN_MS + 5);
        assert_eq!(b.list().len(), 3);
    }

    #[test]
    fn titles_prefer_the_plan_then_the_branch_then_the_prompt() {
        let mut b = MissionBook::new(false);
        b.context(1, Some("m9".into()), Some("Missions and review".into()));
        b.prompt(1, "go", 0);
        b.agent_started(1, 1);
        assert_eq!(b.get(b.of_tab(1).unwrap()).unwrap().title_from, TitleFrom::Plan);
        b.context(2, Some("m9".into()), None);
        b.prompt(2, "go", 0);
        b.agent_started(2, 1);
        assert_eq!(b.get(b.of_tab(2).unwrap()).unwrap().title, "m9");
    }

    #[test]
    fn the_prompt_is_forgotten_once_named_or_failed() {
        let mut b = MissionBook::new(true);
        b.prompt(1, "secret plan text", 0);
        let id = named(&b.agent_started(1, 1)).unwrap().0;
        assert!(b.tabs[&1].turn.as_ref().unwrap().prompt.is_some());
        b.name_failed(id);
        assert!(b.tabs[&1].turn.as_ref().unwrap().prompt.is_none());
        assert!(!b.get(id).unwrap().naming);
        // Without the model, never held past the decision.
        let mut b = MissionBook::new(false);
        b.prompt(1, "secret", 0);
        b.agent_started(1, 1);
        assert!(b.tabs[&1].turn.as_ref().unwrap().prompt.is_none());
    }

    #[test]
    fn merge_keeps_every_lead_turn_and_agent_and_a_users_name() {
        let mut b = MissionBook::new(false);
        for tab in [1, 2] {
            b.prompt(tab, "t", 0);
            b.agent_started(tab, 1);
            b.stop(tab, 2);
        }
        let (a, c) = (b.of_tab(1).unwrap(), b.of_tab(2).unwrap());
        b.rename(a, "  Mine  ");
        let fx = b.merge(a, c);
        assert_eq!(fx, vec![Effect::Removed(a), Effect::Changed(c)]);
        let m = b.get(c).unwrap();
        assert_eq!((m.leads.clone(), m.turns, m.agents, m.title.as_str(), m.title_from), (vec![2, 1], 2, 2, "Mine", TitleFrom::User));
        assert_eq!(b.of_tab(1), Some(c));
        assert!(b.merge(c, c).is_empty());
    }

    #[test]
    fn split_here_starts_a_new_mission_from_a_turn_that_joined_and_not_from_one_that_began_its_own() {
        let mut b = MissionBook::new(false);
        b.prompt(1, "t", 0);
        b.agent_started(1, 1);
        let first = b.of_tab(1).unwrap();
        // This turn began the mission: nothing to split.
        assert!(b.split_here(1, 2).is_empty());
        assert!(b.pin(1, 2).is_empty());
        assert_eq!(b.list().len(), 1);
        b.stop(1, 3);
        // A turn that joins it (an agent, the same branch, soon after).
        b.prompt(1, "u", 4);
        b.agent_started(1, 5);
        assert_eq!((b.list().len(), b.of_tab(1)), (1, Some(first)));
        let fx = b.split_here(1, 6);
        assert_eq!(b.list().len(), 2);
        let second = b.of_tab(1).unwrap();
        assert_ne!(first, second);
        assert!(fx.contains(&Effect::Changed(second)));
    }

    #[test]
    fn the_oldest_idle_mission_goes_past_the_cap_never_one_in_use() {
        let mut b = MissionBook::new(false);
        b.prompt(999, "kept", 0);
        b.agent_started(999, 0);
        let kept = b.of_tab(999).unwrap();
        let mut removed = Vec::new();
        for tab in 1..=MISSIONS_MAX as u32 + 1 {
            b.prompt(tab, "t", tab as u64 * 10);
            for e in b.agent_started(tab, tab as u64 * 10) {
                if let Effect::Removed(id) = e {
                    removed.push(id);
                }
            }
            b.tab_gone(tab);
        }
        assert!(b.list().len() <= MISSIONS_MAX);
        assert!(b.get(kept).is_some(), "the open tab's mission stays");
        assert!(!removed.is_empty());
    }

    #[test]
    fn titles_are_one_line_and_cut_with_an_ellipsis() {
        assert_eq!(tidy("  a\n b\tc  "), "a b c");
        let long = "x".repeat(100);
        let t = tidy(&long);
        assert_eq!(t.chars().count(), TITLE_MAX);
        assert!(t.ends_with('…'));
        assert_eq!(tidy(&"y".repeat(TITLE_MAX)), "y".repeat(TITLE_MAX));
        assert_eq!(cut("é", 1), "");
    }
}
