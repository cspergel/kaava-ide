// A Chief of Staff build's change requests on the Build Map (docs/plans/2026-11-29-change-requests-
// and-mockups.md, §2.4, §2.8; task CM-B3), its own lazy chunk (`CosChanges`), loaded by
// ui/BuildMap.tsx for a plan with a Chief of Staff block while the supervisor lists
// FEATURE_COS_CHANGES:
//
// - **In the header:** the change chip ("C1 sent · waiting for the lead", "C1 · re-planning",
//   "Spec rev 2 · 2 reopened · 1 added · 1 cancelled"), **Change or add…** (the `CosChange` sheet)
//   and **Changes** (the history).
// - **In the body:** the look-question cards (the mockup's thumbnail, **Answer…** and **Accept the
//   nearest match**: composer fills, R2), the mismatches (shown, never fixed: a change's counts, a
//   frozen revision edited, a revision missing, a mockup missing, a staged file not copied 10
//   minutes after its change was applied: computed when this renders, never on a timer), and the
//   history: one row per change, newest first, with its screens' look history and judged scores
//   over the reviews (counts and the reviewers' 1-5, never a percentage).
import type { JSX } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { changeChip, countsWords, goalChanges, lookLine, mismatchWords, noteSent, sentOf, STATE_WORD, type GoalChanges } from '../state/changes';
import type { LookHistory } from '../state/cosChangeTypes';
import { cosOf, goalOf, isAnswered, type CosState } from '../state/cosView';
import { checkMockups, inbox, readImage, useMockups } from '../state/mockups';
import type { ProjectKey } from '../state/projects';
import type { Store } from '../state/store';
import type { Ui } from './CosBoard';
import { fill, leadTab } from './cosFill';
import { clockTime } from './names';

type O = Record<string, unknown>;

export interface ChangeProps {
  store: Store;
  project: ProjectKey;
  /** The raw plan (its `cos` and `changes`), as the supervisor sent it. */
  raw: O;
  ui: Ui;
  setUi: (u: Ui) => void;
}

/** The goal's checked cos, its raw goal and its change fields (null: no goal read yet). */
function useGoal(p: ChangeProps): { cos: CosState; ch: GoalChanges | null; folder: string } | null {
  const raw = p.store.cos.byProject.value.get(p.project);
  const cos = cosOf(raw);
  const folder = (p.raw.cos as { folder?: string } | undefined)?.folder;
  const goal = cos ? goalOf(cos, folder) : undefined;
  if (!cos || !goal) return null;
  const rawGoal = (raw!.goals as O[]).find((g) => g.slug === goal.slug);
  return { cos, ch: goalChanges(rawGoal), folder: folder ?? cos.folder };
}

const linesOf = (cos: CosState, folder: string) => goalOf(cos, folder)?.reports.flatMap((r) => r.recent.map((l) => ({ ...l, lead: r.lead }))) ?? [];

export function ChangeHead(p: ChangeProps): JSX.Element {
  const g = useGoal(p);
  const sent = p.store.composer.sent.value;
  noteSent(p.project, sent, p.store.cos.now.value || Date.now());
  const chip = g ? changeChip(g.ch, linesOf(g.cos, g.folder) as { kind: string }[], sentOf(p.project)) : null;
  const toggle = (c: Ui['change']): void => p.setUi({ ...p.ui, change: p.ui.change === c ? null : c });
  return (
    <>
      {chip && <span class="cos-chip" data-change>{chip}</span>}
      <button type="button" class="btn btn-ghost" aria-pressed={p.ui.change === 'sheet'} onClick={() => toggle('sheet')}>
        Change or add…
      </button>
      {!!g?.ch?.changes.length && (
        <button type="button" class="btn btn-ghost" aria-pressed={p.ui.change === 'history'} onClick={() => toggle('history')}>
          Changes
        </button>
      )}
    </>
  );
}

let sheet: typeof import('./CosChange') | undefined;

