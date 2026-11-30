// The two doors (the user's ask, 2026-11-30: "2 entryways with customization after"), the
// `Walkthrough` chunk. No questions up front:
//
// - **Door 1, New project:** New project's own sheet (ui/NewProject.tsx): a name, a parent folder,
//   the plan; its Go creates the project and starts the run here (`go`).
// - **Door 2, Existing project:** pick a project, then Map it, Resume, or Use this plan…; Go.
// - **Defaults** in one line on each Go screen (Smart, architect Opus, leeway Goal), with a small
//   Customize… (ui/RunOptions.tsx); changed after the start from the Chief of Staff panel.
// - **Go** (the user's click is the send) opens the lead's Claude tab in the project folder
//   (`claude`, exactly as the + menu starts it). While Claude shows its first-run trust question the
//   sheet says "Approve this folder in Claude" with a button that shows that tab, and waits: Kaava
//   never answers Claude's own dialogs. Once the tab is Idle at its prompt, the brief
//   (state/walkthrough.ts `briefFor`: autonomous, no interview) is sent to it **once** (the
//   composer's `deliver`, keyed by the run: a second send of one run is refused; held by the
//   supervisor until it can be typed). If the supervisor holds it at Claude's trust dialog
//   (`trust_folder`, the composer's guard), it says "Approve this folder in Claude" again, with Show
//   that tab, and the brief goes by itself after; if Claude exits there, the brief was cancelled
//   (nothing sent) and Retry starts afresh. A new Go on the folder cancels the old run's brief still
//   held, so no brief is ever typed twice. If Claude exits, or isn't installed, it says so and
//   offers Retry.
// - **Then the Watch view** (ui/WalkWatch.tsx): the agents' tiles (the lead first, then its
//   subagents and teammates), their Spy rows, the Chief of Staff panel and the Build Map strip. A
//   "Plan running" chip on the project row reopens it.
//
// No timer: a click, a reply or a signal moves it on.
import type { ComponentChildren, JSX } from 'preact';
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { composeMsg } from '../compose';
import type { Receipt } from '../state/compose';
import { newProjectLink } from '../newProject';
import { profilesLink } from '../profiles';
import { runsLink } from '../runs';
import { DEFAULT_ROOT, LEAD_NAME } from '../state/cosPrompts';
import { folderKey, folderName } from '../state/projects';
import { DEFAULTS, type RunOpts } from '../state/runDefaults';
import type { Actions, SessionFacts, Store } from '../state/store';
import { briefFor, countPlan, fromSurvey, parseFound, preselect, startWords, suggestTeam, type Choices, type Found, type PlanChoice, type Suggestion } from '../state/walkthrough';
import { walkLink } from '../walkthrough';
import { adoptCss } from './adopt-css';
import { Icon } from './icons';
import { Opt, RunOptions } from './RunOptions';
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

/** A started run: its choices, and how far its lead got. */
export interface Run {
  c: Choices;
  /** Kaava's quick look (none for a new project): a hint in the Smart brief. */
  s?: Suggestion;
  key: string;
  /** The tabs there were at Go: the lead is the new Claude tab in the folder. */
  before: Set<number>;
  /** The connection's words at Go (a later "Claude Code CLI not found" is this Go's). */
  conn: string;
  lead?: number;
  sentAt?: number;
  id?: string;
  /** The lead's last state (a turn's end reads its questions). */
  was?: string;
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

/** On each change: the lead found; the brief sent once it is Idle (once); a turn's end reads its question. */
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
  // The Chief of Staff's own links: the leeway setting and the lead's tab (its questions' and the panel's lead).
  runsLink.send?.({ type: 'set_cos_folder', project: r.c.folder, folder: DEFAULT_ROOT, leeway: r.c.leeway });
  store.cos.setLeads(t.project, [{ lead: LEAD_NAME, session_id: t.id, ...(t.key ? { key: t.key } : {}), picked: at }, ...store.cos.leads(t.project).filter((l) => l.lead !== LEAD_NAME)]);
  // The run's brief (`briefFor`, the autonomous one): the panel's Restart the run sends it again.
  void import('./CosStart').then((m) => m.keepBrief(t.id, at, text));
}

