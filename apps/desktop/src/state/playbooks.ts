// The Start chips (the controller plan, M1.4; §2.3): one-step playbooks, as data. Each is a prompt
// template, a default recipient (the project's lead tab: the Claude tab with the lowest chip, ①
// unless it was closed) and a default Mode. Choosing one fills the composer; nothing is sent until
// the user's Enter. Imported only by ui/Start.tsx, so this lives in the Start chunk.
//
// The user's model preference (2026-11-25): Opus at different effort levels, never Haiku. A chip
// names the effort it suits (`effort`), shown beside it; Kaava never types `/effort` or `/model`
// for the user (the composer types exactly what the user sends). The effort is a hint to type it.
import type { PlanSurveyMsg } from '../plan';
import type { Mode } from './compose';

export interface Playbook {
  id: 'build' | 'fix' | 'refactor' | 'plan' | 'review' | PresetId;
  label: string;
  /** A Start chip's Mode (never Relay: that one is the user's to pick, M3.4). */
  mode: Exclude<Mode, 'relay'>;
  /** The field's text: `▌` marks where the user's words go; it becomes the placeholder. */
  text: string;
  /**
   * The words of its placeholder (`‹what to build›`), put where `▌` is and selected. A text with no
   * `▌` (the planning presets: no words are needed) has none: the caret goes at its end.
   */
  goal?: string;
  /** The Opus effort level it suits (a hint shown beside it, never typed by Kaava). */
  effort: 'low' | 'medium' | 'high';
}

/** Where the user's words go in a playbook's text. */
export const CARET = '▌';

/**
 * A playbook's placeholder: its goal's words in ‹ › (visible, so a chip chosen with no goal typed
 * never reads "Plan  as phases"). It is selected, so typing replaces it, and the composer refuses
 * to send while one is left (composeLogic.ts `PLACEHOLDER`).
 */
export const placeholder = (p: Playbook): string => `‹${p.goal ?? 'your words'}›`;

export const PLAYBOOKS: readonly Playbook[] = [
  {
    id: 'build',
    label: 'Build a feature',
    mode: 'delegate',
    effort: 'medium',
    goal: 'what to build',
    text: 'Build: ▌. Write the plan into `docs/BUILD-PLAN.md` first (phases, tasks with ids, dependencies), keep it current as you go, use subagents for independent tasks, and run the tests before saying a task is done.',
  },
  { id: 'fix', label: 'Fix an issue', mode: 'plan', effort: 'high', goal: 'the issue', text: 'Fix: ▌. Reproduce it with a failing test first, then fix it, then show the test passing.' },
  { id: 'refactor', label: 'Refactor', mode: 'plan', effort: 'medium', goal: 'what to refactor', text: "Refactor ▌ without changing behaviour. List what you'll change and why, then wait for my go-ahead." },
  { id: 'plan', label: 'Plan & delegate', mode: 'delegate', effort: 'high', goal: 'what to build', text: 'Plan ▌ as phases and tasks in `docs/BUILD-PLAN.md`, then start the first phase with subagents.' },
  { id: 'review', label: 'Review & QA', mode: 'review', effort: 'low', goal: 'what to review', text: "Review ▌ with three subagents, one each for correctness, security and tests. Report findings; don't edit." },
];

/**
 * A playbook's text with its placeholder where `▌` was, and the placeholder's range (selected).
 * With no `▌` (a planning preset): its text as it is, the caret at its end, no placeholder.
 */
export function fill(p: Playbook): { text: string; caret: readonly [number, number] } {
  const at = p.text.indexOf(CARET);
  if (at < 0) return { text: p.text, caret: [p.text.length, p.text.length] };
  const goal = placeholder(p);
  return { text: p.text.slice(0, at) + goal + p.text.slice(at + CARET.length), caret: [at, at + goal.length] };
}

