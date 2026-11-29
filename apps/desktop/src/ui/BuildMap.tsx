// The Build Map and Mission Control (the controller plan, M1.6 and M1.7; DESIGN §7d), one lazy
// chunk (`BuildMap`, its styles with it through adopt-css): loaded the first time either opens.
//
// - **The Build Map:** a project's plan as the lead keeps it (`docs/BUILD-PLAN.md`), read-only:
//   phases as columns, task cards with their state, owner and "after", the evidence beside each
//   state and MC10's stale mark. A card selected outlines what it needs and what it unblocks, and
//   opens its detail (Jump to session). The revision banner compares the newest two versions;
//   "Show changes" lists them. No plan: the planning presets (ui/PlanPresets.tsx) fill the
//   composer, "Map this project" first for an existing project and "Create a build plan" (Start's
//   "Plan & delegate") first for a new folder; nothing is sent until Enter.
// - **Mission Control:** every watched project with a plan, its chip and its attention, Needs you
//   first; a click opens its Build Map.
// - **Static:** no timer, no percentage, no bar. It renders on its signals only (a plan message,
//   a session's state turning, the open board), and the stale marks are computed then.
//
// Keys: ←/→ move across columns, ↑/↓ within one, Enter (or a click) selects a card, Esc closes the
// detail, then the board (the keyboard back to the terminal).
import type { ComponentChildren, JSX } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { FEATURE_PLAN_FILES, FEATURE_PLAN_HISTORY, FEATURE_PLAN_SOURCE } from '../plan';
import { boardView, changedCards, checkCommits, checkPlan, planChanges, type Board, type Card, type Ctx, type Plan } from '../state/buildmap';
import { checkEvidence } from '../state/buildmap-checks';
import { modeWord } from '../state/permissionMode';
import { allVersions, checkHistory, checkSince, pastCommits, planEvents, versionAt } from '../state/planTimeline';
import { checkWords } from './StatusBar';
import { PlanPresets } from './PlanPresets';
import type { Actions, Store } from '../state/store';
import { adoptCss } from './adopt-css';
import css from './buildmap.css?inline';
import { Chip } from './Chip';
import { Icon } from './icons';
import { MissionControl } from './MissionControl';
import { clockTime } from './names';
import { Glyph } from './StateBadge';
import { PlanTimeline } from './BuildMapTimeline';
import { rectOf } from './Popover';
import { runsLink } from '../runs';
import type { Ui } from './CosBoard';

/** The Chief of Staff's part of the board (FEATURE_COS; its chunk, ui/CosBoard.tsx), once loaded. */
let cosBoard: typeof import('./CosBoard') | undefined;
/** A Chief of Staff build's change requests (FEATURE_COS_CHANGES; its chunk, ui/CosChanges.tsx), once loaded. */
let cosChanges: typeof import('./CosChanges') | undefined;
/** An agent team's task list (M3.1; its chunk, ui/TeamTasks.tsx), once loaded. */
let teamTasks: typeof import('./TeamTasks') | undefined;

export interface Props {
  store: Store;
  actions: Actions;
}

/** How often each part rendered (tests' counters: a board renders only on its own signals). */
export const boardCounters = { map: 0 };

/** The board open now (the Build Map or Mission Control), as one sheet over the work area. */
export function Board(props: Props): JSX.Element | null {
  adoptCss('buildmap', css);
  const open = props.store.plans.open.value;
  if (!open) return null;
  return open.view === 'map' ? <BuildMap {...props} project={open.project} key={open.project} /> : <MissionControl {...props} />;
}

export function close(props: Props): void {
  props.store.plans.close();
  props.actions.focusTerminal();
}

/** The sheet's frame: its title, its ✕, Esc to close, and the keyboard into it on open. */
export function Sheet({ label, children, onKey, ...props }: Props & { label: string; children: ComponentChildren; onKey?: (e: KeyboardEvent) => boolean }): JSX.Element {
  const root = useRef<HTMLElement>(null);
  useEffect(() => root.current?.focus(), []);
  return (
    <section
      class="bm-sheet"
      role="dialog"
      aria-label={label}
      tabIndex={-1}
      ref={root}
      onKeyDown={(e) => {
        if (onKey?.(e)) return;
        if (e.key === 'Escape') {
          e.preventDefault();
          e.stopPropagation();
          close(props);
        }
      }}
    >
      {children}
    </section>
  );
}

