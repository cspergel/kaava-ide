// Run plan… (docs/plans/2026-11-30-run-plan-walkthrough.md), the `Walkthrough` chunk: one guided
// walkthrough, the same for an existing and a new project. Four steps, each one screen (a big
// title, a sentence of help, the choices, Back and Next): Project, Plan, Team, How much it asks;
// then a summary and **Start ▶**.
//
// - **Start** (the user's click is the send) opens the lead's Claude tab in the project folder
//   (`claude`, exactly as the + menu starts it). While Claude shows its first-run trust question the
//   walkthrough says "Approve this folder in Claude" with a button that shows that tab, and waits:
//   Kaava never answers Claude's own dialogs. Once the tab is Idle at its prompt, the brief built
//   from the four choices (state/walkthrough.ts, with the Chief of Staff's prompts) is sent to it
//   **once** (the composer's `deliver`, keyed by the run: a second send of one run is refused; held
//   by the supervisor until it can be typed). If the supervisor holds it at Claude's trust dialog
//   (`trust_folder`, the composer's guard), the walkthrough says "Approve this folder in Claude"
//   again, with Show that tab, and the brief goes by itself after; if Claude exits there, the brief
//   was cancelled (nothing sent) and Retry starts afresh. A new Start on the folder cancels the old
//   run's brief still held, so no brief is ever typed twice. If Claude exits, or isn't installed, it
//   says so and offers Retry.
// - **Then the Watch view:** the project's agents (a click opens the tab), the live previews (the
//   Peek grid), the Build Map line, the Chief of Staff panel (the dock's, `walkLink.cosPanel`, where
//   the lead's questions are answered), and the phone line. A "Plan running" chip on the project row reopens it.
// - **Never stuck:** each wait says what it waits for and what to do (the trust question, the lead
//   busy, a question for you, the supervisor reconnecting, no plan found, no Claude).
//
// No timer: a click, a reply or a signal moves it on.
import type { ComponentChildren, JSX } from 'preact';
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { composeMsg } from '../compose';
import type { Receipt } from '../state/compose';
import { newProjectLink } from '../newProject';
import { profilesLink } from '../profiles';
import { runsLink, type Leeway } from '../runs';
import { confirmText, DEFAULT_ROOT, LEAD_NAME, rootOf, slugOf } from '../state/cosPrompts';
import { folderKey, folderName } from '../state/projects';
import type { Actions, SessionFacts, Store } from '../state/store';
import { ASKS, briefFor, countPlan, DEFAULTS, fromSurvey, goalOf, parseFound, preselect, suggestTeam, summary, TEAMS, type Architect, type Choices, type Found, type Suggestion, type TeamChoice } from '../state/walkthrough';
import { walkLink } from '../walkthrough';
import { adoptCss } from './adopt-css';
import { Icon } from './icons';
import studioCss from './studio.css?inline';
import css from './walk.css?inline';

interface Props {
  store: Store;
  actions: Actions;
}

/** Each folder's last `plan_found` (by its key), and the open sheet's redraw. */
export const found = new Map<string, Found>();
let redraw: (() => void) | null = null;
walkLink.take = (raw) => {
  let f: Found | null = null;
  try {
    f = parseFound(JSON.parse(raw));
  } catch {
    /* not JSON */
  }
  if (!f) return false;
  found.set(folderKey(f.path), f);
  redraw?.();
  return true;
};

/** A started plan: its choices, and how far its lead got. */
export interface Run {
  c: Choices;
  s: Suggestion;
  key: string;
  /** The tabs there were at Start: the lead is the new Claude tab in the folder. */
  before: Set<number>;
  /** The connection's words at Start (a later "Claude Code CLI not found" is this Start's). */
  conn: string;
  lead?: number;
  sentAt?: number;
  id?: string;
  /** The lead's last state (a turn's end reads its questions). */
  was?: string;
  grid?: boolean;
  stop?: () => void;
}
/** The runs, by folder key (this window's). */
export const runs = new Map<string, Run>();

