// Team Builder's model ("Decided 2026-11-27 (the user): Team Builder and the Opus team preset"), in
// its chunk: the tree (the lead, its team leads, their subagents), its edits, the protection check,
// and the playbook it launches as (a run of the M2 runner; `kaava.playbook/1` with the team kept
// beside its steps). Pure: no DOM, no timer, nothing sent.
//
// - **Models and efforts go in a new tab's environment only** (the supervisor's one merge,
//   `profiles::tab_vars`): `ANTHROPIC_MODEL`, `CLAUDE_CODE_EFFORT_LEVEL`, and the subagents'
//   `CLAUDE_CODE_SUBAGENT_MODEL` and `CLAUDE_CODE_SUBAGENT_EFFORT`. Claude Code puts a subagent at
//   `CLAUDE_CODE_EFFORT_LEVEL` first when that is set (code.claude.com/docs/en/sub-agents), so a
//   node whose own effort differs from its subagents' has its own effort as a hint: the user picks
//   it in that tab with `/effort` (Kaava never types it). `pinned` says which.
// - **A team lead with a tab of its own** is a step of the run: its own new tab (or isolated one,
//   `claude --worktree`), started on the user's click. Without one, it is a subagent the lead starts,
//   as the lead's instructions ask (its model and effort asked, not enforced). Subagents share
//   their node's subagent model and effort, unless the user opted in to **per-agent models**
//   ("Decided 2026-11-28"): then each subagent may have its own (`picks`, by index, moved with it),
//   written into an approved Claude Code subagent file (ui/AgentFiles.tsx), and the team's tabs
//   start without `CLAUDE_CODE_EFFORT_LEVEL` (`agent_files` on each step).
// - **The lead's interview prompt** fills the composer at launch; the user's Enter sends it.
import type { CosRole, Effort, PlaybookInfo, SubagentPick, TeamNode, TeamSpec } from '../runs';

/** The caps (crates/kaava-ipc/src/playbooks.rs). */
export const MAX_TEAM_LEADS = 6;
export const MAX_TEAM_TABS = 3;
export const MAX_TEAM_SUBAGENTS = 8;
export const MAX_TEAM_LABEL = 40;
export const MAX_TEAM_AGENTS = 99;
/** A step's text cap (`MAX_STEP_TEXT`): the interview prompt must fit. */
export const MAX_TEXT = 4000;

export const TEAM_EFFORTS: readonly Effort[] = ['low', 'medium', 'high', 'xhigh', 'max'];
/** Opus first (the user's preference); Sonnet and Haiku for lower-level agents, if the user wants. */
export const TEAM_MODELS: ReadonlyArray<[string, string]> = [['opus', 'Opus'], ['sonnet', 'Sonnet'], ['haiku', 'Haiku'], ['', "Claude's default"]];

/** "Opus lead + Opus team": the lead on Opus at high, its subagents on Opus at medium. */
export function opusPreset(): TeamSpec {
  return {
    name: 'Opus lead + Opus team',
    lead: { label: 'Lead', model: 'opus', effort: 'high', subagent_model: 'opus', subagent_effort: 'medium', subagents: [], tab: true },
    teams: [],
    limits: { total: 6, parallel: 3 },
  };
}

/** A node of the tree: the lead (`t` -1) or team lead `t`; with `s`, its subagent `s`. */
export interface Ref {
  t: number;
  s?: number;
}

const nodeAt = (spec: TeamSpec, t: number): TeamNode | undefined => (t < 0 ? spec.lead : spec.teams[t]);

function withNode(spec: TeamSpec, t: number, f: (n: TeamNode) => TeamNode): TeamSpec {
  if (t < 0) return { ...spec, lead: f(spec.lead) };
  if (!spec.teams[t]) return spec;
  return { ...spec, teams: spec.teams.map((n, i) => (i === t ? f(n) : n)) };
}

