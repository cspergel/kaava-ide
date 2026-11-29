// Playbooks and runs, the `runs` chunk (the controller plan, M2.4 and M2.5): loaded at a welcome
// that lists FEATURE_PLAYBOOKS (runs.ts `connectRuns`), it watches the runs, reads and checks the
// supervisor's playbook and run messages into runsLink's signals, and holds what the run strip,
// Studio, Start and Mission Control share: the words, the order of presets, and Send ▸.
//
// - **Send ▸ never sends.** It fills the composer with the step's To (its tabs), Mode and text and
//   its `compose_id`; the user's Enter sends it under the composer's rules (MC2, MC3, MC11). A step
//   to new tabs first asks for them (`run_spawn`, the click's), then fills the composer once the
//   run says they started; the supervisor holds the message until each is linked and Idle (MC7).
// - **Run plan** starts the run (`run_start`, which types nothing) and then fills step 1 as Send ▸.
// - **No timer, no thread:** everything here runs on a message or a click.
// - A run that did not change keeps its object (and its project's other runs theirs), so the strip
//   showing it is not drawn again.
// Only types from runs.ts: a value import of it from this chunk, which main loads, makes the build
// split Preact's hooks out of the main bundle (k7.test.ts). The link is handed in (`bind`).
import type { AgentFilesReply, PlaybookInfo, PlaybookReply, QuestionsReply, RunMsg, RunPlan, RunsLink, RunView, StepRefusal, StepState, TeamNode, TeamReply, TeamSpec } from '../runs';
import { folderKey } from './projects';
import type { Store } from './store';

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isStr = (v: unknown): v is string => typeof v === 'string';
const isNum = (v: unknown): v is number => typeof v === 'number' && Number.isInteger(v) && v >= 0;
const optStr = (v: unknown): boolean => v === undefined || isStr(v);
const optNum = (v: unknown): boolean => v === undefined || isNum(v);
const MODES = ['ask', 'plan', 'delegate', 'review'];
const KINDS = ['waiting', 'ready', 'sent', 'finished', 'approved', 'skipped', 'held', 'refused'];

const refusalOk = (r: unknown): boolean => r === undefined || (isObj(r) && isStr(r.reason) && optStr(r.detail));
/** The fields a saved step, a planned one and a run's step share: `mode` strict (it fills the composer). */
const stepOk = (s: Record<string, unknown>): boolean => isStr(s.id) && isStr(s.when) && isStr(s.text) && isStr(s.effort) && MODES.includes(s.mode as string);

function checkStep(s: unknown): StepState | null {
  if (!isObj(s) || !stepOk(s) || !isStr(s.state) || !isStr(s.to) || !isStr(s.compose_id) || !Array.isArray(s.sessions) || !s.sessions.every(isNum)) return null;
  if (!optNum(s.new_tabs) || !(s.spawned === undefined || typeof s.spawned === 'boolean') || !optNum(s.ready_since) || !refusalOk(s.refused)) return null;
  const e = s.evidence;
  if (e !== undefined && !(isObj(e) && isStr(e.kind) && isNum(e.at) && isStr(e.detail))) return null;
  // A state this build doesn't know is shown as such, never guessed (the wire's forward-compatible enum).
  return { ...(s as unknown as StepState), state: KINDS.includes(s.state) ? (s.state as StepState['state']) : 'unknown' };
}

/** A `run`'s run, checked whole (null: not one). */
export function checkRun(r: unknown): RunView | null {
  if (!isObj(r) || !isStr(r.run_id) || !isStr(r.project) || !isStr(r.name) || !isStr(r.goal) || !isNum(r.started_at) || !Array.isArray(r.steps)) return null;
  const steps = r.steps.map(checkStep);
  if (steps.length === 0 || steps.some((s) => s === null)) return null;
  const asks = r.asks;
  if (asks !== undefined && !(Array.isArray(asks) && asks.every((a) => isObj(a) && isNum(a.from) && isNum(a.to) && Array.isArray(a.steps) && a.steps.every(isStr)))) return null;
  return { run_id: r.run_id, project: r.project, name: r.name, goal: r.goal, started_at: r.started_at, steps: steps as StepState[], ...(asks ? { asks: asks as RunView['asks'] } : {}) };
}

