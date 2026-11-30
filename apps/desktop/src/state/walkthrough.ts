// The two doors' model (the user's ask, 2026-11-30: "2 entryways with customization after"), pure,
// in the `Walkthrough` chunk: the plan files found (`plan_found`, else the survey's), how the run
// starts (a new project's plans, Map it, Resume, or Use this plan…), the team suggestion (local
// rules over the plan's counts and the folder's file list: no model call, no tokens; it feeds the
// Smart brief silently), and the one brief Go sends, autonomous by default, built with the Chief
// of Staff's own prompts (state/cosPrompts.ts `runBrief`) and the planning presets' Map and Resume
// texts (state/playbooks.ts) as its first step.
import type { Leeway } from '../runs';
import { DEFAULT_ROOT, HEARTBEAT, LEAD_NAME, LEEWAY, LOOK_NOWHERE, MOCKUPS_RULE, NEW_PROJECT_MOCKUPS, OUT_RULE, planFormats, REPORT_EXAMPLE, rootOfGoal, slugOf } from './cosPrompts';
import { presetOf } from './playbooks';
import { ARCHITECT, type RunOpts } from './runDefaults';

export { DEFAULTS, type Architect, type RunOpts, type TeamChoice } from './runDefaults';

/** One plan file found (crates/kaava-ipc/src/plan_find.rs `FoundPlan`). */
export interface FoundPlan {
  path: string;
  bytes: number;
  modified?: number;
  title?: string;
  lines?: string[];
  phases?: number;
  tasks?: number;
}

/** The folder's shape from its file list (plan_find.rs `RepoShape`). */
export interface RepoShape {
  files: number;
  capped?: boolean;
  exts?: Array<{ ext: string; files: number }>;
  top?: string[];
  mockups?: boolean;
}

export interface Found {
  path: string;
  files: FoundPlan[];
  more?: number;
  repo: RepoShape | null;
}

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const n = (v: unknown): v is number => typeof v === 'number' && Number.isInteger(v) && v >= 0;
const s = (v: unknown): v is string => typeof v === 'string';

/** A `plan_found`, checked (anything else: null). */
export function parseFound(m: unknown): Found | null {
  if (!isObj(m) || m.type !== 'plan_found' || !s(m.path) || !Array.isArray(m.files) || !isObj(m.repo) || !n(m.repo.files)) return null;
  const files = m.files.filter((f): f is FoundPlan => isObj(f) && s(f.path) && n(f.bytes));
  return files.length === m.files.length ? { path: m.path, files, more: n(m.more) ? m.more : 0, repo: m.repo as unknown as RepoShape } : null;
}

/** The survey's plan files (no `plan_find`): `docs/plans/*.md`, `PLAN.md`, `docs/BUILD-PLAN.md`, as it lists them (newest plans first). */
export const fromSurvey = (path: string, files: ReadonlyArray<{ path: string; bytes: number }>): Found => ({
  path,
  files: files.filter((f) => /^(docs\/plans\/[^/]+|PLAN|docs\/BUILD-PLAN|plans\/[^/]+|[^/]+\.plan)\.md$/i.test(f.path)).map((f) => ({ path: f.path, bytes: f.bytes })),
  repo: null,
});

/** The plan preselected: New project's first plan when it is found, else the newest. */
export const preselect = (found: Found, wanted?: readonly string[]): string | null =>
  found.files.find((f) => wanted?.includes(f.path))?.path ?? found.files[0]?.path ?? null;