/** + team lead: on the lead's subagents' model and effort, its own subagents the same; as a subagent of the lead. */
export function addTeam(spec: TeamSpec, label = `Team lead ${spec.teams.length + 1}`): TeamSpec {
  if (spec.teams.length >= MAX_TEAM_LEADS) return spec;
  const l = spec.lead;
  const model = l.subagent_model ?? 'opus';
  const effort = l.subagent_effort ?? 'medium';
  return { ...spec, teams: [...spec.teams, { label, model, effort, subagent_model: model, subagent_effort: effort, subagents: [] }] };
}

/** + subagent under node `t`. */
export function addSub(spec: TeamSpec, t: number, label?: string): TeamSpec {
  const n = nodeAt(spec, t);
  if (!n || n.subagents.length >= MAX_TEAM_SUBAGENTS) return spec;
  return withNode(spec, t, (x) => ({ ...x, subagents: [...x.subagents, label ?? `Subagent ${x.subagents.length + 1}`] }));
}

/** A label typed (the user's own words, kept as typed; the cap applies). */
export function rename(spec: TeamSpec, r: Ref, label: string): TeamSpec {
  const l = label.slice(0, MAX_TEAM_LABEL);
  return withNode(spec, r.t, (n) => (r.s === undefined ? { ...n, label: l } : { ...n, subagents: n.subagents.map((x, i) => (i === r.s ? l : x)) }));
}

/** Subagent `s`'s own model and effort (empty: its node's subagent model and effort). */
export const pickOf = (n: TeamNode, s: number): SubagentPick => n.picks?.[s] ?? {};

/** `n` with `picks` (padded by index), trailing empty ones dropped, and no `picks` at all when none is left. */
function withPicks(n: TeamNode, picks: SubagentPick[]): TeamNode {
  const out = picks.map((p): SubagentPick => ({ ...(p.model ? { model: p.model } : {}), ...(p.effort ? { effort: p.effort } : {}), ...(p.role ? { role: p.role } : {}), ...(p.notes ? { notes: p.notes } : {}) }));
  while (out.length > 0 && Object.keys(out[out.length - 1]).length === 0) out.pop();
  const { picks: _, ...rest } = n;
  return out.length > 0 ? { ...rest, picks: out } : rest;
}

const padded = (n: TeamNode): SubagentPick[] => n.subagents.map((_, i) => pickOf(n, i));

/** Subagent `r`'s own model or effort picked ('' for a model: the node's again). */
export function setPick(spec: TeamSpec, r: Ref, patch: SubagentPick): TeamSpec {
  if (r.s === undefined) return spec;
  const s = r.s;
  return withNode(spec, r.t, (n) => (s < n.subagents.length ? withPicks(n, padded(n).map((p, i) => (i === s ? { ...p, ...patch } : p))) : n));
}

/** Takes node `r` out: a team lead with its subagents, or one subagent. The lead stays. */
export function remove(spec: TeamSpec, r: Ref): TeamSpec {
  if (r.s !== undefined) return withNode(spec, r.t, (n) => withPicks({ ...n, subagents: n.subagents.filter((_, i) => i !== r.s) }, padded(n).filter((_, i) => i !== r.s)));
  return r.t < 0 ? spec : { ...spec, teams: spec.teams.filter((_, i) => i !== r.t) };
}

/** A node's fields changed (a picker, Own tab, Own worktree). A worktree needs a tab; a tab needs room. */
export function setNode(spec: TeamSpec, t: number, patch: Partial<Omit<TeamNode, 'label' | 'subagents'>>): TeamSpec {
  if (patch.tab && t >= 0 && !spec.teams[t]?.tab && spec.teams.filter((n) => n.tab).length >= MAX_TEAM_TABS) return spec;
  return withNode(spec, t, (n) => {
    const next = { ...n, ...patch };
    if (t >= 0 && !next.tab) next.worktree = false;
    return next;
  });
}

export function setLimits(spec: TeamSpec, total: number, parallel: number): TeamSpec {
  const tot = Math.min(MAX_TEAM_AGENTS, Math.max(1, Math.floor(total) || 1));
  return { ...spec, limits: { total: tot, parallel: Math.min(tot, Math.max(1, Math.floor(parallel) || 1)) } };
}