const optBool = (v: unknown): boolean => v === undefined || typeof v === 'boolean';
const ROLES = ['architect', 'scout', 'team_lead', 'implementer', 'merger', 'reviewer_standards', 'reviewer_spec'];
const optRole = (v: unknown): boolean => v === undefined || ROLES.includes(v as string);
const pickOk = (p: unknown): boolean => isObj(p) && optStr(p.model) && optStr(p.effort) && optRole(p.role) && optStr(p.notes);
const nodeOk = (n: unknown): n is TeamNode =>
  isObj(n) && isStr(n.label) && optStr(n.model) && optStr(n.effort) && optStr(n.subagent_model) && optStr(n.subagent_effort) && Array.isArray(n.subagents) && n.subagents.every(isStr) && optBool(n.tab) && optBool(n.worktree) && optRole(n.role) && optStr(n.notes) &&
  (n.models === undefined || n.models === 'fixed' || n.models === 'smart') && optNum(n.budget) && (n.allowed === undefined || (Array.isArray(n.allowed) && n.allowed.every(isStr))) &&
  (n.picks === undefined || (Array.isArray(n.picks) && n.picks.length <= n.subagents.length && n.picks.every(pickOk)));
/** The Chief of Staff's fields of a team: strict words (each decides a brief). */
const cosOk = (t: Record<string, unknown>): boolean =>
  (t.leeway === undefined || ['ask', 'plan', 'goal'].includes(t.leeway as string)) &&
  (t.architect === undefined || (isObj(t.architect) && ['opus', 'fable'].includes(t.architect.model as string) && optStr(t.architect.effort))) &&
  (t.cos === undefined || (isObj(t.cos) && isStr(t.cos.folder) && optStr(t.cos.integration) && optStr(t.cos.fixed) && optNum(t.cos.heartbeat_min)));
/** A team's tree, checked whole (null: not one); the supervisor's parser has checked its caps. */
export function checkTeam(t: unknown): TeamSpec | null {
  if (!isObj(t) || !isStr(t.name) || !nodeOk(t.lead) || !Array.isArray(t.teams) || !t.teams.every(nodeOk) || !isObj(t.limits) || !isNum(t.limits.total) || !isNum(t.limits.parallel) || !optBool(t.agent_files) || !cosOk(t)) return null;
  return t as unknown as TeamSpec;
}

/** A `questions_reply`, checked whole (null: not one): a block only as the supervisor's parser took it. */
export function checkQuestions(m: Record<string, unknown>): QuestionsReply | null {
  if (!isNum(m.session_id) || !optStr(m.text) || !optNum(m.at) || !optNum(m.line) || !optNum(m.column) || !optStr(m.message)) return null;
  const b = m.block;
  const qOk = (q: unknown): boolean => isObj(q) && isNum(q.n) && isStr(q.q) && isStr(q.recommended) && optStr(q.why);
  if (b === undefined) return m as unknown as QuestionsReply;
  // `questions` is left out when there are none (a done round).
  const qs = isObj(b) ? (b.questions ?? []) : null;
  if (!isObj(b) || !isNum(b.round) || !Array.isArray(qs) || qs.length > 12 || !qs.every(qOk) || !optBool(b.done) || !optStr(b.summary)) return null;
  return { ...(m as unknown as QuestionsReply), block: { ...(b as unknown as NonNullable<QuestionsReply['block']>), questions: qs as NonNullable<QuestionsReply['block']>['questions'] } };
}

function checkInfo(p: unknown): PlaybookInfo | null {
  if (!isObj(p) || !isStr(p.id) || !isStr(p.name) || typeof p.builtin !== 'boolean' || !isNum(p.updated) || !optStr(p.project) || !Array.isArray(p.steps)) return null;
  if (p.team !== undefined && !checkTeam(p.team)) return null;
  const ok = p.steps.every((s) => isObj(s) && stepOk(s) && isStr(s.to) && optNum(s.count) && optStr(s.root) && optStr(s.profile));
  return ok ? (p as unknown as PlaybookInfo) : null;
}