// ---- Planning presets for an existing project (the controller plan, "Decided 2026-11-27 (the
// user): planning presets for existing projects") ----
//
// Each fills the composer for the lead, as a chip does, and never sends: the user's Enter does. No
// caret mark (no words are needed): the caret goes at the end, for any the user adds. The ones that
// write the plan ask for exactly the shape the plan reader parses (build_plan.rs, the controller
// plan's §2.4 schema v1): `EXAMPLE` is read by a supervisor test (tests/plan_presets.rs) through
// that reader, and by the desktop's through the board's check. Keep it on one line, in single
// quotes, with no escape in it.

export type PresetId = 'map' | 'import' | 'next' | 'resume' | 'stabilize';

/** The plan file's shape, as an example the reader parses whole (one phase, one task, one revision). */
export const EXAMPLE = '{"schema": "kaava.build-plan/1", "title": "…", "phases": [{"id": "1", "name": "…", "goal": "…"}], "tasks": [{"id": "1.1", "phase": "1", "name": "…", "does": "…", "fits": "…", "state": "not_started", "owner": "…", "after": []}], "revisions": [{"at": "2026-01-01T00:00:00Z", "by": "…", "summary": "…", "reason": "…"}]}';

const SCHEMA = `Kaava reads the plan from the first \`\`\`json block in \`docs/BUILD-PLAN.md\`, in exactly this shape: ${EXAMPLE}. A task's state is one of not_started, working, needs_you, in_review, done or failed; every id is unique, every task names a listed phase, and each text stays under 400 characters.`;

/** What a survey found that the presets name (`plan_survey`; none yet: nothing named). */
export type Found = Pick<PlanSurveyMsg, 'existing' | 'files' | 'more' | 'kaava_plans'>;

const code = (p: string): string => `\`${p}\``;
/** "a, b and c". */
const and = (xs: string[]): string => (xs.length < 2 ? xs.join('') : `${xs.slice(0, -1).join(', ')} and ${xs[xs.length - 1]}`);
const PLANS = 'docs/plans/';
const isPlans = (p: string): boolean => p.startsWith(PLANS);

/** A found file as the composer's text names it. */
function named(f: Found['files'][number]): string {
  if (f.path === 'CHANGELOG.md') return `${code(f.path)} (its latest entries only)`;
  if (f.section) return `the “${f.section}” section of ${code(f.path)}`;
  return code(f.path);
}

/**
 * The files "Import my existing plan" converts: every planning file found but the changelog (a
 * history, not a plan: named only beside another), and not `docs/plans/` when it is in Kaava's own
 * format (the Build Map reads it as it is: "Kaava plans" is offered instead).
 */
export function importFiles(s: Found | undefined): Found['files'] {
  const files = (s?.files ?? []).filter((f) => !(s?.kaava_plans && isPlans(f.path)));
  return files.some((f) => f.path !== 'CHANGELOG.md') ? files : [];
}

/** The import's list of files, each named ("and 3 more in `docs/plans/`" past the survey's cap). */
function importList(s: Found, files: Found['files']): string {
  const more = s.more && !s.kaava_plans && files.some((f) => isPlans(f.path)) ? [`${s.more} more in ${code(PLANS)}`] : [];
  return and([...files.map(named), ...more]);
}

/** The notes found, short (`docs/plans/` as one): " (Kaava found `TODO.md` and `docs/plans/`)". */
function notes(s: Found | undefined): string {
  const files = s?.files ?? [];
  const plans = files.filter((f) => isPlans(f.path)).length + (s?.more ?? 0);
  const xs = [...files.filter((f) => !isPlans(f.path)).map(named), ...(plans > 0 ? [`${code(PLANS)} (${plans} file${plans === 1 ? '' : 's'})`] : [])];
  return xs.length > 0 ? ` (Kaava found ${and(xs)})` : '';
}

const preset = (id: PresetId, label: string, mode: Playbook['mode'], effort: Playbook['effort'], text: string): Playbook => ({ id, label, mode, effort, text });

