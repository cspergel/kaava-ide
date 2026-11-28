// Strategy Studio's step model (the controller plan, M2.5; MC17), in the Studio chunk: a preset as
// the Steps tab edits it, its JSON for the Text tab (`kaava.playbook/1`), and the JSON read back.
// The supervisor's parser (crates/kaava-supervisor/src/playbooks/format.rs) is the one that checks
// a preset whole, on Dry run and on Save; this side only shapes it, and refuses a text it can't
// show as steps (the Text tab keeps it, and the supervisor names its line). The shared fixture
// (crates/kaava-ipc/fixtures/playbook_studio.json) holds what `toJson` writes, which the parser
// takes whole (its test).
import type { Effort, PlaybookInfo, PlaybookStep, StepMode, TeamSpec } from '../runs';

export const SCHEMA = 'kaava.playbook/1';
/** The format's caps (crates/kaava-ipc/src/playbooks.rs). */
export const MAX_STEPS = 6;

export interface Draft {
  name: string;
  /** The project folder it is saved for (Save is scoped to the project). */
  project?: string;
  steps: PlaybookStep[];
  /** A saved team's tree (Team Builder's), kept as it is through an edit here. */
  team?: TeamSpec;
}

export const MODES: readonly StepMode[] = ['ask', 'plan', 'delegate', 'review'];
export const EFFORTS: readonly Effort[] = ['low', 'medium', 'high', 'xhigh', 'max'];

/** The JSON of a draft, its keys in the format's order, two spaces (what the Text tab shows). */
export function toJson(d: Draft): string {
  const steps = d.steps.map((s) => ({
    id: s.id,
    to: s.to,
    ...(s.count !== undefined && s.count !== 1 ? { count: s.count } : {}),
    mode: s.mode,
    effort: s.effort,
    ...(s.model ? { model: s.model } : {}),
    ...(s.subagent_model ? { subagent_model: s.subagent_model } : {}),
    ...(s.subagent_effort ? { subagent_effort: s.subagent_effort } : {}),
    when: s.when,
    text: s.text,
    ...(s.root ? { root: s.root } : {}),
    ...(s.profile ? { profile: s.profile } : {}),
  }));
  return JSON.stringify({ schema: SCHEMA, name: d.name, ...(d.project ? { project: d.project } : {}), ...(d.team ? { team: d.team } : {}), steps }, null, 2);
}

/** A saved preset (or a built-in, to duplicate) as a draft for `folder`. */
export const fromInfo = (p: PlaybookInfo, folder: string): Draft => ({ name: p.name, project: folder, steps: p.steps.map((s) => ({ ...s })), ...(p.team ? { team: p.team } : {}) });

/** The Text tab's JSON as steps; an error when it is no such shape (the supervisor checks the rest). */
export function fromJson(text: string): { draft: Draft } | { error: string } {
  let v: unknown;
  try {
    v = JSON.parse(text);
  } catch (e) {
    return { error: `Not JSON: ${(e as Error).message}` };
  }
  const o = v as Record<string, unknown> | null;
  if (!o || typeof o !== 'object' || typeof o.name !== 'string' || !Array.isArray(o.steps)) return { error: 'A preset is { "schema", "name", "steps": [...] }' };
  const steps: PlaybookStep[] = [];
  for (const [i, s] of o.steps.entries()) {
    const r = s as Record<string, unknown> | null;
    const strs = r && ['id', 'to', 'mode', 'effort', 'when', 'text'].every((k) => typeof r[k] === 'string');
    if (!strs) return { error: `Step ${i + 1} needs id, to, mode, effort, when and text` };
    steps.push(r as unknown as PlaybookStep);
  }
  return { draft: { name: o.name, ...(typeof o.project === 'string' ? { project: o.project } : {}), ...(o.team && typeof o.team === 'object' ? { team: o.team as TeamSpec } : {}), steps } };
}

/** A step id not taken yet: s1, s2, … */
const freeId = (d: Draft): string => {
  let n = d.steps.length + 1;
  while (d.steps.some((s) => s.id === `s${n}`)) n++;
  return `s${n}`;
};