/**
 * Moves node `r` by `by` (Alt+↑/↓): a team lead among the team leads; a subagent among its
 * siblings, and past the first or last into the node above or below (the keyboard's re-parent:
 * the lead is above every team lead). Null where it can't go.
 */
export function moveNode(spec: TeamSpec, r: Ref, by: -1 | 1): TeamSpec | null {
  if (r.s === undefined) {
    const j = r.t + by;
    if (r.t < 0 || j < 0 || j >= spec.teams.length) return null;
    const teams = [...spec.teams];
    [teams[r.t], teams[j]] = [teams[j], teams[r.t]];
    return { ...spec, teams };
  }
  const n = nodeAt(spec, r.t);
  if (!n) return null;
  const j = r.s + by;
  if (j >= 0 && j < n.subagents.length) {
    const subs = [...n.subagents];
    const picks = padded(n);
    [subs[r.s], subs[j]] = [subs[j], subs[r.s]];
    [picks[r.s], picks[j]] = [picks[j], picks[r.s]];
    return withNode(spec, r.t, (x) => withPicks({ ...x, subagents: subs }, picks));
  }
  const to = r.t + by;
  if (to < -1 || to >= spec.teams.length) return null;
  return reparent(spec, r, to, by > 0 ? 0 : undefined);
}

/** Subagent `r` dropped onto node `to` (a drag, or the keyboard past an end): at `at`, else last. */
export function reparent(spec: TeamSpec, r: Ref, to: number, at?: number): TeamSpec | null {
  const from = nodeAt(spec, r.t);
  const dest = nodeAt(spec, to);
  if (r.s === undefined || !from || !dest || to === r.t || dest.subagents.length >= MAX_TEAM_SUBAGENTS) return null;
  const label = from.subagents[r.s];
  if (label === undefined) return null;
  const pick = pickOf(from, r.s);
  const out = remove(spec, r);
  return withNode(out, to, (n) => {
    const subs = [...n.subagents];
    const picks = padded(n);
    subs.splice(at ?? subs.length, 0, label);
    picks.splice(at ?? picks.length, 0, pick);
    return withPicks({ ...n, subagents: subs }, picks);
  });
}

/** Team lead `from` dropped onto team lead `to`: put where `to` is. */
export function dropTeam(spec: TeamSpec, from: number, to: number): TeamSpec {
  if (from === to || !spec.teams[from] || !spec.teams[to]) return spec;
  const teams = [...spec.teams];
  const [n] = teams.splice(from, 1);
  teams.splice(to, 0, n);
  return { ...spec, teams };
}

// ---- Words ----

const cap = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);
/** "Opus at high effort"; "Claude's default model at medium effort". */
export const modelWords = (model?: string, effort?: Effort): string => `${model ? cap(model) : "Claude's default model"}${effort ? ` at ${effort} effort` : ''}`;
const names = (n: TeamNode): string => {
  if (n.subagents.length === 0) return 'none named yet';
  return n.subagents.map((s, i) => {
    const p = pickOf(n, i);
    return p.model || p.effort ? `${s} (${modelWords(p.model ?? n.subagent_model, p.effort ?? n.subagent_effort)})` : s;
  }).join(', ');
};

/**
 * Whether node `n`'s own effort goes in its tab's `CLAUDE_CODE_EFFORT_LEVEL` (the supervisor's
 * `TabModels::effort_pinned`): only when its subagents' effort is none or the same.
 */
export const pinned = (n: TeamNode): boolean => n.subagent_effort === undefined || n.subagent_effort === n.effort;

