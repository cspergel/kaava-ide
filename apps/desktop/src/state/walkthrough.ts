// Run plan…'s model (docs/plans/2026-11-30-run-plan-walkthrough.md), pure, in the `Walkthrough`
// chunk: the four steps' choices and defaults, the plan files found (`plan_found`, else the
// survey's), the Team step's suggestion (local rules over the plan's counts and the folder's file
// list: no model call, no tokens), and the one brief the Start sends, built from the four choices
// with the Chief of Staff's own prompts (state/cosPrompts.ts).
import type { Leeway } from '../runs';
import { DEFAULT_ROOT, interviewPrompt, LEEWAY, LOOK_NOWHERE, type Brief } from './cosPrompts';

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

/** Where the plan comes from (step 2). */
export type PlanChoice = { kind: 'found'; path: string } | { kind: 'file'; name: string; text: string } | { kind: 'goal'; text: string };
/** The team (step 3). */
export type TeamChoice = 'recommended' | 'smart' | 'pick' | 'solo';
export type Architect = 'opus' | 'fable';

export interface Choices {
  folder: string;
  name: string;
  plan: PlanChoice;
  team: TeamChoice;
  architect: Architect;
  leeway: Leeway;
  /** New project copied mockups into `docs/cos/mockups/`. */
  mockups?: boolean;
}

/** The defaults (the user's approved flow): the Team step's suggestion, Opus, Goal. */
export const DEFAULTS = { team: 'recommended' as TeamChoice, architect: 'opus' as Architect, leeway: 'goal' as Leeway };

/** The Team step's four, one line each: what it means and its rough token cost. */
export const TEAMS: Record<TeamChoice, { label: string; line: string; cost: string }> = {
  recommended: { label: 'Recommended for this project', line: 'Kaava suggests a structure from a quick look at the plan and the folder', cost: 'tokens: as the structure needs' },
  smart: { label: 'Smart', line: 'the leads pick agents, models and effort as they go', cost: 'tokens: the cheapest model that does each ticket' },
  pick: { label: 'Pick it myself', line: 'Team Builder: leads, roles, models and effort, or a saved team', cost: 'tokens: as you set them' },
  solo: { label: 'Solo', line: 'one Claude, no team', cost: 'tokens: the fewest' },
};

/** Step 4's three, one line each (Goal first: the default). */
export const ASKS: Record<Leeway, string> = {
  goal: 'Goal: stops only for real blockers',
  plan: 'Plan: stops once for you to review the spec and tickets, then goes on',
  ask: 'Ask: asks you before anything beyond its tickets',
};

const UI_EXTS = ['tsx', 'jsx', 'vue', 'svelte', 'html', 'css', 'scss', 'swift', 'dart', 'xaml'];
const BACK_EXTS = ['rs', 'go', 'py', 'java', 'cs', 'rb', 'php', 'ex', 'kt', 'c', 'cpp', 'sql'];
const UI_DIRS = ['ui', 'web', 'frontend', 'client', 'app', 'apps'];
const TEST_DIRS = ['test', 'tests', 'e2e', 'spec', '__tests__'];

/** The Team step's suggestion: a structure, its words, and why in one sentence. */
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

const MODEL: Record<Architect, string> = { opus: 'Opus', fable: 'Fable' };

/** How much the lead asks, as the brief tells it (step 4). */
const ASK_LINE: Record<Leeway, string> = {
  goal: 'Settle what the plan leaves open yourself and ask me only about real blockers: if the plan settles everything, send the block with "done": true at once.',
  plan: 'Ask me only what the plan leaves open; then stop once for my review of the spec and the tickets.',
  ask: 'Ask me about anything the plan leaves open.',
};

/** The goal the brief names: the user's words, else the plan to build. */
export const goalOf = (c: Choices): string => (c.plan.kind === 'goal' ? c.plan.text.trim() : `build ${c.name} as ${c.plan.kind === 'found' ? c.plan.path : c.plan.name} describes`);

/**
 * The one message Start sends to the lead's tab, built from the four choices. A team (anything
 * but Solo): the Chief of Staff's interview prompt (state/cosPrompts.ts), the plan as its brief,
 * then the team and how much it asks. Solo: a plain prompt for one Claude.
 */
export function briefFor(c: Choices, s: Suggestion): string {
  const picked = c.plan.kind === 'file' ? `The plan (${c.plan.name}, not in this folder):\n\n${c.plan.text.trim()}` : '';
  const leeway = `How much to ask me: ${LEEWAY[c.leeway].words}. ${ASK_LINE[c.leeway]}`;
  if (c.team === 'solo') {
    const what = c.plan.kind === 'found' ? `Build this project as ${c.plan.path} describes: read it first.` : c.plan.kind === 'file' ? 'Build this project as the plan below describes.' : `The goal: ${goalOf(c)}`;
    return [`${what} Work alone in this tab, one step at a time, tests first where the project has them. ${LOOK_NOWHERE}`, leeway, 'Never push, and ask me before anything outside the plan.', ...(picked ? [picked] : [])].join('\n\n');
  }
  const brief: Brief = { plans: c.plan.kind === 'found' ? [c.plan.path] : [], mockups: !!c.mockups };
  const arch = `; the architect runs on ${MODEL[c.architect]}`;
  const team =
    c.team === 'recommended'
      ? s.solo
        ? `Team: Kaava suggests no team for this project (${s.reason}): do the tickets yourself, one at a time${arch} if one is needed.`
        : `Team: Kaava suggests ${s.text} for this project (${s.reason}) Shape the team like that when you write the tickets${arch}.`
      : c.team === 'smart'
        ? `Team: Smart. You and the leads pick each agent, its model and effort per ticket: the cheapest that does it well${arch}.`
        : `Team: I shape it myself in Kaava's Team Builder once the tickets are written${arch}.`;
  return [interviewPrompt(goalOf(c), [], DEFAULT_ROOT, [], brief), ...(picked ? [picked] : []), team, leeway].join('\n\n');
}

/** The summary card's four lines. */
export function summary(c: Choices, s: Suggestion): string[] {
  const plan = c.plan.kind === 'found' ? c.plan.path : c.plan.kind === 'file' ? `${c.plan.name} (picked)` : `“${c.plan.text.trim().slice(0, 60)}”`;
  const team = c.team === 'recommended' ? s.text : TEAMS[c.team].label;
  return [`Project: ${c.name}`, `Plan: ${plan}`, `Team: ${team}${c.team === 'solo' || (c.team === 'recommended' && s.solo) ? '' : ` · architect ${MODEL[c.architect]}`}`, `Asks: ${ASKS[c.leeway].split(':')[0]}`];
}