function checkPlan(m: Record<string, unknown>): RunPlan | null {
  const envOk = (e: unknown): boolean => e === undefined || (Array.isArray(e) && e.every((l) => isObj(l) && isStr(l.name) && optStr(l.value)));
  const recipientOk = (r: unknown): boolean => isObj(r) && optNum(r.session_id) && (r.new === undefined || (isObj(r.new) && isStr(r.new.root))) && optStr(r.permission_mode);
  const ok = isStr(m.plan_id) && isStr(m.project) && isStr(m.name) && isStr(m.goal) && isNum(m.new_tabs) && Array.isArray(m.steps) &&
    m.steps.every((s) => isObj(s) && stepOk(s) && Array.isArray(s.to) && s.to.every(recipientOk) && refusalOk(s.refused) && envOk(s.env)) &&
    (m.shared_copy === undefined || (Array.isArray(m.shared_copy) && m.shared_copy.every((c) => isObj(c) && isStr(c.worktree) && Array.isArray(c.steps) && c.steps.every(isStr))));
  return ok ? (m as unknown as RunPlan) : null;
}

let runsLink = null as unknown as RunsLink;
/** runs.ts's signals, handed in by main (`start`) and by each chunk that uses this one. */
export function bind(l: RunsLink): void {
  runsLink = l;
}

/** The last text of each run as told, to keep the object of one that did not change. */
const told = new Map<string, string>();
/** A step whose new tabs were asked for: its composer is filled once the run says they started. */
let fillAfterSpawn: { run: string; step: string; store: Store } | null = null;
/** Run plan was clicked: the project's next new run fills its step 1. */
let afterStart: { key: string; store: Store } | null = null;

const send = (m: RunMsg): void => runsLink.send?.(m);

function setRun(key: string, run: RunView | null): void {
  const next = new Map(runsLink.runs.peek());
  if (run) next.set(key, run);
  else next.delete(key);
  runsLink.runs.value = next;
}

