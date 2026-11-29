// The compare overlay (docs/plans/2026-11-29-change-requests-and-mockups.md, §2.6-§2.8; tasks
// CM-B4 and CM-B5), its own lazy chunk (`MockupCompare`), opened by the review card's Look row: a
// screen's current mockup beside its newest shot, 960 × 600 at most, inside the window, never
// refitting the terminal.
//
// - **Side by side** always; **Onion skin** (one over the other, a slider); **Difference** only
//   when both images have the same pixel size, else disabled and said why (CM10).
// - **An HTML mockup** is shown in a frame with every script off (`sandbox` with no allow-*) and a
//   CSP of `default-src 'none'; img-src data:; style-src 'unsafe-inline'`: Kaava loads nothing for
//   it, and says how many outside files it renders without.
// - **The notes are the Spec reviewer's**, and the scores the reviewers' and the lead's, each
//   labelled "judged" with its reasons; Kaava adds nothing of its own (honest, DESIGN principle 9).
// - **Its buttons fill the composer** (R2, CM1): Ask for a design pass (a look-only change request),
//   Ask for a shot, Hand to the lead. **Capture…** (CM-B5) asks the supervisor for a capture of a
//   page on this PC, after the user's OK per origin, in the page (never a native dialog).
//
// **The review card's Look row** (`Look`, §2.6) is here too, loaded by ui/ReviewAxes.tsx when the
// Spec review has a `look` list, so the review card's own chunk stays small.
//
// Images are read when it opens (once each, kept for the window), never watched. No timer.
import type { JSX } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { changePrompt, goalChanges, nextChangeId } from '../state/changes';
import type { LookPair, MockupEntry, ShotEntry } from '../state/cosChangeTypes';
import type { CosState } from '../state/cosView';
import { allowOrigin, capture, captures, captureTarget, checkLook, checkMockups, checkScores, handCapture, handed, judged, judgedWords, originOf, readImage, useMockups, type Judged } from '../state/mockups';
import type { SessionFacts, Store } from '../state/store';
import { adoptCss } from './adopt-css';
import { fill, leadTab } from './cosFill';
import css from './lookcompare.css?inline';

/** The frame's policy: nothing loads, no script runs (`sandbox=""` turns every script off). */
export const FRAME_CSP = "default-src 'none'; img-src data:; style-src 'unsafe-inline'";