export const leadOf = (r: Run, store: Store): SessionFacts | undefined =>
  store.sessions.value.find((f) => (r.lead !== undefined ? f.id === r.lead : f.program === 'claude' && !r.before.has(f.id) && folderKey(f.folder) === r.key));
export const offline = (conn: string): boolean => /reconnect|disconnect|starting kaava|connecting/i.test(conn);

export type Phase = 'starting' | 'trust' | 'exited' | 'untrusted' | 'noclaude' | 'sent';
/** The run's brief's newest receipt (none: not sent, or no word yet). */
export const briefReceipt = (r: Run, store: Store): Receipt | undefined => (r.id ? store.composer.delivered.value.get(r.id)?.receipt : undefined);
/** Where a run is, from the store alone. */
export function phaseOf(r: Run, store: Store): Phase {
  if (r.sentAt) {
    // The supervisor's trust guard (the composer's note): held at Claude's trust dialog, or cancelled there.
    const b = briefReceipt(r, store);
    if (b?.reason === 'trust_folder') return b.state === 'held' ? 'trust' : b.state === 'cancelled' ? 'untrusted' : 'sent';
    return 'sent';
  }
  const t = leadOf(r, store);
  const conn = store.connection.value;
  if (!t) return conn !== r.conn && /claude/i.test(conn) && /not found/i.test(conn) ? 'noclaude' : 'starting';
  if (!t.alive) return 'exited';
  return store.status.value.sessions.get(t.id)?.state === 'needsYou' ? 'trust' : 'starting';
}

/** On each change: the lead found; the brief sent once it is Idle (once); a turn's end reads its questions. */
function advance(r: Run, store: Store): void {
  const t = leadOf(r, store);
  if (!t) return;
  r.lead = t.id;
  const state = store.status.value.sessions.get(t.id)?.state;
  if (r.sentAt) {
    if (r.c.team !== 'solo' && r.was === 'working' && state !== 'working') runsLink.send?.({ type: 'questions_reply', session_id: t.id, after: r.sentAt });
    r.was = state;
    return;
  }
  if (!t.alive || state !== 'idle' || t.link === 'not_linked' || !store.composer.ready.peek()) return;
  const at = Date.now();
  const key = `walk-${at.toString(36)}`;
  const text = briefFor(r.c, r.s);
  // Once per run (`deliver` refuses a second): the supervisor holds it until it can type, at a
  // trust dialog too (`trust_folder`). Its receipt is the run's (`briefReceipt`), whatever else the
  // composer sends; the receipt row shows it as a composer send would (Show that tab at the trust).
  if (!store.composer.deliver(key, t.id, text)) return;
  r.sentAt = at;
  r.id = key;
  const id = store.composer.delivered.peek().get(key)?.id;
  if (id) store.composer.sent.value = { id, receipts: new Map([[t.id, { state: 'sent' }]]), text };
  if (r.c.team === 'solo') return;
  // The Chief of Staff's own links: the leeway setting, the lead's tab, and its sheet's draft at the interview.
  runsLink.send?.({ type: 'set_cos_folder', project: r.c.folder, folder: DEFAULT_ROOT, leeway: r.c.leeway });
  store.cos.setLeads(t.project, [{ lead: LEAD_NAME, session_id: t.id, ...(t.key ? { key: t.key } : {}), picked: at }, ...store.cos.leads(t.project).filter((l) => l.lead !== LEAD_NAME)]);
  const brief = { plans: r.c.plan.kind === 'found' ? [r.c.plan.path] : [], mockups: !!r.c.mockups };
  void import('./CosStart').then((m) => {
    m.cosDrafts.set(t.project, { goal: goalOf(r.c), typed: null, pick: t.id, skills: false, chosen: r.c.leeway, lead: t.id, ...(t.key ? { leadKey: t.key } : {}), after: at, started: at, brief });
    // The interview's Confirm, as the sheet builds it for this draft: the dock (the Watch view's panel) sends it.
    m.keepConfirm(t.id, at, confirmText(`${rootOf(DEFAULT_ROOT)}/${slugOf(goalOf(r.c))}`, [], r.c.leeway));
    // The run's brief: the panel's Restart the run sends it again.
    m.keepBrief(t.id, at, text);
  });
}