/** Go (and Retry): the lead's Claude tab in the folder, on this click; the brief follows once it is ready. */
export function go(store: Store, actions: Actions, c: Choices, s?: Suggestion): void {
  const key = folderKey(c.folder);
  const old = runs.get(key);
  old?.stop?.();
  // The old run's brief, still held for its tab (at the trust dialog, say): cancelled, so that tab
  // never types it once this run's lead has it too.
  const b = old?.lead !== undefined && old.id ? store.composer.delivered.peek().get(old.id) : undefined;
  if (old?.lead !== undefined && b?.id && b.receipt?.state === 'held') profilesLink.send?.(composeMsg.cancelHeld(b.id, old.lead));
  const r: Run = { c, ...(s ? { s } : {}), key, before: new Set(store.sessions.peek().map((f) => f.id)), conn: store.connection.peek() };
  runs.set(key, r);
  walkLink.running.value = new Set(runs.keys());
  const tick = (): void => advance(r, store);
  const offs = [store.sessions.subscribe(tick), store.status.subscribe(tick), store.composer.ready.subscribe(tick)];
  r.stop = () => offs.forEach((f) => f());
  actions.spawn('claude', false, c.folder);
  walkLink.open.value = { folder: c.folder };
}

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
  if (run && open.view === undefined) return <Watch {...props} run={run} key={run.key} />;
  return open.view === 'doors' ? <Doors {...props} /> : <Existing {...props} n={n} key={open.folder ?? ''} />;
}

const close = (actions: Actions): void => {
  walkLink.open.value = null;
  actions.focusTerminal();
};

