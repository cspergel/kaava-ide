//! The playbook format, `kaava.playbook/1` (the controller plan, M2.1): pure, one parser, in the
//! supervisor. A playbook is 1-6 steps; each step a recipient (`to`), a Mode, an Opus effort hint,
//! a "ready when" condition and a text (with `{goal}`).
//!
//! **Checked whole:** unknown fields are ignored; anything else wrong (the JSON, a field's type, an
//! unknown `to` or `when`, a cap passed, a step named before it is defined) refuses the playbook
//! whole, with the line it is on. Nothing is half-taken.
//!
//! **Substitutions:** `{goal}` (the preview's goal), put in once: the goal's own text is never read
//! for another (`str::replace` scans the step's text only); `{branch:<id>}` (an isolated step's
//! worktree branch), put in once its tab is started. Nothing else.

use kaava_ipc::playbooks::{Effort, MAX_GOAL, MAX_TEAM_AGENTS, MAX_TEAM_LABEL, MAX_TEAM_LEADS, MAX_TEAM_SUBAGENTS, MAX_TEAM_TABS, TEAM_SCHEMA, TeamSpec, MAX_PLAYBOOK_BYTES, MAX_PLAYBOOK_NAME, MAX_RUN_NEW_TABS, MAX_STEP_RECIPIENTS, MAX_STEP_TEXT, MAX_STEPS, PLAYBOOK_SCHEMA, PlaybookStep, StepMode};
use kaava_ipc::cos::{ArchitectModel, CosRole, HEARTBEAT_MIN_MINUTES, MAX_COS_PATH, MAX_NOTES};
use serde::Deserialize;

/// The longest step id (its compose id is `run-<12>-<id>`: well inside the composer's 64).
pub const MAX_STEP_ID: usize = 16;
/// The most plan tasks a `tasks:` condition names.
pub const MAX_TASKS: usize = 20;
/// The longest plan task id a `tasks:` condition names.
pub const MAX_TASK_ID: usize = 32;

/// A step's recipient (MC14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum To {
    /// The project's Claude tab with the lowest chip.
    Lead,
    /// The tabs an earlier step used.
    Step(String),
    /// A tab the user picks in the preview.
    Pick,
    /// `count` new Claude tabs (MC7's path), each isolated (`claude --worktree <name>`, MC15) or not.
    New { count: u8, isolated: bool },
}

/// A step's "ready when" (MC12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum When {
    Now,
    /// Every step named has finished (a join: `finished:a,b` waits for all of them, the
    /// "Decided 2026-11-27" builder's tree; one id is the M2.1 form).
    Finished(Vec<String>),
    Approved(String),
    Tasks(Vec<String>),
    /// The Chief of Staff's preset (§2.8): step `<id>`'s tab wrote a `kaava-questions` block with
    /// `"done": true` after it was sent (`questions_done:<id>`).
    QuestionsDone(String),
    /// The user approved the team's agent files after the run started (`team_approved`).
    TeamApproved,
    /// Both review files of the team's goal folder were read (`reviews_read`).
    ReviewsRead,
}

/// One checked step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub id: String,
    pub to: To,
    pub mode: StepMode,
    pub effort: Effort,
    pub when: When,
    pub text: String,
    /// The model it suits (`opus`, `sonnet`, a model's name): its new tabs start with it in their
    /// environment (`ANTHROPIC_MODEL`); to a running tab, a hint only.
    pub model: Option<String>,
    /// The folder its new tabs start in (absent: the project's).
    pub root: Option<String>,
    /// The launch profile its new tabs start with (absent: the project's default).
    pub profile: Option<String>,
    /// Its new tabs' subagents' model and effort (`CLAUDE_CODE_SUBAGENT_MODEL`,
    /// `CLAUDE_CODE_SUBAGENT_EFFORT`): new tabs only.
    pub subagent_model: Option<String>,
    pub subagent_effort: Option<Effort>,
    /// Its new tabs' team uses the approved subagent files ("Decided 2026-11-28"): they start
    /// without `CLAUDE_CODE_EFFORT_LEVEL`. New tabs only.
    pub agent_files: bool,
}

/// A checked playbook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playbook {
    pub name: String,
    pub steps: Vec<Step>,
    /// The project folder a saved playbook is scoped to (absent: offered in every project).
    pub project: Option<String>,
    /// The Team Builder tree it was made from (a saved team), checked whole as the steps are.
    pub team: Option<TeamSpec>,
}

/// Why a playbook was refused: where (1-based), when it is the text, and what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatError {
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub message: String,
}

impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(l) => write!(f, "line {l}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

#[derive(Deserialize)]
struct RawPlaybook {
    schema: String,
    name: String,
    steps: Vec<RawStep>,
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    team: Option<TeamSpec>,
}

#[derive(Deserialize)]
struct RawStep {
    id: String,
    to: String,
    mode: StepMode,
    effort: String,
    when: String,
    text: String,
    #[serde(default)]
    count: Option<u8>,
    #[serde(default)]
    root: Option<String>,
    #[serde(default)]
    profile: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    subagent_model: Option<String>,
    #[serde(default)]
    subagent_effort: Option<String>,
    #[serde(default)]
    agent_files: bool,
}

impl To {
    /// The word the format uses for it.
    pub fn word(&self) -> String {
        match self {
            To::Lead => "lead".into(),
            To::Step(id) => format!("step:{id}"),
            To::Pick => "pick".into(),
            To::New { isolated: false, .. } => "new".into(),
            To::New { isolated: true, .. } => "new_isolated".into(),
        }
    }
}

impl When {
    /// The word the format uses for it.
    pub fn word(&self) -> String {
        match self {
            When::Now => "now".into(),
            When::Finished(ids) => format!("finished:{}", ids.join(",")),
            When::Approved(id) => format!("approved:{id}"),
            When::Tasks(ids) => format!("tasks:{}", ids.join(",")),
            When::QuestionsDone(id) => format!("questions_done:{id}"),
            When::TeamApproved => "team_approved".into(),
            When::ReviewsRead => "reviews_read".into(),
        }
    }
}

/// The step as the wire lists it.
pub fn wire_step(s: &Step) -> PlaybookStep {
    let count = match s.to {
        To::New { count, .. } => Some(count),
        _ => None,
    };
    PlaybookStep { id: s.id.clone(), to: s.to.word(), mode: s.mode, effort: s.effort, when: s.when.word(), text: s.text.clone(), count, root: s.root.clone(), profile: s.profile.clone(), model: s.model.clone(), subagent_model: s.subagent_model.clone(), subagent_effort: s.subagent_effort, agent_files: s.agent_files }
}

/// Claude Code's word for `e` (none for one this build doesn't know).
pub fn effort_word(e: Effort) -> Option<&'static str> {
    Some(match e {
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::Xhigh => "xhigh",
        Effort::Max => "max",
        Effort::Unknown => return None,
    })
}

fn effort(word: &str) -> Option<Effort> {
    Some(match word {
        "low" => Effort::Low,
        "medium" => Effort::Medium,
        "high" => Effort::High,
        "xhigh" => Effort::Xhigh,
        "max" => Effort::Max,
        _ => return None,
    })
}

fn step_id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_STEP_ID && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') && id.as_bytes()[0].is_ascii_lowercase()
}

/// The longest model name a step names.
pub const MAX_MODEL: usize = 64;

/// A model alias or name (`opus`, `sonnet[1m]`, `claude-opus-5-5`): put in an environment variable
/// as it is, so nothing that could be read as anything else.
fn model_ok(m: &str) -> bool {
    !m.is_empty() && m.len() <= MAX_MODEL && m.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-[]".contains(&b))
}

fn task_id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_TASK_ID && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// The 1-based line of the first `needle` in `text` at or after byte `from` (`None`: not found).
fn line_of(text: &str, needle: &str, from: usize) -> Option<(u32, usize)> {
    let at = text.get(from..)?.find(needle)? + from;
    Some((text[..at].matches('\n').count() as u32 + 1, at))
}