/** Start ▶ (and Retry): the lead's Claude tab in the folder, on this click; the brief follows once it is ready. */
function start(store: Store, actions: Actions, c: Choices, s: Suggestion): void {
  const key = folderKey(c.folder);
  const old = runs.get(key);
  old?.stop?.();
  // The old run's brief, still held for its tab (at the trust dialog, say): cancelled, so that tab
  // never types it once this run's lead has it too.
  const b = old?.lead !== undefined && old.id ? store.composer.delivered.peek().get(old.id) : undefined;
  if (old?.lead !== undefined && b?.id && b.receipt?.state === 'held') profilesLink.send?.(composeMsg.cancelHeld(b.id, old.lead));
  const r: Run = { c, s, key, before: new Set(store.sessions.peek().map((f) => f.id)), conn: store.connection.peek() };
  runs.set(key, r);
  walkLink.running.value = new Set(runs.keys());
  const tick = (): void => advance(r, store);
  const offs = [store.sessions.subscribe(tick), store.status.subscribe(tick), store.composer.ready.subscribe(tick)];
  r.stop = () => offs.forEach((f) => f());
  actions.spawn('claude', false, c.folder);
  walkLink.open.value = { folder: c.folder };
}

const STEPS = ['Project', 'Plan', 'Team', 'How much it asks'];

export function Walkthrough(props: Props): JSX.Element | null {
  adoptCss('studio', studioCss);
  adoptCss('walk', css);
  const [n, bump] = useState(0);
  useEffect(() => {
    redraw = () => bump((n) => n + 1);
    return () => void (redraw = null);
  }, []);
  const open = walkLink.open.value;
  if (!open) return null;
  const run = open.folder ? runs.get(folderKey(open.folder)) : undefined;
  return run && open.step === undefined ? <Watch {...props} run={run} key={run.key} /> : <Steps {...props} n={n} key={open.folder ?? ''} />;
}

const close = (actions: Actions): void => {
  walkLink.open.value = null;
  actions.focusTerminal();
};

/** One screen: the step line, its big title (focused as it shows), its help, its body, its buttons. */
export function Screen(p: { store?: Store; actions: Actions; n?: number; title: string; help: string; children?: ComponentChildren; foot?: ComponentChildren }): JSX.Element {
  const h = useRef<HTMLHeadingElement>(null);
  useLayoutEffect(() => h.current?.focus(), [p.title]);
  return (
    <section class="studio walk" role="dialog" aria-labelledby="wk-title" tabIndex={-1} onKeyDown={(e) => e.key === 'Escape' && (e.stopPropagation(), close(p.actions))}>
      <header class="st-head">
        <span class="st-note" aria-live="polite">
          {p.n !== undefined ? `Run plan · Step ${p.n + 1} of 4: ${STEPS[p.n]}` : 'Run plan'}
        </span>
        <button type="button" class="icon-btn" aria-label="Close Run plan" onClick={() => close(p.actions)}>
          <Icon name="x" />
        </button>
      </header>
      <h2 class="wk-title" id="wk-title" tabIndex={-1} ref={h}>
        {p.title}
      </h2>
      <p>{p.help}</p>
      {p.children}
      <footer class="st-foot">{p.foot}</footer>
    </section>
  );
}