/** A message main's parse doesn't know: true if it is one of these (taken, or a malformed one dropped). */
export function take(raw: string): boolean {
  let m: unknown;
  try {
    m = JSON.parse(raw);
  } catch {
    return false;
  }
  if (!isObj(m)) return false;
  const l = runsLink;
  switch (m.type) {
    case 'playbooks': {
      const list = Array.isArray(m.list) ? m.list.map(checkInfo) : [null];
      if (list.some((p) => p === null)) break; // never a half-read list
      l.playbooks.value = list as PlaybookInfo[];
      const r = l.reply.peek();
      if (r?.type === 'pending' && r.save) l.reply.value = { type: 'saved', at: Date.now() };
      break;
    }
    case 'playbook_refused':
      if (isStr(m.message) && optNum(m.line) && optNum(m.column)) l.reply.value = m as RunMsg & { type: 'playbook_refused'; message: string };
      break;
    case 'run_plan': {
      const plan = checkPlan(m);
      if (plan) l.reply.value = plan;
      break;
    }
    case 'run': {
      const run = checkRun(m.run);
      if (!run) break;
      const key = folderKey(run.project);
      const text = JSON.stringify(m.run);
      const before = l.runs.peek().get(key);
      if (before?.run_id !== run.run_id || told.get(run.run_id) !== text) {
        told.set(run.run_id, text);
        setRun(key, run);
      }
      const a = afterStart;
      if (a && a.key === key && !before) {
        afterStart = null;
        l.studio.value = l.team.value = null;
        sendStep(a.store, run, run.steps[0]);
      }
      const f = fillAfterSpawn;
      const s = f && f.run === run.run_id ? run.steps.find((x) => x.id === f.step) : undefined;
      if (f && s?.spawned && s.sessions.length > 0) {
        fillAfterSpawn = null;
        fill(f.store, s);
      }
      break;
    }
    case 'run_ended':
      for (const [key, run] of l.runs.peek()) {
        if (run.run_id !== m.run_id) continue;
        told.delete(run.run_id);
        setRun(key, null);
      }
      break;
    case 'playbook_reply':
      if (isNum(m.session_id) && optStr(m.text) && optNum(m.at) && optNum(m.line) && optNum(m.column) && optStr(m.message)) l.reply.value = m as unknown as PlaybookReply;
      break;
    case 'team_reply':
      if (isNum(m.session_id) && optStr(m.text) && optNum(m.at) && optNum(m.line) && optNum(m.column) && optStr(m.message) && (m.team === undefined || checkTeam(m.team))) l.reply.value = m as unknown as TeamReply;
      break;
    // The Chief of Staff's questions panel (FEATURE_COS; ui/Questions.tsx): read-only, types nothing.
    case 'questions_reply': {
      const q = checkQuestions(m);
      if (q) l.questions.value = q;
      break;
    }
    // A team's agent files (FEATURE_AGENT_FILES): the guided flow (ui/AgentFiles.tsx) checks and shows them.
    case 'agent_files':
    case 'agent_files_preview':
    case 'agent_files_refused':
      l.files.value = m as AgentFilesReply;
      break;
    // Mockups (FEATURE_MOCKUPS; the change-requests plan, §5): the inbox, an image read, a capture.
    case 'inbox_staged':
    case 'inbox_state':
    case 'image':
    case 'captured':
      l.mockups?.(m);
      break;
    // Smart mode's drill-down (FEATURE_SMART): read once on the click; the Spend view checks it.
    case 'spawn_facts':
      l.spawns.value = m;
      break;
    case 'run_refused': {
      if (!isStr(m.reason) || !optStr(m.detail)) break;
      const words = runRefusalWords(m.reason, m.detail as string | undefined);
      if (fillAfterSpawn?.run === m.run_id) fillAfterSpawn = null;
      const hit = [...l.runs.peek()].find(([, r]) => r.run_id === m.run_id);
      if (hit) setRun(hit[0], { ...hit[1], note: words });
      else {
        afterStart = null;
        l.reply.value = { type: 'run_refused', reason: m.reason, ...(isStr(m.detail) ? { detail: m.detail } : {}) };
      }
      break;
    }
    default:
      return false;
  }
  return true;
}

/** The chunk loaded for this connection: it reads the messages, and watches the runs. */
export function start(l: RunsLink): void {
  bind(l);
  runsLink.take = take;
  told.clear();
  fillAfterSpawn = afterStart = null;
  send({ type: 'watch_runs' });
  send({ type: 'playbooks' });
}

// ---- Words ----

export const MODE_WORD: Record<string, string> = { ask: 'Ask', plan: 'Plan first', delegate: 'Delegate', review: 'Review' };

const REFUSAL: Record<string, string> = {
  no_lead: 'no Claude tab in this project to lead it',
  no_pick: 'pick a tab for it',
  not_claude: 'not a Claude tab (a shell runs what is typed)',
  no_composer: "its agent can't take messages",
  ended: 'its tab has ended',
  no_recipient: 'no tab to send it to',
  too_many_new_tabs: 'a run starts 4 new tabs at most',
  not_a_repo: 'not a git repository: no isolated session',
  network: 'a network folder: no isolated session',
  synced: 'a synced folder: no isolated session',
  too_long: 'the worktree folder would be too long',
  no_name: 'no free worktree name',
  no_profile: 'its launch profile is gone',
};

/** A step's refusal in words (the preflight's own words after it, when it gave some). */
export const refusalWords = (r: StepRefusal): string => (r.detail ? `${REFUSAL[r.reason] ?? r.reason}: ${r.detail}` : (REFUSAL[r.reason] ?? r.reason));

const RUN_REFUSAL: Record<string, string> = {
  one_active_run: 'This project has a run already: end it first',
  no_plan: 'That dry run is gone: run it again',
  no_run: 'That run has ended',
  no_step: 'No such step',
  step_done: 'That step is done',
  spawned: 'Its tabs have started already',
  bad_tab: 'That tab is not a live Claude tab',
  too_many_new_tabs: 'A run starts 4 new tabs at most',
  no_playbook: 'That preset is gone',
  spawn_failed: 'The new tab could not start',
};