/** One screen: its big title (focused as it shows), its help, its body, its buttons. */
export function Screen(p: { actions: Actions; title: string; help: string; children?: ComponentChildren; foot?: ComponentChildren }): JSX.Element {
  const h = useRef<HTMLHeadingElement>(null);
  useLayoutEffect(() => h.current?.focus(), [p.title]);
  return (
    <section class="studio walk" role="dialog" aria-labelledby="wk-title" tabIndex={-1} onKeyDown={(e) => e.key === 'Escape' && (e.stopPropagation(), close(p.actions))}>
      <header class="st-head">
        <span class="st-note">Start a build</span>
        <button type="button" class="icon-btn" aria-label="Close" onClick={() => close(p.actions)}>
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

/** The two doors: New project, or an existing one. */
function Doors({ store, actions }: Props): JSX.Element {
  const open = walkLink.open.value!;
  const cur = open.folder ?? store.projects.value.find((p) => p.key === store.current.value)?.folder ?? store.projects.value.find((p) => p.folder)?.folder ?? null;
  return (
    <Screen actions={actions} title="What are we building?" help="Two ways in, no questions first: give it the plan and Go. Smart mode, architect Opus and leeway Goal are set for you (Customize… on the next screen).">
      <div class="wk-doors">
        {newProjectLink.on && (
          <button type="button" class="btn wk-door" data-door="new" onClick={() => ((walkLink.open.value = null), (store.overlay.value = { kind: 'newProject', anchor: null }))}>
            <b>New project</b>
            <span class="st-note">a name, a folder and your plan (.md): Go</span>
          </button>
        )}
        <button type="button" class="btn wk-door" data-door="existing" onClick={() => (walkLink.open.value = { folder: cur, view: 'existing' })}>
          <b>Existing project</b>
          <span class="st-note">Map it, Resume, or Use this plan…: Go</span>
        </button>
      </div>
    </Screen>
  );
}

type How = 'map' | 'resume' | 'plan';

/** Door 2: a project, how it starts (Map it, Resume, Use this plan…), the defaults, Go. `n`: a reply came. */
function Existing({ store, actions }: Props & { n: number }): JSX.Element {
  const open = walkLink.open.value!;
  const cur = store.projects.value.find((p) => p.key === store.current.value)?.folder ?? null;
  const [folder, setFolder] = useState(open.folder ?? cur);
  const [how, setHow] = useState<How | null>(null);
  const [sel, setSel] = useState<string | null>(null);
  const [file, setFile] = useState<{ name: string; text: string } | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [opts, setOpts] = useState<RunOpts>(DEFAULTS);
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
  // Resume when there is a plan to resume from, else Map it.
  const hasPlan = !!(project && store.plans.byProject.value.get(project.key)?.plan) || !!f?.files.some((x) => x.path === 'docs/BUILD-PLAN.md');
  const way: How = how ?? (hasPlan ? 'resume' : 'map');
  const others = f?.files.filter((x) => x.path !== 'docs/BUILD-PLAN.md') ?? [];
  const pick = sel ?? (f ? preselect({ ...f, files: others }) : null) ?? (file ? 'file' : null);
  const plan: PlanChoice | null =
    way === 'map' ? { kind: 'map' } : way === 'resume' ? { kind: 'resume' } : pick === 'file' ? (file ? { kind: 'file', ...file } : null) : pick ? { kind: 'found', path: pick } : null;
  const fp = plan?.kind === 'found' ? f?.files.find((x) => x.path === plan.path) : undefined;
  const stats = fp ?? (plan?.kind === 'file' ? { ...countPlan(plan.text), bytes: plan.text.length } : null);
  const s = suggestTeam(stats, f?.repo ?? null);
  const name = project?.name ?? (folder ? folderName(folder) : '');
  const c: Choices | null = folder && plan ? { folder, name, plan, ...opts } : null;
  const read = (list: FileList | null): void => {
    const x = list?.[0];
    if (!x) return;
    if (x.size > 48_000) return setNote(`${x.name} is over 48 KB: put it in the project's docs/plans/ and pick it from the list`);
    void x.text().then((text) => (setFile({ name: x.name, text }), setSel('file'), setNote(null)));
  };
  return (
    <Screen
      actions={actions}
      title="Run an existing project"
      help="Pick the project and how it starts; then Go. The lead plans, builds and asks you only about real blockers."
      foot={[
        <button type="button" class="btn" key="back" onClick={() => (walkLink.open.value = { folder, view: 'doors' })}>
          Back
        </button>,
        <button type="button" class="btn btn-quiet" key="go" disabled={!c} onClick={() => c && go(store, actions, c, s)}>
          Go ▶
        </button>,
      ]}
    >
      <fieldset aria-label="Project">
        {store.projects.value
          .filter((p) => p.folder)
          .map((p) => (
            <Opt key={p.key} name="wk-project" checked={folderKey(p.folder) === key} on={() => (setFolder(p.folder), setSel(null), setHow(null))} label={p.name} line={p.folder!} />
          ))}
      </fieldset>
      <p class="st-row">
        <button type="button" class="btn" onClick={() => void actions.pickFolder().then((x) => x && (actions.openFolder(x), setFolder(x), setSel(null), setHow(null)))}>
          Add a folder…
        </button>
      </p>
      {folder ? (
        <fieldset aria-label="How it starts">
          <Opt name="wk-how" checked={way === 'map'} on={() => setHow('map')} label="Map it" line="turn the code into the plan, then build what's left" />
          <Opt name="wk-how" checked={way === 'resume'} on={() => setHow('resume')} label="Resume" line="go on from docs/BUILD-PLAN.md and the Chief of Staff's log" />
          <Opt name="wk-how" checked={way === 'plan'} on={() => setHow('plan')} label="Use this plan…" line="a plan in the project, or a .md from anywhere" />
        </fieldset>
      ) : (
        <p class="st-warn">No project yet: add a folder, or go Back for New project.</p>
      )}
      {folder && way === 'plan' && (
        <fieldset aria-label="Plan">
          {!f && <p class="st-note" role="status">{`Looking for plans in ${name}…`}</p>}
          {others.map((x) => <Opt key={x.path} name="wk-plan" checked={pick === x.path} on={() => setSel(x.path)} label={x.title ? `${x.title} · ${x.path}` : x.path} line={x.lines?.slice(0, 2).join(' ')} />)}
          <Opt name="wk-plan" checked={pick === 'file'} on={() => setSel('file')} label={file ? `Picked: ${file.name}` : 'Pick a file…'} line="a plan from anywhere (.md), sent with the brief" />
          {pick === 'file' && <input type="file" accept=".md,.markdown,.txt" aria-label="Plan file" onChange={(e) => read(e.currentTarget.files)} />}
        </fieldset>
      )}
      {note && <p class="st-warn">{note}</p>}
      {plan && <p class="st-note">{startWords(plan)}</p>}
      <RunOptions value={opts} set={setOpts} />
    </Screen>
  );
}

/** The Watch view's own chunk (ui/WalkWatch.tsx), loaded once a run is watched. */
let W: typeof import('./WalkWatch') | null = null;

/** After Go: the wait for the lead, then the Watch view. */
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
    <button type="button" class="btn btn-quiet" key="retry" onClick={() => go(store, actions, r.c, r.s)}>
      Retry
    </button>
  );
  const conn = store.connection.value;
  const away = offline(conn) && <p class="st-warn" role="status">{`Reconnecting to Kaava's supervisor… Your agents keep running; this goes on by itself once it is back.`}</p>;
  // The composer's note (state/composeLogic.ts TRUST_WAIT), in the sheet's words.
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