/** How many outside files an HTML mockup asks for (stylesheets, scripts, fonts, images): shown without them. */
export function outsideFiles(html: string): number {
  return (html.match(/(?:\b(?:src|href)\s*=\s*["']?|url\(\s*["']?|@import\s+["'])(?:https?:)?\/\//gi) ?? []).length;
}

/** The mockup's text as the frame shows it: the policy first, so even a `<meta>` of its own can't loosen it. */
export const framed = (html: string): string => `<meta http-equiv="Content-Security-Policy" content="${FRAME_CSP}">${html}`;

export interface CompareProps {
  store: Store;
  cos: CosState;
  /** The goal's folder (its change requests), and its raw goal (the plan's ids, the spec's revision). */
  folder: string;
  goal: Record<string, unknown>;
  pair: LookPair;
  mockup?: MockupEntry;
  shot?: ShotEntry;
  judged: Judged[];
  /** The lead's tab (the fills' To). */
  lead?: number;
  onClose: () => void;
}

type View = 'side' | 'onion' | 'difference';

/** Origins the user allowed for this project in this window (Allow for this project; the supervisor keeps it too). */
const allowed = new Set<string>();

export function MockupCompare(p: CompareProps): JSX.Element {
  adoptCss('mockups', css);
  useMockups();
  const { store, cos, pair } = p;
  const [view, setView] = useState<View>('side');
  const [mix, setMix] = useState(50);
  const [typed, setTyped] = useState<string | null>(null);
  const [ask, setAsk] = useState<string | null>(null);
  const [shotOf, setShotOf] = useState('');
  const [handing, setHanding] = useState(false);
  const where = cos.project;
  const root = cos.folder;
  const m = pair.mockup_found && pair.mockup ? readImage(where, `${root}/${pair.mockup}`) : undefined;
  const cap = captures.get(where);
  const capId = cap && !cap.refused && cap.screen === pair.screen ? cap.id : undefined;
  const s = capId ? readImage(where, `capture:${capId}`) : pair.shot_found && pair.shot ? readImage(where, `${root}/${pair.shot}`) : undefined;
  const html = m?.mime === 'text/html' || p.mockup?.kind === 'html';
  const mw = m?.w ?? p.mockup?.w;
  const mh = m?.h ?? p.mockup?.h;
  const sw = s?.w ?? p.shot?.w;
  const sh = s?.h ?? p.shot?.h;
  const same = !html && mw !== undefined && mw === sw && mh === sh;
  const src = (x?: { mime?: string; data?: string }): string | undefined => (x?.data ? `data:${x.mime ?? 'image/png'};base64,${x.data}` : undefined);
  const out = html && m?.text ? outsideFiles(m.text) : 0;
  const notes = pair.notes ?? [];
  const designPass = (): void => {
    const ch = goalChanges(p.goal);
    const lines = cos.goals.flatMap((g) => g.reports.flatMap((r) => r.recent));
    const id = nextChangeId([...(ch?.changes.map((c) => c.id) ?? []), ...lines.flatMap((l) => [l.id, (l as { change?: string }).change])]);
    const what = `make ${pair.screen} match ${pair.mockup ?? 'its mockup'}${notes.length ? `; the Spec review's notes: ${notes.map((n) => `${n.area ? `${n.area}: ` : ''}${n.text}`).join(' ')}` : ''}`;
    p.onClose();
    fill(store, changePrompt({ n: Number(id.slice(1)), kind: 'design', folder: p.folder, what, touched: [...new Set(notes.flatMap((n) => (n.ticket ? [n.ticket] : [])))], attachments: [], leeway: cos.settings.leeway ?? 'ask', lookOnly: [pair.screen], rev: ch?.spec_rev?.rev ?? 1 }), p.lead);
  };
  // ---- Capture… (§2.7, §3.7): this PC's own pages only, after the user's OK per origin ----
  const target = typed !== null ? captureTarget(typed) : null;
  const shoot = (): void => {
    if (!target) return;
    const o = 'url' in target ? originOf(target.url) : null;
    if (o && !allowed.has(o) && ask !== o) return setAsk(o);
    setAsk(null);
    setShotOf('url' in target ? target.url : target.file);
    capture(where, target, sw ?? mw ?? 1440, sh ?? mh ?? 900, pair.screen);
  };
  const allow = (always: boolean): void => {
    if (always && ask) (allowed.add(ask), allowOrigin(where, ask));
    shoot();
  };
  // Hand to the lead (§2.7): its unsealed copy staged in the inbox, then the composer filled (the user sends it).
  const got = handing ? handed.get(where) : undefined;
  useEffect(() => {
    if (!got?.path) return;
    handed.delete(where);
    setHanding(false);
    p.onClose();
    fill(store, `Here is a capture of ${shotOf || 'the page'} (screen ${pair.screen}), at ${got.path}, sha256 ${got.sha256 ?? '?'}: copy it into ${root}/shots/ as ${pair.screen}.capture.<YYYYMMDD-HHMM>.png and use it in the review.▌`, p.lead);
  }, [got]);
  return (
    <section class="mk-cmp" role="dialog" aria-label={`Compare ${pair.screen}`} tabIndex={-1} onKeyDown={(e) => e.key === 'Escape' && (e.stopPropagation(), p.onClose())}>
      <header class="mk-row">
        <h2>{`${pair.screen} · mockup${p.mockup?.added ? ` (${p.mockup.added})` : ''} ↔ ${capId ? 'your capture' : pair.shot ? `shot${p.shot?.ticket ? ` ${p.shot.ticket}` : ''}` : 'no shot'}`}</h2>
        <button type="button" class="icon-btn" aria-label="Close the compare" onClick={p.onClose}>
          ✕
        </button>
      </header>
      <p class="mk-row" role="tablist">
        {(['side', 'onion', 'difference'] as const).map((v) => (
          <button type="button" class="btn btn-ghost" role="tab" key={v} aria-selected={view === v} disabled={(v === 'difference' && !same) || (v === 'onion' && (html || !s))} onClick={() => setView(v)}>
            {v === 'side' ? 'Side by side' : v === 'onion' ? 'Onion skin' : 'Difference'}
          </button>
        ))}
        <span class="st-note">{`mockup ${mw && mh ? `${mw}×${mh}` : html ? 'HTML' : '?'} · shot ${sw && sh ? `${sw}×${sh}` : '?'}`}</span>
      </p>
      {!same && s && !html && <p class="st-note" data-nodiff>{`the images differ in size (${mw ?? '?'}×${mh ?? '?'}, ${sw ?? '?'}×${sh ?? '?'}): no difference view`}</p>}
      {view === 'side' || !s ? (
        <div class="mk-views">
          <figure>
            <figcaption class="st-note">{pair.mockup ?? 'mockup'}</figcaption>
            {!pair.mockup_found ? (
              <p class="st-warn">{`${pair.mockup ?? 'the mockup'}: not found`}</p>
            ) : html ? (
              m?.text !== undefined && <iframe title={`The mockup of ${pair.screen}`} sandbox="" srcdoc={framed(m.text)} />
            ) : (
              src(m) && <img alt={`The mockup of ${pair.screen}`} src={src(m)} />
            )}
            {out > 0 && <p class="st-note" data-outside>{`this mockup loads ${out} outside file${out === 1 ? '' : 's'}; Kaava shows it without them. Ask for a PNG, or render it in the project.`}</p>}
          </figure>
          <figure>
            <figcaption class="st-note">{capId ? `capture ${capId}` : (pair.shot ?? 'built')}</figcaption>
            {s?.data ? (
              <img alt={`The built ${pair.screen}`} src={src(s)} />
            ) : pair.shot && !pair.shot_found ? (
              <p class="st-warn">{`${pair.shot}: not found`}</p>
            ) : !pair.shot ? (
              <p class="st-note" data-noshot>{`no shot of ${pair.screen} yet${notes[0]?.ticket ? `: the implementer of ${notes[0].ticket} didn't save one` : ''}`}</p>
            ) : null}
            {p.shot?.before_mockup && <p class="st-note">taken before the mockup changed</p>}
          </figure>
        </div>
      ) : (
        <div class="mk-stack" data-view={view}>
          <img alt={`The mockup of ${pair.screen}`} src={src(m)} />
          <img alt={`The built ${pair.screen}`} src={src(s)} style={view === 'onion' ? { opacity: mix / 100 } : undefined} />
          {view === 'onion' && <input type="range" aria-label="Onion skin" min={0} max={100} value={mix} onInput={(e) => setMix(Number(e.currentTarget.value))} />}
        </div>
      )}
      <p class="st-note">{`The Spec review's notes (${notes.length})${pair.more ? `, +${pair.more} more in its file` : ''}:`}</p>
      <ul class="mk-look">
        {notes.map((n, i) => (
          <li key={i}>{`${n.severity} · ${n.area ? `${n.area}: ` : ''}${n.text}${n.ticket ? ` (${n.ticket})` : ''}`}</li>
        ))}
      </ul>
      {p.judged.map((j) => (
        <details key={j.axis} data-judged={j.axis}>
          <summary>{`${j.axis === 'look' ? 'Look' : j.axis === 'usability' ? 'Usability' : 'Feasibility'} ${j.score} (judged)`}</summary>
          <ul class="mk-look">
            {j.criteria.map((c) => (
              <li key={c.name}>{`${c.name} ${c.score}${c.reason ? ` · ${c.reason}` : ''}`}</li>
            ))}
          </ul>
        </details>
      ))}
      <p class="mk-row">
        <button type="button" class="btn" onClick={designPass}>
          Ask for a design pass
        </button>
        {!pair.shot && (
          <button type="button" class="btn btn-ghost" onClick={() => (p.onClose(), fill(store, `Save a shot of ${pair.screen} into ${root}/shots/ as ${pair.screen}.<ticket>.<YYYYMMDD-HHMM>.png, with the project's own tools (ask me before installing anything), and tell the Spec reviewer.▌`, p.lead))}>
            Ask for a shot
          </button>
        )}
        <button type="button" class="btn btn-ghost" aria-pressed={typed !== null} onClick={() => setTyped(typed === null ? '' : null)}>
          Capture…
        </button>
        {capId && (
          <button type="button" class="btn btn-ghost" onClick={() => (handed.delete(where), setHanding(true), handCapture(capId))}>
            Hand to the lead
          </button>
        )}
      </p>
      {typed !== null && (
        <p class="mk-row" aria-label="Capture">
          <input aria-label="Page to capture" placeholder="http://localhost:5173/settings, or a file in the project" value={typed} onInput={(e) => (setTyped(e.currentTarget.value), setAsk(null))} />
          <button type="button" class="btn" disabled={!target} onClick={shoot}>
            Capture
          </button>
          <span class="st-note">{typed && !target ? 'Kaava captures only this PC’s own pages' : 'A hidden Edge, outside hosts blocked; the capture stays in Kaava'}</span>
        </p>
      )}
      {ask && (
        <p class="mk-row" role="alert" data-origin={ask}>
          {`Let Kaava open ${ask} in a hidden Edge to capture it?`}
          <button type="button" class="btn" onClick={() => allow(true)}>
            Allow for this project
          </button>
          <button type="button" class="btn btn-ghost" onClick={() => allow(false)}>
            Just this once
          </button>
        </p>
      )}
      {cap?.refused && <p class="st-warn">{CAPTURE_REFUSED[cap.refused] ?? cap.refused}</p>}
    </section>
  );
}

const CAPTURE_REFUSED: Record<string, string> = {
  not_local: 'Kaava captures only this PC’s own pages',
  outside_project: 'That file is not in the project',
  not_allowed: 'Allow this origin first',
  no_edge: 'Capture needs Microsoft Edge; save a screenshot into shots/ instead.',
  timed_out: 'The capture took over 20 s and was stopped',
  failed: 'The capture failed',
};

/** A 48 px thumbnail (inline: the mockups CSS comes with the overlay's chunk). */
const THUMB = { display: 'inline-block', width: 48, height: 32, objectFit: 'cover', border: '1px solid var(--k-border-subtle)' } as const;
const VERDICT: Record<string, string> = { matches: 'matches', close: 'close', differs: 'differs', no_shot: 'no shot', unknown: 'unknown' };

/** The Look row (§2.6): the Spec review's screens, their thumbnails, verdicts, notes and judged scores. */
export function Look({ store, facts, cos, slug, folder }: { store: Store; facts: SessionFacts; cos: CosState; slug: string; folder: string }): JSX.Element | null {
  useMockups();
  const [open, setOpen] = useState<LookPair | null>(null);
  const raw = store.cos.byProject.value.get(facts.project);
  const goal = ((raw?.goals ?? []) as Record<string, unknown>[]).find((x) => x.slug === slug);
  const rv = (goal?.reviews ?? {}) as Record<string, { scores?: unknown } | undefined>;
  const look = checkLook((rv as { look?: unknown }).look);
  if (!goal || !look?.length) return null;
  const scores = [...(checkScores(rv.spec?.scores) ?? []), ...(checkScores(rv.standards?.scores) ?? [])];
  const feas = cos.goals.find((x) => x.slug === slug)?.reports.flatMap((r) => r.recent).filter((l) => l.kind === 'feasibility') as { screen?: string }[];
  const mk = checkMockups(raw);
  const at = (f?: string) => (f ? readImage(cos.project, `${cos.folder}/${f}`) : undefined);
  const thumb = (f: string | undefined, found: boolean, what: string) => {
    const i = found ? at(f) : undefined;
    return i?.data ? <img style={THUMB} alt={what} src={`data:${i.mime ?? 'image/png'};base64,${i.data}`} /> : <span style={THUMB} aria-label={`${what}: ${found ? 'not read' : 'none'}`} />;
  };
  const count = (v: string): number => look.filter((x) => x.verdict === v).length;
  return (
    <section class="rv-axis" data-look aria-label="Look">
      <h5>Look (from the Spec review)</h5>
      <p class="rv-line">{`${look.length} screen${look.length === 1 ? '' : 's'} · ${['matches', 'close', 'differs', 'no_shot'].map((v) => `${count(v)} ${VERDICT[v]}`).join(' · ')}`}</p>
      <ul class="mk-look">
        {look.map((x) => {
          const j = judged(x.screen, scores, feas as never);
          const shot = mk?.shots.find((s) => s.file === x.shot);
          return (
            <li key={x.screen} data-screen={x.screen}>
              {thumb(x.mockup, x.mockup_found, `The mockup of ${x.screen}`)}
              {thumb(x.shot, x.shot_found, `The built ${x.screen}`)}
              <span class="rv-what">
                {`${x.screen} · ${VERDICT[x.verdict]}${x.notes?.length ? ` · ${x.notes.length} note${x.notes.length === 1 ? '' : 's'}: ${x.notes.map((n) => n.area ?? n.text).join('; ')}` : ''}`}
                {!x.mockup_found && ' · mockup not found'}
                {x.shot && !x.shot_found && ' · shot not found'}
                {!x.shot && ` · no shot for "${x.screen}"`}
                {shot?.before_mockup && ' · taken before the mockup changed'}
              </span>
              {j.length > 0 && (
                <details data-judged>
                  <summary>{judgedWords(j)}</summary>
                  <ul class="rv-list">
                    {j.flatMap((a) => a.criteria.map((c) => <li key={a.axis + c.name}>{`${a.axis} · ${c.name} ${c.score}${c.reason ? `: ${c.reason}` : ''}`}</li>))}
                  </ul>
                </details>
              )}
              <button type="button" class="btn btn-ghost" onClick={() => setOpen(x)}>
                Compare
              </button>
            </li>
          );
        })}
      </ul>
      {open && (
        <MockupCompare store={store} cos={cos} folder={folder} goal={goal} pair={open} judged={judged(open.screen, scores, feas as never)} lead={leadTab(store, facts.project) ?? facts.id} onClose={() => setOpen(null)}
          {...(mk?.mockups.find((m) => m.file === open.mockup) ? { mockup: mk.mockups.find((m) => m.file === open.mockup)! } : {})} {...(mk?.shots.find((s) => s.file === open.shot) ? { shot: mk.shots.find((s) => s.file === open.shot)! } : {})} />
      )}
    </section>
  );
}