/** A plan's phases and tasks from its text (plan_find.rs `read_plan`'s counts, for a picked file). */
export function countPlan(text: string): { phases: number; tasks: number } {
  let named = 0;
  let h2 = 0;
  let tasks = 0;
  let fence = false;
  for (const raw of text.split('\n')) {
    const l = raw.trim();
    if (/^(```|~~~)/.test(l)) fence = !fence;
    else if (fence) continue;
    else if (/^#{1,6} /.test(l)) {
      if (/^## /.test(l)) h2++;
      if (/^#+ (phase|milestone|stage|part)\b/i.test(l)) named++;
      if (/^#+ (task|ticket)\b/i.test(l)) tasks++;
    } else if (/^[-*] \[[ xX]\]/.test(l)) tasks++;
  }
  return { phases: named || (h2 >= 2 ? h2 : 0), tasks };
}

// ---- A run's brief (the two doors, the user's ask 2026-11-30: "give it the markdown build
// idea/plan and you go"): autonomous by default. No design interview: the lead reads the plan,
// writes or updates docs/BUILD-PLAN.md in Kaava's format (cosPrompts.ts `planFormats`), spins up
// the team and builds; it reports through the report lines and asks only about real blockers, one
// question at a time. ----

/** A blocker question's block: exactly one question (the questions mechanism, never a round of them). */
export const BLOCKER_EXAMPLE = '{"round": 1, "questions": [{"n": 1, "q": "Blocked: may the team work in the ArcMinute repo?", "recommended": "yes, branch-only", "why": "…"}], "done": false, "summary": null}';

/** How a run asks: only real blockers, one short question at a time, in the one-question block. */
export const BLOCKERS_ONLY = `Ask me only about a real blocker: something you cannot settle from the plan, the code or a sensible default (access, money, a step outside this project, a missing secret). Ask one question at a time, in plain short words, with your recommended answer, as one \`\`\`kaava-questions block holding exactly one question, e.g. ${BLOCKER_EXAMPLE}. Count "round" up by one at each new question; never send "done": true, and never a numbered list of questions. While it waits, go on with any work it doesn't hold up.`;

/** Where a run stops for the user, by leeway (Goal: nowhere but a blocker). */
const RUN_STOP: Record<Leeway, string> = {
  goal: 'Never stop for a review: once the plan and the tickets are written, go straight on to building.',
  plan: 'Stop once, when the plan and the tickets are written, for my review: say so in one short line and wait for my OK; then build.',
  ask: 'Stop for my review once the plan and the tickets are written, and ask me before anything beyond your tickets.',
};

export interface RunBrief {
  /** The goal, in a sentence ("build App as docs/plans/x.md describes"). */
  goal: string;
  /** The goal's Chief of Staff folder (`docs/cos/<slug>`). */
  folder: string;
  /** The first step: read the plan, map the project, or resume it. */
  first: string;
  /** The team's line (Smart, Team Builder). */
  team: string;
  leeway: Leeway;
  /** New project copied mockups into `docs/cos/mockups/`. */
  mockups?: boolean;
  /** A picked plan's text (not in the folder), sent at the end. */
  picked?: string;
}

/** A run's brief for a team (`briefFor` builds `first` and `team`), with the Chief of Staff's own formats. */
export function runBrief(b: RunBrief): string {
  const g = b.goal.trim();
  const root = rootOfGoal(b.folder);
  const l = LEEWAY[b.leeway];
  return [
    `You are the Chief of Staff for this goal: ${/[.!?…]$/.test(g) ? g : `${g}.`} You coordinate; you delegate work to fresh-context subagents by pointer (files, commits, sections), never by pasting. You run autonomously: there is no design interview. Settle what the plan leaves open yourself, and record each such decision in ${b.folder}/contracts.md.`,
    `${LOOK_NOWHERE} Read ${root}/log/index.md first if it exists.`,
    `First: ${b.first}`,
    ...(b.mockups ? [`${MOCKUPS_RULE(root)} The mockups are already in ${NEW_PROJECT_MOCKUPS}/, listed in ${NEW_PROJECT_MOCKUPS}/index.md: read them now.`] : []),
    `Then write or update the plan in Kaava's format, for what is left to build (keep what docs/BUILD-PLAN.md already holds). ${RUN_STOP[b.leeway]}`,
    ...planFormats(b.folder, false),
    b.team,
    `Then build: compute the ready frontier (not_started tasks whose after are all done); start one subagent per ready ticket, each in its own worktree; when one reports done, merge its branch into this worktree's branch (the integration branch), one merge at a time; set the task's state in the plan; recompute the frontier. At the end, review the integration branch's diff from main on the standards and on the spec, into ${b.folder}/reviews/, and report outcome first.`,
    `Report: append a line to ${b.folder}/reports/${LEAD_NAME}.jsonl at each started, done, failed, blocked or retry, and a heartbeat at most every ${HEARTBEAT} minutes while work runs (shape: ${REPORT_EXAMPLE}; ${OUT_RULE}).`,
    `Leeway is ${l.words}: ${l.may}. For ${l.waits.join(', ')}, and for a tool denied to you or a subagent, write the report line with "ack": true and an "id", and stop that branch of work until I answer it. ${BLOCKERS_ONLY}`,
    'Never merge into main, never push, and ask me before anything outside the plan.',
    ...(b.picked ? [b.picked] : []),
  ].join('\n\n');
}

/**
 * How the run starts. Door 1 (New project): the plans it copied in. Door 2 (an existing project):
 * Map it (the code into the plan, then build what's left), Resume (from docs/BUILD-PLAN.md and the
 * Chief of Staff's log), or Use this plan… (a plan found in the folder, or a file picked).
 */
export type PlanChoice =
  | { kind: 'new'; plans: readonly string[] }
  | { kind: 'map' }
  | { kind: 'resume' }
  | { kind: 'found'; path: string }
  | { kind: 'file'; name: string; text: string };

export interface Choices extends RunOpts {
  folder: string;
  name: string;
  plan: PlanChoice;
  /** New project copied mockups into `docs/cos/mockups/`. */
  mockups?: boolean;
}

const UI_EXTS = ['tsx', 'jsx', 'vue', 'svelte', 'html', 'css', 'scss', 'swift', 'dart', 'xaml'];
const BACK_EXTS = ['rs', 'go', 'py', 'java', 'cs', 'rb', 'php', 'ex', 'kt', 'c', 'cpp', 'sql'];
const UI_DIRS = ['ui', 'web', 'frontend', 'client', 'app', 'apps'];
const TEST_DIRS = ['test', 'tests', 'e2e', 'spec', '__tests__'];

/** Kaava's suggested structure: a structure, its words, and why in one sentence. */
export interface Suggestion {
  solo: boolean;
  leads: string[];
  architect: boolean;
  text: string;
  reason: string;
}

/**
 * The structure Kaava suggests (local rules, no tokens): the plan's tasks (else 3 per phase, else
 * one per 2 KB) and phases, the folder's file count, languages (extensions) and top folders, and
 * whether there is a UI or mockups.
 * - a small plan (3 tasks or fewer, one phase at most) in a small folder (under 300 files): Solo;
 * - up to 8 tasks, nothing large: 1 lead;
 * - else a lead per area: backend (or core), UI when there is one, tests; and an architect when it
 *   is large (12 tasks or more, 3 phases or more, or 400 files or more).
 */
export function suggestTeam(plan: { phases?: number; tasks?: number; bytes?: number } | null, repo: RepoShape | null): Suggestion {
  const phases = plan?.phases ?? 0;
  const tasks = plan ? plan.tasks || phases * 3 || Math.ceil((plan.bytes ?? 0) / 2000) : 0;
  const files = repo?.files ?? 0;
  const has = (list: string[]): boolean => !!repo?.exts?.some((e) => list.includes(e.ext));
  const dir = (list: string[]): boolean => !!repo?.top?.some((t) => list.includes(t.toLowerCase()));
  const ui = has(UI_EXTS) || dir(UI_DIRS) || !!repo?.mockups;
  const big = tasks >= 12 || phases >= 3 || files >= 400;
  const reason = `${plan ? `${tasks} task${tasks === 1 ? '' : 's'}${phases ? ` in ${phases} phases` : ''}` : 'no plan counted'}, ${files} files${ui ? `, a UI${repo?.mockups ? ' and mockups' : ''}` : ''}.`;
  if (tasks <= 3 && phases <= 1 && files < 300) return { solo: true, leads: [], architect: false, text: 'Solo: one Claude', reason: `A small job: ${reason}` };
  if (tasks <= 8 && !big) return { solo: false, leads: ['build'], architect: false, text: '1 lead + implementers', reason: `A modest job: ${reason}` };
  const leads = [has(BACK_EXTS) || dir(['server', 'api', 'backend', 'crates']) ? 'backend' : 'core', ...(ui ? ['UI'] : []), ...(dir(TEST_DIRS) || tasks >= 8 ? ['tests'] : [])];
  return { solo: false, leads, architect: big, text: `${leads.length} leads (${leads.join(', ')})${big ? ' + architect' : ''}`, reason: `${big ? 'A large' : 'A sizeable'} job: ${reason}` };
}

/** The goal the brief names. */
export function goalOf(c: Choices): string {
  switch (c.plan.kind) {
    case 'new':
      return c.plan.plans.length ? `build ${c.name} as ${c.plan.plans.join(', ')} describe${c.plan.plans.length > 1 ? '' : 's'}` : `build ${c.name}`;
    case 'map':
      return `map ${c.name} into its plan, then build what is left`;
    case 'resume':
      return `resume ${c.name} from its plan and build what is left`;
    case 'found':
      return `build ${c.name} as ${c.plan.path} describes`;
    case 'file':
      return `build ${c.name} as ${c.plan.name} describes`;
  }
}

/** The goal's Chief of Staff folder: `docs/cos/<the project's slug>`. */
export const goalFolder = (c: Choices): string => `${DEFAULT_ROOT}/${slugOf(c.name) || 'build'}`;

/** The map preset's own stop, and what replaces it at Goal (the run goes on into building). */
const MAP_STOP = 'Change no code and no other file, and stop once the plan is written so I can review it.';
const RESUME_STOP = "Then propose the next few tasks, in order, and stop for my review. Don't change any file yet.";

/**
 * The first step. A new project's plans, a plan found or picked: read it. Map it and Resume: the
 * planning presets' own texts (state/playbooks.ts), so the run maps or resumes as those do; at Goal
 * their stop for review is dropped and the run goes on into building (at Plan or Ask it stays).
 */
export function firstStep(c: Choices): string {
  const goOn = c.leeway === 'goal';
  switch (c.plan.kind) {
    case 'new':
      return c.plan.plans.length ? `read this new project's plan${c.plan.plans.length > 1 ? 's' : ''}, ${c.plan.plans.join(', ')}, whole.` : 'there is no plan file yet: ask me what to build, as one blocker question.';
    case 'found':
      return `read the plan, ${c.plan.path}, whole.`;
    case 'file':
      return 'read the plan below (it is not in this folder) whole.';
    case 'map': {
      const t = presetOf('map').text;
      return goOn ? t.replace(MAP_STOP, "Change no code while you map: that comes next, as below.") : t;
    }
    case 'resume': {
      const t = presetOf('resume').text.replace('`docs/BUILD-PLAN.md` and the notes here', `\`docs/BUILD-PLAN.md\`, the Chief of Staff's log (${DEFAULT_ROOT}/log/) and the notes here`);
      return goOn ? t.replace(RESUME_STOP, "Then take the open work as the plan's next tasks, in order, and go on: don't stop for my review.") : t;
    }
  }
}

/** The team's line in the brief. Smart: Kaava's quick look (the suggestion) as a hint only. */
export function teamLine(c: Choices, s?: Suggestion): string {
  const arch = `The architect runs on ${ARCHITECT[c.architect]}, for cross-cutting design, ambiguity or a high blast radius only.`;
  if (c.team === 'pick') return `Team: I shape it myself in Kaava's Team Builder once the tickets are written; start each ticket with the agents it writes. ${arch}`;
  return `Team: Smart. Spin the team up yourself: you and the leads pick each agent, its model and effort per ticket, the cheapest that does it well (reading and look-ups haiku, low; a well-specified ticket its tests pin sonnet, medium; an ambiguous, cross-module, concurrency, persistence, security or public-interface ticket opus, medium to high). ${s ? `Kaava's quick look suggests ${s.solo ? 'no team' : s.text} (${s.reason.replace(/\.$/, '')}): a starting point, not a rule. ` : ''}${arch}`;
}

/** How a Solo run asks and stops, by leeway. */
const SOLO_ASK: Record<Leeway, string> = {
  goal: "Go on by yourself: don't stop for a review.",
  plan: 'Stop once, when the plan is written, for my review; then build.',
  ask: 'Ask me before anything beyond the plan.',
};

/**
 * The one message Go sends to the lead's tab: autonomous by default (no interview). A team: the
 * Chief of Staff's run brief (state/cosPrompts.ts `runBrief`). Solo: a plain prompt for one Claude.
 */
export function briefFor(c: Choices, s?: Suggestion): string {
  const picked = c.plan.kind === 'file' ? `The plan (${c.plan.name}, not in this folder):\n\n${c.plan.text.trim()}` : undefined;
  if (c.team === 'solo') {
    const ask = 'Otherwise ask me only about a real blocker, one short question at a time, in plain words, with your recommended answer; never a list of questions.';
    return [
      `Build this project: ${goalOf(c)}. Work alone in this tab, one step at a time, tests first where the project has them, and keep docs/BUILD-PLAN.md current as you go. ${LOOK_NOWHERE}`,
      `First: ${firstStep(c)}`,
      `${SOLO_ASK[c.leeway]} ${ask}`,
      'Never push, and ask me before anything outside the plan.',
      ...(picked ? [picked] : []),
    ].join('\n\n');
  }
  return runBrief({ goal: goalOf(c), folder: goalFolder(c), first: firstStep(c), team: teamLine(c, s), leeway: c.leeway, ...(c.mockups ? { mockups: true } : {}), ...(picked ? { picked } : {}) });
}

/** How the run starts, in a few words (the Go screen and the Watch view). */
export function startWords(p: PlanChoice): string {
  switch (p.kind) {
    case 'new':
      return p.plans.length ? `New project · ${p.plans.join(', ')}` : 'New project';
    case 'map':
      return 'Map it, then build what is left';
    case 'resume':
      return 'Resume from docs/BUILD-PLAN.md';
    case 'found':
      return `Use ${p.path}`;
    case 'file':
      return `Use ${p.name} (picked)`;
  }
}
