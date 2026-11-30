// The Chief of Staff sheet (docs/plans/2026-11-28-chief-of-staff-teams.md, §2.1, §2.2, §2.9), the
// `Cos` chunk, opened from Start, Team Builder's and Studio's presets (and Mission Control's row).
//
// - **Start:** the goal, the folder (a Kaava setting, `set_cos_folder`: nothing is written to disk),
//   the lead (an idle Claude tab, or a new one in its own worktree: exactly
//   `claude --worktree kaava-s<NN>-cos-<slug>`, started on the click), and the project's skills (Use
//   them rewrites the prompts only). **Fill the composer** puts the interview prompt there,
//   addressed to the lead; nothing is sent until the user's Enter (R2).
// - **The interview:** the questions panel (ui/Questions.tsx), read after each of the lead's turns.
//   Its Answer and Confirm send to the lead at once (the user's decision, 2026-11-30: the click is
//   the user's send; ui/cosAnswer.ts), held while it works; every other button here only fills.
// - **Shape the team:** once the plan has the spec's tickets, Team Builder opens with the team
//   shaped from the graph (state/teamShape.ts), for the user to edit, preview and approve.
// - **The project's saved settings** (its `cos` message, watched while the sheet is open): the
//   folder, the heartbeat, and the leeway level, except that a project's first run (no goal in its
//   folder yet) starts at Ask (question 9). The lead's tab is told to the Build Map's views
//   (`cos.setLeads`), so their lead lines and composer fills reach that tab.
//
// The E2E fixes (2026-11-28; the plan's "As built"):
// - **Nothing is lost on close** (B4): the sheet's state (the goal, the lead, the round, the team
//   shaped and edited in Team Builder) is kept per project for this window (`cosDrafts`); reopening
//   resumes at its step. The interview prompt is filled again only after an explicit **Start over**.
// - **A lead that ended** (B1): a new worktree lead in a folder Claude hasn't trusted exits at once.
//   The sheet says so, offers a plain Claude tab in the project (the user accepts the trust there;
//   Kaava never does) and **Try again**, and the composer is no longer addressed to the dead tab.
// - **Its own steps** (B12): Interview, Team approved, Build, from what the sheet and its links saw.
// - **A new folder's trust question** (2026-11-30): while the lead's tab shows Claude Code's "trust
//   this folder?" dialog, the interview prompt the user sent is held by the supervisor
//   (`trust_folder`); the sheet says so, with **Show that tab** (the answer is the user's; Kaava
//   never gives it). It is typed once Claude is at its prompt; if Claude exits there it is
//   cancelled, and the sheet says that too.
//
// Change requests and mockups (docs/plans/2026-11-29-change-requests-and-mockups.md, §2.1, §2.2):
// with FEATURE_MOCKUPS, a **Mockups** row at the start stages files in Kaava's inbox (the
// `CosChange` chunk's zone), and the prompts carry them; with FEATURE_COS_CHANGES, the run step's
// **Change or add…** opens that chunk's sheet. Both load on first use.
//
// No timer: a turn's end, a click or a message moves it on.
import type { JSX } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { runsLink, type Leeway, type TeamSpec } from '../runs';
import { askQuestions, bind, tabWord } from '../state/runs';
import { confirmText, DEFAULT_ROOT, folderOk, interviewPrompt, LEAD_NAME, LEEWAY, NEW_PROJECT_MOCKUPS, rootOf, skillsFound, slugOf, withMockups, type Brief } from '../state/cosPrompts';
import type { Staged } from '../state/mockups';
import { looksSmall, shapeFromGraph } from '../state/teamShape';
import type { ProjectKey } from '../state/projects';
import type { Actions, Store } from '../state/store';
import { adoptCss } from './adopt-css';
import { clockTime } from './names';
import { answerLead, answerOf, keepBrief, keepConfirm, leadRun, retryAnswer, roundKey } from './cosAnswer';
import { Icon } from './icons';
import { Questions } from './Questions';
import studioCss from './studio.css?inline';
import css from './team.css?inline';

bind(runsLink);

interface Props {
  store: Store;
  actions: Actions;
}

const NEW = 0;