/// Parses and checks playbook `text` (see the module docs).
pub fn parse(text: &str) -> Result<Playbook, FormatError> {
    let bad = |line: Option<u32>, message: String| FormatError { line, column: None, message };
    if text.len() > MAX_PLAYBOOK_BYTES {
        return Err(bad(None, format!("the playbook is {} bytes; at most {MAX_PLAYBOOK_BYTES}", text.len())));
    }
    let raw: RawPlaybook = serde_json::from_str(text).map_err(|e| FormatError { line: u32::try_from(e.line()).ok().filter(|&l| l > 0), column: u32::try_from(e.column()).ok().filter(|&c| c > 0), message: e.to_string() })?;
    let top = |needle: &str| line_of(text, needle, 0).map(|(l, _)| l);
    if raw.schema != PLAYBOOK_SCHEMA {
        return Err(bad(top("\"schema\""), format!("schema must be {PLAYBOOK_SCHEMA:?}, not {:?}", raw.schema)));
    }
    let name = raw.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > MAX_PLAYBOOK_NAME || name.chars().any(char::is_control) {
        return Err(bad(top("\"name\""), format!("the name must be 1 to {MAX_PLAYBOOK_NAME} characters, with no control character")));
    }
    if let Some(f) = &raw.project
        && (f.trim().is_empty() || f.chars().count() > 260 || f.chars().any(char::is_control) || !std::path::Path::new(f).is_absolute())
    {
        return Err(bad(top("\"project\""), "project is an absolute folder of 260 characters at most".into()));
    }
    if raw.steps.is_empty() || raw.steps.len() > MAX_STEPS {
        return Err(bad(top("\"steps\""), format!("a playbook has 1 to {MAX_STEPS} steps, not {}", raw.steps.len())));
    }
    let mut steps: Vec<Step> = Vec::with_capacity(raw.steps.len());
    let mut new_tabs = 0usize;
    // Where each step's text starts (its id's string), so an error names its line.
    let mut cursor = 0usize;
    for (i, r) in raw.steps.into_iter().enumerate() {
        let here = line_of(text, &format!("\"{}\"", r.id), cursor).or_else(|| line_of(text, "\"id\"", cursor));
        if let Some((_, at)) = here {
            cursor = at + 1;
        }
        let line = here.map(|(l, _)| l);
        let ctx = |what: String| bad(line, format!("step {} ({:?}): {what}", i + 1, r.id));
        if !step_id_ok(&r.id) {
            return Err(ctx(format!("an id is 1 to {MAX_STEP_ID} of a-z 0-9 _, starting with a letter")));
        }
        if steps.iter().any(|s| s.id == r.id) {
            return Err(ctx("another step has this id".into()));
        }
        let earlier = |id: &str| steps.iter().any(|s| s.id == id);
        let isolated = r.to == "new_isolated";
        let to = match r.to.as_str() {
            "lead" => To::Lead,
            "pick" => To::Pick,
            "new" | "new_isolated" => {
                let count = r.count.unwrap_or(1);
                if count == 0 || usize::from(count) > MAX_STEP_RECIPIENTS {
                    return Err(ctx(format!("count is 1 to {MAX_STEP_RECIPIENTS}, not {count}")));
                }
                new_tabs += usize::from(count);
                To::New { count, isolated }
            }
            other => match other.strip_prefix("step:") {
                Some(id) if earlier(id) => To::Step(id.to_owned()),
                Some(id) => return Err(ctx(format!("to names step {id:?}, which is not an earlier step"))),
                None => return Err(ctx(format!("unknown to {other:?}: lead, step:<id>, pick, new or new_isolated"))),
            },
        };
        if r.count.is_some() && !matches!(to, To::New { .. }) {
            return Err(ctx("count is only for new and new_isolated".into()));
        }
        let Some(effort) = effort(&r.effort) else { return Err(ctx(format!("unknown effort {:?}: low, medium, high, xhigh or max", r.effort))) };
        let when = match r.when.split_once(':') {
            None if r.when == "now" => When::Now,
            None if r.when == "team_approved" => When::TeamApproved,
            None if r.when == "reviews_read" => When::ReviewsRead,
            Some(("questions_done", id)) if earlier(id) => When::QuestionsDone(id.to_owned()),
            Some(("questions_done", id)) => return Err(ctx(format!("when names step {id:?}, which is not an earlier step"))),
            Some(("finished", ids)) => {
                let ids: Vec<String> = ids.split(',').map(|t| t.trim().to_owned()).collect();
                if let Some(id) = ids.iter().find(|id| !earlier(id)) {
                    return Err(ctx(format!("when names step {id:?}, which is not an earlier step")));
                }
                if ids.iter().enumerate().any(|(k, id)| ids[..k].contains(id)) {
                    return Err(ctx("when names a step twice".into()));
                }
                When::Finished(ids)
            }
            Some(("approved", id)) if earlier(id) => When::Approved(id.to_owned()),
            Some(("approved", id)) => return Err(ctx(format!("when names step {id:?}, which is not an earlier step"))),
            Some(("tasks", ids)) => {
                let ids: Vec<String> = ids.split(',').map(|t| t.trim().to_owned()).collect();
                if ids.len() > MAX_TASKS || !ids.iter().all(|t| task_id_ok(t)) {
                    return Err(ctx(format!("tasks: names 1 to {MAX_TASKS} plan task ids, each 1 to {MAX_TASK_ID} of A-Z a-z 0-9 . _ -")));
                }
                When::Tasks(ids)
            }
            _ => return Err(ctx(format!("unknown when {:?}: now, finished:<id>, approved:<id>, tasks:<id>,…, questions_done:<id>, team_approved or reviews_read", r.when))),
        };
        let n = r.text.chars().count();
        if r.text.trim().is_empty() || n > MAX_STEP_TEXT {
            return Err(ctx(format!("a text is 1 to {MAX_STEP_TEXT} characters, not {n}")));
        }
        // The composer's own rule (one rule, in one place): no control character but tabs and newlines.
        crate::compose::paste(&r.text).map_err(ctx)?;
        if let Some(root) = &r.root
            && (root.trim().is_empty() || root.chars().count() > 260 || !std::path::Path::new(root).is_absolute() || !matches!(to, To::New { .. }))
        {
            return Err(ctx("root is an absolute folder of 260 characters at most, for new tabs only".into()));
        }
        if let Some(p) = &r.profile
            && (p.is_empty() || p.len() > 64 || !matches!(to, To::New { .. }))
        {
            return Err(ctx("profile is a launch profile's id, for new tabs only".into()));
        }
        if let Some(m) = &r.model
            && !model_ok(m)
        {
            return Err(ctx(format!("model is an alias or a model's name: 1 to {MAX_MODEL} of A-Z a-z 0-9 . _ - [ ]")));
        }
        if (r.subagent_model.is_some() || r.subagent_effort.is_some()) && !matches!(to, To::New { .. }) {
            return Err(ctx("subagent_model and subagent_effort are for new tabs only".into()));
        }
        if r.agent_files && !matches!(to, To::New { .. }) {
            return Err(ctx("agent_files is for new tabs only".into()));
        }
        if let Some(m) = &r.subagent_model
            && !model_ok(m)
        {
            return Err(ctx(format!("subagent_model is an alias or a model's name: 1 to {MAX_MODEL} of A-Z a-z 0-9 . _ - [ ]")));
        }
        let subagent_effort = match &r.subagent_effort {
            None => None,
            Some(w) => Some(self::effort(w).ok_or_else(|| ctx(format!("unknown subagent_effort {w:?}: low, medium, high, xhigh or max")))?),
        };
        steps.push(Step { id: r.id, to, mode: r.mode, effort, when, text: r.text, model: r.model, root: r.root, profile: r.profile, subagent_model: r.subagent_model, subagent_effort, agent_files: r.agent_files });
    }
    if new_tabs > MAX_RUN_NEW_TABS {
        return Err(bad(top("\"steps\""), format!("the steps start {new_tabs} new tabs; a run starts {MAX_RUN_NEW_TABS} at most")));
    }
    if let Some(t) = &raw.team {
        check_team(t).map_err(|m| bad(top("\"team\""), m))?;
    }
    Ok(Playbook { name, steps, project: raw.project, team: raw.team })
}