export function ChangeBody(p: ChangeProps): JSX.Element | null {
  useMockups();
  const [, loaded] = useState(0);
  const on = p.ui.change === 'sheet';
  useEffect(() => void (on && !sheet && import('./CosChange').then((m) => loaded(+!!(sheet = m)))), [on]);
  const g = useGoal(p);
  if (!g) return null;
  const { cos, ch, folder } = g;
  const { store, project } = p;
  const lead = leadTab(store, project, (p.raw.cos as { integration?: string } | undefined)?.integration);
  const lines = linesOf(cos, folder);
  const out = store.composer.sent.value;
  // Look questions waiting (§2.5): a line with its id and ack that no later line of its lead repeats without ack.
  const questions = lines.filter((l, i) => l.kind === 'look_question' && l.id && l.ack && !lines.slice(i + 1).some((x) => x.lead === l.lead && x.id === l.id && !x.ack));
  const mk = checkMockups(store.cos.byProject.value.get(project));
  const spec = ch?.spec_rev;
  const applied = lines.filter((l) => l.kind === 'change_applied' && l.at !== undefined);
  const staged = (inbox.get(cos.project) ?? []).filter((e) => e.state === 'staged').length;
  const now = Math.max(store.cos.now.value, store.plans.now.value);
  const late = staged > 0 && applied.some((l) => now - l.at! >= 10 * 60_000);
  const flags = [
    ...(ch?.changes.flatMap(mismatchWords) ?? []),
    ...(spec?.frozen ?? []).filter((f) => f.edited).map((f) => `${f.path} changed after it was frozen`),
    ...(spec?.gaps ?? []).map((r) => `spec revision ${r} has no frozen copy (spec-revs/rev-${r}.md)`),
    ...(mk?.mockups ?? []).filter((m) => m.missing).map((m) => `${m.file} is in mockups/index.md but not in the folder`),
    ...(late ? [`${staged} staged file${staged === 1 ? '' : 's'} not copied 10 minutes after the change was applied`] : []),
  ];
  const S = on ? sheet : undefined;
  const mockPath = (m?: string): string => `${cos.folder}/${m ?? ''}`;
  return (
    <>
      {S && <S.ChangeSheet store={store} project={project} plan={p.raw} onClose={() => p.setUi({ ...p.ui, change: null })} />}
      {questions.map((q) => {
        const c = { lead: q.lead, id: q.id!, kind: q.kind, outcome: q.outcome ?? '', ...(q.at !== undefined ? { at: q.at } : {}) };
        const m = (q as { mockup?: string }).mockup;
        const img = m ? readImage(cos.project, mockPath(m)) : undefined;
        return isAnswered(c, out, lead) ? (
          <p class="bm-sub" data-answered key={q.id}>{`${q.lead} · look question ${q.id}: answered · waiting for the lead`}</p>
        ) : (
          <div class="cos-card" data-ack data-look={q.id} key={q.id}>
            {img?.data && <img class="mk-thumb" alt={`The mockup of ${(q as { screen?: string }).screen ?? 'the screen'}`} src={`data:${img.mime ?? 'image/png'};base64,${img.data}`} />}
            <p>
              <b>{q.lead}</b> {`can't match the mockup · ${q.id}${q.ticket ? ` (${q.ticket})` : ''}${q.at !== undefined ? ` · ${clockTime(q.at)}` : ''}: ${q.outcome ?? ''}`}
            </p>
            <button type="button" class="btn" onClick={() => fill(store, `${q.id}: ▌`, lead)}>
              Answer…
            </button>
            <button type="button" class="btn btn-ghost" onClick={() => fill(store, `ack ${q.id}`, lead)}>
              Accept the nearest match
            </button>
          </div>
        );
      })}
      {flags.length > 0 && (
        <ul class="cg-flags" aria-label="Change mismatches">
          {flags.map((f) => (
            <li key={f}>{f}</li>
          ))}
        </ul>
      )}
      {p.ui.change === 'history' && ch && <History ch={ch} />}
    </>
  );
}

/** The change history (§2.4), newest first, and each change's screens' look history (§2.8). */
function History({ ch }: { ch: GoalChanges }): JSX.Element {
  const screens = [...new Set(ch.look_history.map((h) => h.screen))];
  return (
    <section class="bm-detail" aria-label="Changes">
      <h3>Changes</h3>
      <ul class="bm-commits">
        {ch.changes.map((c) => (
          <li key={c.id} data-change-row={c.id}>
            <b>{c.id}</b>
            {` · ${c.at?.slice(0, 10) ?? 'undated'} · ${(c.kind ?? 'other').replace('_', ' ')}${c.rev ? ` · spec rev ${c.rev - 1} → ${c.rev}` : ''} · ${countsWords(c)} · ${STATE_WORD[c.state]}`}
            {c.summary && <span class="bm-sub">{` · ${c.summary}`}</span>}
            <span class="bm-sub">{[c.record, ...(c.mockups ?? [])].filter(Boolean).join(' · ')}</span>
          </li>
        ))}
      </ul>
      {screens.map((s) => (
        <p class="bm-sub" key={s} data-look-history={s}>
          {lookLine(s, ch.look_history)}
          <Chart h={ch.look_history.filter((x) => x.screen === s)} />
        </p>
      ))}
    </section>
  );
}

/** A screen's judged scores over its reviews (each axis's mean, 1-5), a line per axis, labelled "judged". */
function Chart({ h }: { h: LookHistory[] }): JSX.Element | null {
  const axes = (['look', 'usability'] as const).map((a) => ({ a, pts: h.flatMap((x) => x.scores?.filter((s) => s.axis === a && s.criteria > 0).map((s) => s.total / s.criteria) ?? []) })).filter((x) => x.pts.length);
  if (!axes.length) return null;
  return (
    <span data-chart>
      {axes.map(({ a, pts }) => (
        <span key={a}>
          {` · ${a === 'look' ? 'Look' : 'Usability'} ${pts.map((v) => v.toFixed(1)).join(' → ')} (judged) `}
          <svg width={8 + 16 * pts.length} height="16" role="img" aria-label={`${a} over the reviews`}>
            <polyline fill="none" stroke="currentColor" points={pts.map((v, i) => `${4 + 16 * i},${15 - (v - 1) * 3.5}`).join(' ')} />
          </svg>
        </span>
      ))}
    </span>
  );
}