/** The lead's instructions: the tree with its labels, models and limits; ask first, propose, then wait. */
export function interview(spec: TeamSpec, goal = ''): string {
  const l = spec.lead;
  const lines = [
    `You lead a team I set up in Kaava ("${spec.name}"). You plan, make the decisions and orchestrate; the team does the work.`,
    '',
    'The team:',
    `- You, the ${l.label}: ${modelWords(l.model, l.effort)}. Your subagents: ${modelWords(l.subagent_model, l.subagent_effort)}: ${names(l)}.`,
    ...spec.teams.map((t) =>
      t.tab
        ? `- ${t.label}, a team lead in its own Claude tab${t.worktree ? ' and its own worktree' : ''}: ${modelWords(t.model, t.effort)}. Its subagents: ${modelWords(t.subagent_model, t.subagent_effort)}: ${names(t)}.`
        : `- ${t.label}, a team lead you start as a subagent, with ${modelWords(t.model, t.effort)}. Its subagents: ${modelWords(t.subagent_model, t.subagent_effort)}: ${names(t)}.`,
    ),
    '',
    `Limits: send out at most ${spec.limits.total} agents in all, and run at most ${spec.limits.parallel} at once.`,
    '',
    'Before any work:',
    '1. Ask me what each team should do, and how many subagents each should use, within those limits.',
    '2. Then propose the plan: who does what, what runs in parallel and what waits, and where two agents might touch the same files.',
    '3. Wait for my go-ahead before you delegate, start a subagent or edit anything.',
  ];
  if (spec.teams.some((t) => t.tab)) lines.push('The team leads in their own tabs take their tasks from me: once I agree to the plan, write each one\'s task as a message I can send to it.');
  if (spec.agent_files) lines.push('Each subagent (and each team lead you start) has its own definition in .claude/agents/kaava/, named kaava-<its label>: start it by that name, so it runs with its own model and effort.');
  if (goal.trim()) lines.push('', `The goal, as I put it: ${goal.trim()}`);
  return lines.join('\n');
}

/** A team lead's own tab's first message: who it is, its subagents, the limits; wait for its task. */
export function brief(spec: TeamSpec, t: TeamNode): string {
  return [
    `You are the ${t.label} in a team I set up in Kaava ("${spec.name}"), under a lead in another Claude tab. Your subagents: ${modelWords(t.subagent_model, t.subagent_effort)}: ${names(t)}. The team's limits: at most ${spec.limits.total} agents in all, ${spec.limits.parallel} at once.`,
    "Wait for your task: I'll send it once the lead and I agree on the plan. Don't start any work before that.",
  ].join('\n');
}

const STEP_ID = (k: number): string => `team${k + 1}`;

/** The playbook the team launches as (`kaava.playbook/1`, the team beside its steps), as Save writes it. */
export function toPlaybook(spec: TeamSpec, folder: string | undefined, goal = ''): Record<string, unknown> {
  const step = (id: string, n: TeamNode, to: string, text: string): Record<string, unknown> => ({
    id,
    to,
    mode: 'ask',
    effort: n.effort ?? 'medium',
    ...(n.model ? { model: n.model } : {}),
    ...(n.subagent_model ? { subagent_model: n.subagent_model } : {}),
    ...(n.subagent_effort ? { subagent_effort: n.subagent_effort } : {}),
    ...(spec.agent_files ? { agent_files: true } : {}),
    when: 'now',
    text,
  });
  const tabs = spec.teams.filter((t) => t.tab);
  return {
    schema: 'kaava.playbook/1',
    name: spec.name,
    ...(folder ? { project: folder } : {}),
    team: spec,
    steps: [step('lead', spec.lead, 'new', interview(spec, goal)), ...tabs.map((t, k) => step(STEP_ID(k), t, t.worktree ? 'new_isolated' : 'new', brief(spec, t)))],
  };
}

/** The step id of team lead `t`'s tab (none for one without a tab). */
export function stepOf(spec: TeamSpec, t: number): string | undefined {
  const k = spec.teams.slice(0, t + 1).filter((n) => n.tab).length - 1;
  return spec.teams[t]?.tab ? STEP_ID(k) : undefined;
}

/** A saved team's tree, from its playbook (none: not a team). */
export const fromInfo = (p: PlaybookInfo | undefined): TeamSpec | null => (p?.team ? structuredClone(p.team) : null);

// ---- The Chief of Staff's roles in the tree (docs/plans/2026-11-28-chief-of-staff-teams.md, §2.3b, §4) ----