/// A team's checks (Team Builder's tree, whole or not at all): labels 1 to [`MAX_TEAM_LABEL`]
/// characters with no control character; at most [`MAX_TEAM_LEADS`] team leads, [`MAX_TEAM_TABS`]
/// of them in tabs of their own, a worktree only for one; [`MAX_TEAM_SUBAGENTS`] subagents a node;
/// models as a step's; every effort one Claude Code takes; limits `1 <= parallel <= total <=`
/// [`MAX_TEAM_AGENTS`].
pub fn check_team(t: &TeamSpec) -> Result<(), String> {
    let label = |what: &str, l: &str| -> Result<(), String> {
        let n = l.trim().chars().count();
        if n == 0 || n > MAX_TEAM_LABEL || l.chars().any(char::is_control) {
            return Err(format!("{what}: a label is 1 to {MAX_TEAM_LABEL} characters, with no control character"));
        }
        Ok(())
    };
    let name = t.name.trim();
    if name.is_empty() || name.chars().count() > MAX_PLAYBOOK_NAME || name.chars().any(char::is_control) {
        return Err(format!("the team's name must be 1 to {MAX_PLAYBOOK_NAME} characters, with no control character"));
    }
    if t.teams.len() > MAX_TEAM_LEADS {
        return Err(format!("a team has {MAX_TEAM_LEADS} team leads at most, not {}", t.teams.len()));
    }
    let tabs = t.teams.iter().filter(|n| n.tab).count();
    if tabs > MAX_TEAM_TABS {
        return Err(format!("{MAX_TEAM_TABS} team leads at most in tabs of their own (a run starts {MAX_RUN_NEW_TABS} new tabs, the lead's one of them), not {tabs}"));
    }
    for (i, n) in std::iter::once(&t.lead).chain(&t.teams).enumerate() {
        let what = if i == 0 { "the lead".to_owned() } else { format!("team lead {i}") };
        label(&what, &n.label)?;
        if n.subagents.len() > MAX_TEAM_SUBAGENTS {
            return Err(format!("{what}: {MAX_TEAM_SUBAGENTS} subagents at most, not {}", n.subagents.len()));
        }
        for (k, s) in n.subagents.iter().enumerate() {
            label(&format!("{what}, subagent {}", k + 1), s)?;
        }
        // Each subagent's own model and effort, by index: never more than there are subagents.
        if n.picks.len() > n.subagents.len() {
            return Err(format!("{what}: {} picks for {} subagents", n.picks.len(), n.subagents.len()));
        }
        for (k, p) in n.picks.iter().enumerate() {
            if p.model.as_deref().is_some_and(|m| !model_ok(m)) {
                return Err(format!("{what}, subagent {}: a model is an alias or a model's name: 1 to {MAX_MODEL} of A-Z a-z 0-9 . _ - [ ]", k + 1));
            }
            if p.effort == Some(Effort::Unknown) {
                return Err(format!("{what}, subagent {}: an effort is low, medium, high, xhigh or max", k + 1));
            }
        }
        for m in [&n.model, &n.subagent_model].into_iter().flatten() {
            if !model_ok(m) {
                return Err(format!("{what}: a model is an alias or a model's name: 1 to {MAX_MODEL} of A-Z a-z 0-9 . _ - [ ]"));
            }
        }
        if [n.effort, n.subagent_effort].contains(&Some(Effort::Unknown)) {
            return Err(format!("{what}: an effort is low, medium, high, xhigh or max"));
        }
        if n.worktree && !n.tab && i > 0 {
            return Err(format!("{what}: a worktree of its own needs a tab of its own"));
        }
    }
    let l = t.limits;
    if l.parallel == 0 || l.parallel > l.total || l.total > MAX_TEAM_AGENTS {
        return Err(format!("the limits are 1 <= parallel <= total <= {MAX_TEAM_AGENTS}, not {} in parallel of {}", l.parallel, l.total));
    }
    check_cos(t)
}

/// The longest heartbeat a team asks for, in minutes.
pub const MAX_HEARTBEAT_MIN: u32 = 120;

/// A goal folder: relative to the project, `/`-separated, each part 1 or more of A-Z a-z 0-9 . _ -
/// and never `.` or `..`.
pub fn cos_folder_ok(f: &str) -> bool {
    !f.is_empty() && f.len() <= MAX_COS_PATH && f.split('/').all(|p| !p.is_empty() && p != "." && p != ".." && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)))
}

/// A branch or commit a brief names (`git diff <fixed>...HEAD`): A-Z a-z 0-9 . _ / -, not starting
/// with `-`, no `..`.
pub fn cos_ref_ok(r: &str) -> bool {
    !r.is_empty() && r.len() <= MAX_COS_PATH && !r.starts_with('-') && !r.contains("..") && r.bytes().all(|b| b.is_ascii_alphanumeric() || b"._/-".contains(&b))
}

/// The Chief of Staff's part of a team's checks (§2.3a, §4): roles where they make sense (the lead
/// has none, a team lead node only `team_lead`, a subagent any but that), at most one architect, a
/// goal folder for any role; the architect Opus at high or above, or Fable, never lower; brief
/// tweaks at most [`MAX_NOTES`] characters with no control character but newlines.
fn check_cos(t: &TeamSpec) -> Result<(), String> {
    let notes_ok = |what: &str, n: &Option<String>| -> Result<(), String> {
        match n {
            Some(n) if n.chars().count() > MAX_NOTES || n.chars().any(|c| c.is_control() && c != '\n') => Err(format!("{what}: a brief tweak is {MAX_NOTES} characters at most, with no control character but newlines")),
            _ => Ok(()),
        }
    };
    let mut roles = 0usize;
    let mut architects = 0usize;
    if t.lead.role.is_some() {
        return Err("the lead is the Chief of Staff's own tab: it has no role file".into());
    }
    for (i, n) in std::iter::once(&t.lead).chain(&t.teams).enumerate() {
        let what = if i == 0 { "the lead".to_owned() } else { format!("team lead {i}") };
        match n.role {
            None => {}
            Some(CosRole::TeamLead) if i > 0 => roles += 1,
            Some(_) => return Err(format!("{what}: a team lead's role is team_lead")),
        }
        notes_ok(&what, &n.notes)?;
        smart_ok(t, i, &what, n)?;
        for (k, p) in n.picks.iter().enumerate() {
            let sub = format!("{what}, subagent {}", k + 1);
            match p.role {
                None => {}
                Some(CosRole::TeamLead) => return Err(format!("{sub}: team_lead is a team lead node's role, not a subagent's")),
                Some(r) => {
                    roles += 1;
                    architects += usize::from(r == CosRole::Architect);
                }
            }
            notes_ok(&sub, &p.notes)?;
        }
    }
    if architects > 1 {
        return Err(format!("a team has one architect at most, not {architects}"));
    }
    if let Some(a) = t.architect
        && a.effort.is_some_and(|e| !matches!(e, Effort::High | Effort::Xhigh | Effort::Max))
    {
        let model = match a.model {
            ArchitectModel::Opus => "Opus",
            ArchitectModel::Fable => "Fable",
        };
        return Err(format!("the architect is Opus at high, xhigh or max, or Fable: never {model} at {}", a.effort.and_then(effort_word).unwrap_or("an unknown effort")));
    }
    match &t.cos {
        None if roles > 0 => return Err("a team with roles needs its goal's folder (cos)".into()),
        None => {}
        Some(c) => {
            if !cos_folder_ok(&c.folder) {
                return Err(format!("the goal's folder is relative to the project, /-separated, {MAX_COS_PATH} characters at most of A-Z a-z 0-9 . _ - (no . or .. part)"));
            }
            for (what, r) in [("the integration branch", &c.integration), ("the review's fixed point", &c.fixed)] {
                if r.as_deref().is_some_and(|r| !cos_ref_ok(r)) {
                    return Err(format!("{what} is a branch or commit: {MAX_COS_PATH} characters at most of A-Z a-z 0-9 . _ / -, not starting with -, no .."));
                }
            }
            if c.heartbeat_min.is_some_and(|m| !(HEARTBEAT_MIN_MINUTES..=MAX_HEARTBEAT_MIN).contains(&m)) {
                return Err(format!("the heartbeat is {HEARTBEAT_MIN_MINUTES} to {MAX_HEARTBEAT_MIN} minutes"));
            }
        }
    }
    Ok(())
}

