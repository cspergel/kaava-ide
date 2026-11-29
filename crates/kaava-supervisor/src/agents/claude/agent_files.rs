//! A Team Builder team's Claude Code subagent files, and only as the user approved them
//! ("Decided 2026-11-28 (the user): per-individual-subagent models and effort";
//! `kaava_ipc::agent_files`).
//!
//! - [`render`] turns a team into its files, pure: one `kaava-<slug>.md` per node Claude starts as
//!   a subagent (every subagent, and each team lead without a tab of its own), with YAML
//!   frontmatter (`name`, `description`, `model`, `effort`, `color`, `isolation`, and Kaava's
//!   [`MARKER`] line) and a short body on its role; and the folder's own `.gitignore` (`*`), so
//!   nothing in it is committed. Every string from the user is a double-quoted YAML scalar
//!   ([`yaml_str`]), so a colon, a quote or a newline in a label is text, never YAML.
//! - [`plan`] reads the folder and works out the exact change, file by file (made, replaced,
//!   removed, unchanged), and writes nothing. A file is **Kaava's** only when its bytes hash to the
//!   last write Kaava recorded for its name and it has the marker line ([`ours`]); any other file
//!   that would be written or removed refuses the whole plan (`Foreign`, or `Edited` when Kaava
//!   wrote it and it changed since). Files it doesn't name are left as they are. A subagent `name`
//!   another file in `.claude/agents/` already has refuses it too (Claude Code loads only one).
//! - [`plan_undo`] is the undo of a recorded write: every file back to exactly its bytes from
//!   before it, and only while each is still exactly as that write left it.
//! - [`write_files_approved`] is the only function here that writes (the static check S5s holds
//!   that: `scripts/repo-safety/rs_static.py`'s `S5_ALLOWED`). It takes a [`Plan`] the user
//!   approved, checks again that every file is byte for byte what the plan read, and writes exactly
//!   the plan's bytes (a temporary file beside each, then a rename); a failure puts back the files
//!   it already changed. Only in the project's `.claude/agents/kaava/`, never through a link, never
//!   in Claude's own folder.

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
};

use kaava_ipc::{
    agent_files::{AGENT_FILES_DIR, AgentFilesRefusal, FileAction},
    cos::{ArchitectModel, ArchitectPick, CosRole, HEARTBEAT_MINUTES, LeadModels, Leeway, SMART_DEFAULT_MODELS, SMART_MODELS, SMART_TIERS, role_text},
    playbooks::{Effort, TeamSpec},
    project_model::DiffLine,
};
use sha2::{Digest, Sha256};

use super::local_settings::{diff, fold, is_link, within};

/// Why a change was not planned or not made: the wire's reason and the words.
pub type Refused = (AgentFilesRefusal, String);

/// The line in every file Kaava writes (in the frontmatter, a YAML comment Claude Code ignores).
pub const MARKER: &str = "# kaava-agent-file: v1 (written by Kaava with your approval; Kaava changes or removes it only while it is exactly as written)";
/// The folder's own ignore file, and its text: everything in the folder, itself too.
pub const GITIGNORE: &str = ".gitignore";
pub const GITIGNORE_TEXT: &str = "# Kaava's subagent files (written with your approval): kept out of git.\n*\n";
/// The largest file Kaava reads in the folder (its own are a few hundred bytes).
pub const MAX_BYTES: u64 = 64 * 1024;
/// The longest slug in a file's name.
pub const SLUG_MAX: usize = 40;
/// Claude Code's subagent colours, one per team: the lead's subagents first, then each team lead's.
pub const COLORS: [&str; 8] = ["blue", "green", "purple", "orange", "cyan", "pink", "yellow", "red"];
/// The most other subagent files read for their names (`.claude/agents/` outside Kaava's folder).
pub const MAX_SCANNED: usize = 400;

/// SHA-256 of `bytes`, lower-case hex.
pub fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// One file the team has: its name in the folder, its subagent's `name` (none for `.gitignore`),
/// and its whole text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub file: String,
    pub agent: Option<String>,
    pub text: String,
}