/** The sheet's state for one project (B4): what the user chose, and how far the run got. */
export interface CosDraft {
  goal: string;
  typed: string | null;
  pick: number;
  skills: boolean;
  chosen: Leeway | null;
  /** The lead's tab (NEW: asked for, not there yet; null: not started). */
  lead: number | null;
  /** Its session key: found again after a restart (B6). */
  leadKey?: string;
  /** When the interview prompt was filled (its rounds are read from then). */
  after: number;
  /** The team shaped, as last edited in Team Builder (not approved yet). */
  team?: TeamSpec;
  confirmed?: number;
  approved?: number;
  /** When a round of questions was first read: a lead that ends after it isn't untrusted (E2E run 2). */
  round?: number;
  /** When this goal's run started (its lead link's `picked`). */
  started?: number;
  /** The small-goal hint was dismissed for this goal (Use Chief of Staff anyway). */
  big?: boolean;
  /** The mockups staged at its start (the change-requests plan, §2.1). */
  mockups?: Staged[];
  /** The run step's Change or add… sheet is open. */
  change?: boolean;
  /** A new project's brief (New project, docs/plans/2026-11-29-new-project.md): its plans and mockups, already in the folder. */
  brief?: Brief;
}

/** Where "Never for this project" of the small-goal hint is kept (this browser; none: shown again). */
const SMALL_KEY = 'kaava.cos.smallNever';
const neverSmall = (): string[] => {
  try {
    const v = JSON.parse(localStorage.getItem(SMALL_KEY) ?? '[]') as unknown;
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : [];
  } catch {
    return [];
  }
};

/** The small-goal hint's /goal fill: a finish condition to edit, selected (the user sends it, never Kaava). */
export const GOAL_FILL = '/goal the tests pass';

/** A Claude tab, or a shell tab whose title starts with a glyph and a space, as Claude Code's does (a claude typed there). */
const isClaude = (f: { program: string }, title?: string): boolean => f.program === 'claude' || (f.program === 'shell' && /^[^\p{L}\p{N}\s] /u.test(title ?? ''));
const norm = (f: string): string => f.replace(/[\\/]+/g, '\\').replace(/\\$/, '').toLowerCase();
/** Folder `f` is the project `root`, or inside one of its worktrees (`<root>\.claude\worktrees\…`). */
const inTree = (f: string | null, root: string): boolean => !!f && (norm(f) === norm(root) || norm(f).startsWith(`${norm(root)}\\.claude\\worktrees\\`));

/** Each project's draft, kept while this window lives (module state of the lazy chunk). */
export const cosDrafts = new Map<ProjectKey, CosDraft>();
/** Go (the two doors) keeps its run's brief through this chunk, for the panel's Restart the run (no chunk of its own for it: K7). */
export { keepBrief };

/** What this PC runs comfortably: Team Builder's number (kept in this browser), else half its processors. */
function cap(): number {
  try {
    const n = Number(localStorage.getItem('kaava.team.cap'));
    if (Number.isInteger(n) && n >= 1) return n;
  } catch {
    /* no storage: the guess */
  }
  return Math.min(16, Math.max(2, Math.floor((navigator.hardwareConcurrency || 4) / 2)));
}

/** ui/CosChange.tsx (the mockups zone, the Change or add… sheet), once loaded. */
let M: typeof import('./CosChange') | undefined;

export function CosStart(props: Props): JSX.Element | null {
  adoptCss('studio', studioCss);
  adoptCss('team', css);
  const open = runsLink.cos.value;
  return open ? <Sheet {...props} key={open.project} /> : null;
}

