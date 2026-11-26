// The Build Map and Mission Control (the controller plan, M1.6 and M1.7; DESIGN §7d), one lazy
// chunk (`BuildMap`, its styles with it through adopt-css): loaded the first time either opens.
//
// - **The Build Map:** a project's plan as the lead keeps it (`docs/BUILD-PLAN.md`), read-only:
//   phases as columns, task cards with their state, owner and "after", the evidence beside each
//   state and MC10's stale mark. A card selected outlines what it needs and what it unblocks, and
//   opens its detail (Jump to session). The revision banner compares the newest two versions;
//   "Show changes" lists them. No plan: "Create a build plan" fills the composer with Start's
//   "Plan & delegate" (nothing is sent until Enter).
// - **Mission Control:** every watched project with a plan, its chip and its attention, Needs you
//   first; a click opens its Build Map.
// - **Static:** no timer, no percentage, no bar. It renders on its signals only (a plan message,
//   a session's state turning, the open board), and the stale marks are computed then.
//
// Keys: ←/→ move across columns, ↑/↓ within one, Enter (or a click) selects a card, Esc closes the
// detail, then the board (the keyboard back to the terminal).
import type { ComponentChildren, JSX } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { boardView, changedCards, checkCommits, checkPlan, planChanges, type Board, type Card, type Plan } from '../state/buildmap';
import { checkEvidence } from '../state/buildmap-checks';
import { fill, PLAYBOOKS } from '../state/playbooks';
import type { Actions, Store } from '../state/store';
import { adoptCss } from './adopt-css';
import css from './buildmap.css?inline';
import { Chip } from './Chip';
import { Icon } from './icons';
import { MissionControl } from './MissionControl';
import { clockTime } from './names';
import { Glyph } from './StateBadge';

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
  const [selected, setSelected] = useState<string | null>(null);
  const [showChanges, setShowChanges] = useState(false);
  const [dismissed, setDismissed] = useState<number | null>(null);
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
  const board: Board | null = plan
    ? boardView(plan, {
        sessions: store.sessions.value.filter((s) => s.project === project),
        states: store.status.value.sessions,
        quiet: plans.quiet.value,
        commits: checkCommits(msg?.commits),
        now: plans.now.value,
        clock: clockTime,
        checks: (id) => checkEvidence(store.repos.value, id),
      })
    : null;
  const changed = plan ? changedCards(older, plan) : new Set<string>();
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
  const banner = plan && olderAt !== null && seen !== undefined && dismissed !== seen;
  return (
    <Sheet {...props} label={`Build Map · ${name}`} onKey={move}>
      <header class="bm-head">
        <h2>Build Map · {name}</h2>
        {board?.chip && <span class="bm-chip">{board.chip}</span>}
        <button type="button" class="icon-btn" aria-label="Close the Build Map" onClick={() => close(props)}>
          <Icon name="x" />
        </button>
      </header>
      {msg === undefined ? (
        <p class="note">Reading the plan…</p>
      ) : !plan ? (
        <div class="bm-empty">
          <p>{msg.error ? `The plan file can't be read: ${msg.error.message}` : 'No build plan in this project yet. The lead agent keeps it in docs/BUILD-PLAN.md; Kaava only reads it.'}</p>
          <button
            type="button"
            class="btn"
            disabled={!store.composer.ready.value}
            onClick={() => {
              plans.close();
              const p = PLAYBOOKS.find((b) => b.id === 'plan')!;
              store.composer.summon();
              store.composer.play({ mode: p.mode, ...fill(p) });
            }}
          >
            Create a build plan
          </button>
        </div>
      ) : (
        <>
          <p class="bm-src">
            {msg.file ?? 'docs/BUILD-PLAN.md'} · read-only{seen !== undefined && ` · seen ${clockTime(seen)}`} · {versions.length} version{versions.length === 1 ? '' : 's'}
            {board!.dropped > 0 && ` · ${board!.dropped} left out (no id, phase or name)`}
            {msg.error && <span class="bm-err">{`The plan file has an error${msg.error.line ? ` at line ${msg.error.line}` : ''}; showing the version from ${seen !== undefined ? clockTime(seen) : 'before'}`}</span>}
          </p>
          {banner && (
            <div class="bm-banner" role="status">
              <span>
                ◇ Plan updated {clockTime(seen!)}
                {last?.by ? ` by ${last.by}` : ''}: {last?.summary ?? (older ? `${changes.length} change${changes.length === 1 ? '' : 's'}` : 'a new version')}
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
          <div class="bm-board" ref={grid}>
            {board!.columns.map((col) => (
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
          {sel && <TaskDetail c={sel} actions={actions} onClose={() => setSelected(null)} />}
        </>
      )}
    </Sheet>
  );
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

function TaskDetail({ c, actions, onClose }: { c: Card; actions: Actions; onClose: () => void }): JSX.Element {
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
              <code>{k.hash}</code> {k.subject}
            </li>
          ))}
          {c.moreCommits > 0 && <li>+{c.moreCommits} more</li>}
        </ul>
      )}
      {c.owner?.session !== undefined && (
        <button type="button" class="btn" onClick={() => actions.activate(c.owner!.session!)}>
          Jump to session
        </button>
      )}
    </aside>
  );
}