export const runRefusalWords = (reason: string, detail?: string): string => `${RUN_REFUSAL[reason] ?? reason}${detail ? `: ${detail}` : ''}`;

/** "after step 1 finishes" (the step's number in `ids`). */
export function whenWords(when: string, ids: readonly string[]): string {
  const [kind, rest = ''] = when.split(/:(.*)/s);
  const n = ids.indexOf(rest) + 1;
  const all = rest.split(',');
  if (kind === 'finished') return all.length > 1 ? `after steps ${all.map((id) => ids.indexOf(id) + 1).join(' and ')} finish` : `after step ${n} finishes`;
  if (kind === 'approved') return `after you approve step ${n}`;
  if (kind === 'tasks') return `after plan tasks ${rest.split(',').join(', ')} are done`;
  if (kind === 'questions_done') return `after step ${n}'s interview is done`;
  if (kind === 'team_approved') return "after you approve the team's agent files";
  if (kind === 'reviews_read') return 'after both reviews are written';
  return kind === 'now' ? 'now' : when;
}

/** A run's step state in words: "ready: S01 ended its turn; no subagents running". */
export function stateWords(s: StepState, ids: readonly string[]): string {
  switch (s.state) {
    case 'ready':
      return s.evidence && s.evidence.kind !== 'now' ? `ready: ${s.evidence.detail}` : 'ready';
    case 'waiting':
      return `waiting ${whenWords(s.when, ids)}`;
    case 'held':
      return 'held: Release on its tab first';
    case 'refused':
      return s.refused ? `refused: ${refusalWords(s.refused)}` : 'refused';
    default:
      return s.state;
  }
}

/** Done with: nothing more to send for it. */
const done = (s: StepState): boolean => s.state === 'finished' || s.state === 'approved' || s.state === 'skipped' || s.state === 'refused';

/** The step the run is at: the first ready one, else the first not done (null: none). */
export function current(run: RunView): { i: number; step: StepState } | null {
  let i = run.steps.findIndex((s) => s.state === 'ready');
  if (i < 0) i = run.steps.findIndex((s) => !done(s));
  return i < 0 ? null : { i, step: run.steps[i] };
}

/** Whether Send ▸ can fill the composer for this step (ready, or waiting: "Send anyway"). */
export const sendable = (s: StepState): boolean => (s.state === 'ready' || s.state === 'waiting') && (s.sessions.length > 0 || (s.new_tabs ?? 0) > 0);

/** A project's presets, its saved ones first (scoped to its folder, or to none), then the built-ins. */
export function presetsFor(list: readonly PlaybookInfo[], folder: string | null): PlaybookInfo[] {
  const key = folderKey(folder);
  const saved = list.filter((p) => !p.builtin && (p.project === undefined || folderKey(p.project) === key));
  return [...saved, ...list.filter((p) => p.builtin)];
}

/** A tab's short name ("S01"), as its title starts; one gone: "a closed tab". */
export function tabWord(store: Store, id: number): string {
  const t = store.sessions.value.find((s) => s.id === id)?.title;
  return t ? t.split(' · ')[0] : 'a closed tab';
}

/** A project's folder (its primary root), as a run names it; null for one with none. */
export const folderOf = (store: Store, project: string | null): string | null => store.projects.value.find((p) => p.key === project)?.folder ?? null;

// ---- Actions (each a click's) ----

/** A placeholder left in a step's text (Studio's goal left empty, state/playbooks.ts `placeholder`): the composer's rule. */
const PLACEHOLDER = /‹[^‹›\n]{1,40}›/;

function fill(store: Store, s: StepState): void {
  const c = store.composer;
  // The placeholder selected, so typing replaces it, and the composer refuses Send while it is left.
  const left = PLACEHOLDER.exec(s.text);
  const caret: readonly [number, number] = left ? [left.index, left.index + left[0].length] : [s.text.length, s.text.length];
  c.play({ mode: s.mode, text: s.text, caret, to: s.sessions, id: s.compose_id });
  c.summon();
}