function Sheet({ store, actions }: Props): JSX.Element {
  const open = runsLink.cos.value!;
  const link = runsLink;
  const c = store.composer;
  const project = open.project;
  // The lead's candidates (E2E run 2): every live Claude tab in the project or one of its worktrees
  // (a resumed tab too, and a claude typed in a shell tab, told by its title's glyph), idle first.
  const tabs = store.sessions.value.filter((f) => f.alive && isClaude(f, store.status.value.sessions.get(f.id)?.title) && (f.project === project || inTree(f.folder, open.folder))).sort((a, b) => a.chip - b.chip);
  const working = (t: { id: number }): boolean => store.status.value.sessions.get(t.id)?.state === 'working';
  const idle = [...tabs.filter((t) => !working(t)), ...tabs.filter(working)];
  // The project's saved settings, as its `cos` message says (watched while the sheet is open).
  useEffect(() => store.cos.view(project, open.folder), []);
  const saved = store.cos.byProject.value.get(project) as { folder?: string; settings?: { leeway?: Leeway; heartbeat_min?: number }; goals?: unknown[] } | undefined;
  const baseRoot = saved?.folder ?? DEFAULT_ROOT;
  const baseLeeway = saved?.settings?.leeway ?? 'ask';
  const fresh = (): CosDraft => ({ goal: '', typed: null, pick: tabs.find((t) => !working(t))?.id ?? NEW, skills: false, chosen: null, lead: null, after: 0 });
  const [d, setDraft] = useState<CosDraft>(() => cosDrafts.get(project) ?? fresh());
  const feats = store.plans.features.value;
  const [, loaded] = useState(0);
  const want = (d.lead === null && feats.includes('mockups')) || !!d.change;
  useEffect(() => void (want && !M && import('./CosChange').then((m) => loaded(+!!(M = m)))), [want]);
  const att = M ? M.attached(d.mockups ?? []) : [];
  const set = (patch: Partial<CosDraft>): void => {
    const next = { ...(cosDrafts.get(project) ?? d), ...patch };
    cosDrafts.set(project, next);
    setDraft(next);
  };
  const root = d.typed ?? baseRoot;
  // A project's first run (no goal in its folder yet) starts at Ask; later ones at the saved level.
  const leeway = d.chosen ?? (saved?.goals?.length ? baseLeeway : 'ask');
  const was = useRef<string | undefined>(undefined);
  const survey = store.plans.surveys.value.get(project) as { skills?: unknown } | undefined;
  const found = skillsFound(Array.isArray(survey?.skills) ? survey.skills.filter((s): s is string => typeof s === 'string') : []);
  const use = d.skills ? found : [];
  const slug = slugOf(d.goal);
  const r = rootOf(root);
  const folder = `${r}/${slug}`;
  const ok = slug.length > 0 && folderOk(r);
  useEffect(() => store.plans.askSurvey(project), []);
  // A new tab for the lead: it is the composer's recipient once it appears (MC7).
  const asked = d.lead === NEW && !c.awaitingTab.value ? c.to.value[0] : undefined;
  useEffect(() => void (asked && set({ lead: asked })), [asked]);
  // The lead's tab: by its key first (its id changes with a supervisor restart), else the link a
  // Resume moved (E2E run 2: a new id and key), else its id.
  const byKey = d.leadKey ? store.sessions.value.find((f) => f.key === d.leadKey)?.id : undefined;
  const moved = d.lead !== null ? store.cos.leads(project).find((l) => l.lead === LEAD_NAME)?.session_id : undefined;
  const id = byKey ?? (moved !== undefined && store.sessions.value.some((f) => f.id === moved && f.alive) ? moved : undefined) ?? (d.lead && d.lead !== NEW ? d.lead : 0);
  const leadTab = store.sessions.value.find((f) => f.id === id);
  useEffect(() => void (leadTab?.key && leadTab.key !== d.leadKey && set({ leadKey: leadTab.key })), [leadTab?.key]);
  // The lead's tab, for the Build Map's lead lines and fills (its grace starts at the build prompt: B9).
  useEffect(() => {
    if (!id) return;
    const ls = store.cos.leads(project);
    const was = ls.find((l) => l.lead === LEAD_NAME && l.session_id === id);
    store.cos.setLeads(project, [{ lead: LEAD_NAME, session_id: id, ...(leadTab?.key ? { key: leadTab.key } : {}), ...(was?.since !== undefined ? { since: was.since } : {}), ...(was?.loaded !== undefined ? { loaded: was.loaded } : {}), picked: d.started ?? was?.picked ?? Date.now() }, ...ls.filter((l) => l.lead !== LEAD_NAME)]);
  }, [id, leadTab?.key]);
  // B1: the lead's tab ended (Claude exits at once in a folder it hasn't trusted).
  const dead = id > 0 && (!leadTab || !leadTab.alive);
  useEffect(() => {
    if (dead && c.to.peek().includes(id)) c.remove(id);
  }, [dead, id]);
  const state = id ? store.status.value.sessions.get(id)?.state : undefined;
  // The lead's turn ended since the last fill: its newest block is read (an event, never a timer).
  useEffect(() => {
    if (id && was.current === 'working' && state !== 'working') askQuestions(id, d.after);
    was.current = state;
  }, [state, id]);
  const reply = link.questions.value?.session_id === id ? link.questions.value : null;
  // A round was read (E2E run 2): a lead that ends after it is no untrusted folder.
  useEffect(() => void (reply?.block && !d.round && set({ round: Date.now() })), [reply?.block]);
  // Reopened at the interview with no round read in this window: read the newest once (a read, no typing).
  const reopened = useRef(d.lead !== null && d.after > 0);
  useEffect(() => {
    if (!reopened.current || !id || dead) return;
    reopened.current = false;
    if (!reply) askQuestions(id, d.after);
  }, [id]);
  // B12: the team approved since this run began (the agent files' last write, not an undo).
  const files = link.files.value as { type?: string; project?: string; writes?: Array<{ at: number; undoes?: number }> } | null;
  const w0 = files?.type === 'agent_files' && files.project === open.folder ? files.writes?.[0] : undefined;
  useEffect(() => void (w0 && w0.undoes === undefined && d.after && w0.at >= d.after && !d.approved && set({ approved: w0.at })), [w0?.at]);
  const fill = (text: string, to: number): void => {
    c.play({ mode: 'ask', text, caret: [text.length, text.length], to: to ? [to] : [] });
    c.summon();
    set({ after: Date.now(), ...(text === confirm ? { confirmed: Date.now() } : {}) });
  };
  // A round's Answer or Confirm: sent to the lead on the click (not filled), so the next round is read after it.
  // Its key is the dock's and Run plan's too (the goal's start, `leadRun`): answered once, anywhere.
  const run = d.started ?? leadRun(store, project, id || undefined);
  const roundOf = (round: number, done: boolean): string => roundKey(id, run, round, done);
  const answer = (text: string, round: number, done: boolean): string | null => {
    const why = answerLead(store, { key: roundOf(round, done), text, lead: id || undefined });
    if (why === null) set({ after: Date.now(), ...(done ? { confirmed: Date.now() } : {}) });
    return why;
  };
  const start = (): void => {
    // Kaava's settings (state.db): the folder, and the level once the user raised it past Ask.
    if (r !== baseRoot || leeway !== baseLeeway) link.send?.({ type: 'set_cos_folder', project: open.folder, folder: r, leeway });
    // `started`: this goal's start (E2E run 3): an earlier goal's Approve is not this one's.
    set({ lead: d.pick, leadKey: undefined, confirmed: undefined, approved: undefined, team: undefined, started: Date.now() });
    if (att.length || d.brief?.mockups) withMockups.add(folder);
    fill(interviewPrompt(d.goal, use, r, att, d.brief), d.pick);
    // Exactly `claude --worktree kaava-s<NN>-cos-<slug>` (the supervisor builds it), on this click.
    if (d.pick === NEW) c.newTab(() => link.send?.({ type: 'spawn_isolated', cwd: open.folder, name: `cos-${slug}`, cols: 120, rows: 32 }));
  };
  const close = (): void => {
    link.cos.value = null;
    actions.focusTerminal();
  };
  const over = (): void => {
    cosDrafts.delete(project);
    store.cos.setLeads(project, store.cos.leads(project).filter((l) => l.lead !== LEAD_NAME));
    setDraft(fresh());
  };
  const plan = store.plans.byProject.value.get(project)?.plan;
  const live = store.sessions.value.filter((f) => f.program === 'claude' && f.alive && !f.before).length;
  const shape = id ? shapeFromGraph({ plan, slug, root: r, integration: leadTab?.worktree, live, cap: cap(), leeway, ...(saved?.settings?.heartbeat_min ? { heartbeat: saved.settings.heartbeat_min } : {}) }) : null;
  const who = id ? tabWord(store, id) : 'the new tab';
  const confirm = confirmText(folder, use, leeway, !d.team || [d.team.lead, ...d.team.teams].some((n) => n.picks?.some((p) => p.role === 'scout')), att);
  // The dock's Confirm sends the same text.
  if (id) keepConfirm(id, run, confirm);
  const since = store.cos.leads(project).find((l) => l.lead === LEAD_NAME)?.since;
  const running = Array.isArray(plan?.tasks) && (plan.tasks as Array<{ state?: unknown }>).some((t) => t.state === 'working');
  const steps = `Interview ${d.confirmed || reply?.block?.done ? '✓' : '…'} · Team approved ${d.approved ? '✓' : '…'} · Build ${running ? 'running' : since ? `prompt filled ${clockTime(since)}` : '…'}`;
  const toShape = (): void => {
    const team = d.team ?? shape?.spec;
    if (!team) return;
    link.cos.value = null;
    // Every ticket merged (E2E run 3): the team stays reachable, read-only, nothing pending.
    if (!shape) return void (link.team.value = { project, folder: open.folder, shaped: team, lead: id, done: true });
    // Team Builder's edits come back here (B4): the shaped team survives closing either sheet.
    link.team.value = { project, folder: open.folder, shaped: team, lead: id, keep: (s) => cosDrafts.has(project) && cosDrafts.set(project, { ...cosDrafts.get(project)!, team: s }) };
  };
  const exit = leadTab?.exitCode;
  // The composer's receipt for the lead (the interview prompt the user sent): held at the trust
  // dialog, or cancelled there.
  const sentTo = id ? c.sent.value?.receipts.get(id) : undefined;
  const atTrust = sentTo?.state === 'held' && sentTo.reason === 'trust_folder';
  const untrusted = sentTo?.state === 'cancelled' && sentTo.reason === 'trust_folder';
  // The small-goal hint (the user's ask, 2026-11-28): after the spec, 2 tickets or fewer in one area.
  const [never, setNever] = useState(() => neverSmall().includes(project));
  const small = looksSmall(shape) && !d.big && !never && !d.team;
  const goalFill = (): void => {
    // A plain Claude tab, started on this click; the composer holds /goal for it, and the user's Enter sends it.
    // The sheets close first (E2E run 4: the composer opened under Mission Control's), keeping the draft.
    link.cos.value = null;
    store.plans.close();
    c.play({ mode: 'ask', text: GOAL_FILL, caret: [6, GOAL_FILL.length], to: [] });
    c.summon();
    c.newTab(() => actions.spawn('claude', false, open.folder));
  };
  const noMore = (): void => {
    try {
      localStorage.setItem(SMALL_KEY, JSON.stringify([...neverSmall(), project]));
    } catch {
      /* this window only */
    }
    setNever(true);
  };
  return (
    <section class="studio team cos-sheet" role="dialog" aria-label={`Chief of Staff · ${store.projects.value.find((p) => p.key === project)?.name ?? open.folder}`} tabIndex={-1} onKeyDown={(e) => e.key === 'Escape' && (e.stopPropagation(), close())}>
      <header class="st-head">
        <h2>Chief of Staff</h2>
        {d.lead !== null && <span class="st-note" aria-label="Steps">{steps}</span>}
        <button type="button" class="icon-btn" aria-label="Close Chief of Staff" onClick={close}>
          <Icon name="x" />
        </button>
      </header>
      {d.lead === null ? (
        <>
          <p class="st-row">
            <input class="grow" aria-label="Goal" maxLength={600} placeholder="The goal, e.g. add offline reading with resume" value={d.goal} onInput={(e) => set({ goal: e.currentTarget.value })} />
          </p>
          <p class="st-row">
            <label>
              {'Folder '}
              <input aria-label="Folder" value={root} onInput={(e) => set({ typed: e.currentTarget.value })} />
            </label>
            <span class="st-note">{ok ? `${folder}/ (spec, tickets, reports, reviews; the log and the pack beside it). Written by the agents; Kaava only reads it.` : 'A folder in the project, and a goal.'}</span>
          </p>
          <p class="st-row">
            <span class="st-note">Lead</span>
            <select aria-label="Lead" value={d.pick} onChange={(e) => set({ pick: Number(e.currentTarget.value) })}>
              {idle.map((t) => (
                <option value={t.id} key={t.id}>{`${tabWord(store, t.id)} (${working(t) ? 'working' : 'idle'})`}</option>
              ))}
              <option value={NEW}>New Claude tab in its own worktree</option>
            </select>
            <select aria-label="Leeway" title="How much the architect and leads may decide alone: a project's first run starts at Ask" value={leeway} onChange={(e) => set({ chosen: e.currentTarget.value as Leeway })}>
              {(Object.keys(LEEWAY) as Leeway[]).map((l) => (
                <option value={l} key={l}>{`Leeway: ${LEEWAY[l].words}`}</option>
              ))}
            </select>
          </p>
          {d.brief && (d.brief.plans.length > 0 || d.brief.mockups) && (
            <p class="st-row" aria-label="Brief">
              <span class="st-note">{`Brief (from New project): ${[...d.brief.plans, ...(d.brief.mockups ? [`${NEW_PROJECT_MOCKUPS}/`] : [])].join(', ')}. The interview prompt asks the lead to read them first.`}</span>
            </p>
          )}
          {M && feats.includes('mockups') && <M.MockupsRow project={open.folder} rows={d.mockups ?? []} onRows={(mockups) => set({ mockups })} />}
          {found.length > 0 && (
            <p class="st-row">
              <span class="st-note">{`Found in this project: ${found.join(', ')} skills`}</span>
              <label>
                <input type="checkbox" checked={d.skills} onChange={(e) => set({ skills: e.currentTarget.checked })} /> Use them
              </label>
            </p>
          )}
          <footer class="st-foot">
            <span class="st-note">{d.pick === NEW ? `Starts claude --worktree kaava-s‹NN›-cos-${slug.slice(0, 26).replace(/-+$/, '') || '…'} on this click` : 'Nothing is sent until your Enter'}</span>
            <button type="button" class="btn" onClick={close}>
              Cancel
            </button>
            <button type="button" class="btn btn-quiet" disabled={!ok} onClick={start}>
              Fill the composer
            </button>
          </footer>
        </>
      ) : dead && (d.round || d.confirmed) ? (
        <section class="st-step" aria-label="The lead ended" role="alert">
          <p class="st-warn">{`${who} ended${exit != null ? ` (exit ${exit})` : ''}. Resume its conversation to go on: Kaava's Resume, in the folder it was recorded in (its own worktree).`}</p>
          <p class="st-row">
            <button type="button" class="btn btn-quiet" onClick={() => actions.resume(id, false)}>
              Resume the lead
            </button>
          </p>
        </section>
      ) : dead ? (
        <section class="st-step" aria-label="The lead ended" role="alert">
          <p class="st-warn">{`${who} ended${exit != null ? ` (exit ${exit})` : ''} before the interview.${untrusted ? ' The interview prompt was cancelled: nothing was sent.' : ''} Claude needs you to trust this folder first: open a plain Claude tab here and accept its question (Kaava never accepts it for you), then try again.`}</p>
          <p class="st-row">
            <button type="button" class="btn btn-quiet" onClick={() => actions.spawn('claude', false, open.folder)}>
              Open a plain Claude tab here
            </button>
            <button type="button" class="btn" onClick={() => set({ lead: null, leadKey: undefined })}>
              Try again
            </button>
          </p>
        </section>
      ) : (
        <>
          {atTrust && (
            <p class="st-row" role="status" aria-label="Waiting for the trust question" data-trust>
              <span class="st-note">{`Waiting: trust this folder in the Claude tab first. ${who} is asking whether to trust it; answer there (Kaava never answers it for you). The interview prompt sends once Claude is at its prompt.`}</span>
              <button type="button" class="btn btn-quiet" onClick={() => actions.activate(id)}>
                Show that tab
              </button>
            </p>
          )}
          <Questions who={who} reply={reply} answer={answer} sent={(round, done) => answerOf(store, roundOf(round, done))} confirm={confirm} read={() => id && askQuestions(id, d.after)} retry={(round, done) => void retryAnswer(store, roundOf(round, done), id || undefined)} />
          {small && (
            <p class="st-row" aria-label="A small goal" data-small>
              <span class="st-note">{'This looks small: a single tab with /goal <finish condition> may be cheaper.'}</span>
              <button type="button" class="btn" onClick={() => set({ big: true })}>
                Use Chief of Staff anyway
              </button>
              <button type="button" class="btn btn-quiet" onClick={goalFill}>
                Fill a /goal prompt
              </button>
              <button type="button" class="btn btn-ghost" onClick={noMore}>
                Never for this project
              </button>
            </p>
          )}
          <footer class="st-foot">
            <span class="st-note">{shape ? `Graph: ${shape.tickets} tickets, widest ready frontier ${shape.widest}${shape.cycles.length ? `; a cycle: ${shape.cycles.join(', ')}` : ''}${shape.large.length ? `; split first: ${shape.large.join(', ')}` : ''}` : d.team ? 'No open tickets: nothing pending' : 'Shape the team once the tickets are in docs/BUILD-PLAN.md'}</span>
            <button type="button" class="btn" title="A new goal: the interview prompt can be filled again" onClick={over}>
              Start over
            </button>
            {feats.includes('cos_changes') && plan && (
              <button type="button" class="btn" aria-pressed={!!d.change} onClick={() => set({ change: !d.change })}>
                Change or add…
              </button>
            )}
            <button type="button" class="btn btn-quiet" disabled={!shape && !d.team} title={!shape && d.team ? 'Every ticket is merged: the team as it was, read-only' : undefined} onClick={toShape}>
              {d.team ? 'Back to the team' : 'Shape the team'}
            </button>
          </footer>
          {M && d.change && plan && <M.ChangeSheet store={store} project={project} plan={plan as Record<string, unknown>} onClose={() => set({ change: false })} />}
        </>
      )}
    </section>
  );
}