/** Each preset, its text for what was found. */
export function presetOf(id: PresetId, s?: Found): Playbook {
  switch (id) {
    case 'map':
      return preset(id, 'Map this project', 'plan', 'high', `Map this project as it stands into \`docs/BUILD-PLAN.md\`. Read the code, the recent git history and the notes already here${notes(s)}, without changing anything. Make a phase for each area of work: finished work is a \`done\` task only with evidence (name the commit or the file in its \`does\`), open work is \`not_started\`, and nothing is guessed as \`working\`. Add one revision saying the plan was mapped from the project's current state. Change no code and no other file, and stop once the plan is written so I can review it. ${SCHEMA}`);
    case 'import': {
      const files = importFiles(s);
      const list = s && files.length > 0 ? importList(s, files) : "this project's planning notes";
      return preset(id, 'Import my existing plan', 'plan', 'medium', `Import my existing plan from ${list} into \`docs/BUILD-PLAN.md\`. Keep its phases, tasks and wording as written (shorten only a name that is too long), mark a task \`done\` only where it says so, and every other one \`not_started\`. If \`docs/BUILD-PLAN.md\` is already there, keep its text and add the block at its top. Leave every other file and the code as they are, and stop once the plan is written so I can review it. ${SCHEMA}`);
    }
    case 'next':
      return preset(id, 'Plan the next milestone', 'plan', 'high', `Plan the next milestone. Read \`docs/BUILD-PLAN.md\` (if it isn't there yet, first map the project's current state into it, read-only) and the recent git history, then propose the next phase: its goal, and its tasks as \`not_started\`, each with what it does, how it fits and what it comes after. Add that phase to the plan with a revision saying why, change nothing else, and stop for my review before any work starts. ${SCHEMA}`);
    case 'resume':
      return preset(id, 'Pick up where we left off', 'plan', 'medium', `Pick up where we left off. Read the recent git history, the uncommitted changes, \`docs/BUILD-PLAN.md\` and the notes here${notes(s)}, without changing anything, and tell me where things stand: what was finished last, what is half done, and what is still open. Then propose the next few tasks, in order, and stop for my review. Don't change any file yet.`);
    case 'stabilize':
      return preset(id, 'Stabilize', 'review', 'high', `Plan a stabilizing pass over this project. Find its weak spots by reading the code, the tests and the recent history, without changing anything: failing, flaky or missing tests, TODO and FIXME notes, dead code, unclear errors. Add them to \`docs/BUILD-PLAN.md\` as one new phase of \`not_started\` QA, cleanup and test tasks, the riskiest first, with a revision saying why. Change no code, and stop for my review. ${SCHEMA}`);
  }
}

/** "Create a build plan": Start's Plan & delegate, as the empty states have always offered it. */
export const CREATE: Playbook = { ...PLAYBOOKS.find((p) => p.id === 'plan')!, label: 'Create a build plan' };

/**
 * The planning presets for a project without a plan, in order: an existing project (git history,
 * a planning file, or files beyond a skeleton: the survey's `existing`) "Map this project" first
 * and "Create a build plan" last; a new folder (or one not surveyed yet) the other way round.
 * "Import my existing plan" only when there is something to import.
 */
export function planPresets(s?: Found): Playbook[] {
  const ids: PresetId[] = ['map', ...(importFiles(s).length > 0 ? (['import'] as const) : []), 'resume', 'next', 'stabilize'];
  const list = ids.map((id) => presetOf(id, s));
  return s?.existing ? [...list, CREATE] : [CREATE, ...list];
}

/**
 * Start's rows: the five chips and the planning presets (but "Create a build plan", which is Plan &
 * delegate), the presets first for an existing project; `sep`: the row a separator goes before.
 */
export function startRows(s?: Found): { rows: Playbook[]; sep: number } {
  const presets = planPresets(s).filter((p) => p !== CREATE);
  return s?.existing ? { rows: [...presets, ...PLAYBOOKS], sep: presets.length } : { rows: [...PLAYBOOKS, ...presets], sep: PLAYBOOKS.length };
}