/** + step: after the last step, to the same tab (the first: the lead, now); Opus, as the user prefers. */
export function addStep(d: Draft): Draft {
  if (d.steps.length >= MAX_STEPS) return d;
  const last = d.steps.at(-1);
  const s: PlaybookStep = last
    ? { id: freeId(d), to: `step:${last.id}`, mode: 'ask', effort: 'medium', model: 'opus', when: `finished:${last.id}`, text: '' }
    : { id: freeId(d), to: 'lead', mode: 'plan', effort: 'high', model: 'opus', when: 'now', text: 'Plan {goal}, then wait for my go-ahead.' };
  return { ...d, steps: [...d.steps, s] };
}

// ---- The tree ("Decided 2026-11-27": the visual builder) ----
//
// A step's parents are the steps its `when` names: `finished:a,b` (a join: ready once all of them
// finished) or `approved:a`. Steps with the same parent run in parallel, on their own recipients.
// The format wants each step after every step it names (its parents, and a `to: step:<id>`), so a
// change that moves a step in the tree reorders the list (`ordered`), and one that would make a
// loop is refused.

/** The steps step `s` waits on. */
export function parents(s: PlaybookStep): string[] {
  const at = s.when.indexOf(':');
  const kind = s.when.slice(0, at);
  const rest = s.when.slice(at + 1);
  return kind === 'finished' ? rest.split(',').filter(Boolean) : kind === 'approved' ? [rest] : [];
}

/** What step `s` names: its parents, and the step whose tabs it goes to. */
const needs = (s: PlaybookStep): string[] => [...parents(s), ...(s.to.startsWith('step:') ? [s.to.slice(5)] : [])];

/** The steps, each after what it names, in their order otherwise (stable); null for a loop. */
export function ordered(steps: readonly PlaybookStep[]): PlaybookStep[] | null {
  const out: PlaybookStep[] = [];
  const rest = [...steps];
  const placed = (id: string): boolean => out.some((x) => x.id === id) || !steps.some((x) => x.id === id);
  while (rest.length > 0) {
    const i = rest.findIndex((s) => needs(s).every(placed));
    if (i < 0) return null;
    out.push(...rest.splice(i, 1));
  }
  return out;
}

/** Whether step `id` waits on step `on`, directly or through others. */
function under(steps: readonly PlaybookStep[], id: string, on: string, seen = new Set<string>()): boolean {
  const s = steps.find((x) => x.id === id);
  if (!s || seen.has(id)) return false;
  seen.add(id);
  return needs(s).some((p) => p === on || under(steps, p, on, seen));
}

/** Each step's depth in the tree: a root 0, a step one deeper than its deepest parent. */
export function depths(steps: readonly PlaybookStep[]): number[] {
  const at = new Map<string, number>();
  return steps.map((s) => {
    const d = Math.max(-1, ...parents(s).map((p) => at.get(p) ?? -1)) + 1;
    at.set(s.id, d);
    return d;
  });
}

/** A step taken out: a join forgets it, what waited on it alone starts at once, what went to its tabs goes to the lead. */
export function removeStep(d: Draft, i: number): Draft {
  const gone = d.steps[i]?.id;
  if (gone === undefined) return d;
  const steps = d.steps
    .filter((_, j) => j !== i)
    .map((s) => {
      const ps = parents(s);
      if (!ps.includes(gone) && s.to !== `step:${gone}`) return s;
      const left = ps.filter((p) => p !== gone);
      const when = !ps.includes(gone) ? s.when : left.length > 0 ? `finished:${left.join(',')}` : 'now';
      return { ...s, when, ...(s.to === `step:${gone}` ? { to: 'lead' } : {}) };
    });
  return { ...d, steps };
}

/** Moves step `i` by `by` among the list (Alt+↑/↓); refused (null) past an end or before a step it names. */
export function moveStep(d: Draft, i: number, by: -1 | 1): Draft | null {
  const j = i + by;
  if (j < 0 || j >= d.steps.length) return null;
  const steps = [...d.steps];
  steps[i] = d.steps[j];
  steps[j] = d.steps[i];
  const first = steps[Math.min(i, j)];
  return needs(first).includes(steps[Math.max(i, j)].id) ? null : { ...d, steps };
}

/**
 * Step `i`'s fields changed (a picker, a drop in the tree, its Ready menu): the steps reordered so
 * each follows what it names; the draft as it was when the change would make a loop.
 */
export function setStep(d: Draft, i: number, patch: Partial<PlaybookStep>): Draft {
  const o = ordered(d.steps.map((s, j) => (j === i ? { ...s, ...patch } : s)));
  return o ? { ...d, steps: o } : d;
}