function BuildMap(props: Props & { project: string }): JSX.Element {
  boardCounters.map++;
  const { store, actions, project } = props;
  const plans = store.plans;
  const msg = plans.byProject.value.get(project);
  const info = store.projects.value.find((p) => p.key === project);
  const name = info?.name ?? project;
  const feats = plans.features.value;
  const [selected, setSelected] = useState<string | null>(null);
  const [showChanges, setShowChanges] = useState(false);
  const [dismissed, setDismissed] = useState<number | null>(null);
  // The timeline's cursor (M2.6): an event's index, or null (Live).
  const [cursor, setCursor] = useState<number | null>(null);
  const [ui, setUi] = useState<Ui>({ graph: null, log: false });
  const [, loaded] = useState(0);
  // The last plan checked whole: a newer message that does not check keeps it (C8's "never a
  // half-parsed board").
  const good = useRef<{ raw: unknown; plan: Plan } | null>(null);
  if (msg?.plan && good.current?.raw !== msg.plan) {
    const p = checkPlan(msg.plan);
    if (p) good.current = { raw: msg.plan, plan: p };
  }
  if (!msg?.plan) good.current = null;
  const plan = good.current?.plan ?? null;
  const versions = msg?.versions ?? [];
  const olderAt = versions.length >= 2 ? versions[versions.length - 2] : null;
  useEffect(() => {
    if (olderAt !== null) plans.askVersion(project, olderAt);
  }, [olderAt]);
  const olderRaw = olderAt !== null ? plans.versions.value.get(`${project}@${olderAt}`) : undefined;
  const older = olderRaw ? checkPlan(olderRaw) : null;
  const sessions = store.sessions.value.filter((s) => s.project === project);
  const commits = checkCommits(msg?.commits);
  const ctx: Ctx = {
    sessions,
    states: store.status.value.sessions,
    quiet: plans.quiet.value,
    commits,
    now: plans.now.value,
    clock: clockTime,
    checks: (id) => checkEvidence(store.repos.value, id),
    since: checkSince(msg?.changed),
    mark: (id) => store.review.marks.value.get(id),
    // Read as of this render (an event's): the Spy's pace would redraw the board for nothing else.
    mode: (id) => modeWord(store.spy.peek().get(id)?.mode),
    asBuilt: msg?.source === 'kaava_plans',
  };
  const live: Board | null = plan ? boardView(plan, ctx) : null;
  // ---- The timeline (M2.6): read when the board first shows a plan, and again at a new version ----
  const timeline = plan !== null && feats.includes(FEATURE_PLAN_HISTORY);
  const newest = versions[versions.length - 1] ?? 0;
  useEffect(() => {
    if (timeline) plans.askHistory(project, newest);
  }, [timeline, newest]);
  const histMsg = timeline ? plans.histories.value.get(project) : undefined;
  const history = histMsg ? checkHistory(histMsg) : null;
  const repo = info?.folder ? store.repos.value.get(info.folder) : undefined;
  const checks = repo?.checks ? (['build', 'tests'] as const).flatMap((k) => (repo.checks![k] ? [{ at: repo.checks![k]!.at, label: checkWords(k === 'build' ? 'Build' : 'Tests', repo.checks![k]!) }] : [])) : [];
  const reviews = (live?.columns ?? []).flatMap((c) => c.cards).flatMap((c) => (c.owner?.session !== undefined ? [c.owner] : []));
  const reviewAt = [...new Map(reviews.map((o) => [o.session!, o])).values()].flatMap((o) => {
    const at = store.review.marks.value.get(o.session!)?.reviewed_at;
    return at !== undefined ? [{ at, label: `S${String(o.chip).padStart(2, '0')} approved` }] : [];
  });
  const events = timeline ? planEvents({ history, seen: versions, commits, checks, reviews: reviewAt, clock: clockTime }) : [];
  const here = cursor !== null ? events[cursor] : undefined;
  const asOf = here ? versionAt(allVersions(history, versions), here.at) : null;
  const pastId = asOf && asOf.at !== msg?.seen_at ? `${project}@${asOf.at}${asOf.rev ? `#${asOf.rev}` : ''}` : null;
  useEffect(() => {
    if (asOf && pastId) plans.askVersion(project, asOf.at, asOf.rev);
  }, [pastId]);
  const pastRaw = pastId ? plans.versions.value.get(pastId) : undefined;
  const pastPlan = !here || !asOf ? null : pastId === null ? plan : pastRaw ? checkPlan(pastRaw) : null;
  // Scrubbed back: the version's plan with the evidence of before then (no state now, no checks).
  const board: Board | null = !here ? live : pastPlan ? boardView(pastPlan, { ...ctx, past: true, commits: pastCommits(commits, here.at), since: undefined }) : null;
  const changed = plan && !here ? changedCards(older, plan) : new Set<string>();
  const sel = board?.columns.flatMap((c) => c.cards).find((c) => c.id === selected) ?? null;
  const grid = useRef<HTMLDivElement>(null);
  const move = (e: KeyboardEvent): boolean => {
    if (!['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(e.key)) {
      if (e.key === 'Escape' && selected !== null) {
        e.preventDefault();
        e.stopPropagation();
        const id = selected;
        setSelected(null);
        [...(grid.current?.querySelectorAll<HTMLElement>('[data-task]') ?? [])].find((el) => el.dataset.task === id)?.focus();
        return true;
      }
      return false;
    }
    const cols = [...(grid.current?.querySelectorAll<HTMLElement>('.bm-col') ?? [])].map((c) => [...c.querySelectorAll<HTMLElement>('[data-task]')]);
    const at = document.activeElement as HTMLElement | null;
    let ci = cols.findIndex((c) => c.includes(at!));
    let ri = ci >= 0 ? cols[ci].indexOf(at!) : -1;
    if (ci < 0) {
      ci = cols.findIndex((c) => c.length > 0);
      ri = 0;
    } else if (e.key === 'ArrowDown') ri = Math.min(ri + 1, cols[ci].length - 1);
    else if (e.key === 'ArrowUp') ri = Math.max(ri - 1, 0);
    else {
      const step = e.key === 'ArrowRight' ? 1 : -1;
      let n = ci + step;
      while (n >= 0 && n < cols.length && cols[n].length === 0) n += step;
      if (n >= 0 && n < cols.length) {
        ci = n;
        ri = Math.min(ri, cols[n].length - 1);
      }
    }
    const to = cols[ci]?.[ri];
    if (to) {
      e.preventDefault();
      to.focus();
    }
    return true;
  };
  const last = plan?.revisions[plan.revisions.length - 1];
  const changes = plan && older ? planChanges(older, plan) : [];
  const seen = msg?.seen_at;
  const banner = plan && !here && olderAt !== null && seen !== undefined && dismissed !== seen;
  const source = feats.includes(FEATURE_PLAN_SOURCE) && (
    <select aria-label="Plan source" value={msg?.source ?? 'build_plan'} onChange={(e) => plans.setSource(project, (e.currentTarget as HTMLSelectElement).value as 'build_plan' | 'kaava_plans')}>
      <option value="build_plan">Plan file: docs/BUILD-PLAN.md</option>
      <option value="kaava_plans">Kaava plans (docs/plans/*.md)</option>
    </select>
  );
  // A plan with a Chief of Staff block, while the supervisor reads its folder: the Chief of Staff's part.
  const cosOn = feats.includes('cos') && msg?.plan?.cos !== undefined;
  useEffect(() => void (cosOn && !cosBoard && import('./CosBoard').then((m) => loaded(+!!(cosBoard = m)))), [cosOn]);
  const K = cosOn && plan ? cosBoard : undefined;
  // Its change requests (the change-requests plan, §2.4): the chip, Change or add…, the history, the cards.
  const changesOn = cosOn && feats.includes('cos_changes');
  useEffect(() => void (changesOn && !cosChanges && import('./CosChanges').then((m) => loaded(+!!(cosChanges = m)))), [changesOn]);
  const C = K && changesOn && !here ? cosChanges : undefined;
  // Agent teams' task lists, a second source (M3.1): only while the supervisor reads them.
  const teamsOn = feats.includes('agent_teams');
  useEffect(() => void (teamsOn && !teamTasks && import('./TeamTasks').then((m) => loaded(+!!(teamTasks = m)))), [teamsOn]);
  const T = teamsOn ? teamTasks : undefined;
  const cp = { store, actions, project, folder: info?.folder ?? null, cosPlan: msg?.plan?.cos ?? {}, runs: runsLink, raw: msg?.plan ?? {}, frontier: msg?.frontier, past: !!here, ui, setUi };
  const note = history ? [history.skipped > 0 && `${history.skipped} older version${history.skipped === 1 ? '' : 's'} in git could not be read`, history.more && 'git history: the latest 50 commits'].filter(Boolean).join(' · ') : undefined;
  return (
    <Sheet {...props} label={`Build Map · ${name}`} onKey={move}>
      <header class="bm-head">
        <h2>Build Map · {name}</h2>
        {board?.chip && <span class="bm-chip">{board.chip}</span>}
        {K && <K.CosHead {...cp} />}
        {C && <C.ChangeHead {...cp} />}
        <button type="button" class="icon-btn" aria-label="Close the Build Map" onClick={() => close(props)}>
          <Icon name="x" />
        </button>
      </header>
      {T && <T.TeamTasks store={store} project={project} />}
      {msg === undefined ? (
        <p class="note">Reading the plan…</p>
      ) : !plan ? (
        <div class="bm-empty">
          <p>{msg.error ? `The plan file can't be read: ${msg.error.message}` : 'No build plan in this project yet. The lead agent keeps it in docs/BUILD-PLAN.md; Kaava only reads it.'}</p>
          {source}
          <PlanPresets {...props} project={project} />
        </div>
      ) : (
        <>
          <p class="bm-src">
            {msg.file ?? 'docs/BUILD-PLAN.md'} · read-only{seen !== undefined && ` · seen ${clockTime(seen)}`} · {versions.length} version{versions.length === 1 ? '' : 's'}
            {board && board.dropped > 0 && ` · ${board.dropped} left out (no id, phase or name)`}
            {msg.error && <span class="bm-err">{`The plan file has an error${msg.error.line ? ` at line ${msg.error.line}` : ''}; showing the version from ${seen !== undefined ? clockTime(seen) : 'before'}`}</span>}
            {source}
          </p>
          {here && (
            <div class="bm-banner" role="status" data-past>
              <span>
                {asOf ? `Viewing the build as of ${dayTime(asOf.at)}` : 'Before the first version Kaava knows of'}
                {asOf && !board ? (pastRaw === null ? ' · this version is no longer kept' : ' · reading it…') : ''}
              </span>
              <button type="button" class="btn btn-ghost" onClick={() => setCursor(null)}>
                Live
              </button>
            </div>
          )}
          {banner && (
            <div class="bm-banner" role="status">
              <span>
                ◇ Plan updated {clockTime(seen!)}
                {/* The plan's own word (its revision's `by`), never Kaava's attribution: the E2E fixes, B8. */}
                {last?.by ? ` · its revision says by ${last.by}` : ''}: {last?.summary ?? (older ? `${changes.length} change${changes.length === 1 ? '' : 's'}` : 'a new version')}
                {last?.reason ? ` Reason: ${last.reason}` : ''}
              </span>
              {older && changes.length > 0 && (
                <button type="button" class="btn btn-ghost" aria-expanded={showChanges} onClick={() => setShowChanges(!showChanges)}>
                  {showChanges ? 'Hide changes' : 'Show changes'}
                </button>
              )}
              <button type="button" class="icon-btn" aria-label="Dismiss" onClick={() => setDismissed(seen!)}>
                <Icon name="x" />
              </button>
              {showChanges && (
                <ul class="bm-changes">
                  {changes.map((c) => (
                    <li key={c}>{c}</li>
                  ))}
                </ul>
              )}
            </div>
          )}
          {((b) => (K ? <K.CosBody {...cp} plan={plan}>{b}</K.CosBody> : b))(board && (
            <div class="bm-board" ref={grid}>
              {board.columns.map((col) => (
                <section class="bm-col" data-when={col.when} key={col.id} aria-label={col.label}>
                  <h3 title={col.goal}>
                    {col.name}
                    <span class="bm-count">{col.label}</span>
                  </h3>
                  <ul>
                    {col.cards.map((c) => (
                      <li key={c.id}>
                        <CardView c={c} on={c.id === selected} rel={sel ? (sel.after.includes(c.id) ? 'needs' : sel.unblocks.includes(c.id) ? 'unblocks' : null) : null} changed={changed.has(c.id)} onPick={() => setSelected(c.id === selected ? null : c.id)} />
                      </li>
                    ))}
                  </ul>
                </section>
              ))}
            </div>
          ))}
          {C && <C.ChangeBody {...cp} />}
          {sel && <TaskDetail c={sel} {...props} files={!here && feats.includes(FEATURE_PLAN_FILES)} onClose={() => setSelected(null)} />}
          {timeline && <PlanTimeline events={events} cursor={cursor} onMove={setCursor} note={note || undefined} />}
        </>
      )}
    </Sheet>
  );
}