/** Subagent `s` of node `n`'s role, if it has one. */
export const roleOf = (n: TeamNode, s: number): CosRole | undefined => n.picks?.[s]?.role;

/** Whether the team has any Chief of Staff role. */
export const hasRoles = (spec: TeamSpec): boolean => [spec.lead, ...spec.teams].some((n) => n.role !== undefined || (n.picks ?? []).some((p) => p.role !== undefined));

/** A role's words in the tree. */
export const ROLE_WORD: Record<CosRole, string> = {
  architect: 'architect',
  scout: 'scout · read-only',
  team_lead: 'team lead',
  implementer: 'implementer · own worktree',
  merger: 'merger',
  reviewer_standards: 'review · Standards',
  reviewer_spec: 'review · Spec',
};

/** The architect's chip (§2.3a, the user's pick): Opus at high, xhigh or max, or Fable; nothing lower is offered. */
export const ARCHITECT_PICKS: ReadonlyArray<[string, string]> = [['opus:high', 'Opus · high'], ['opus:xhigh', 'Opus · xhigh'], ['opus:max', 'Opus · max'], ['fable', 'Fable']];
export const architectKey = (spec: TeamSpec): string => (spec.architect?.model === 'fable' ? 'fable' : `opus:${spec.architect?.effort ?? 'high'}`);
export function setArchitect(spec: TeamSpec, key: string): TeamSpec {
  const [model, effort] = key.split(':');
  if (model === 'fable') return { ...spec, architect: { model: 'fable' } };
  return ['high', 'xhigh', 'max'].includes(effort) ? { ...spec, architect: { model: 'opus', effort: effort as Effort } } : spec;
}

/** The protection check's Chief of Staff items (§2.3b): what the roles need, flagged, never fixed. */
export type CosWarning = { kind: 'cos_files' } | { kind: 'mergers'; n: number };

export function cosWarnings(spec: TeamSpec): CosWarning[] {
  if (!hasRoles(spec)) return [];
  const out: CosWarning[] = [];
  // Without agent files no role body is written: no implementer in its own worktree, no scout's tools.
  if (!spec.agent_files) out.push({ kind: 'cos_files' });
  const n = [spec.lead, ...spec.teams].reduce((k, x) => k + (x.picks ?? []).filter((p) => p.role === 'merger').length, 0);
  if (n !== 1) out.push({ kind: 'mergers', n });
  return out;
}

const cosWarningWords = (w: CosWarning): string =>
  w.kind === 'cos_files'
    ? "The roles' briefs are their agent files (implementers in their own worktrees, scouts read-only): turn on Per-agent models, then preview and approve them."
    : `${w.n === 0 ? 'No merger' : `${w.n} mergers`}: one kaava-merger merges each ticket, one at a time.`;

// ---- The protection check (read-only) ----

export interface Facts {
  /** Live Claude tabs, every project's: they share this PC. */
  live: number;
  /** What this PC runs comfortably (the user's number; `defaultCap` until they change it). */
  cap: number;
}

/** A first guess at what this PC runs comfortably: half its logical processors, 2 to 16. */
export const defaultCap = (cores: number | undefined): number => Math.min(16, Math.max(2, Math.floor((cores ?? 4) / 2)));

export type Warning =
  | { kind: 'shared_tree'; labels: string[]; teams: number[] }
  | { kind: 'parallel'; live: number; tabs: number; parallel: number; cap: number }
  | { kind: 'too_long'; chars: number }
  | { kind: 'labels' }
  | CosWarning;

/** The new tabs a launch starts: the lead's, and each team lead's own. */
export const newTabs = (spec: TeamSpec): number => 1 + spec.teams.filter((t) => t.tab).length;

/**
 * The check before launch, read-only, on the radar's rule (two agents editing one working tree at
 * once): every tab that would start in the project's own copy (the lead's, and each team lead's own
 * tab without its own worktree) shares it, so two or more are flagged, with Own worktree to fix it.
 * Then the load: the live Claude tabs, the new tabs and the parallel limit (each subagent at once
 * is an agent too) against what this PC runs comfortably.
 */