/// Smart mode's part of the checks (Part S, decided 2026-11-28): Smart only on a Chief of Staff
/// team lead (`team_lead`) that is a subagent of the lead (its agent file carries the routing
/// brief), in a team with agent files (so no tab gets `CLAUDE_CODE_EFFORT_LEVEL`, SM4); an
/// allowlist of [`kaava_ipc::cos::SMART_MODELS`] only, each once; a budget of 1 to
/// [`kaava_ipc::cos::MAX_BUDGET_TOKENS`] tokens.
fn smart_ok(t: &TeamSpec, i: usize, what: &str, n: &kaava_ipc::playbooks::TeamNode) -> Result<(), String> {
    use kaava_ipc::cos::{LeadModels, MAX_BUDGET_TOKENS, SMART_MODELS};
    if n.models == Some(LeadModels::Smart) {
        // The main lead of a Chief of Staff team routes its own implementers (E2E run 3: a flat
        // tree, the shape of every small run, has no team lead, so Smart was out of reach). Its
        // routing brief goes in the build prompt the user sends; its implementers' files and its
        // tier agents are rendered as a team lead's are.
        let main = i == 0 && t.cos.is_some();
        if !main && (i == 0 || n.role != Some(CosRole::TeamLead)) {
            return Err(format!("{what}: Smart models are for a Chief of Staff team lead (team_lead) or a Chief of Staff team's lead"));
        }
        if !main && n.tab {
            return Err(format!("{what}: a Smart team lead is a subagent of the lead (its agent file carries the routing brief), not a tab of its own"));
        }
        if !t.agent_files {
            return Err(format!("{what}: Smart models need per-agent models (agent files)"));
        }
    }
    if n.allowed.len() > SMART_MODELS.len() {
        return Err(format!("{what}: the allowlist names {} models at most", SMART_MODELS.len()));
    }
    for (k, m) in n.allowed.iter().enumerate() {
        if !SMART_MODELS.iter().any(|a| a.eq_ignore_ascii_case(m.trim())) {
            return Err(format!("{what}: the allowlist names {}, not {m:?}", SMART_MODELS.join(", ")));
        }
        if n.allowed[..k].iter().any(|o| o.trim().eq_ignore_ascii_case(m.trim())) {
            return Err(format!("{what}: the allowlist names {m} twice"));
        }
    }
    if n.budget.is_some_and(|b| b == 0 || b > MAX_BUDGET_TOKENS) {
        return Err(format!("{what}: a budget is 1 to {MAX_BUDGET_TOKENS} tokens"));
    }
    Ok(())
}

/// A `kaava-team` block (Team Builder's Describe): `{"schema": "kaava.team/1", …TeamSpec}`, checked
/// whole by [`check_team`]; serde's line and column for JSON and type errors.
pub fn parse_team(text: &str) -> Result<TeamSpec, FormatError> {
    #[derive(Deserialize)]
    struct Raw {
        schema: String,
        #[serde(flatten)]
        team: TeamSpec,
    }
    if text.len() > MAX_PLAYBOOK_BYTES {
        return Err(FormatError { line: None, column: None, message: format!("the team is {} bytes; at most {MAX_PLAYBOOK_BYTES}", text.len()) });
    }
    let raw: Raw = serde_json::from_str(text).map_err(|e| FormatError { line: u32::try_from(e.line()).ok().filter(|&l| l > 0), column: u32::try_from(e.column()).ok().filter(|&c| c > 0), message: e.to_string() })?;
    if raw.schema != TEAM_SCHEMA {
        return Err(FormatError { line: line_of(text, "\"schema\"", 0).map(|(l, _)| l), column: None, message: format!("schema must be {TEAM_SCHEMA:?}, not {:?}", raw.schema) });
    }
    check_team(&raw.team).map_err(|message| FormatError { line: None, column: None, message })?;
    Ok(raw.team)
}

/// Step text `text` with `{goal}` put in, once: the goal's own text is never read for another.
pub fn with_goal(text: &str, goal: &str) -> String {
    text.replace("{goal}", goal)
}

/// Text `text` with `{branch:<id>}` put in for each step whose branch is known.
pub fn with_branches(text: &str, branch_of: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("{branch:") {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        match tail.find('}').map(|end| (&tail[8..end], end)) {
            Some((id, end)) if step_id_ok(id) => {
                match branch_of(id) {
                    Some(b) => out.push_str(&b),
                    None => out.push_str(&tail[..=end]),
                }
                rest = &tail[end + 1..];
            }
            _ => {
                out.push_str("{branch:");
                rest = &tail[8..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// A goal's checks: 0 to [`MAX_GOAL`] characters, no control character but newlines and tabs.
pub fn goal_ok(goal: &str) -> Result<(), String> {
    if goal.chars().count() > MAX_GOAL {
        return Err(format!("a goal is {MAX_GOAL} characters at most"));
    }
    if goal.chars().any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r')) {
        return Err("a goal holds no control character".into());
    }
    Ok(())
}

/// The built-in playbooks (the plan's table; drafts until H-M1 settles their words, [H-M1]): their
/// ids and text. Read-only; Studio duplicates them.
pub const BUILTINS: &[(&str, &str)] = &[
    (
        "builtin:build-feature",
        r#"{"schema": "kaava.playbook/1", "name": "Build a feature", "steps": [
  {"id": "plan", "to": "lead", "mode": "plan", "effort": "high", "when": "now",
   "text": "Plan {goal} as phases and tasks in docs/BUILD-PLAN.md, then wait for my go-ahead."},
  {"id": "build", "to": "step:plan", "mode": "delegate", "effort": "medium", "when": "finished:plan",
   "text": "Start phase 1 with subagents, and keep docs/BUILD-PLAN.md current."},
  {"id": "review", "to": "new", "mode": "review", "effort": "low", "when": "approved:build",
   "text": "Review the changes for {goal} for correctness, security and tests. Don't edit."}
]}"#,
    ),
    (
        "builtin:fix-issue",
        r#"{"schema": "kaava.playbook/1", "name": "Fix an issue", "steps": [
  {"id": "repro", "to": "lead", "mode": "plan", "effort": "high", "when": "now",
   "text": "Reproduce {goal} with a failing test, then stop."},
  {"id": "fix", "to": "step:repro", "mode": "ask", "effort": "medium", "when": "finished:repro",
   "text": "Fix it; show the test passing."}
]}"#,
    ),
    (
        "builtin:review-qa",
        r#"{"schema": "kaava.playbook/1", "name": "Review & QA, three lenses", "steps": [
  {"id": "correctness", "to": "new", "mode": "review", "effort": "low", "when": "now",
   "text": "Review {goal} for correctness. Don't edit."},
  {"id": "security", "to": "new", "mode": "review", "effort": "low", "when": "now",
   "text": "Review {goal} for security. Don't edit."},
  {"id": "tests", "to": "new", "mode": "review", "effort": "low", "when": "now",
   "text": "Review {goal}'s tests: what is missing or weak. Don't edit."}
]}"#,
    ),
    (
        // The Chief of Staff's preset (docs/plans/2026-11-28-chief-of-staff-teams.md, §2.8): each
        // send a click; shaping the team is Team Builder's (nothing sent), its Approve the gate.
        "builtin:cos",
        r#"{"schema": "kaava.playbook/1", "name": "Spec → tickets → parallel build", "steps": [
  {"id": "interview", "to": "lead", "mode": "ask", "effort": "high", "when": "now",
   "text": "You are the Chief of Staff for this goal: {goal}. You coordinate; you delegate work to fresh-context subagents by pointer (files, commits, sections), never by pasting. First, interview me in rounds to settle the design. Keep a design tree; each round ask only the questions whose prerequisites are settled, numbered, each with your recommended answer worded so that \"yes\" accepts it. Look facts up yourself (start a read-only subagent if needed); ask me only for decisions. End each round with one ```kaava-questions block in this shape: {\"round\": 1, \"questions\": [{\"n\": 1, \"q\": \"…\", \"recommended\": \"…\", \"why\": \"…\"}], \"done\": false, \"summary\": null}. When nothing is left to decide, send the block with \"done\": true and a short summary, and wait for my confirmation. Change no file until I confirm. Read docs/cos/log/index.md first if it exists."},
  {"id": "spec", "to": "step:interview", "mode": "plan", "effort": "high", "when": "questions_done:interview",
   "text": "Confirmed. Write the spec and the tickets as agreed: spec.md, contracts.md and one ticket per file in tickets/, in the goal's folder under docs/cos/, and the task graph as a phase in docs/BUILD-PLAN.md (schema kaava.build-plan/2: a task per ticket, after as the blocking edges, area and size). Then stop for my review."},
  {"id": "build", "to": "step:interview", "mode": "delegate", "effort": "high", "when": "team_approved",
   "text": "The team's agent files are approved (.claude/agents/kaava/). Build the spec through its tickets in docs/BUILD-PLAN.md, on this worktree's branch: it is the integration branch. Loop: compute the ready frontier (not_started tickets whose after are all done); start one implementer per ready ticket by its agent name, within the team's limits; each works in its own worktree. When one reports done, have kaava-merger merge its branch, one merge at a time; set the ticket's state, merged and tries in the plan; recompute the frontier. Before the first implementer, have the scouts write or refresh docs/cos/context/. Report at each milestone in the goal's reports/ folder, one file per lead. Never merge into main, never push, and ask me before anything outside the spec."},
  {"id": "review", "to": "step:interview", "mode": "review", "effort": "medium", "when": "finished:build",
   "text": "Run the two-axis review: start kaava-reviewer-standards and kaava-reviewer-spec in parallel, each on a fresh context, on the integration branch's diff from main. Each writes its file in the goal's reviews/ folder. Then report outcome first."}
]}"#,
    ),
];