/** A drop of step `id` onto step `on` (`join`: beside its other parents), or onto the start (`on` null). */
export function dropOn(d: Draft, id: string, on: string | null, join = false): Draft {
  const i = d.steps.findIndex((s) => s.id === id);
  if (i < 0 || id === on) return d;
  if (on === null) return setStep(d, i, { when: 'now' });
  const ps = join ? parents(d.steps[i]).filter((p) => p !== on && d.steps[i].when.startsWith('finished:')) : [];
  return setStep(d, i, { when: `finished:${[...ps, on].join(',')}` });
}

/** The recipients step `i` may name: the fixed ones, then the tabs of each step not waiting on it. */
export function toChoices(d: Draft, i: number): Array<[string, string]> {
  const me = d.steps[i]?.id ?? '';
  const fixed: Array<[string, string]> = [['lead', 'the lead'], ['pick', 'a tab you pick'], ['new', 'a new Claude tab'], ['new_isolated', 'a new isolated session']];
  return [...fixed, ...d.steps.flatMap((s, j): Array<[string, string]> => (s.id === me || under(d.steps, s.id, me) ? [] : [[`step:${s.id}`, `same as step ${j + 1}`]]))];
}

/**
 * Step `i`'s Ready menu, which is also how it moves in the tree from the keyboard: at the start;
 * after each step not waiting on it; also after another (a join: all must finish); after you
 * approve one. What it has that is none of these (a `tasks:` condition) is kept, as written.
 */
export function whenChoices(d: Draft, i: number): Array<[string, string]> {
  const s = d.steps[i];
  if (!s) return [];
  const n = (id: string): number => d.steps.findIndex((x) => x.id === id) + 1;
  const free = d.steps.filter((x) => x.id !== s.id && !under(d.steps, x.id, s.id));
  const ps = s.when.startsWith('finished:') ? parents(s) : [];
  const out: Array<[string, string]> = [
    ['now', 'at the start'],
    ...free.map((x): [string, string] => [`finished:${x.id}`, `after step ${n(x.id)} finishes`]),
    ...free.filter((x) => ps.length > 0 && !ps.includes(x.id)).map((x): [string, string] => [`finished:${[...ps, x.id].join(',')}`, `after steps ${[...ps, x.id].map(n).join(' and ')} finish`]),
    ...free.map((x): [string, string] => [`approved:${x.id}`, `after you approve step ${n(x.id)}`]),
  ];
  if (out.some(([w]) => w === s.when)) return out;
  return [...out, [s.when, ps.length > 1 ? `after steps ${ps.map(n).join(' and ')} finish` : s.when]];
}

// ---- Describe ("Decided 2026-11-27"): the request Studio puts in the composer ----

/** The composer's text for Describe: the user's words, and the format Claude is to answer in. */
export function describeRequest(words: string): string {
  return [
    `Draft a Kaava playbook (kaava.playbook/1) for this project: ${words.trim()}`,
    '',
    'Reply with the playbook as JSON in one fenced code block whose fence line is ```kaava-playbook, and do no other work.',
    'The shape: {"schema": "kaava.playbook/1", "name": "...", "steps": [{"id": "plan", "to": "lead", "mode": "plan", "effort": "high", "model": "opus", "when": "now", "text": "Plan {goal}, then wait for my go-ahead."}]}',
    '- 1 to 6 steps; an id is a-z, 0-9 or _, starting with a letter.',
    '- to: lead, step:<an earlier id> (its tabs), pick, new or new_isolated (a new one may add "count": 1-4; 4 new tabs in all).',
    '- mode: ask, plan, delegate or review. effort: low, medium, high or max. model: opus or sonnet (prefer opus at different efforts).',
    '- when: now, finished:<id> or finished:<id>,<id> (ready once all of them finished), or approved:<id>; earlier steps only. Steps that wait on the same step run in parallel.',
    '- text: the message the step sends, 4000 characters at most; {goal} stands for the goal.',
  ].join('\n');
}

/** The composer's text asking Claude to fix a block the parser refused. */
export const fixRequest = (where: string, message: string): string =>
  `The kaava-playbook block in your last reply doesn't parse (${where}${message}). Reply again with the whole corrected playbook in one \`\`\`kaava-playbook block, and do no other work.`;