/** A choice: a radio and its words (`rec`: marked Recommended). */
function Opt(p: { name: string; checked: boolean; on: () => void; label: string; line?: string; rec?: boolean }): JSX.Element {
  return (
    <label class="wk-opt">
      <input type="radio" name={p.name} checked={p.checked} onChange={p.on} />
      <span>
        <b>
          {p.label}
          {p.rec && <span class="wk-rec"> · Recommended</span>}
        </b>
        {p.line && <span class="st-note">{p.line}</span>}
      </span>
    </label>
  );
}

/** `n`: a reply came (the signals' integration draws a component again only for new props or signals). */
function Steps({ store, actions }: Props & { n: number }): JSX.Element {
  const open = walkLink.open.value!;
  const cur = store.projects.value.find((p) => p.key === store.current.value)?.folder ?? null;
  const [step, setStep] = useState(open.step ?? 0);
  const [folder, setFolder] = useState(open.folder ?? cur);
  const [sel, setSel] = useState<string | null>(null);
  const [file, setFile] = useState<{ name: string; text: string } | null>(null);
  const [goal, setGoal] = useState('');
  const [note, setNote] = useState<string | null>(null);
  const [team, setTeam] = useState<TeamChoice>(DEFAULTS.team);
  const [arch, setArch] = useState<Architect>(DEFAULTS.architect);
  const [leeway, setLeeway] = useState<Leeway>(DEFAULTS.leeway);
  const key = folderKey(folder);
  const project = store.projects.value.find((p) => p.folder && folderKey(p.folder) === key);
  // The folder's plans: `plan_find`, else the survey's (an older supervisor).
  useEffect(() => {
    if (!folder) return;
    if (walkLink.on) profilesLink.send?.({ type: 'plan_find', path: folder });
    else if (project) store.plans.askSurvey(project.key);
  }, [folder]);
  const survey = project ? store.plans.surveys.value.get(project.key) : undefined;
  const f: Found | undefined = walkLink.on ? found.get(key) : survey ? fromSurvey(survey.path, survey.files) : undefined;
  const looking = !f && (walkLink.on || store.plans.on.value);
  const pick = sel ?? (f ? (preselect(f, open.plans) ?? 'goal') : (open.plans?.[0] ?? (looking ? null : 'goal')));
  const plan = pick === 'file' ? (file ? { kind: 'file' as const, ...file } : null) : pick === 'goal' ? (goal.trim() ? { kind: 'goal' as const, text: goal } : null) : pick ? { kind: 'found' as const, path: pick } : null;
  const fp = f?.files.find((x) => x.path === pick);
  const stats = plan?.kind === 'found' ? (fp ?? null) : plan?.kind === 'file' ? { ...countPlan(plan.text), bytes: plan.text.length } : null;
  const s = suggestTeam(stats, f?.repo ?? null);
  const name = project?.name ?? (folder ? folderName(folder) : '');
  const ok = [!!folder, !!plan, true, true][step];
  const back = step > 0 && (
    <button type="button" class="btn" onClick={() => setStep(step - 1)}>
      Back
    </button>
  );
  const next = (
    <button type="button" class="btn btn-quiet" disabled={!ok} onClick={() => setStep(step + 1)}>
      Next
    </button>
  );
  const read = (list: FileList | null): void => {
    const x = list?.[0];
    if (!x) return;
    if (x.size > 48_000) return setNote(`${x.name} is over 48 KB: put it in the project's docs/plans/ and pick it from the list`);
    void x.text().then((text) => (setFile({ name: x.name, text }), setSel('file'), setNote(null)));
  };
  if (step === 0)
    return (
      <Screen actions={actions} n={0} title="Which project?" help="The plan runs in this project's folder. Pick another, or make a new one." foot={next}>
        <fieldset aria-label="Project">
          {store.projects.value
            .filter((p) => p.folder)
            .map((p) => (
              <Opt key={p.key} name="wk-project" checked={folderKey(p.folder) === key} on={() => (setFolder(p.folder), setSel(null))} label={p.name} line={p.folder!} />
            ))}
        </fieldset>
        <p class="st-row">
          {newProjectLink.on && (
            <button type="button" class="btn" onClick={() => (store.overlay.value = { kind: 'newProject', anchor: null })}>
              New project…
            </button>
          )}
          <button type="button" class="btn" onClick={() => void actions.pickFolder().then((x) => x && (actions.openFolder(x), setFolder(x), setSel(null)))}>
            Add a folder…
          </button>
        </p>
        {!folder && <p class="st-warn">No project yet: make a new one, or add a folder.</p>}
      </Screen>
    );
  if (step === 1)
    return (
      <Screen actions={actions} n={1} title="Which plan?" help="Kaava looked in docs/plans/, plans/, PLAN.md and *.plan.md. The newest is picked; or pick a file, or type the goal." foot={[back, next]}>
        {looking ? <p class="st-note" role="status">Looking for plans in {name}…</p> : f?.files.length === 0 && <p role="status">No plan files found in {name}. Pick one from elsewhere, or type the goal.</p>}
        <fieldset aria-label="Plan">
          {f?.files.map((x) => <Opt key={x.path} name="wk-plan" checked={pick === x.path} on={() => setSel(x.path)} label={x.title ? `${x.title} · ${x.path}` : x.path} line={x.lines?.slice(0, 2).join(' ')} />)}
          {!f && open.plans?.map((x) => <Opt key={x} name="wk-plan" checked={pick === x} on={() => setSel(x)} label={x} />)}
          <Opt name="wk-plan" checked={pick === 'file'} on={() => setSel('file')} label={file ? `Picked: ${file.name}` : 'Pick a file…'} line="a plan from anywhere (.md or .txt), sent with the brief" />
          {pick === 'file' && <input type="file" accept=".md,.markdown,.txt" aria-label="Plan file" onChange={(e) => read(e.currentTarget.files)} />}
          <Opt name="wk-plan" checked={pick === 'goal'} on={() => setSel('goal')} label="Type the goal" line="no plan file: say what to build" />
          {pick === 'goal' && <textarea aria-label="Goal" maxLength={2000} placeholder="e.g. add offline reading with resume" value={goal} onInput={(e) => setGoal(e.currentTarget.value)} />}
        </fieldset>
        {note && <p class="st-warn">{note}</p>}
      </Screen>
    );
  const c: Choices | null = folder && plan ? { folder, name, plan, team, architect: arch, leeway, ...(open.mockups ? { mockups: true } : {}) } : null;
  if (step === 2)
    return (
      <Screen actions={actions} n={2} title="Who does the work?" help="How the agents are organised. Kaava's suggestion comes from a quick look at the plan and the folder: no tokens spent." foot={[back, next]}>
        <fieldset aria-label="Team">
          {(Object.keys(TEAMS) as TeamChoice[]).map((t) => (
            <Opt key={t} name="wk-team" checked={team === t} on={() => setTeam(t)} label={t === 'recommended' ? `${TEAMS[t].label}: ${s.text}` : TEAMS[t].label} line={`${t === 'recommended' ? s.reason : TEAMS[t].line} · ${TEAMS[t].cost}`} rec={t === 'recommended'} />
          ))}
        </fieldset>
        {team === 'pick' && project && (
          <p class="st-row">
            <button type="button" class="btn" onClick={() => (runsLink.team.value = { project: project.key, folder: folder! })}>
              Open Team Builder…
            </button>
          </p>
        )}
        {team !== 'solo' && (
          <p class="st-row">
            <label>
              {'Architect '}
              <select aria-label="Architect" value={arch} onChange={(e) => setArch(e.currentTarget.value as Architect)}>
                <option value="opus">Opus</option>
                <option value="fable">Fable</option>
              </select>
            </label>
            <span class="st-note">for cross-cutting design only</span>
          </p>
        )}
      </Screen>
    );
  return (
    <Screen
      actions={actions}
      n={3}
      title="How much should it ask you?"
      help="When the lead stops to check with you. You can answer from Kaava or your phone."
      foot={[
        back,
        <button type="button" class="btn btn-quiet" key="go" disabled={!c} onClick={() => c && start(store, actions, c, s)}>
          Start ▶
        </button>,
      ]}
    >
      <fieldset aria-label="How much it asks">
        {(Object.keys(ASKS) as Leeway[]).map((l) => (
          <Opt key={l} name="wk-asks" checked={leeway === l} on={() => setLeeway(l)} label={ASKS[l].split(':')[0]} line={ASKS[l].split(': ')[1]} />
        ))}
      </fieldset>
      {c && (
        <div class="st-step wk-sum" aria-label="Summary">
          {summary(c, s).map((line) => (
            <span key={line}>{line}</span>
          ))}
          <span class="st-note">Start opens Claude in the folder and sends this once it is ready. Nothing else is typed.</span>
        </div>
      )}
    </Screen>
  );
}