/** Send ▸: fills the composer with the step (asking for its new tabs first); never sends. */
export function sendStep(store: Store, run: RunView, s: StepState): void {
  if (!sendable(s)) return;
  if ((s.new_tabs ?? 0) > 0 && !s.spawned) {
    fillAfterSpawn = { run: run.run_id, step: s.id, store };
    send({ type: 'run_spawn', run_id: run.run_id, step: s.id });
    return;
  }
  fill(store, s);
}

export const skipStep = (run: RunView, step: string): void => send({ type: 'run_skip', run_id: run.run_id, step });
export const endRun = (run: RunView): void => send({ type: 'run_end', run_id: run.run_id });
/** The retarget question's answer: send `from`'s later steps to `to` (or keep them on `from`). */
export const retarget = (run: RunView, from: number, to: number, keep: boolean): void => send({ type: 'run_retarget', run_id: run.run_id, from, to, ...(keep ? { keep } : {}) });

/** Dry run: the supervisor resolves every step (nothing starts). */
export function dryRun(folder: string, p: { id?: string; text?: string }, goal: string, picks: ReadonlyArray<{ step: string; session_id: number }>): void {
  runsLink.reply.value = { type: 'pending' };
  send({ type: 'run_check', project: folder, ...(p.text !== undefined ? { playbook: p.text } : { playbook_id: p.id }), goal, ...(picks.length > 0 ? { picks } : {}) });
}

/** Run plan: starts the run (typing nothing); its step 1 then fills the composer. */
export function startRun(store: Store, plan: RunPlan, isolate: readonly string[]): void {
  afterStart = { key: folderKey(plan.project), store };
  send({ type: 'run_start', plan_id: plan.plan_id, ...(isolate.length > 0 ? { isolate_steps: [...isolate] } : {}) });
}

export function savePreset(id: string | undefined, text: string): void {
  runsLink.reply.value = { type: 'pending', save: true };
  send({ type: 'playbook_save', ...(id ? { id } : {}), text });
}

export const deletePreset = (id: string): void => send({ type: 'playbook_delete', id });

/** Team Builder's Describe: reads the `kaava-team` block tab `session` wrote since `after` (read-only). */
export function askTeamReply(session: number, after: number): void {
  runsLink.reply.value = { type: 'pending' };
  send({ type: 'team_reply', session_id: session, after });
}

/**
 * A preset's click: a saved team opens Team Builder (its tree), any other preset Studio (`preview`:
 * to run it). Only one of the two sheets is open at a time.
 */
export function openPreset(project: string, folder: string, p: PlaybookInfo | undefined, preview: boolean): void {
  if (p?.team) {
    runsLink.studio.value = null;
    runsLink.team.value = { project, folder, id: p.id };
    return;
  }
  runsLink.team.value = null;
  runsLink.studio.value = { project, folder, ...(p ? { id: p.id } : {}), preview };
}

/** Team Builder for a project: a new team, or the Opus preset. */
export function openTeam(project: string, folder: string, preset?: 'opus'): void {
  runsLink.studio.value = null;
  runsLink.team.value = { project, folder, ...(preset ? { preset } : {}) };
}

/** The Chief of Staff sheet for a project (Start, Team Builder's and Studio's presets): the other sheets close. */
export function openCos(project: string, folder: string): void {
  runsLink.studio.value = runsLink.team.value = null;
  runsLink.cos.value = { project, folder };
}

/** The questions panel: reads the newest `kaava-questions` block tab `session` wrote since `after` (read-only). */
export function askQuestions(session: number, after: number): void {
  send({ type: 'questions_reply', session_id: session, after });
}

/** Describe: reads the `kaava-playbook` block tab `session` wrote since `after` (read-only; nothing runs). */
export function askReply(session: number, after: number): void {
  runsLink.reply.value = { type: 'pending' };
  send({ type: 'playbook_reply', session_id: session, after });
}