/// `s` as a double-quoted YAML scalar: `\` and `"` escaped, every control character an escape
/// (`\n`, `\r`, `\t`, else `\xNN` or `\uNNNN`), the rest as it is. Nothing in it can end the scalar.
pub fn yaml_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // YAML's own line breaks (NEL, LS, PS) are escaped too: a reader may fold them.
            '\u{85}' => out.push_str("\\N"),
            '\u{2028}' => out.push_str("\\L"),
            '\u{2029}' => out.push_str("\\P"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => out.push_str(&format!("\\x{:02x}", c as u32)),
            c if c.is_control() || c == '\u{feff}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A label as one line of a file's body: every control character (a newline too) a space.
fn line(s: &str) -> String {
    s.chars().map(|c| if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') { ' ' } else { c }).collect::<String>().trim().to_owned()
}

/// The user's label as a slug: lower-case ASCII letters and digits, anything else one `-` between
/// them, at most [`SLUG_MAX`] characters, no `-` at either end.
pub fn slug(label: &str) -> String {
    let mut out = String::new();
    for c in label.chars() {
        if out.len() >= SLUG_MAX {
            break;
        }
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

/// Whether `name` is a subagent name Claude Code takes (code.claude.com/docs/en/sub-agents): 1 to
/// 256 characters, no `:`, not starting with `-`; and one of Kaava's: `kaava-`, then `a-z 0-9 -`.
pub fn name_ok(name: &str) -> bool {
    name.len() <= 256 && !name.starts_with('-') && !name.contains(':') && name.strip_prefix("kaava-").is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
}

/// Claude Code's word for `e` (none for one this build doesn't know).
fn effort_word(e: Option<Effort>) -> Option<&'static str> {
    Some(match e? {
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::Xhigh => "xhigh",
        Effort::Max => "max",
        Effort::Unknown => return None,
    })
}

/// One subagent to write: its role, its parent's label, its model and effort, its team's colour,
/// and (a team lead's) its own subagents' names and labels; and its Chief of Staff role and brief
/// tweak, if it has them.
struct Agent<'a> {
    name: String,
    label: std::borrow::Cow<'a, str>,
    parent: &'a str,
    lead: bool,
    model: Option<&'a str>,
    effort: Option<Effort>,
    color: &'static str,
    children: Vec<(String, &'a str)>,
    role: Option<CosRole>,
    notes: Option<&'a str>,
    /// A Smart team lead's (Part S): its allowlist and its tier agents' names, each with its model
    /// and effort.
    smart: Option<(Vec<&'static str>, Vec<Tier>)>,
}

/// A Smart lead's tier agent: its name, model and effort.
type Tier = (String, &'static str, Effort);

/// A scout's tools (§4.3): it reads, and writes only the pack (its body says where; the collision
/// radar's touch index is the check, after the fact: a tool list can't restrict paths).
pub const SCOUT_TOOLS: &str = "Read, Grep, Glob, Write";

/// `text` with each `{key}` that `value` knows replaced, in one pass: a value's own text is never
/// read for another placeholder.
fn fill(text: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    let mut rest = text;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        match tail.find('}').and_then(|end| value(&tail[1..end]).map(|v| (v, end))) {
            Some((v, end)) => {
                out.push_str(&v);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('{');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// A team lead's area, from its label (`Supervisor lead` → `Supervisor`).
fn area_of(label: &str) -> String {
    let l = line(label);
    let cut = l.len().checked_sub(5).filter(|&c| l.is_char_boundary(c) && l[c..].eq_ignore_ascii_case(" lead"));
    cut.map_or(l.clone(), |c| l[..c].trim().to_owned())
}

/// The architect's model and effort as its file says them (§2.3a): the team's pick, else Opus at
/// high; Fable's effort only when one was picked.
fn architect_of(team: &TeamSpec) -> (&'static str, Option<Effort>) {
    match team.architect {
        Some(ArchitectPick { model: ArchitectModel::Fable, effort }) => ("fable", effort),
        Some(ArchitectPick { model: ArchitectModel::Opus, effort }) => ("opus", Some(effort.unwrap_or(Effort::High))),
        None => ("opus", Some(Effort::High)),
    }
}

/// A role's description (what Claude Code delegates by) for agent `label` in team `team`.
fn role_description(role: CosRole, label: &str, team: &str) -> String {
    match role {
        CosRole::Architect => format!("{label}: the architect of the Kaava team \"{team}\". It writes the spec, the contracts and the ticket briefs, then is done. Use it only for cross-cutting design, real ambiguity or a high blast radius."),
        CosRole::Scout => format!("{label}: a context scout of the Kaava team \"{team}\". It reads the code and writes only the context pack's named sections. Use it before implementers start, or to refresh a stale section."),
        CosRole::TeamLead => format!("{label}: a team lead of the Kaava team \"{team}\". It owns its area's tickets and starts its implementers, one per ticket."),
        CosRole::Implementer => format!("{label}: an implementer of the Kaava team \"{team}\". It implements one ticket, test first, in its own worktree."),
        CosRole::Merger => format!("{label}: the merger of the Kaava team \"{team}\". It merges one named branch at a time into the integration branch."),
        CosRole::ReviewerStandards => format!("{label}: the Standards reviewer of the Kaava team \"{team}\". It reviews the integration branch's diff against the repo's documented standards, at the end."),
        CosRole::ReviewerSpec => format!("{label}: the Spec reviewer of the Kaava team \"{team}\". It reviews the integration branch's diff against the spec and its tickets, at the end."),
    }
}

/// Agent `a`'s role body (§4.3, `fixtures/cos_roles.md`), its placeholders filled from the team;
/// a team lead's implementers by name; its brief tweak last.
fn role_body(a: &Agent, role: CosRole, team: &TeamSpec) -> String {
    let cos = team.cos.as_ref();
    let leeway = role_text(team.leeway.unwrap_or(Leeway::Ask).key()).unwrap_or_default();
    let folder = cos.map_or_else(|| kaava_ipc::cos::DEFAULT_FOLDER.to_owned(), |c| c.folder.clone());
    // The Chief of Staff folder: the goal folder's parent (`<root>/<slug>`, §3.0).
    let root = match cos {
        Some(c) => c.folder.trim_end_matches('/').rsplit_once('/').map_or_else(|| kaava_ipc::cos::DEFAULT_FOLDER.to_owned(), |(r, _)| r.to_owned()),
        None => kaava_ipc::cos::DEFAULT_FOLDER.to_owned(),
    };
    let body = fill(role_text(role.key()).unwrap_or_default(), |k| {
        Some(match k {
            "goal" => format!("the goal in {folder}"),
            "root" => root.clone(),
            "folder" => folder.clone(),
            "integration" => cos.and_then(|c| c.integration.clone()).unwrap_or_else(|| "the lead's branch".into()),
            "name" => a.name.clone(),
            "area" => area_of(&a.label),
            "total" => team.limits.total.to_string(),
            "parallel" => team.limits.parallel.to_string(),
            "n" => cos.and_then(|c| c.heartbeat_min).unwrap_or(HEARTBEAT_MINUTES).to_string(),
            "fixed" => cos.and_then(|c| c.fixed.clone()).unwrap_or_else(|| "main".into()),
            "leeway" => leeway.to_owned(),
            _ => return None,
        })
    });
    let mut t = body;
    t.push('\n');
    if role == CosRole::TeamLead && !a.children.is_empty() {
        let list: Vec<String> = a.children.iter().map(|(n, l)| format!("{n} ({})", line(l))).collect();
        t.push_str(&format!("\nYour implementers: {}. Start each by name, one per ready ticket.\n", list.join(", ")));
    }
    models_text(a, &mut t);
    if let Some(n) = a.notes.map(str::trim).filter(|n| !n.is_empty()) {
        let lines: Vec<String> = n.lines().map(|l| format!("- {}", line(l))).filter(|l| l != "- ").collect();
        t.push_str(&format!("\nAccepted brief tweaks (follow them):\n{}\n", lines.join("\n")));
    }
    t
}

/// A team lead's models section (Part S, §S.1 and §S.2; `fixtures/cos_roles.md`'s `models:`
/// sections): Fixed says to start each agent by name with no model or effort of its own; Smart is
/// the routing brief, its allowlist and its tier agents filled in. Nothing for any other agent.
fn models_text(a: &Agent, t: &mut String) {
    if !a.lead {
        return;
    }
    let text = match &a.smart {
        None => role_text("models: fixed").unwrap_or_default().to_owned(),
        Some((allowed, tiers)) => {
            let tiers: Vec<String> = tiers.iter().map(|(n, m, e)| format!("{n} ({m}, {})", effort_word(Some(*e)).unwrap_or_default())).collect();
            let filled = fill(role_text("models: smart").unwrap_or_default(), |k| match k {
                "allowed" => Some(allowed.join(", ")),
                "tiers" => Some(if tiers.is_empty() { "none (no model of the allowlist has one)".to_owned() } else { tiers.join(", ") }),
                _ => None,
            });
            allowed_tiers(&filled, allowed)
        }
    };
    t.push_str(&format!("\n{text}\n"));
}

/// The routing brief's tiers as `allowed` has them (E2E run 4: the brief named opus when opus
/// wasn't allowed): each kind of task on its tier, else the next allowed one up, else the highest
/// allowed (then at high effort).
fn allowed_tiers(brief: &str, allowed: &[&str]) -> String {
    let rank = |x: &str| SMART_MODELS.iter().position(|s| *s == x).unwrap_or(usize::MAX);
    let mut out = brief.to_owned();
    for (from, was) in [("haiku", "low"), ("sonnet", "medium"), ("opus", "medium to high")] {
        let to = allowed.iter().copied().find(|a| rank(a) >= rank(from)).or_else(|| allowed.last().copied()).unwrap_or(from);
        if to != from {
            let effort = if rank(to) < rank(from) { "high" } else { was };
            out = out.replace(&format!(": {from}, {was}."), &format!(": {to}, {effort}."));
        }
    }
    out
}

/// A Smart lead's allowlist: its own aliases of [`SMART_MODELS`] (cheapest first, once each), or
/// [`SMART_DEFAULT_MODELS`] when it names none.
pub fn allowlist(n: &kaava_ipc::playbooks::TeamNode) -> Vec<&'static str> {
    let mine: Vec<&'static str> = SMART_MODELS.into_iter().filter(|m| n.allowed.iter().any(|a| a.trim().eq_ignore_ascii_case(m))).collect();
    if mine.is_empty() { SMART_DEFAULT_MODELS.to_vec() } else { mine }
}

/// The team's files (see the module docs): the definitions in the tree's order, then `.gitignore`.
/// `isolate`: each runs in a worktree of its own (`isolation: worktree`), as the protection check
/// asks when the team's tabs would share one working tree.
pub fn render(team: &TeamSpec, isolate: bool) -> Vec<Wanted> {
    let mut taken: Vec<String> = Vec::new();
    let mut name_for = |label: &str| -> String {
        let s = slug(label);
        let base = if s.is_empty() { "kaava-agent".to_owned() } else { format!("kaava-{s}") };
        let mut name = base.clone();
        let mut n = 2;
        while taken.contains(&name) {
            name = format!("{base}-{n}");
            n += 1;
        }
        taken.push(name.clone());
        name
    };
    let mut agents: Vec<Agent> = Vec::new();
    for (t, n) in std::iter::once(&team.lead).chain(&team.teams).enumerate() {
        let color = COLORS[t % COLORS.len()];
        // A team lead without a tab is a subagent of the lead: its own file, named before its subagents.
        let own = (t > 0 && !n.tab).then(|| name_for(&n.label));
        let children: Vec<String> = n.subagents.iter().map(|s| name_for(s)).collect();
        // A Smart team lead (Part S): its implementers' files leave the model to its per-call
        // choice (`model: inherit`, no effort), and its tier agents set a model and an effort each.
        // A Chief of Staff team's own lead may be Smart too (E2E run 3: a flat tree has no team
        // lead): it has no file, so its routing brief is in the build prompt the user sends.
        let smart = n.models == Some(LeadModels::Smart) && (own.is_some() || (t == 0 && team.cos.is_some()));
        let mut tiers: Vec<Tier> = Vec::new();
        if smart {
            let allowed = allowlist(n);
            for (m, e) in SMART_TIERS.into_iter().filter(|(m, _)| allowed.contains(m)) {
                tiers.push((name_for(&format!("{} {m} {}", n.label, effort_word(Some(e)).unwrap_or_default())), m, e));
            }
        }
        if let Some(name) = own {
            let s = smart.then(|| (allowlist(n), tiers.clone()));
            agents.push(Agent { name, label: n.label.as_str().into(), parent: &team.lead.label, lead: true, model: n.model.as_deref(), effort: n.effort, color, children: children.iter().cloned().zip(n.subagents.iter().map(String::as_str)).collect(), role: n.role, notes: n.notes.as_deref(), smart: s });
        }
        for (i, name) in children.into_iter().enumerate() {
            // Its own pick first, then the node's defaults for its subagents.
            let p = n.picks.get(i);
            let role = p.and_then(|p| p.role);
            let (model, effort) = if role == Some(CosRole::Architect) {
                // The architect's model is the user's pick (the chip), never its row's.
                let (m, e) = architect_of(team);
                (Some(m), e)
            } else {
                (p.and_then(|p| p.model.as_deref()).or(n.subagent_model.as_deref()), p.and_then(|p| p.effort).or(n.subagent_effort))
            };
            // The main lead's other roles (its scouts, merger, reviewers) keep their own models.
            let inherit = smart && match role {
                Some(CosRole::Architect) => false,
                Some(CosRole::Implementer) => true,
                _ => t > 0,
            };
            let (model, effort) = if inherit { (Some("inherit"), None) } else { (model, effort) };
            agents.push(Agent { name, label: n.subagents[i].as_str().into(), parent: &n.label, lead: false, model, effort, color, children: Vec::new(), role, notes: p.and_then(|p| p.notes.as_deref()), smart: None });
        }
        for (name, m, e) in tiers {
            let label = format!("{} {m} {}", line(&n.label), effort_word(Some(e)).unwrap_or_default());
            agents.push(Agent { name, label: label.into(), parent: &n.label, lead: false, model: Some(m), effort: Some(e), color, children: Vec::new(), role: Some(CosRole::Implementer), notes: None, smart: None });
        }
    }
    let total = team.limits.total;
    let parallel = team.limits.parallel;
    let mut out: Vec<Wanted> = agents
        .iter()
        .map(|a| {
            let (label, parent, team_name) = (line(&a.label), line(a.parent), line(&team.name));
            let description = if let Some(r) = a.role {
                role_description(r, &a.label, &team.name)
            } else if a.lead {
                format!("{}: a team lead in the Kaava team \"{}\", started by {}. Use it for the {} part of the work; it starts its own subagents.", a.label, team.name, a.parent, a.label)
            } else {
                format!("{}: a subagent of {} in the Kaava team \"{}\". Use it for the {} part of {}'s work.", a.label, a.parent, team.name, a.label, a.parent)
            };
            let mut t = String::from("---\n");
            t.push_str(MARKER);
            t.push('\n');
            t.push_str(&format!("name: {}\n", a.name));
            t.push_str(&format!("description: {}\n", yaml_str(&description)));
            if let Some(m) = a.model {
                t.push_str(&format!("model: {}\n", yaml_str(m)));
            }
            if let Some(e) = effort_word(a.effort) {
                t.push_str(&format!("effort: {e}\n"));
            }
            t.push_str(&format!("color: {}\n", a.color));
            if a.role == Some(CosRole::Scout) {
                t.push_str(&format!("tools: {SCOUT_TOOLS}\n"));
            }
            // An implementer always works in its own worktree (§2.3b); the others as the check asks.
            if isolate || a.role == Some(CosRole::Implementer) {
                t.push_str("isolation: worktree\n");
            }
            t.push_str("---\n\n");
            if let Some(r) = a.role {
                t.push_str(&role_body(a, r, team));
                return Wanted { file: format!("{}.md", a.name), agent: Some(a.name.clone()), text: t };
            }
            if a.lead {
                t.push_str(&format!("You are {label}, a team lead in the Kaava team \"{team_name}\", started by {parent} as a subagent.\n\n"));
                if a.children.is_empty() {
                    t.push_str("You have no subagents of your own: do the work yourself.\n");
                } else {
                    let list: Vec<String> = a.children.iter().map(|(n, l)| format!("{n} ({})", line(l))).collect();
                    t.push_str(&format!("Your subagents: {}. Start them by name for their parts of your task, and bring their results together for {parent}.\n", list.join(", ")));
                }
            } else {
                t.push_str(&format!("You are {label}, a subagent in the Kaava team \"{team_name}\". {parent} starts you for the {label} part of its work.\n\n"));
            }
            t.push_str(&format!("- Work only on the task you are given, and report back what you did and what is left.\n- The team's limits: at most {total} agents in all, {parallel} at once.\n"));
            Wanted { file: format!("{}.md", a.name), agent: Some(a.name.clone()), text: t }
        })
        .collect();
    out.push(Wanted { file: GITIGNORE.into(), agent: None, text: GITIGNORE_TEXT.into() });
    out
}

/// What becomes of one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub file: String,
    pub agent: Option<String>,
    pub action: FileAction,
    /// Its bytes when it was read (`None`: there was none).
    pub before: Option<Vec<u8>>,
    /// Its bytes after (`None`: removed).
    pub after: Option<Vec<u8>>,
    pub diff: Vec<DiffLine>,
}

/// The exact change, as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub project: PathBuf,
    /// `<project>\.claude\agents\kaava`.
    pub dir: PathBuf,
    pub changes: Vec<Change>,
    /// Kaava's files already as wanted.
    pub unchanged: Vec<String>,
    /// An undo: the folder goes too if it is left empty.
    pub tidy: bool,
}

/// The folder for the project in folder `project`, checked: an existing absolute folder; its
/// `.claude`, `.claude\agents` and `.claude\agents\kaava` plain folders (or not there yet), never
/// links; not in any of `homes`.
pub fn locate(project: &Path, homes: &[PathBuf]) -> Result<PathBuf, Refused> {
    if !project.is_absolute() || !project.is_dir() {
        return Err((AgentFilesRefusal::NotAFolder, format!("{} isn't a folder", project.display())));
    }
    let claude = project.join(".claude");
    let agents = claude.join("agents");
    let dir = agents.join(AGENT_FILES_DIR);
    for p in [&claude, &agents, &dir] {
        if is_link(p) {
            return Err((AgentFilesRefusal::NotProjectLocal, format!("{} is a link: Kaava writes only in a plain folder in the project", p.display())));
        }
        if p.symlink_metadata().is_ok_and(|m| !m.is_dir()) {
            return Err((AgentFilesRefusal::NotProjectLocal, format!("{} isn't a folder", p.display())));
        }
    }
    let at = fold(&claude);
    for h in homes {
        let h = fold(h);
        if within(&at, &h) || within(&h, &at) {
            return Err((AgentFilesRefusal::NotProjectLocal, format!("{} is Claude's own folder: Kaava never writes there", claude.display())));
        }
    }
    Ok(dir)
}

/// The plain files directly in `dir` (none if it isn't there), by name folded to lower case: their
/// name as spelled and their bytes. A link there is refused when its name is in `names`.
fn files_in(dir: &Path, names: &[String]) -> Result<HashMap<String, (String, Vec<u8>)>, Refused> {
    let mut out = HashMap::new();
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err((AgentFilesRefusal::NotProjectLocal, format!("{} can't be read: {e}", dir.display()))),
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let key = name.to_lowercase();
        let path = e.path();
        if is_link(&path) {
            if names.contains(&key) {
                return Err((AgentFilesRefusal::NotProjectLocal, format!("{} is a link: Kaava leaves it as it is", path.display())));
            }
            continue;
        }
        let Ok(m) = path.symlink_metadata() else { continue };
        if !m.is_file() {
            continue;
        }
        if m.len() > MAX_BYTES {
            // Never one of Kaava's: kept out of the read, so it is foreign if it is named.
            out.insert(key, (name, Vec::new()));
            continue;
        }
        let bytes = fs::read(&path).map_err(|e| (AgentFilesRefusal::NotProjectLocal, format!("{} can't be read: {e}", path.display())))?;
        out.insert(key, (name, bytes));
    }
    Ok(out)
}

/// Whether file `file` with `bytes` is Kaava's: they hash to `known` (the last write Kaava recorded
/// for that name) and, for a definition, it has the marker line.
pub fn ours(file: &str, bytes: &[u8], known: Option<&str>) -> bool {
    known.is_some_and(|k| k == sha(bytes)) && (file.eq_ignore_ascii_case(GITIGNORE) || String::from_utf8_lossy(bytes).lines().any(|l| l.trim_end() == MARKER))
}

/// The `name` in a subagent file's frontmatter (plain or quoted), if it has one.
fn front_name(text: &str) -> Option<String> {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    if lines.next()?.trim_end() != "---" {
        return None;
    }
    for l in lines {
        if l.trim_end() == "---" {
            return None;
        }
        if let Some(v) = l.strip_prefix("name:") {
            return Some(v.trim().trim_matches(['"', '\'']).to_owned());
        }
    }
    None
}

/// The subagent names other files in `agents` (`.claude/agents`, recursively, Kaava's folder
/// aside) give, up to [`MAX_SCANNED`] files of [`MAX_BYTES`] at most; links aren't followed.
fn other_names(agents: &Path, ours_dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut stack = vec![(agents.to_path_buf(), 0usize)];
    let mut seen = 0usize;
    while let Some((d, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            if seen >= MAX_SCANNED || is_link(&p) {
                continue;
            }
            let Ok(m) = p.symlink_metadata() else { continue };
            if m.is_dir() {
                if depth < 8 && fold(&p) != fold(ours_dir) {
                    stack.push((p, depth + 1));
                }
            } else if m.is_file() && m.len() <= MAX_BYTES && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("md")) {
                seen += 1;
                if let Some(n) = fs::read(&p).ok().and_then(|b| front_name(&String::from_utf8_lossy(&b))) {
                    out.push((n, p));
                }
            }
        }
    }
    out
}

/// The file's text, lossy: for a diff only.
fn shown(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The exact change giving the project in folder `project` the files `wanted` (see the module
/// docs). `known`: the hash of the last write Kaava recorded for each file name (lower case).
/// Reads only.
pub fn plan(project: &Path, wanted: &[Wanted], known: &HashMap<String, String>, homes: &[PathBuf]) -> Result<Plan, Refused> {
    let dir = locate(project, homes)?;
    for w in wanted {
        if w.agent.as_deref().is_some_and(|a| !name_ok(a) || format!("{a}.md") != w.file) || (w.agent.is_none() && w.file != GITIGNORE) {
            return Err((AgentFilesRefusal::BadTeam, format!("{} isn't a file Kaava writes", w.file)));
        }
    }
    let names: Vec<String> = wanted.iter().map(|w| w.file.to_lowercase()).collect();
    let mut there = files_in(&dir, &names)?;
    let mut changes = Vec::new();
    let mut unchanged = Vec::new();
    for w in wanted {
        let key = w.file.to_lowercase();
        match there.remove(&key) {
            None => changes.push(Change { file: w.file.clone(), agent: w.agent.clone(), action: FileAction::Create, before: None, after: Some(w.text.as_bytes().to_vec()), diff: diff("", &w.text) }),
            Some((spelled, bytes)) => {
                if !ours(&key, &bytes, known.get(&key).map(String::as_str)) {
                    let path = dir.join(&spelled);
                    return Err(if known.contains_key(&key) {
                        (AgentFilesRefusal::Edited, format!("{} changed since Kaava wrote it: Kaava leaves it as it is (remove it, or put it back, to go on)", path.display()))
                    } else {
                        (AgentFilesRefusal::Foreign, format!("{} is there and Kaava didn't write it: Kaava never overwrites it", path.display()))
                    });
                }
                if bytes == w.text.as_bytes() {
                    unchanged.push(w.file.clone());
                } else {
                    changes.push(Change { file: spelled, agent: w.agent.clone(), action: FileAction::Replace, diff: diff(&shown(&bytes), &w.text), before: Some(bytes), after: Some(w.text.as_bytes().to_vec()) });
                }
            }
        }
    }
    // Kaava's files the team no longer has: removed, only while they are as Kaava wrote them.
    let mut rest: Vec<_> = there.into_iter().collect();
    rest.sort();
    for (key, (spelled, bytes)) in rest {
        let Some(k) = known.get(&key) else { continue };
        if !ours(&key, &bytes, Some(k)) {
            return Err((AgentFilesRefusal::Edited, format!("{} changed since Kaava wrote it, and the team no longer has it: Kaava leaves it as it is (remove it yourself to go on)", dir.join(&spelled).display())));
        }
        let agent = spelled.strip_suffix(".md").map(str::to_owned);
        changes.push(Change { file: spelled, agent, action: FileAction::Remove, diff: diff(&shown(&bytes), ""), before: Some(bytes), after: None });
    }
    // A name another subagent file already has: Claude Code would load only one of them.
    let agents_dir = dir.parent().expect("in .claude/agents");
    for (n, at) in other_names(agents_dir, &dir) {
        if wanted.iter().any(|w| w.agent.as_deref() == Some(n.as_str())) {
            return Err((AgentFilesRefusal::NameTaken, format!("{} already names a subagent {n}: rename that node, or that file's agent", at.display())));
        }
    }
    Ok(Plan { project: project.to_path_buf(), dir, changes, unchanged, tidy: false })
}

/// One file a recorded write changed: its name, its bytes before (`None`: there was none) and the
/// hash of its bytes after (`None`: that write removed it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub file: String,
    pub before: Option<Vec<u8>>,
    pub after_sha: Option<String>,
}

/// The exact change undoing the recorded write `entries` would make: every file back to exactly
/// its bytes from before (removed, where it made it), and only while each is still exactly as
/// that write left it; changed since, even by a byte: refused, all left as they are. Reads only.
pub fn plan_undo(project: &Path, entries: &[Entry], homes: &[PathBuf]) -> Result<Plan, Refused> {
    let dir = locate(project, homes)?;
    let names: Vec<String> = entries.iter().map(|e| e.file.to_lowercase()).collect();
    let mut there = files_in(&dir, &names)?;
    let mut changes = Vec::new();
    for e in entries {
        let key = e.file.to_lowercase();
        let now = there.remove(&key);
        let as_left = match (&now, &e.after_sha) {
            (Some((_, b)), Some(h)) => sha(b) == *h,
            (None, None) => true,
            _ => false,
        };
        if !as_left {
            return Err((AgentFilesRefusal::Stale, format!("{} changed since Kaava's write, so it can't be undone: Kaava leaves every file as it is", dir.join(&e.file).display())));
        }
        let before = now.map(|(_, b)| b);
        if before == e.before {
            continue;
        }
        let action = match (&before, &e.before) {
            (_, None) => FileAction::Remove,
            (None, Some(_)) => FileAction::Create,
            _ => FileAction::Replace,
        };
        let agent = e.file.strip_suffix(".md").map(str::to_owned);
        let diff = diff(&before.as_deref().map(shown).unwrap_or_default(), &e.before.as_deref().map(shown).unwrap_or_default());
        changes.push(Change { file: e.file.clone(), agent, action, before, after: e.before.clone(), diff });
    }
    Ok(Plan { project: project.to_path_buf(), dir, changes, unchanged: Vec::new(), tidy: true })
}

/// Reads file `p` as it is now (`None`: it isn't there).
fn read_now(p: &Path) -> Result<Option<Vec<u8>>, Refused> {
    match p.symlink_metadata() {
        Ok(m) if !m.is_file() || is_link(p) => Err((AgentFilesRefusal::Stale, format!("{} isn't a plain file now: preview again", p.display()))),
        Ok(m) if m.len() > MAX_BYTES => Err((AgentFilesRefusal::Stale, format!("{} changed since it was shown: preview again", p.display()))),
        Ok(_) => fs::read(p).map(Some).map_err(|e| (AgentFilesRefusal::Stale, format!("{} can't be read: {e}", p.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err((AgentFilesRefusal::Stale, format!("{} can't be read: {e}", p.display()))),
    }
}

/// Writes the approved `plan`: only if every file is still exactly as the plan read it (and the
/// folder still passes [`locate`]), and then exactly the plan's bytes, each through a temporary file
/// beside it and a rename. Makes the folder (and `.claude\agents`) if it isn't there. If one write
/// fails, the files already changed are put back as they were. `Ok(false)`: nothing to change.
///
/// `then` runs once every file is as the plan says (also when none changes): the rest of the same
/// Approve (the lead's `effortLevel`, written through its own approved write). If it fails, every
/// file is put back as it was and its refusal is the answer: all or nothing.
pub fn write_files_approved(plan: &Plan, homes: &[PathBuf], then: impl FnOnce() -> Result<(), Refused>) -> Result<bool, Refused> {
    let dir = locate(&plan.project, homes)?;
    if dir != plan.dir {
        return Err((AgentFilesRefusal::Stale, "the folder is not the one shown: preview again".into()));
    }
    for c in &plan.changes {
        if !name_ok_file(&c.file) {
            return Err((AgentFilesRefusal::BadTeam, format!("{} isn't a file Kaava writes", c.file)));
        }
        if read_now(&dir.join(&c.file))? != c.before {
            return Err((AgentFilesRefusal::Stale, format!("{} changed since it was shown: preview again", dir.join(&c.file).display())));
        }
    }
    if plan.changes.is_empty() {
        then()?;
        return Ok(false);
    }
    let failed = |p: &Path, e: io::Error| (AgentFilesRefusal::WriteFailed, format!("{} wasn't written: {e}", p.display()));
    let made = !dir.exists();
    if plan.changes.iter().any(|c| c.after.is_some()) {
        fs::create_dir_all(&dir).map_err(|e| failed(&dir, e))?;
        // Made just now through no link: checked again before a byte goes in.
        locate(&plan.project, homes)?;
    }
    let put = |path: &Path, bytes: Option<&[u8]>| -> io::Result<()> {
        match bytes {
            None => match fs::remove_file(path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            },
            Some(b) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let tmp = path.with_file_name(format!("{name}.kaava-{}.tmp", std::process::id()));
                fs::write(&tmp, b)?;
                // `rename` replaces the file (MoveFileExW with MOVEFILE_REPLACE_EXISTING): never half written.
                fs::rename(&tmp, path).inspect_err(|_| {
                    let _ = fs::remove_file(&tmp);
                })
            }
        }
    };
    for (i, c) in plan.changes.iter().enumerate() {
        let path = dir.join(&c.file);
        if let Err(e) = put(&path, c.after.as_deref()) {
            // Every file already changed back as it was, newest first.
            for done in plan.changes[..i].iter().rev() {
                let _ = put(&dir.join(&done.file), done.before.as_deref());
            }
            return Err(failed(&path, e));
        }
    }
    if let Err(why) = then() {
        // The rest of the Approve wasn't made: every file back as it was, newest first.
        for done in plan.changes.iter().rev() {
            let _ = put(&dir.join(&done.file), done.before.as_deref());
        }
        if made {
            // The folder this write made, empty again (`remove_dir` takes only an empty one).
            let _ = fs::remove_dir(&dir);
        }
        return Err(why);
    }
    if plan.tidy && fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_none()) {
        // An undo that left Kaava's folder empty: the folder only (never `.claude\agents`).
        let _ = fs::remove_dir(&dir);
    }
    Ok(true)
}

/// A file name Kaava writes: its `.gitignore`, or `kaava-<slug>.md`.
fn name_ok_file(file: &str) -> bool {
    file == GITIGNORE || file.strip_suffix(".md").is_some_and(name_ok)
}

#[cfg(test)]
mod tests {
    use kaava_ipc::playbooks::{SubagentPick, TeamLimits, TeamNode};

    use super::*;

    fn node(label: &str, subs: &[&str]) -> TeamNode {
        TeamNode { label: label.into(), model: None, effort: None, subagent_model: None, subagent_effort: None, subagents: subs.iter().map(|s| (*s).to_owned()).collect(), picks: Vec::new(), tab: false, worktree: false, role: None, notes: None, models: None, budget: None, allowed: vec![] }
    }

    fn team() -> TeamSpec {
        let mut lead = node("Lead", &["Researcher"]);
        lead.tab = true;
        lead.subagent_model = Some("opus".into());
        lead.subagent_effort = Some(Effort::Medium);
        let mut backend = node("Backend lead", &["API", "Database"]);
        backend.model = Some("opus".into());
        backend.effort = Some(Effort::High);
        backend.subagent_model = Some("sonnet".into());
        backend.subagent_effort = Some(Effort::Low);
        backend.picks = vec![SubagentPick { model: Some("haiku".into()), effort: Some(Effort::Xhigh), ..Default::default() }];
        TeamSpec { name: "Shop".into(), lead, teams: vec![backend], limits: TeamLimits { total: 8, parallel: 3 }, agent_files: true, architect: None, leeway: None, cos: None }
    }

    fn known_of(p: &Plan) -> HashMap<String, String> {
        p.changes.iter().filter_map(|c| c.after.as_ref().map(|a| (c.file.to_lowercase(), sha(a)))).collect()
    }

    /// A YAML double-quoted scalar, parsed back by the rules it was written by (the test's own
    /// small reader): what a YAML reader would read.
    fn unquote(s: &str) -> String {
        let inner = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')).expect("quoted");
        let mut out = String::new();
        let mut it = inner.chars();
        while let Some(c) = it.next() {
            assert_ne!(c, '"', "an unescaped quote ends the scalar early: {s}");
            assert!(!c.is_control(), "a raw control character: {s:?}");
            if c != '\\' {
                out.push(c);
                continue;
            }
            match it.next().unwrap() {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'N' => out.push('\u{85}'),
                'L' => out.push('\u{2028}'),
                'P' => out.push('\u{2029}'),
                'x' => out.push(char::from_u32(u32::from_str_radix(&it.by_ref().take(2).collect::<String>(), 16).unwrap()).unwrap()),
                'u' => out.push(char::from_u32(u32::from_str_radix(&it.by_ref().take(4).collect::<String>(), 16).unwrap()).unwrap()),
                other => panic!("unknown escape \\{other}"),
            }
        }
        out
    }

    #[test]
    fn a_label_with_colons_quotes_and_newlines_is_text_in_one_quoted_scalar() {
        for s in ["API: v2", "say \"hi\"", "two\nlines", "back\\slash", "tab\there", "# not a comment", "- not a list", "key: value\n---\nname: evil", "bell\u{7}", "nel\u{85}ls\u{2028}", "émoji ✓ 日本"] {
            let q = yaml_str(s);
            assert!(!q.contains('\n') && !q.contains('\r'), "one line: {q:?}");
            assert_eq!(unquote(&q), s, "round trip of {s:?}");
        }
        assert_eq!(yaml_str("a\"b\\c\nd"), r#""a\"b\\c\nd""#);
        // In a rendered file: the frontmatter keeps its shape whatever the label says.
        let mut t = team();
        t.teams[0].subagents[1] = "DB: \"main\"\n---\nmodel: evil".into();
        t.name = "Shop: v2 \"beta\"".into();
        let files = render(&t, false);
        let db = files.iter().find(|w| w.agent.as_deref() == Some("kaava-db-main-model-evil")).unwrap_or_else(|| panic!("{:?}", files.iter().map(|w| &w.file).collect::<Vec<_>>()));
        let front: Vec<&str> = db.text.lines().skip(1).take_while(|l| *l != "---").collect();
        assert_eq!(front.iter().map(|l| l.split(':').next().unwrap()).collect::<Vec<_>>(), ["# kaava-agent-file", "name", "description", "model", "effort", "color"], "{front:?}");
        let desc = front[2].strip_prefix("description: ").unwrap();
        assert!(unquote(desc).starts_with("DB: \"main\"\n---\nmodel: evil: a subagent of Backend lead in the Kaava team \"Shop: v2 \"beta\"\""), "{}", unquote(desc));
        assert_eq!(front[3], "model: \"sonnet\"", "the team's model, not the label's");
        assert_eq!(db.text.matches("\n---\n").count(), 1, "the body never closes the frontmatter again: {}", db.text);
        assert!(db.text.contains("You are DB: \"main\" --- model: evil, a subagent"), "the body has the label on one line: {}", db.text);
    }

    #[test]
    fn a_name_is_kaava_and_a_slug_unique_in_the_team_and_never_a_colon_or_a_leading_dash() {
        assert_eq!(slug("Fix the  Lint!"), "fix-the-lint");
        assert_eq!(slug("--API: v2--"), "api-v2");
        assert_eq!(slug("日本"), "");
        assert_eq!(slug(&"a".repeat(60)), "a".repeat(SLUG_MAX));
        for ok in ["kaava-api", "kaava-a-2", "kaava-agent"] {
            assert!(name_ok(ok), "{ok}");
        }
        for bad in ["kaava-", "api", "-kaava-x", "kaava-a:b", "kaava-API", "kaava-a b", &format!("kaava-{}", "a".repeat(260))] {
            assert!(!name_ok(bad), "{bad}");
        }
        let mut t = team();
        t.lead.subagents = vec!["API".into(), "api".into(), "日本".into(), "".into(), "A.P.I".into()];
        let names: Vec<String> = render(&t, false).into_iter().filter_map(|w| w.agent).collect();
        assert_eq!(names, ["kaava-api", "kaava-api-2", "kaava-agent", "kaava-agent-2", "kaava-a-p-i", "kaava-backend-lead", "kaava-api-3", "kaava-database"]);
        assert!(names.iter().all(|n| name_ok(n)));
    }

    #[test]
    fn each_node_claude_starts_is_a_file_with_its_own_model_effort_and_its_teams_colour() {
        let files = render(&team(), true);
        let by = |n: &str| files.iter().find(|w| w.agent.as_deref() == Some(n)).unwrap_or_else(|| panic!("{n}")).text.clone();
        // The lead's subagent: the lead's subagent defaults; the lead itself has no file (it is a tab).
        let r = by("kaava-researcher");
        assert!(r.starts_with("---\n# kaava-agent-file: v1"), "the marker first, after ---: {r}");
        assert!(r.contains("\nmodel: \"opus\"\neffort: medium\ncolor: blue\nisolation: worktree\n---\n"), "{r}");
        // A team lead without a tab: a file of its own, its own model and effort, its subagents named.
        let b = by("kaava-backend-lead");
        assert!(b.contains("\nmodel: \"opus\"\neffort: high\ncolor: green\n"), "{b}");
        assert!(b.contains("Your subagents: kaava-api (API), kaava-database (Database)."), "{b}");
        // Its first subagent's own pick wins; the second takes the team's.
        assert!(by("kaava-api").contains("\nmodel: \"haiku\"\neffort: xhigh\ncolor: green\n"));
        assert!(by("kaava-database").contains("\nmodel: \"sonnet\"\neffort: low\ncolor: green\n"));
        assert!(files.iter().all(|w| w.agent.is_none() || w.text.contains("The team's limits: at most 8 agents in all, 3 at once.")));
        // The folder's ignore file, last; no isolation without the check's word.
        assert_eq!(files.last().unwrap(), &Wanted { file: ".gitignore".into(), agent: None, text: GITIGNORE_TEXT.into() });
        assert!(!render(&team(), false).iter().any(|w| w.text.contains("isolation")));
        // A team lead with a tab of its own is no subagent: no file; its subagents are.
        let mut t = team();
        t.teams[0].tab = true;
        let names: Vec<String> = render(&t, false).into_iter().filter_map(|w| w.agent).collect();
        assert_eq!(names, ["kaava-researcher", "kaava-api", "kaava-database"]);
        // No model anywhere: no model line (Claude's own choice, CLAUDE_CODE_SUBAGENT_MODEL).
        let mut t = team();
        t.lead.subagent_model = None;
        assert!(!render(&t, false)[0].text.contains("model:"));
    }

    fn project() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn dir(p: &Path) -> PathBuf {
        p.join(".claude").join("agents").join("kaava")
    }

    /// Approved and written, as the coordinator records it: the plan's hashes become `known`.
    fn approve(p: &Path, wanted: &[Wanted], known: &mut HashMap<String, String>) -> Plan {
        let plan = plan(p, wanted, known, &[]).unwrap();
        assert!(write_files_approved(&plan, &[], || Ok(())).unwrap() || plan.changes.is_empty());
        for c in &plan.changes {
            match &c.after {
                Some(a) => known.insert(c.file.to_lowercase(), sha(a)),
                None => known.remove(&c.file.to_lowercase()),
            };
        }
        plan
    }

    #[test]
    fn nothing_is_written_until_the_plan_is_approved_and_then_exactly_its_bytes() {
        let p = project();
        let wanted = render(&team(), false);
        let plan = plan(p.path(), &wanted, &HashMap::new(), &[]).unwrap();
        assert!(!p.path().join(".claude").exists(), "a plan writes nothing");
        assert_eq!(plan.changes.len(), wanted.len());
        assert!(plan.changes.iter().all(|c| c.action == FileAction::Create && c.diff.iter().all(|l| l.op == "+")));
        assert!(write_files_approved(&plan, &[], || Ok(())).unwrap());
        for w in &wanted {
            assert_eq!(fs::read(dir(p.path()).join(&w.file)).unwrap(), w.text.as_bytes(), "{}", w.file);
        }
        let mut names: Vec<_> = fs::read_dir(dir(p.path())).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names.len(), wanted.len(), "no temporary file left: {names:?}");
        // The same plan again: the files are no longer as it read them.
        assert_eq!(write_files_approved(&plan, &[], || Ok(())).unwrap_err().0, AgentFilesRefusal::Stale);
        // Unchanged since: nothing to do.
        let again = super::plan(p.path(), &wanted, &known_of(&plan), &[]).unwrap();
        assert!(again.changes.is_empty() && again.unchanged.len() == wanted.len());
        assert!(!write_files_approved(&again, &[], || Ok(())).unwrap());
    }

    /// The rest of the Approve (`then`) runs after the files, also when none changes; when it
    /// fails, every file is back as it was (the folder it made gone too) and its refusal answers.
    #[test]
    fn when_the_rest_of_the_approve_fails_every_file_goes_back() {
        let p = project();
        let wanted = render(&team(), false);
        let first = plan(p.path(), &wanted, &HashMap::new(), &[]).unwrap();
        let no = || Err((AgentFilesRefusal::Stale, "the settings file changed".to_owned()));
        assert_eq!(write_files_approved(&first, &[], no).unwrap_err().1, "the settings file changed");
        assert!(!dir(p.path()).exists(), "the folder it made is gone again");
        let mut ran = false;
        assert!(write_files_approved(&first, &[], || {
            ran = dir(p.path()).join(&wanted[0].file).exists();
            Ok(())
        })
        .unwrap());
        assert!(ran, "after the files are written");
        // A replacement and a removal, then a refusal: both back byte for byte.
        let mut t = team();
        t.lead.subagents = vec!["Writer".into()];
        let next = plan(p.path(), &render(&t, true), &known_of(&first), &[]).unwrap();
        assert!(next.changes.iter().any(|c| c.action == FileAction::Remove) && next.changes.iter().any(|c| c.action == FileAction::Replace));
        assert!(write_files_approved(&next, &[], no).is_err());
        for w in &wanted {
            assert_eq!(fs::read(dir(p.path()).join(&w.file)).unwrap(), w.text.as_bytes(), "{} back", w.file);
        }
        assert!(!dir(p.path()).join("kaava-writer.md").exists());
        // Nothing to change: `then` still runs, and its refusal answers.
        let same = plan(p.path(), &wanted, &known_of(&first), &[]).unwrap();
        assert!(same.changes.is_empty());
        let mut ran = false;
        assert!(!write_files_approved(&same, &[], || {
            ran = true;
            Ok(())
        })
        .unwrap());
        assert!(ran);
        assert!(write_files_approved(&same, &[], no).is_err());
    }

    #[test]
    fn a_file_kaava_didnt_write_is_never_overwritten_or_removed() {
        let p = project();
        let d = dir(p.path());
        fs::create_dir_all(&d).unwrap();
        // The user's own file at one of the team's names, even with the marker (copied from Kaava's).
        let mine = format!("---\n{MARKER}\nname: kaava-api\ndescription: mine\n---\nmine\n");
        fs::write(d.join("kaava-api.md"), &mine).unwrap();
        let wanted = render(&team(), false);
        let (reason, message) = plan(p.path(), &wanted, &HashMap::new(), &[]).unwrap_err();
        assert_eq!(reason, AgentFilesRefusal::Foreign, "{message}");
        assert!(message.contains("kaava-api.md") && message.contains("never overwrites"), "{message}");
        // Its hash recorded, but no marker line: not Kaava's either.
        let no_marker = "---\nname: kaava-api\n---\n";
        fs::write(d.join("kaava-api.md"), no_marker).unwrap();
        let known: HashMap<String, String> = [("kaava-api.md".to_owned(), sha(no_marker.as_bytes()))].into();
        assert_eq!(plan(p.path(), &wanted, &known, &[]).unwrap_err().0, AgentFilesRefusal::Edited);
        // A file of another name in the folder: left as it is, through a whole write.
        fs::remove_file(d.join("kaava-api.md")).unwrap();
        fs::write(d.join("notes.md"), "mine").unwrap();
        fs::write(d.join("kaava-old.md"), &mine).unwrap();
        let mut known = HashMap::new();
        let first = approve(p.path(), &wanted, &mut known);
        assert!(first.changes.iter().all(|c| c.action == FileAction::Create));
        assert_eq!(fs::read_to_string(d.join("notes.md")).unwrap(), "mine");
        assert_eq!(fs::read_to_string(d.join("kaava-old.md")).unwrap(), mine, "not Kaava's: not removed though the team doesn't have it");
        // Kaava's file edited since: never replaced, never removed.
        fs::write(d.join("kaava-api.md"), "edited").unwrap();
        assert_eq!(plan(p.path(), &wanted, &known, &[]).unwrap_err().0, AgentFilesRefusal::Edited);
        let mut fewer = team();
        fewer.teams[0].subagents.clear();
        fewer.teams[0].picks.clear();
        assert_eq!(plan(p.path(), &render(&fewer, false), &known, &[]).unwrap_err().0, AgentFilesRefusal::Edited);
        assert_eq!(fs::read_to_string(d.join("kaava-api.md")).unwrap(), "edited");
        // Changed between the preview and the approval: refused, theirs kept.
        fs::write(d.join("kaava-api.md"), &wanted.iter().find(|w| w.file == "kaava-api.md").unwrap().text).unwrap();
        let mut t = team();
        t.teams[0].picks.clear();
        let shown = plan(p.path(), &render(&t, false), &known, &[]).unwrap();
        fs::write(d.join("kaava-api.md"), "theirs").unwrap();
        assert_eq!(write_files_approved(&shown, &[], || Ok(())).unwrap_err().0, AgentFilesRefusal::Stale);
        assert_eq!(fs::read_to_string(d.join("kaava-api.md")).unwrap(), "theirs");
    }

    #[test]
    fn kaavas_own_files_are_replaced_and_those_the_team_lost_removed() {
        let p = project();
        let d = dir(p.path());
        let mut known = HashMap::new();
        approve(p.path(), &render(&team(), false), &mut known);
        let mut t = team();
        t.teams[0].subagents = vec!["API".into()];
        t.teams[0].picks = vec![SubagentPick { model: Some("opus".into()), effort: None, ..Default::default() }];
        let plan = approve(p.path(), &render(&t, false), &mut known);
        let acts: Vec<(String, FileAction)> = plan.changes.iter().map(|c| (c.file.clone(), c.action)).collect();
        assert_eq!(acts, [("kaava-backend-lead.md".into(), FileAction::Replace), ("kaava-api.md".into(), FileAction::Replace), ("kaava-database.md".into(), FileAction::Remove)]);
        assert!(plan.changes[1].diff.iter().any(|l| l.op == "-" && l.text == "model: \"haiku\"") && plan.changes[1].diff.iter().any(|l| l.op == "+" && l.text == "model: \"opus\""), "{:?}", plan.changes[1].diff);
        assert!(!d.join("kaava-database.md").exists());
        assert!(fs::read_to_string(d.join("kaava-api.md")).unwrap().contains("model: \"opus\""));
    }

    #[test]
    fn a_name_another_subagent_file_has_is_refused() {
        let p = project();
        let other = p.path().join(".claude").join("agents").join("mine");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("api.md"), "---\nname: \"kaava-api\"\ndescription: x\n---\n").unwrap();
        let (reason, message) = plan(p.path(), &render(&team(), false), &HashMap::new(), &[]).unwrap_err();
        assert_eq!(reason, AgentFilesRefusal::NameTaken, "{message}");
        assert!(message.contains("api.md"), "{message}");
        fs::write(other.join("api.md"), "---\nname: my-api\n---\nname: kaava-api in the body\n").unwrap();
        assert!(plan(p.path(), &render(&team(), false), &HashMap::new(), &[]).is_ok());
    }

    #[test]
    fn an_undo_puts_back_exactly_the_files_from_before_and_only_while_they_are_as_left() {
        let p = project();
        let d = dir(p.path());
        let mut known = HashMap::new();
        let first = approve(p.path(), &render(&team(), false), &mut known);
        let entries = |plan: &Plan| -> Vec<Entry> { plan.changes.iter().map(|c| Entry { file: c.file.clone(), before: c.before.clone(), after_sha: c.after.as_deref().map(sha) }).collect() };
        let before_second: Vec<(String, Vec<u8>)> = fs::read_dir(&d).unwrap().map(|e| e.unwrap()).map(|e| (e.file_name().into_string().unwrap(), fs::read(e.path()).unwrap())).collect();
        let mut t = team();
        t.lead.subagents.push("Writer".into());
        t.teams[0].subagents.pop();
        let second = approve(p.path(), &render(&t, false), &mut known);
        // Undo the second: every file exactly as it was, the one it removed back, the one it made gone.
        let undo = plan_undo(p.path(), &entries(&second), &[]).unwrap();
        assert!(d.join("kaava-writer.md").exists(), "a plan writes nothing");
        assert!(write_files_approved(&undo, &[], || Ok(())).unwrap());
        let mut now: Vec<(String, Vec<u8>)> = fs::read_dir(&d).unwrap().map(|e| e.unwrap()).map(|e| (e.file_name().into_string().unwrap(), fs::read(e.path()).unwrap())).collect();
        let mut was = before_second.clone();
        now.sort();
        was.sort();
        assert_eq!(now, was, "exactly the files and bytes from before");
        // Changed since, by one byte: refused, all left as they are.
        let undo_first = entries(&first);
        let api = d.join("kaava-api.md");
        let mut bytes = fs::read(&api).unwrap();
        bytes.push(b' ');
        fs::write(&api, &bytes).unwrap();
        assert_eq!(plan_undo(p.path(), &undo_first, &[]).unwrap_err().0, AgentFilesRefusal::Stale);
        assert!(d.join("kaava-researcher.md").exists());
        // As left: the undo of the write that made the folder removes every file, and the folder.
        bytes.pop();
        fs::write(&api, &bytes).unwrap();
        let undo = plan_undo(p.path(), &undo_first, &[]).unwrap();
        assert!(undo.changes.iter().all(|c| c.action == FileAction::Remove));
        assert!(write_files_approved(&undo, &[], || Ok(())).unwrap());
        assert!(!d.exists(), "Kaava's folder goes when an undo empties it");
        assert!(p.path().join(".claude").join("agents").is_dir(), "never .claude\\agents");
    }

    #[test]
    fn never_in_claudes_own_folder_never_through_a_link_and_never_a_name_outside_the_folder() {
        let home = project();
        let claude = home.path().join(".claude");
        fs::create_dir_all(&claude).unwrap();
        let (reason, _) = plan(home.path(), &render(&team(), false), &HashMap::new(), std::slice::from_ref(&claude)).unwrap_err();
        assert_eq!(reason, AgentFilesRefusal::NotProjectLocal);
        // An approved plan, then the folder is Claude's: refused when written.
        let p = project();
        let ok = plan(p.path(), &render(&team(), false), &HashMap::new(), &[]).unwrap();
        assert_eq!(write_files_approved(&ok, &[p.path().join(".claude")], || Ok(())).unwrap_err().0, AgentFilesRefusal::NotProjectLocal);
        assert!(!p.path().join(".claude").exists());
        // `.claude\agents` a junction elsewhere: a link, refused.
        let linked = project();
        let elsewhere = project();
        fs::create_dir_all(linked.path().join(".claude")).unwrap();
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(linked.path().join(".claude").join("agents")).arg(elsewhere.path()).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let r = plan(linked.path(), &render(&team(), false), &HashMap::new(), &[]);
        let _ = fs::remove_dir(linked.path().join(".claude").join("agents"));
        assert_eq!(r.unwrap_err().0, AgentFilesRefusal::NotProjectLocal);
        assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0, "nothing written through it");
        // A plan naming a file Kaava doesn't write (a path out of the folder): refused, read or write.
        let bad = [Wanted { file: r"..\..\settings.json".into(), agent: None, text: "{}".into() }];
        assert_eq!(plan(p.path(), &bad, &HashMap::new(), &[]).unwrap_err().0, AgentFilesRefusal::BadTeam);
        let mut forged = ok.clone();
        forged.changes[0].file = r"..\x.md".into();
        assert_eq!(write_files_approved(&forged, &[], || Ok(())).unwrap_err().0, AgentFilesRefusal::BadTeam);
        assert!(!p.path().join(".claude").exists());
    }

    // ---- The Chief of Staff's roles (docs/plans/2026-11-28-chief-of-staff-teams.md, §4; CS-B3, CS-B6) ----

    fn role(r: CosRole, model: Option<&str>, effort: Option<Effort>) -> SubagentPick {
        SubagentPick { model: model.map(str::to_owned), effort, role: Some(r), notes: None }
    }

    /// A shaped team (§2.3b): the lead's architect, scout, merger and reviewers; one team lead with
    /// two implementers.
    fn cos_team() -> TeamSpec {
        let mut lead = node("Chief of Staff", &["Architect", "Scout 1", "Merger", "Reviewer standards", "Reviewer spec"]);
        lead.tab = true;
        lead.subagent_model = Some("opus".into());
        lead.subagent_effort = Some(Effort::Medium);
        lead.picks = vec![role(CosRole::Architect, Some("haiku"), Some(Effort::Low)), role(CosRole::Scout, Some("sonnet"), Some(Effort::Low)), role(CosRole::Merger, Some("opus"), Some(Effort::Low)), role(CosRole::ReviewerStandards, None, None), role(CosRole::ReviewerSpec, None, None)];
        let mut sup = node("Supervisor lead", &["supervisor impl 1", "supervisor impl 2"]);
        sup.model = Some("opus".into());
        sup.effort = Some(Effort::High);
        sup.subagent_model = Some("opus".into());
        sup.subagent_effort = Some(Effort::Medium);
        sup.role = Some(CosRole::TeamLead);
        sup.picks = vec![role(CosRole::Implementer, None, None), role(CosRole::Implementer, None, None)];
        let cos = kaava_ipc::cos::CosTeam { folder: "docs/cos/offline-reading".into(), integration: Some("worktree-kaava-cos-offline-reading".into()), heartbeat_min: Some(15), fixed: None };
        TeamSpec { name: "Chief of Staff · offline-reading".into(), lead, teams: vec![sup], limits: TeamLimits { total: 12, parallel: 4 }, agent_files: true, architect: None, leeway: Some(Leeway::Plan), cos: Some(cos) }
    }

    fn file_of(files: &[Wanted], name: &str) -> String {
        files.iter().find(|w| w.agent.as_deref() == Some(name)).unwrap_or_else(|| panic!("{name} in {:?}", files.iter().map(|w| &w.file).collect::<Vec<_>>())).text.clone()
    }

    fn front(text: &str) -> Vec<&str> {
        text.lines().skip(1).take_while(|l| *l != "---").collect()
    }

    fn body(text: &str) -> &str {
        text.split_once("\n---\n").expect("a body after the frontmatter").1
    }

    /// The architect's file says the user's pick (Opus at high by default, xhigh or max as raised,
    /// or Fable), never its row's own model: CS-B5's "the architect model not written".
    #[test]
    fn the_architects_model_is_the_users_pick_never_its_rows() {
        let mut t = cos_team();
        let a = file_of(&render(&t, false), "kaava-architect");
        assert!(front(&a).contains(&"model: \"opus\"") && front(&a).contains(&"effort: high"), "{a}");
        assert!(!a.contains("haiku") && !a.contains("effort: low"), "the row's own pick is never written: {a}");
        t.architect = Some(ArchitectPick { model: ArchitectModel::Opus, effort: Some(Effort::Max) });
        let a = file_of(&render(&t, false), "kaava-architect");
        assert!(front(&a).contains(&"model: \"opus\"") && front(&a).contains(&"effort: max"), "{a}");
        t.architect = Some(ArchitectPick { model: ArchitectModel::Fable, effort: None });
        let a = file_of(&render(&t, false), "kaava-architect");
        assert!(front(&a).contains(&"model: \"fable\""), "{a}");
        assert!(!front(&a).iter().any(|l| l.starts_with("effort:")), "Fable has an effort only when one was picked: {a}");
        assert!(body(&a).contains("docs/cos/offline-reading/spec.md") && body(&a).contains("contracts.md"), "{a}");
    }

    /// A scout gets exactly the read-only tools and Write (CS-B5's "a scout with Edit"); an
    /// implementer always its own worktree, even when the check found no shared tree (CS-B5's "a
    /// shaped implementer without a worktree"); nobody else gets a tool list.
    #[test]
    fn a_scout_reads_and_an_implementer_works_in_its_own_worktree() {
        let files = render(&cos_team(), false);
        let s = file_of(&files, "kaava-scout-1");
        let tools: Vec<&str> = front(&s).into_iter().filter(|l| l.starts_with("tools:")).collect();
        assert_eq!(tools, ["tools: Read, Grep, Glob, Write"], "{s}");
        for bad in ["Edit", "Bash", "MultiEdit", "NotebookEdit"] {
            assert!(!tools[0].contains(bad), "{bad}");
        }
        assert!(body(&s).contains("only under docs/cos/context/"), "{s}");
        for name in ["kaava-supervisor-impl-1", "kaava-supervisor-impl-2"] {
            let i = file_of(&files, name);
            assert!(front(&i).contains(&"isolation: worktree"), "{i}");
            assert!(body(&i).contains("(worktree-kaava-cos-offline-reading)"), "the integration branch filled in: {i}");
        }
        for name in ["kaava-architect", "kaava-merger", "kaava-reviewer-standards", "kaava-reviewer-spec", "kaava-supervisor-lead"] {
            let f = file_of(&files, name);
            assert!(!front(&f).iter().any(|l| l.starts_with("tools:") || l.starts_with("isolation:")), "{name}: {f}");
        }
    }

    /// A project's own Chief of Staff folder (not `docs/cos`) is the one every role body names.
    #[test]
    fn a_projects_own_folder_reaches_every_role_body() {
        let mut t = cos_team();
        t.cos.as_mut().unwrap().folder = "notes/chief/offline-reading".into();
        let files = render(&t, false);
        let (scout, architect) = (file_of(&files, "kaava-scout-1"), file_of(&files, "kaava-architect"));
        assert!(body(&scout).contains("only under notes/chief/context/"), "{scout}");
        assert!(body(&architect).contains("notes/chief/log/index.md"), "{architect}");
        for f in &files {
            assert!(!f.text.contains("docs/cos"), "{}: names the default folder: {}", f.file, f.text);
        }
    }

    /// Each role's body is its fixture text with every placeholder filled (none left), at most
    /// 2 000 characters, naming no command; a team lead names its implementers.
    #[test]
    fn every_role_body_is_the_fixtures_text_filled_in() {
        let files = render(&cos_team(), false);
        let known = ["{goal}", "{root}", "{folder}", "{integration}", "{name}", "{area}", "{total}", "{parallel}", "{n}", "{fixed}", "{leeway}"];
        for (name, role) in [("kaava-architect", CosRole::Architect), ("kaava-scout-1", CosRole::Scout), ("kaava-merger", CosRole::Merger), ("kaava-reviewer-standards", CosRole::ReviewerStandards), ("kaava-reviewer-spec", CosRole::ReviewerSpec), ("kaava-supervisor-lead", CosRole::TeamLead), ("kaava-supervisor-impl-1", CosRole::Implementer)] {
            let b = body(&file_of(&files, name)).trim().to_owned();
            assert!(known.iter().all(|k| !b.contains(k)), "{name}: a placeholder left: {b}");
            assert!(b.chars().count() <= kaava_ipc::cos::MAX_ROLE_BODY, "{name}: {} characters", b.chars().count());
            assert!(!b.contains("/model") && !b.contains("/effort"), "{name}");
            // The fixture's first line, filled in, starts the body.
            let first = role_text(role.key()).unwrap().lines().next().unwrap();
            let head = first.split('{').next().unwrap();
            assert!(b.starts_with(head), "{name}: {b}");
        }
        let lead = body(&file_of(&files, "kaava-supervisor-lead")).trim().to_owned();
        assert!(lead.starts_with("You are the team lead for the Supervisor area, kaava-supervisor-lead."), "{lead}");
        assert!(lead.contains("docs/cos/offline-reading/reports/kaava-supervisor-lead.jsonl") && lead.contains("every 15 minutes") && lead.contains("within 12 agents out and 4 at once"), "{lead}");
        assert!(lead.contains("Your implementers: kaava-supervisor-impl-1 (supervisor impl 1), kaava-supervisor-impl-2 (supervisor impl 2)."), "{lead}");
        let rv = body(&file_of(&files, "kaava-reviewer-spec")).to_owned();
        assert!(rv.contains("git diff main...HEAD") && rv.contains("docs/cos/offline-reading/reviews/spec.md"), "{rv}");
        // The goal's own words are never in a file Kaava writes (CS12): only its folder.
        assert!(!files.iter().any(|w| w.text.contains("{goal}")));
    }

    /// CS13: each leeway level renders exactly its own section into the architect's and each team
    /// lead's body, and only theirs; no level set reads as Ask (a project's first run).
    #[test]
    fn each_leeway_level_is_written_into_the_briefs_that_decide() {
        let mut t = cos_team();
        for (level, key) in [(Some(Leeway::Ask), "leeway: ask"), (Some(Leeway::Plan), "leeway: plan"), (Some(Leeway::Goal), "leeway: goal"), (None, "leeway: ask")] {
            t.leeway = level;
            let files = render(&t, false);
            let want = role_text(key).unwrap();
            for name in ["kaava-architect", "kaava-supervisor-lead"] {
                let b = file_of(&files, name);
                assert!(b.contains(want), "{name} at {level:?}: {b}");
                for other in ["leeway: ask", "leeway: plan", "leeway: goal"].into_iter().filter(|k| *k != key) {
                    assert!(!b.contains(role_text(other).unwrap()), "{name} at {level:?} also says {other}");
                }
            }
            for name in ["kaava-scout-1", "kaava-merger", "kaava-supervisor-impl-1"] {
                assert!(!file_of(&files, name).contains("Leeway is"), "{name}: no level of its own");
            }
        }
    }

    /// An accepted brief tweak is its role body's addendum, one line each, after the body; a node
    /// or subagent without a role keeps today's generic body.
    #[test]
    fn a_brief_tweak_is_an_addendum_and_no_role_keeps_the_generic_body() {
        let mut t = cos_team();
        t.teams[0].picks[0].notes = Some("Run the crate's tests, not the workspace's.\nKeep commits small.".into());
        let i = file_of(&render(&t, false), "kaava-supervisor-impl-1");
        assert!(i.ends_with("\nAccepted brief tweaks (follow them):\n- Run the crate's tests, not the workspace's.\n- Keep commits small.\n"), "{i}");
        assert!(!file_of(&render(&t, false), "kaava-supervisor-impl-2").contains("Accepted brief tweaks"));
        t.teams[0].picks[1].role = None;
        let plain = file_of(&render(&t, false), "kaava-supervisor-impl-2");
        assert!(plain.contains("You are supervisor impl 2, a subagent in the Kaava team"), "{plain}");
        assert!(!front(&plain).contains(&"isolation: worktree"), "a subagent with no role: as the check asks");
    }

    fn smart_team(allowed: &[&str]) -> TeamSpec {
        let mut t = cos_team();
        t.teams[0].models = Some(LeadModels::Smart);
        t.teams[0].allowed = allowed.iter().map(|s| (*s).to_owned()).collect();
        t.teams[0].picks[0].model = Some("opus".into());
        t.teams[0].picks[0].effort = Some(Effort::High);
        t
    }

    /// Part S, §S.1-§S.2 (SM4): a Smart team lead's file carries the routing brief with its
    /// allowlist and its tier agents; its implementers leave the model to its per-call choice
    /// (`model: inherit`, no effort, whatever their row said); each tier agent sets its model and
    /// effort in its file (the file's effort is applied: recorded 2026-11-28), only for an allowed
    /// model, in its own worktree. Nothing names the effort variable or a settings key.
    #[test]
    fn a_smart_lead_gets_the_routing_brief_inherit_implementers_and_its_tiers() {
        let files = render(&smart_team(&["haiku", "sonnet"]), false);
        let lead = file_of(&files, "kaava-supervisor-lead");
        let want = role_text("models: smart").unwrap().split("{allowed}").next().unwrap();
        assert!(lead.contains(want), "{lead}");
        assert!(lead.contains("Use only these models: haiku, sonnet."), "{lead}");
        // E2E run 4: only allowed tiers are named; an ambiguous ticket goes to the highest allowed.
        assert!(!lead.contains(": opus,") && lead.contains("a failing test you don't understand: sonnet, high."), "{lead}");
        let up = render(&smart_team(&["sonnet", "opus"]), false);
        let up = file_of(&up, "kaava-supervisor-lead");
        assert!(up.contains("summarising: sonnet, low.") && up.contains("understand: opus, medium to high.") && !up.contains(": haiku,"), "{up}");
        assert!(lead.contains("kaava-supervisor-lead-haiku-low (haiku, low), kaava-supervisor-lead-sonnet-medium (sonnet, medium)."), "{lead}");
        assert!(!lead.contains(role_text("models: fixed").unwrap()), "Smart is not also Fixed");
        for name in ["kaava-supervisor-impl-1", "kaava-supervisor-impl-2"] {
            let f = file_of(&files, name);
            let fr = front(&f);
            assert!(fr.contains(&"model: \"inherit\"") && !fr.iter().any(|l| l.starts_with("effort:")), "{name}: {f}");
            assert!(fr.contains(&"isolation: worktree"), "{name}");
        }
        let haiku = file_of(&files, "kaava-supervisor-lead-haiku-low");
        assert!(front(&haiku).contains(&"model: \"haiku\"") && front(&haiku).contains(&"effort: low") && front(&haiku).contains(&"isolation: worktree"), "{haiku}");
        assert!(body(&haiku).trim_start().starts_with(role_text("implementer").unwrap().lines().next().unwrap()), "a tier is an implementer: {haiku}");
        assert!(front(&file_of(&files, "kaava-supervisor-lead-sonnet-medium")).contains(&"effort: medium"));
        assert!(!files.iter().any(|w| w.file.contains("opus")), "opus is not allowed: no opus tier");
        for f in &files {
            for never in ["CLAUDE_CODE_EFFORT_LEVEL", "availableModels", "deniedModels"] {
                assert!(!f.text.contains(never), "{}: names {never}", f.file);
            }
        }
        // The default allowlist: haiku, sonnet, opus; Fable only when picked.
        let files = render(&smart_team(&[]), false);
        assert!(file_of(&files, "kaava-supervisor-lead").contains("Use only these models: haiku, sonnet, opus."));
        assert_eq!(files.iter().filter(|w| w.file.starts_with("kaava-supervisor-lead-")).count(), 4, "haiku low, sonnet medium, opus medium, opus high");
        assert!(file_of(&render(&smart_team(&["fable", "haiku"]), false), "kaava-supervisor-lead").contains("Use only these models: haiku, fable."), "cheapest first, as SMART_MODELS");
    }

    /// E2E run 3 (2026-11-28): Smart was out of reach for a small run (a flat tree: no team lead,
    /// the lead starts its implementers itself). A Chief of Staff team's own lead may be Smart: its
    /// implementers are `model: inherit` with no effort, its tier agents are written, and its other
    /// roles (scout, merger, reviewers, the architect) keep their own models. Its brief is the
    /// build prompt's (it has no file); nothing names the effort variable or a settings key.
    #[test]
    fn a_smart_main_lead_in_a_flat_tree_gets_inherit_implementers_and_its_tiers() {
        let mut t = cos_team();
        t.teams.clear();
        t.lead.subagents.push("impl 1".into());
        t.lead.picks.push(role(CosRole::Implementer, Some("opus"), Some(Effort::High)));
        t.lead.models = Some(LeadModels::Smart);
        t.lead.allowed = vec!["haiku".into(), "sonnet".into()];
        assert_eq!(crate::playbooks::format::check_team(&t), Ok(()));
        let files = render(&t, false);
        let i = file_of(&files, "kaava-impl-1");
        assert!(front(&i).contains(&"model: \"inherit\"") && !front(&i).iter().any(|l| l.starts_with("effort:")), "{i}");
        assert!(front(&file_of(&files, "kaava-merger")).contains(&"model: \"opus\""), "the merger keeps its own model");
        assert!(front(&file_of(&files, "kaava-scout-1")).contains(&"model: \"sonnet\""), "a scout keeps its own model");
        let tiers: Vec<&str> = files.iter().filter_map(|w| w.agent.as_deref()).filter(|n| n.starts_with("kaava-chief-of-staff-")).collect();
        assert_eq!(tiers, ["kaava-chief-of-staff-haiku-low", "kaava-chief-of-staff-sonnet-medium"]);
        assert!(front(&file_of(&files, "kaava-chief-of-staff-haiku-low")).contains(&"effort: low"));
        for f in &files {
            for never in ["CLAUDE_CODE_EFFORT_LEVEL", "availableModels", "deniedModels"] {
                assert!(!f.text.contains(never), "{}: names {never}", f.file);
            }
        }
        // Without it, Fixed: the implementer keeps its row's model, and no tier is written.
        t.lead.models = None;
        let fixed = render(&t, false);
        assert!(front(&file_of(&fixed, "kaava-impl-1")).contains(&"model: \"opus\""));
        assert!(!fixed.iter().any(|w| w.agent.as_deref().is_some_and(|n| n.starts_with("kaava-chief-of-staff-"))));
    }

    /// Fixed (the default, §S.1): the lead's brief says to start each agent by name with no model
    /// or effort of its own; its implementers keep their own model and effort; no tier files.
    #[test]
    fn a_fixed_lead_starts_agents_by_name_and_keeps_their_models() {
        let mut t = smart_team(&["haiku"]);
        t.teams[0].models = Some(LeadModels::Fixed);
        let files = render(&t, false);
        let lead = file_of(&files, "kaava-supervisor-lead");
        assert!(lead.contains(role_text("models: fixed").unwrap()) && !lead.contains("Models are Smart"), "{lead}");
        assert!(front(&file_of(&files, "kaava-supervisor-impl-1")).contains(&"model: \"opus\""));
        assert!(front(&file_of(&files, "kaava-supervisor-impl-1")).contains(&"effort: high"));
        assert!(!files.iter().any(|w| w.file.starts_with("kaava-supervisor-lead-")), "no tier files");
        t.teams[0].models = None;
        assert_eq!(render(&t, false), files, "absent is Fixed");
        // A Smart lead in a tab of its own has no file: nothing of Smart is written.
        t.teams[0].models = Some(LeadModels::Smart);
        t.teams[0].tab = true;
        assert!(!render(&t, false).iter().any(|w| w.text.contains("Models are Smart")));
    }
}