/** After Start: the wait for the lead, then the Watch view. */
/** The Watch view's own chunk (ui/WalkWatch.tsx), loaded once a run is watched. */
let W: typeof import('./WalkWatch') | null = null;

function Watch({ store, actions, run: r }: Props & { run: Run }): JSX.Element {
  const [, loaded] = useState(0);
  // Shown once its panel (the dock's chunk) is wired too: drawn whole, no redraw race.
  useEffect(() => void (W || import('./WalkWatch').then((m) => m.ready.then(() => loaded(+!!(W = m))))), []);
  const phase = phaseOf(r, store);
  const t = leadOf(r, store);
  const show = t && (
    <button type="button" class="btn btn-quiet" key="show" onClick={() => actions.activate(t.id)}>
      Show that tab
    </button>
  );
  const retry = (
    <button type="button" class="btn btn-quiet" key="retry" onClick={() => start(store, actions, r.c, r.s)}>
      Retry
    </button>
  );
  const conn = store.connection.value;
  const away = offline(conn) && <p class="st-warn" role="status">{`Reconnecting to Kaava's supervisor… Your agents keep running; this goes on by itself once it is back.`}</p>;
  // The composer's note (state/composeLogic.ts TRUST_WAIT), in the walkthrough's words.
  if (phase === 'trust') return <Screen actions={actions} title="Approve this folder in Claude" help="Waiting: trust this folder in the Claude tab first. Claude is asking you something first, usually whether you trust this folder. Answer it in its tab: Kaava never answers it for you. Your brief goes by itself, once, as soon as Claude is at its prompt." foot={[show]} />;
  if (phase === 'untrusted') return <Screen actions={actions} title="Claude stopped" help="Claude ended at its trust question (the folder was not trusted), so your brief was cancelled: nothing was sent. Retry opens Claude again; approve the folder there." foot={[retry]} />;
  if (phase === 'exited') return <Screen actions={actions} title="Claude stopped" help={`Claude exited${t?.exitCode != null ? ` (exit ${t.exitCode})` : ''} before it was ready, so nothing was sent. If it asked about trusting the folder, approve it next time. Retry opens it again.`} foot={[retry]} />;
  if (phase === 'noclaude') return <Screen actions={actions} title="Claude isn't installed here" help="Kaava couldn't find Claude Code (claude.exe) on PATH. Install it (npm install -g @anthropic-ai/claude-code) and open a new Kaava window, or set KAAVA_CLAUDE_PATH to claude.exe; then Retry." foot={[retry]} />;
  if (phase === 'starting')
    return (
      <Screen actions={actions} title="Starting Claude…" help={`A Claude tab is opening in ${r.c.folder}. Your brief goes once Claude is ready at its prompt: nothing to do.`} foot={[show]}>
        {away}
      </Screen>
    );
  return W ? <W.Running store={store} actions={actions} run={r} lead={t} away={away} /> : <Screen actions={actions} title={`Watching ${r.c.name}`} help="…" />;
}