export function check(spec: TeamSpec, f: Facts, goal = ''): Warning[] {
  const out: Warning[] = [];
  const shared = spec.teams.map((t, i) => [t, i] as const).filter(([t]) => t.tab && !t.worktree);
  if (shared.length > 0) out.push({ kind: 'shared_tree', labels: [spec.lead.label, ...shared.map(([t]) => t.label)], teams: shared.map(([, i]) => i) });
  const tabs = newTabs(spec);
  if (f.live + tabs + spec.limits.parallel > f.cap) out.push({ kind: 'parallel', live: f.live, tabs, parallel: spec.limits.parallel, cap: f.cap });
  const chars = Math.max(interview(spec, goal).length, ...spec.teams.map((t) => brief(spec, t).length));
  if (chars > MAX_TEXT) out.push({ kind: 'too_long', chars });
  const labels = [spec.lead, ...spec.teams].flatMap((n) => [n.label, ...n.subagents]);
  if (!spec.name.trim() || labels.some((l) => !l.trim())) out.push({ kind: 'labels' });
  // A Chief of Staff team's: its roles need their agent files, and one merger (teamShape.ts).
  out.push(...cosWarnings(spec));
  return out;
}

/** A warning in words, with how it was worked out. */
export function warningWords(w: Warning): string {
  switch (w.kind) {
    case 'shared_tree':
      return `${w.labels.join(' and ')} would work in one copy of the repository at once (the collision radar's rule). Give each team lead its own worktree?`;
    case 'parallel': {
      const sum = w.live + w.tabs + w.parallel;
      return `${w.live} live Claude tab${w.live === 1 ? '' : 's'} + ${w.tabs} new + ${w.parallel} agents at once = ${sum}, above the ${w.cap} this PC runs comfortably. Lower the parallel limit, or raise the number if this PC copes.`;
    }
    case 'too_long':
      return `The instructions are ${w.chars} characters; a message is ${MAX_TEXT} at most. Shorten the labels.`;
    case 'labels':
      return 'Every node needs a label, and the team a name.';
    default:
      return cosWarningWords(w);
  }
}

/** Only these stop a launch; the rest are warnings the user may go past. */
export const blocks = (ws: readonly Warning[]): boolean => ws.some((w) => w.kind === 'too_long' || w.kind === 'labels');

// ---- Describe ----

/** The composer's text for Describe: the user's words, and the format Claude is to answer in. */
export function teamRequest(words: string): string {
  return [
    `Draft a Kaava team (kaava.team/1) for this project: ${words.trim()}`,
    '',
    'Reply with the team as JSON in one fenced code block whose fence line is ```kaava-team, and do no other work.',
    'The shape: {"schema": "kaava.team/1", "name": "...", "lead": {"label": "Lead", "model": "opus", "effort": "high", "subagent_model": "opus", "subagent_effort": "medium", "subagents": ["Researcher"]}, "teams": [{"label": "Backend lead", "model": "opus", "effort": "medium", "subagent_model": "opus", "subagent_effort": "low", "subagents": ["API"], "tab": true, "worktree": true}], "limits": {"total": 8, "parallel": 3}}',
    `- 0 to ${MAX_TEAM_LEADS} team leads, ${MAX_TEAM_TABS} of them at most with "tab": true (a Claude tab of its own; "worktree": true gives that tab its own worktree). ${MAX_TEAM_SUBAGENTS} subagent labels a node at most, each label ${MAX_TEAM_LABEL} characters at most.`,
    '- model: opus, sonnet or haiku (prefer opus at different efforts). effort: low, medium, high, xhigh or max.',
    `- limits: total agents sent out (1 to ${MAX_TEAM_AGENTS}) and at most how many at once (parallel, no more than total).`,
  ].join('\n');
}

/** The composer's text asking Claude to fix a block the parser refused. */
export const teamFixRequest = (where: string, message: string): string =>
  `The kaava-team block in your last reply doesn't parse (${where}${message}). Reply again with the whole corrected team in one \`\`\`kaava-team block, and do no other work.`;