/** "Nov 23, 3:10 PM": a version's day and time (the scrub's banner). */
function dayTime(at: number): string {
  return new Date(at).toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
}
function CardView({ c, on, rel, changed, onPick }: { c: Card; on: boolean; rel: 'needs' | 'unblocks' | null; changed: boolean; onPick: () => void }): JSX.Element {
  return (
    <button type="button" class="bm-card" data-task={c.id} data-rel={rel ?? undefined} data-changed={changed ? '' : undefined} aria-pressed={on} onClick={onPick}>
      <span class="bm-name">
        <b>{c.id}</b> {c.name}
      </span>
      <span class="bm-state">
        <Glyph state={c.glyph} />
        {c.stale ? <span class="bm-stale">{c.stale}</span> : c.word}
        {c.owner?.chip !== undefined ? <Chip n={c.owner.chip} /> : c.owner ? <span class="bm-owner">{c.owner.text}</span> : null}
      </span>
      {c.after.length > 0 && <span class="bm-after">after {c.after.join(', ')}</span>}
    </button>
  );
}

function TaskDetail({ c, store, actions, project, files, onClose }: Props & { c: Card; project: string; files: boolean; onClose: () => void }): JSX.Element {
  // A task's files (M2.7): asked for when its detail opens, again only when its commits change.
  const n = c.commits.length + c.moreCommits;
  useEffect(() => {
    if (files && n > 0) store.plans.askFiles(project, c.id, n);
  }, [c.id, n, files]);
  const got = files ? store.plans.files.value.get(`${project}@${c.id}`) : undefined;
  const list = got && Array.isArray(got.files) ? got.files.filter((f): f is { path: string; added?: number; removed?: number } => typeof (f as { path?: unknown }).path === 'string') : [];
  const owner = c.owner?.session;
  const alive = owner !== undefined && store.sessions.value.some((s) => s.id === owner && s.alive);
  return (
    <aside class="bm-detail" aria-label={`Task ${c.id}`}>
      <h3>
        {c.id} {c.name}
        <button type="button" class="icon-btn" aria-label="Close the task" onClick={onClose}>
          <Icon name="x" />
        </button>
      </h3>
      <p>
        The plan says: <b>{c.word}</b>
        {c.stale && <span class="bm-stale"> · {c.stale}</span>}
      </p>
      {c.does && <p>{c.does}</p>}
      {c.fits && <p class="bm-sub">{c.fits}</p>}
      <p class="bm-sub">Evidence: {c.evidence.length ? c.evidence.join(' · ') : 'none seen'}</p>
      {c.after.length > 0 && <p class="bm-sub">Needs: {c.after.join(', ')}</p>}
      {c.unblocks.length > 0 && <p class="bm-sub">Unblocks: {c.unblocks.join(', ')}</p>}
      {c.commits.length > 0 && (
        <ul class="bm-commits">
          {c.commits.map((k) => (
            <li key={k.hash}>
              <code>{k.hash.slice(0, 7)}</code> {k.subject}
            </li>
          ))}
          {c.moreCommits > 0 && <li>+{c.moreCommits} more</li>}
        </ul>
      )}
      {got && (
        <div class="bm-files" data-files>
          <p class="bm-sub">
            {list.length + (got.more ?? 0)} file{list.length + (got.more ?? 0) === 1 ? '' : 's'} changed in {got.commits} commit{got.commits === 1 ? '' : 's'}
            {got.unread ? ` · ${got.unread} not readable` : ''}
          </p>
          <ul class="bm-commits">
            {list.slice(0, 8).map((f) => (
              <li key={f.path}>
                {f.path} {f.added === undefined ? 'binary' : `+${f.added} −${f.removed ?? 0}`}
              </li>
            ))}
          </ul>
        </div>
      )}
      {owner !== undefined && (
        <div class="bm-acts">
          <button type="button" class="btn" onClick={() => actions.activate(owner)}>
            Jump to session
          </button>
          {alive && actions.peek && (
            <button type="button" class="btn btn-ghost" data-opens="peek" onClick={(e) => actions.peek!.show(owner, rectOf(e.currentTarget), 'card', false)}>
              Peek
            </button>
          )}
        </div>
      )}
    </aside>
  );
}