/// Built-in `id`'s playbook.
pub fn builtin(id: &str) -> Option<Playbook> {
    BUILTINS.iter().find(|(i, _)| *i == id).map(|(_, t)| parse(t).expect("a built-in playbook parses"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(step: &str) -> String {
        format!(r#"{{"schema": "kaava.playbook/1", "name": "P", "steps": [{step}]}}"#)
    }

    const PLAN: &str = r#"{"id": "plan", "to": "lead", "mode": "plan", "effort": "high", "when": "now", "text": "Plan {goal}."}"#;

    #[test]
    fn the_built_ins_parse_and_say_what_the_plan_says() {
        let b = builtin("builtin:build-feature").unwrap();
        assert_eq!(b.name, "Build a feature");
        assert_eq!(b.steps.iter().map(|s| (s.id.as_str(), s.to.word(), s.when.word())).collect::<Vec<_>>(), [("plan", "lead".into(), "now".into()), ("build", "step:plan".into(), "finished:plan".into()), ("review", "new".into(), "approved:build".into())]);
        assert_eq!(builtin("builtin:fix-issue").unwrap().steps.len(), 2);
        let qa = builtin("builtin:review-qa").unwrap();
        assert!(qa.steps.iter().all(|s| s.mode == StepMode::Review && s.when == When::Now && s.to == To::New { count: 1, isolated: false }));
        // No built-in uses `tasks:` until H-M1 shows leads keep the plan current (Q3).
        assert!(BUILTINS.iter().all(|(_, t)| !t.contains("tasks:")));
        assert!(builtin("builtin:nothing").is_none());
    }

    #[test]
    fn an_unknown_to_or_when_refuses_the_playbook_whole_with_its_line() {
        let text = "{\"schema\": \"kaava.playbook/1\", \"name\": \"P\", \"steps\": [\n".to_owned() + PLAN + ",\n" + r#"{"id": "two", "to": "everyone", "mode": "ask", "effort": "low", "when": "now", "text": "hi"}"# + "\n]}";
        let e = parse(&text).unwrap_err();
        assert_eq!(e.line, Some(3), "{e}");
        assert!(e.message.contains("unknown to \"everyone\""), "{e}");
        let e = parse(&one(r#"{"id": "a", "to": "lead", "mode": "ask", "effort": "low", "when": "later", "text": "hi"}"#)).unwrap_err();
        assert!(e.message.contains("unknown when"), "{e}");
        // A step named before it is defined, or not at all.
        let e = parse(&one(r#"{"id": "a", "to": "step:a", "mode": "ask", "effort": "low", "when": "now", "text": "hi"}"#)).unwrap_err();
        assert!(e.message.contains("not an earlier step"), "{e}");
        let e = parse(&one(r#"{"id": "a", "to": "lead", "mode": "ask", "effort": "low", "when": "finished:b", "text": "hi"}"#)).unwrap_err();
        assert!(e.message.contains("not an earlier step"), "{e}");
        // An unknown effort, mode or schema; bad JSON with its line and column.
        assert!(parse(&one(r#"{"id": "a", "to": "lead", "mode": "ask", "effort": "huge", "when": "now", "text": "hi"}"#)).is_err());
        assert!(parse(&one(r#"{"id": "a", "to": "lead", "mode": "shout", "effort": "low", "when": "now", "text": "hi"}"#)).is_err());
        assert!(parse(&one(PLAN).replace("playbook/1", "playbook/2")).is_err());
        let e = parse("{\n  \"schema\": \"kaava.playbook/1\",\n  \"name\": \"P\"\n  \"steps\": []}").unwrap_err();
        assert_eq!((e.line, e.column.is_some()), (Some(4), true), "{e}");
        // Unknown fields are ignored.
        assert!(parse(&one(&PLAN.replace("\"text\"", "\"colour\": \"gold\", \"text\""))).is_ok());
    }

    #[test]
    fn the_caps_hold_at_their_boundaries() {
        let step = |id: usize| format!(r#"{{"id": "s{id}", "to": "lead", "mode": "ask", "effort": "low", "when": "now", "text": "hi"}}"#);
        let steps = |n: usize| (0..n).map(step).collect::<Vec<_>>().join(",");
        assert_eq!(parse(&one(&steps(MAX_STEPS))).unwrap().steps.len(), MAX_STEPS);
        assert!(parse(&one(&steps(MAX_STEPS + 1))).is_err(), "7 steps");
        assert!(parse(r#"{"schema": "kaava.playbook/1", "name": "P", "steps": []}"#).is_err(), "no step");
        // A text of 4 000 characters, and one more.
        let text = |n: usize| one(&format!(r#"{{"id": "a", "to": "lead", "mode": "ask", "effort": "low", "when": "now", "text": "{}"}}"#, "é".repeat(n)));
        assert!(parse(&text(MAX_STEP_TEXT)).is_ok());
        assert!(parse(&text(MAX_STEP_TEXT + 1)).is_err(), "a text over the cap kept");
        // 4 new tabs in a run, and 5.
        let new = |count: u8| one(&format!(r#"{{"id": "a", "to": "new_isolated", "count": {count}, "mode": "review", "effort": "low", "when": "now", "text": "hi"}}"#));
        assert!(matches!(parse(&new(4)).unwrap().steps[0].to, To::New { count: 4, isolated: true }));
        assert!(parse(&new(5)).is_err());
        assert!(parse(&new(0)).is_err());
        let two = one(&format!("{},{}", r#"{"id": "a", "to": "new", "count": 3, "mode": "review", "effort": "low", "when": "now", "text": "hi"}"#, r#"{"id": "b", "to": "new", "count": 2, "mode": "review", "effort": "low", "when": "now", "text": "hi"}"#));
        assert!(parse(&two).unwrap_err().message.contains("5 new tabs"));
        // Ids: 16 of a-z 0-9 _, and 17; a repeat.
        let id = |id: &str| one(&format!(r#"{{"id": "{id}", "to": "lead", "mode": "ask", "effort": "low", "when": "now", "text": "hi"}}"#));
        assert!(parse(&id(&"a".repeat(MAX_STEP_ID))).is_ok());
        assert!(parse(&id(&"a".repeat(MAX_STEP_ID + 1))).is_err());
        assert!(parse(&id("Plan")).is_err() && parse(&id("1a")).is_err() && parse(&id("a-b")).is_err());
        assert!(parse(&one(&format!("{PLAN},{PLAN}"))).unwrap_err().message.contains("another step"));
        // The composer's rule on control characters; a count on a step to an existing tab.
        assert!(parse(&one(r#"{"id": "a", "to": "lead", "mode": "ask", "effort": "low", "when": "now", "text": "hi\u0007"}"#)).is_err());
        assert!(parse(&one(r#"{"id": "a", "to": "lead", "count": 1, "mode": "ask", "effort": "low", "when": "now", "text": "hi"}"#)).is_err());
        // tasks: ids.
        assert_eq!(parse(&one(r#"{"id": "a", "to": "lead", "mode": "ask", "effort": "low", "when": "tasks:1.1, 2.3", "text": "hi"}"#)).unwrap().steps[0].when, When::Tasks(vec!["1.1".into(), "2.3".into()]));
        assert!(parse(&one(r#"{"id": "a", "to": "lead", "mode": "ask", "effort": "low", "when": "tasks:", "text": "hi"}"#)).is_err());
    }

    /// A saved playbook's project (Studio's Save is scoped to the project, "Decided 2026-11-27"):
    /// an absolute folder of 260 characters at most, or none.
    #[test]
    fn a_project_is_an_absolute_folder_or_none() {
        let with = |f: &str| format!(r#"{{"schema": "kaava.playbook/1", "name": "P", "project": {}, "steps": [{PLAN}]}}"#, serde_json::to_string(f).unwrap());
        assert_eq!(parse(&one(PLAN)).unwrap().project, None);
        assert_eq!(parse(&with(r"C:\Work\App")).unwrap().project.as_deref(), Some(r"C:\Work\App"));
        let long = format!(r"C:\{}", "a".repeat(257));
        assert_eq!(long.chars().count(), 260);
        assert!(parse(&with(&long)).is_ok());
        let e = parse(&with(&format!("{long}a"))).unwrap_err();
        assert!(e.message.contains("project is an absolute folder"), "{e}");
        assert!(parse(&with(r"Work\App")).is_err(), "a relative folder");
        assert!(parse(&with(" ")).is_err() && parse(&with("C:\\a\u{7}")).is_err());
    }

    /// What Studio writes (apps/desktop/src/state/playbookSteps.ts `toJson`; its test holds the same
    /// text in the shared fixture): the one parser takes it whole.
    #[test]
    fn the_studio_s_json_parses_whole() {
        let p = parse(include_str!("../../../kaava-ipc/fixtures/playbook_studio.json")).unwrap();
        assert_eq!((p.name.as_str(), p.project.as_deref(), p.steps.len()), ("Ship it", Some(r"C:\Work\App"), 4));
        let words: Vec<(String, String)> = p.steps.iter().map(|s| (s.to.word(), s.when.word())).collect();
        assert_eq!(words, [("lead".into(), "now".into()), ("step:plan".into(), "finished:plan".into()), ("new_isolated".into(), "finished:plan".into()), ("step:plan".into(), "finished:build,review".into())]);
        assert_eq!((p.steps[2].to.clone(), p.steps[0].effort, p.steps[0].mode), (To::New { count: 2, isolated: true }, Effort::High, StepMode::Plan));
        assert_eq!((p.steps[0].model.as_deref(), p.steps[1].model.as_deref()), (Some("opus"), None));
        assert_eq!(p.steps[3].when, When::Finished(vec!["build".into(), "review".into()]));
    }

    /// A join ("Decided 2026-11-27"): `finished:a,b` names earlier steps only, each once; the
    /// model is an alias or a name, 64 characters at most, nothing that reads as more.
    #[test]
    fn a_join_names_earlier_steps_once_and_a_model_is_a_plain_name() {
        let two = |when: &str| one(&format!(r#"{PLAN}, {{"id": "b", "to": "lead", "mode": "ask", "effort": "low", "when": "now", "text": "b"}}, {{"id": "c", "to": "lead", "mode": "ask", "effort": "low", "when": "{when}", "text": "c"}}"#));
        assert_eq!(parse(&two("finished:plan,b")).unwrap().steps[2].when, When::Finished(vec!["plan".into(), "b".into()]));
        assert_eq!(parse(&two("finished:plan")).unwrap().steps[2].when.word(), "finished:plan", "the one-step form");
        for bad in ["finished:plan,c", "finished:plan,plan", "finished:", "finished:plan,", "finished:zz"] {
            assert!(parse(&two(bad)).is_err(), "{bad}");
        }
        let model = |m: &str| one(&PLAN.replace("\"when\"", &format!("\"model\": {}, \"when\"", serde_json::to_string(m).unwrap())));
        assert_eq!(parse(&model("opus")).unwrap().steps[0].model.as_deref(), Some("opus"));
        assert!(parse(&model("sonnet[1m]")).is_ok() && parse(&model("claude-opus-5-5")).is_ok());
        assert!(parse(&model(&"a".repeat(MAX_MODEL))).is_ok());
        for bad in ["a".repeat(MAX_MODEL + 1), String::new(), "opus --x".into(), "a=b".into(), "op us".into()] {
            assert!(parse(&model(&bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_goal_is_put_in_once_never_again_inside_itself() {
        assert_eq!(with_goal("Plan {goal}, then {goal}.", "offline reading"), "Plan offline reading, then offline reading.");
        assert_eq!(with_goal("Plan {goal}.", "my {goal} here"), "Plan my {goal} here.", "the goal's own text read for another");
        assert_eq!(with_goal("No goal.", "x"), "No goal.");
        assert_eq!(with_branches("Merge {branch:fix} into {branch:other} and {branch:", |id| (id == "fix").then(|| "worktree-kaava-r01-fix".into())), "Merge worktree-kaava-r01-fix into {branch:other} and {branch:");
        assert!(goal_ok(&"g".repeat(MAX_GOAL)).is_ok());
        assert!(goal_ok(&"g".repeat(MAX_GOAL + 1)).is_err());
        assert!(goal_ok("a\u{1b}b").is_err());
    }

    /// Team Builder's fields: a new tab's subagents' model and effort (and `xhigh`), for new tabs
    /// only; anything else about them refuses the playbook whole.
    #[test]
    fn a_new_tab_s_subagents_model_and_effort_parse_and_nothing_else_does() {
        let lead = r#"{"id": "lead", "to": "new", "mode": "ask", "effort": "xhigh", "model": "opus", "subagent_model": "opus", "subagent_effort": "medium", "when": "now", "text": "Lead."}"#;
        let p = parse(&one(lead)).unwrap();
        let s = &p.steps[0];
        assert_eq!((s.effort, s.subagent_model.as_deref(), s.subagent_effort), (Effort::Xhigh, Some("opus"), Some(Effort::Medium)));
        assert_eq!(wire_step(s).subagent_effort, Some(Effort::Medium));
        let e = parse(&one(&lead.replace("\"to\": \"new\"", "\"to\": \"lead\""))).unwrap_err();
        assert!(e.message.contains("for new tabs only"), "{e}");
        let e = parse(&one(&lead.replace("\"subagent_effort\": \"medium\"", "\"subagent_effort\": \"huge\""))).unwrap_err();
        assert!(e.message.contains("unknown subagent_effort"), "{e}");
        assert!(parse(&one(&lead.replace("\"subagent_model\": \"opus\"", "\"subagent_model\": \"opus --x\""))).is_err());
        // An old playbook (no such fields) reads as before.
        assert_eq!(parse(&one(PLAN)).unwrap().steps[0].subagent_model, None);
    }

    fn team(teams: usize, tabs: usize, subagents: usize, label: usize, total: u16, parallel: u16) -> TeamSpec {
        use kaava_ipc::playbooks::{TeamLimits, TeamNode};
        let node = |l: String, tab: bool| TeamNode { label: l, model: Some("opus".into()), effort: Some(Effort::Medium), subagent_model: Some("opus".into()), subagent_effort: Some(Effort::Low), subagents: (0..subagents).map(|k| format!("s{k}")).collect(), picks: Vec::new(), tab, worktree: tab, role: None, notes: None, models: None, budget: None, allowed: vec![] };
        TeamSpec { name: "T".into(), lead: node("L".repeat(label), true), teams: (0..teams).map(|k| node(format!("t{k}"), k < tabs)).collect(), limits: TeamLimits { total, parallel }, agent_files: false, architect: None, leeway: None, cos: None }
    }

    /// The team's caps at their boundaries and one past each; a worktree needs a tab; efforts known.
    #[test]
    fn a_team_holds_every_cap_at_its_boundary_and_is_refused_one_past_it() {
        assert_eq!(check_team(&team(MAX_TEAM_LEADS, MAX_TEAM_TABS, MAX_TEAM_SUBAGENTS, MAX_TEAM_LABEL, MAX_TEAM_AGENTS, MAX_TEAM_AGENTS)), Ok(()));
        assert!(check_team(&team(MAX_TEAM_LEADS + 1, 0, 0, 1, 1, 1)).unwrap_err().contains("team leads at most"));
        assert!(check_team(&team(MAX_TEAM_LEADS, MAX_TEAM_TABS + 1, 0, 1, 1, 1)).unwrap_err().contains("tabs of their own"));
        assert!(check_team(&team(1, 0, MAX_TEAM_SUBAGENTS + 1, 1, 1, 1)).unwrap_err().contains("subagents at most"));
        assert!(check_team(&team(0, 0, 0, MAX_TEAM_LABEL + 1, 1, 1)).unwrap_err().contains("a label is"));
        assert!(check_team(&team(0, 0, 0, 0, 1, 1)).is_err(), "an empty label");
        assert!(check_team(&team(0, 0, 0, 1, 3, 4)).unwrap_err().contains("parallel <= total"));
        assert!(check_team(&team(0, 0, 0, 1, 3, 0)).is_err());
        assert!(check_team(&team(0, 0, 0, 1, MAX_TEAM_AGENTS + 1, 1)).is_err());
        assert_eq!(check_team(&team(0, 0, 0, 1, 3, 3)), Ok(()), "parallel = total");
        let mut t = team(1, 0, 0, 1, 2, 1);
        t.teams[0].worktree = true;
        assert!(check_team(&t).unwrap_err().contains("needs a tab"));
        let mut t = team(1, 1, 0, 1, 2, 1);
        t.teams[0].subagent_effort = Some(Effort::Unknown);
        assert!(check_team(&t).unwrap_err().contains("an effort is"));
        let mut t = team(0, 0, 1, 1, 2, 1);
        t.lead.subagents[0] = "a\u{7}b".into();
        assert!(check_team(&t).is_err(), "a control character");
    }

    /// Each subagent's own model and effort ("Decided 2026-11-28"): no more picks than subagents,
    /// a model as a step's, an effort Claude Code takes; and `agent_files` on a step, new tabs only.
    #[test]
    fn a_subagents_own_pick_is_checked_and_agent_files_are_for_new_tabs() {
        use kaava_ipc::playbooks::SubagentPick;
        let pick = |m: Option<&str>, e: Option<Effort>| SubagentPick { model: m.map(str::to_owned), effort: e, ..Default::default() };
        let mut t = team(0, 0, 2, 1, 2, 1);
        t.lead.picks = vec![pick(Some("haiku"), Some(Effort::Xhigh)), pick(None, None)];
        assert_eq!(check_team(&t), Ok(()), "one each, at the limit");
        t.lead.picks.push(pick(None, None));
        assert!(check_team(&t).unwrap_err().contains("3 picks for 2 subagents"));
        t.lead.picks = vec![pick(Some("opus --x"), None)];
        assert!(check_team(&t).unwrap_err().contains("subagent 1: a model is"));
        t.lead.picks = vec![pick(None, Some(Effort::Unknown))];
        assert!(check_team(&t).unwrap_err().contains("an effort is"));
        let step = r#"{"id": "lead", "to": "new", "mode": "ask", "effort": "high", "agent_files": true, "when": "now", "text": "Lead."}"#;
        let p = parse(&one(step)).unwrap();
        assert!(p.steps[0].agent_files && wire_step(&p.steps[0]).agent_files);
        assert!(parse(&one(&step.replace("\"to\": \"new\"", "\"to\": \"lead\""))).unwrap_err().message.contains("agent_files is for new tabs only"));
        assert!(!parse(&one(PLAN)).unwrap().steps[0].agent_files, "an old playbook reads as before");
    }

    /// A `kaava-team` block: whole, or refused with its line (serde's) or its message.
    #[test]
    fn a_team_block_parses_whole_or_says_why() {
        let good = r#"{"schema": "kaava.team/1", "name": "Mine", "lead": {"label": "Lead", "model": "opus", "effort": "high"}, "teams": [{"label": "Backend lead", "tab": true, "subagents": ["API"]}], "limits": {"total": 4, "parallel": 2}, "extra": 1}"#;
        let t = parse_team(good).unwrap();
        assert_eq!((t.lead.label.as_str(), t.teams[0].subagents.len(), t.limits.parallel), ("Lead", 1, 2));
        let e = parse_team(&good.replace("kaava.team/1", "kaava.team/2")).unwrap_err();
        assert!(e.message.contains("schema must be"), "{e}");
        let e = parse_team("{\"schema\": \"kaava.team/1\",\n \"name\": \"T\"}").unwrap_err();
        assert_eq!(e.line, Some(2), "{e}");
        assert!(e.message.contains("missing field"), "{e}");
        let e = parse_team(&good.replace("\"parallel\": 2", "\"parallel\": 9")).unwrap_err();
        assert!(e.message.contains("parallel <= total"), "{e}");
        // A saved team: the playbook carries it, checked whole with the steps.
        let saved = format!(r#"{{"schema": "kaava.playbook/1", "name": "P", "team": {}, "steps": [{PLAN}]}}"#, good.replace(r#""schema": "kaava.team/1", "#, ""));
        assert_eq!(parse(&saved).unwrap().team.unwrap().teams[0].label, "Backend lead");
        assert!(parse(&saved.replace("\"parallel\": 2", "\"parallel\": 0")).unwrap_err().message.contains("limits"));
    }

    /// The Opus team preset, as Team Builder writes it (the shared fixture; `state/teams.test.ts`
    /// holds the desktop to it): taken whole, its lead a new tab with Opus at high and its
    /// subagents Opus at medium.
    #[test]
    fn the_opus_team_preset_as_the_desktop_writes_it_parses_whole() {
        let p = parse(include_str!("../../../kaava-ipc/fixtures/team_preset.json")).unwrap();
        let lead = &p.steps[0];
        assert_eq!((lead.to.clone(), lead.model.as_deref(), lead.effort, lead.subagent_model.as_deref(), lead.subagent_effort), (To::New { count: 1, isolated: false }, Some("opus"), Effort::High, Some("opus"), Some(Effort::Medium)));
        assert_eq!(p.team.unwrap().lead.label, "Lead");
    }

    /// A cut-and-flip pass over a built-in: never a panic, and whatever parses holds every cap.
    #[test]
    fn a_broken_playbook_never_panics_and_never_passes_a_cap() {
        let base = BUILTINS[0].1.as_bytes();
        let mut seed = 0x2545_f491u32;
        for cut in 0..base.len() {
            let _ = std::str::from_utf8(&base[..cut]).map(parse);
        }
        for _ in 0..2000 {
            let mut b = base.to_vec();
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let i = seed as usize % b.len();
            b[i] = (seed >> 8) as u8;
            if let Ok(t) = std::str::from_utf8(&b)
                && let Ok(p) = parse(t)
            {
                assert!(!p.steps.is_empty() && p.steps.len() <= MAX_STEPS);
                assert!(p.steps.iter().all(|s| step_id_ok(&s.id) && s.text.chars().count() <= MAX_STEP_TEXT));
            }
        }
    }

    // ---- The Chief of Staff (docs/plans/2026-11-28-chief-of-staff-teams.md; CS-B3, CS-B4) ----

    fn cos_team() -> TeamSpec {
        use kaava_ipc::{cos::CosTeam, playbooks::SubagentPick};
        let mut t = team(1, 0, 2, 5, 8, 3);
        t.agent_files = true;
        t.lead.picks = vec![SubagentPick { role: Some(CosRole::Architect), ..Default::default() }, SubagentPick { role: Some(CosRole::Scout), ..Default::default() }];
        t.teams[0].role = Some(CosRole::TeamLead);
        t.teams[0].picks = vec![SubagentPick { role: Some(CosRole::Implementer), ..Default::default() }];
        t.cos = Some(CosTeam { folder: "docs/cos/offline-reading".into(), integration: Some("worktree-kaava-cos-offline".into()), heartbeat_min: None, fixed: None });
        t
    }

    /// Part S (SM4): Smart only on a Chief of Staff team lead that is a subagent, in a team with
    /// agent files (so no tab of it gets `CLAUDE_CODE_EFFORT_LEVEL`); an allowlist of the four
    /// aliases, each once; a budget of 1 to a billion tokens.
    #[test]
    fn smart_models_are_checked_whole() {
        use kaava_ipc::cos::{LeadModels, MAX_BUDGET_TOKENS};
        let with = |f: &dyn Fn(&mut TeamSpec)| {
            let mut t = cos_team();
            t.teams[0].models = Some(LeadModels::Smart);
            f(&mut t);
            check_team(&t)
        };
        assert_eq!(with(&|_| {}), Ok(()));
        assert_eq!(with(&|t| (t.teams[0].allowed = vec!["haiku".into(), "Sonnet".into()], t.teams[0].budget = Some(MAX_BUDGET_TOKENS)).1), Ok(()));
        assert!(with(&|t| t.agent_files = false).unwrap_err().contains("need per-agent models"));
        assert!(with(&|t| t.teams[0].tab = true).unwrap_err().contains("not a tab of its own"));
        assert!(with(&|t| t.teams[0].role = None).unwrap_err().contains("Chief of Staff team lead"));
        // E2E run 3: a Chief of Staff team's own lead may be Smart (a flat tree routes from it), in
        // its tab, with agent files; a plain team's lead may not.
        assert_eq!(with(&|t| (t.teams[0].models = None, t.lead.models = Some(LeadModels::Smart)).1), Ok(()));
        assert!(with(&|t| (t.lead.models = Some(LeadModels::Smart), t.agent_files = false).1).unwrap_err().contains("need per-agent models"));
        assert!(with(&|t| (t.lead.models = Some(LeadModels::Smart), t.cos = None).1).unwrap_err().contains("Chief of Staff team lead"));
        assert!(with(&|t| t.teams[0].allowed = vec!["gpt-5".into()]).unwrap_err().contains("not \"gpt-5\""));
        assert!(with(&|t| t.teams[0].allowed = vec!["haiku".into(), "HAIKU".into()]).unwrap_err().contains("twice"));
        assert!(with(&|t| t.teams[0].budget = Some(0)).unwrap_err().contains("a budget is 1 to"));
        assert!(with(&|t| t.teams[0].budget = Some(MAX_BUDGET_TOKENS + 1)).unwrap_err().contains("a budget is 1 to"));
        // Fixed (the default) needs none of it.
        let mut t = cos_team();
        t.agent_files = false;
        t.teams[0].models = Some(LeadModels::Fixed);
        assert_eq!(check_team(&t), Ok(()));
    }

    /// Roles where they make sense, one architect, a goal folder for any role; the architect never
    /// below Opus at high; the folder, the branches, the heartbeat and the tweaks within their caps.
    #[test]
    fn a_chief_of_staff_team_is_checked_whole() {
        use kaava_ipc::cos::{ArchitectModel, ArchitectPick};
        assert_eq!(check_team(&cos_team()), Ok(()));
        let with = |f: &dyn Fn(&mut TeamSpec)| {
            let mut t = cos_team();
            f(&mut t);
            check_team(&t)
        };
        assert!(with(&|t| t.lead.role = Some(CosRole::TeamLead)).unwrap_err().contains("no role file"));
        assert!(with(&|t| t.teams[0].role = Some(CosRole::Scout)).unwrap_err().contains("a team lead's role is team_lead"));
        assert!(with(&|t| t.lead.picks[1].role = Some(CosRole::TeamLead)).unwrap_err().contains("not a subagent's"));
        assert!(with(&|t| t.lead.picks[1].role = Some(CosRole::Architect)).unwrap_err().contains("one architect at most"));
        assert!(with(&|t| t.cos = None).unwrap_err().contains("needs its goal's folder"));
        for bad in ["", "/docs/cos", "docs//cos", "docs/../x", "./docs", "C:\\docs", "docs/cos x", &"a".repeat(MAX_COS_PATH + 1)] {
            assert!(with(&|t| t.cos.as_mut().unwrap().folder = bad.to_owned()).unwrap_err().contains("goal's folder"), "{bad:?}");
        }
        for bad in ["-x", "a..b", "a b", "a;b"] {
            assert!(with(&|t| t.cos.as_mut().unwrap().integration = Some(bad.to_owned())).unwrap_err().contains("integration branch"), "{bad:?}");
            assert!(with(&|t| t.cos.as_mut().unwrap().fixed = Some(bad.to_owned())).unwrap_err().contains("fixed point"), "{bad:?}");
        }
        assert_eq!(with(&|t| t.cos.as_mut().unwrap().heartbeat_min = Some(HEARTBEAT_MIN_MINUTES)), Ok(()));
        assert_eq!(with(&|t| t.cos.as_mut().unwrap().heartbeat_min = Some(MAX_HEARTBEAT_MIN)), Ok(()));
        assert!(with(&|t| t.cos.as_mut().unwrap().heartbeat_min = Some(HEARTBEAT_MIN_MINUTES - 1)).unwrap_err().contains("heartbeat"));
        assert!(with(&|t| t.cos.as_mut().unwrap().heartbeat_min = Some(MAX_HEARTBEAT_MIN + 1)).unwrap_err().contains("heartbeat"));
        // The architect: Opus at high, xhigh or max (or no effort: high), or Fable; nothing lower.
        for (model, effort) in [(ArchitectModel::Opus, None), (ArchitectModel::Opus, Some(Effort::High)), (ArchitectModel::Opus, Some(Effort::Xhigh)), (ArchitectModel::Opus, Some(Effort::Max)), (ArchitectModel::Fable, None), (ArchitectModel::Fable, Some(Effort::High))] {
            assert_eq!(with(&|t| t.architect = Some(ArchitectPick { model, effort })), Ok(()), "{model:?} {effort:?}");
        }
        for (model, effort) in [(ArchitectModel::Opus, Effort::Medium), (ArchitectModel::Opus, Effort::Low), (ArchitectModel::Fable, Effort::Low), (ArchitectModel::Opus, Effort::Unknown)] {
            assert!(with(&|t| t.architect = Some(ArchitectPick { model, effort: Some(effort) })).unwrap_err().contains("never"), "{model:?} {effort:?}");
        }
        // Brief tweaks: at most MAX_NOTES characters, newlines only.
        assert_eq!(with(&|t| t.teams[0].picks[0].notes = Some("a\nb".into())), Ok(()));
        assert!(with(&|t| t.teams[0].picks[0].notes = Some("x".repeat(MAX_NOTES + 1))).unwrap_err().contains("brief tweak"));
        assert!(with(&|t| t.teams[0].notes = Some("bell\u{7}".into())).unwrap_err().contains("brief tweak"));
        // A kaava-team block with roles reads through the one parser too.
        let block = serde_json::to_string(&serde_json::json!({"schema": TEAM_SCHEMA, "name": "C", "lead": {"label": "Lead", "subagents": ["Arch"], "picks": [{"role": "architect"}], "tab": true}, "limits": {"total": 2, "parallel": 1}, "agent_files": true, "cos": {"folder": "docs/cos/g"}, "architect": {"model": "fable"}, "leeway": "plan"})).unwrap();
        assert_eq!(parse_team(&block).unwrap().lead.picks[0].role, Some(CosRole::Architect));
    }

    /// The three new conditions read and write back as written; a `questions_done:` names an earlier
    /// step only.
    #[test]
    fn the_chief_of_staffs_conditions_parse() {
        let two = |when: &str| format!(r#"{{"schema": "kaava.playbook/1", "name": "P", "steps": [{PLAN}, {{"id": "b", "to": "step:plan", "mode": "ask", "effort": "low", "when": "{when}", "text": "go"}}]}}"#);
        for (w, want) in [("questions_done:plan", When::QuestionsDone("plan".into())), ("team_approved", When::TeamApproved), ("reviews_read", When::ReviewsRead)] {
            let p = parse(&two(w)).unwrap();
            assert_eq!(p.steps[1].when, want);
            assert_eq!(p.steps[1].when.word(), w);
        }
        assert!(parse(&two("questions_done:b")).unwrap_err().message.contains("not an earlier step"));
        assert!(parse(&two("questions_done:zzz")).unwrap_err().message.contains("not an earlier step"));
        assert!(parse(&two("team_approved:x")).unwrap_err().message.contains("unknown when"));
    }

    /// The preset (§2.8): the interview, then the spec at the interview's done block, the build at
    /// the team's Approve, the review after the build; each one click, nothing typed by Kaava.
    #[test]
    fn the_chief_of_staff_preset_says_what_the_plan_says() {
        let p = builtin("builtin:cos").unwrap();
        assert_eq!(p.name, "Spec → tickets → parallel build");
        let ids: Vec<&str> = p.steps.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["interview", "spec", "build", "review"]);
        assert_eq!(p.steps.iter().map(|s| s.when.clone()).collect::<Vec<_>>(), [When::Now, When::QuestionsDone("interview".into()), When::TeamApproved, When::Finished(vec!["build".into()])]);
        assert_eq!(p.steps[0].to, To::Lead);
        assert!(p.steps[1..].iter().all(|s| s.to == To::Step("interview".into())), "one lead, its own tab");
        let interview = &p.steps[0].text;
        assert!(interview.contains("{goal}") && interview.contains("```kaava-questions") && interview.contains("\"done\": true") && interview.contains("Change no file until I confirm"));
        assert!(p.steps.iter().all(|s| !s.text.contains("/model") && !s.text.contains("/effort") && !s.text.contains("/goal")), "no command");
        assert!(p.steps[2].text.contains("Never merge into main, never push"));
    }
}
