// The **Change or add…** sheet (docs/plans/2026-11-29-change-requests-and-mockups.md, §2.1, §2.2;
// task CM-B1), its own lazy chunk (`CosChange`), opened from the Build Map's header and the Chief of
// Staff sheet's run step; and the **Mockups** row of the Chief of Staff sheet's start, the same
// staging zone.
//
// - **Staging, never into the project** (R3, CM2): a file dropped from Explorer (Tauri's own
//   drag-drop event gives its path: no plugin, R5), picked (a plain `<input type="file">`) or pasted
//   (Ctrl+V) goes to Kaava's inbox through the supervisor (state/mockups.ts). Each row: its name,
//   size, pixel size, a screen name (from the file name, editable), what it replaces, Remove, and
//   **copied ✓** once the lead's copy is seen. Kaava never fetches a URL.
// - **Fill the composer** puts the change-request prompt there (state/changes.ts), addressed to the
//   goal's lead; the user reads it, edits it and sends it (R2, CM1). Nothing else is sent but the
//   staging and Remove.
// - **Kept per goal** for this window (as the Chief of Staff's drafts are): the kind, the text (in
//   memory only, at most 2 000 characters), the rows, Look only and the touched tickets.
//
// No timer: a drop, a click or a reply moves it on.
import type { JSX } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { listen } from '@tauri-apps/api/event';
import { changePrompt, goalChanges, KIND_WORD, nextChangeId, type Kind } from '../state/changes';
import { cosOf, goalOf, LEEWAY_WORD } from '../state/cosView';
import { base64, checkMockups, copiedTo, currentScreens, LARGE, refusal, screenOf, sizeWords, stage, TYPES, unstage, useMockups, type Staged } from '../state/mockups';
import type { ProjectKey } from '../state/projects';
import type { Store } from '../state/store';
import { adoptCss } from './adopt-css';
import { fill, leadTab } from './cosFill';
import css from './lookcompare.css?inline';
import studioCss from './studio.css?inline';

type O = Record<string, unknown>;

// ---- The staging zone (shared by both sheets) ----

export interface ZoneProps {
  /** The project's folder, as the supervisor names it (its replies name it back). */
  project: string;
  rows: Staged[];
  onRows: (rows: Staged[]) => void;
  /** The screens of mockups/index.md: what a new file can replace (none: the Chief of Staff's start). */
  screens?: readonly string[];
}

export function Zone({ project, rows, onRows, screens = [] }: ZoneProps): JSX.Element {
  adoptCss('mockups', css);
  useMockups();
  const [note, setNote] = useState<string | null>(null);
  const rowsNow = useRef(rows);
  rowsNow.current = rows;
  const add = (name: string, bytes: number | undefined, from: () => Promise<{ path: string } | { bytes: string }>, count: number): Staged | null => {
    const why = refusal(name, bytes, count);
    if (why) return setNote(why), null;
    const row: Staged = { name, screen: screenOf(name), ...(screens.includes(screenOf(name)) ? { replaces: screenOf(name) } : {}) };
    void from().then(
      (f) => stage(project, row, f),
      () => onRows([...rowsNow.current.filter((x) => x !== row), Object.assign(row, { refused: "can't be read" })]),
    );
    return row;
  };
  const files = (list: FileList | null | undefined): void => {
    const got: Staged[] = [];
    for (const f of Array.from(list ?? [])) {
      const r = add(f.name || 'pasted.png', f.size, async () => ({ bytes: base64(await f.arrayBuffer()) }), rows.length + got.length);
      if (r) got.push(r);
    }
    if (got.length) onRows([...rows, ...got]);
  };
  // Tauri's own drag-drop (R5: no plugin): the dropped files' paths, staged by the supervisor.
  const drop = useRef<(paths: readonly string[]) => void>(() => undefined);

  useEffect(() => {
    let off: (() => void) | undefined;
    let gone = false;
    try {
      void listen<{ paths?: string[] }>('tauri://drag-drop', (e) => drop.current(e.payload?.paths ?? []))
        .then((u) => (gone ? u() : (off = u)))
        .catch(() => undefined);
    } catch {
      /* no Tauri here (the tests, the comparison page): the picker and paste still work */
    }
    return () => ((gone = true), off?.());
  }, []);
  const dropped = (paths: readonly string[]): void => {
    const got: Staged[] = [];
    for (const p of paths) {
      const r = add(p.split(/[\\/]/).pop() ?? p, undefined, async () => ({ path: p }), rows.length + got.length);
      if (r) got.push(r);
    }
    if (got.length) onRows([...rows, ...got]);
  };
  drop.current = zoneDrop.current = dropped;
  const set = (i: number, patch: Partial<Staged>): void => onRows(rows.map((r, j) => (j === i ? Object.assign(r, patch) : r)));
  return (
    <div class="mk-zone" data-zone onPaste={(e) => files((e as ClipboardEvent).clipboardData?.files)}>
      <p class="st-note">
        {'Drop images or HTML here · '}
        <input type="file" multiple aria-label="Choose files…" accept={TYPES.join(',')} onChange={(e) => (files(e.currentTarget.files), (e.currentTarget.value = ''))} />
        {' · Ctrl+V. From a browser: save the image first, or copy it and paste it here; Kaava never fetches a URL.'}
      </p>
      {note && <p class="st-warn">{note}</p>}
      {rows.length > 0 && (
        <ul>
          {rows.map((r, i) => {
            const copied = copiedTo(project, r);
            return (
              <li key={i} data-staged={r.id ?? ''}>
                <b>{r.name}</b>
                <span class="st-note">{r.refused ? `refused: ${r.refused}` : r.id ? [r.w && r.h ? `${r.w}×${r.h}` : r.kind === 'html' ? 'HTML' : '', sizeWords(r.bytes ?? 0)].filter(Boolean).join(' · ') : 'staging…'}</span>
                {!r.refused && (
                  <label>
                    {'screen '}
                    <input aria-label={`Screen of ${r.name}`} value={r.screen} onInput={(e) => set(i, { screen: screenOf(e.currentTarget.value) })} />
                  </label>
                )}
                {!r.refused && screens.length > 0 && (
                  <select aria-label={`What ${r.name} replaces`} value={r.replaces ?? ''} onChange={(e) => set(i, { replaces: e.currentTarget.value || undefined })}>
                    <option value="">a new screen</option>
                    {screens.map((s) => (
                      <option value={s} key={s}>{`replaces ${s}`}</option>
                    ))}
                  </select>
                )}
                {copied && <span class="st-note">{`copied ✓ · ${copied}`}</span>}
                {(r.bytes ?? 0) > LARGE && <span class="st-warn">{`large mockup (${sizeWords(r.bytes!)}): committed with the goal`}</span>}
                <button type="button" class="btn btn-ghost" onClick={() => (unstage(r), onRows(rows.filter((_, j) => j !== i)))}>
                  Remove
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

/** The newest zone's drop handler (the tests' door to Tauri's event, which jsdom has not). */
export const zoneDrop: { current: ((paths: readonly string[]) => void) | null } = { current: null };

/** The staged rows a prompt can name: answered, not refused. */
export const attached = (rows: readonly Staged[]) => rows.filter((r) => r.id && r.path && r.sha256).map((r) => ({ path: r.path!, screen: r.screen, sha256: r.sha256!, ...(r.replaces ? { replaces: r.replaces } : {}) }));

// ---- The sheet (§2.2) ----

interface Draft {
  kind: Kind;
  what: string;
  rows: Staged[];
  look: boolean;
  touched: string[];
}
/** Each goal's draft (`project\nfolder`), kept while this window lives. */
const drafts = new Map<string, Draft>();

export interface SheetProps {
  store: Store;
  project: ProjectKey;
  /** The raw plan (its `cos`, phases, tasks and `changes`), as the supervisor sent it. */
  plan: O;
  onClose: () => void;
}

/** The newest spec phase's open and merged tickets: the Touches hint (§2.2 step 5). */
function ticketsOf(plan: O): { id: string; name: string }[] {
  const phases = Array.isArray(plan.phases) ? (plan.phases as O[]) : [];
  const ph = ([...phases].reverse().find((p) => typeof p.spec === 'string') ?? phases[phases.length - 1])?.id;
  return (Array.isArray(plan.tasks) ? (plan.tasks as O[]) : []).filter((t) => t.phase === ph && t.state !== 'cancelled' && typeof t.id === 'string').map((t) => ({ id: t.id as string, name: String(t.name ?? '') }));
}

export function ChangeSheet({ store, project, plan, onClose }: SheetProps): JSX.Element {
  adoptCss('studio', studioCss);
  const pc = (plan.cos ?? {}) as { folder?: string; integration?: string };
  const folder = pc.folder ?? 'docs/cos';
  const key = `${project}\n${folder}`;
  const [d, setD] = useState<Draft>(() => drafts.get(key) ?? { kind: 'feature', what: '', rows: [], look: false, touched: [] });
  const set = (patch: Partial<Draft>): void => {
    const next = { ...d, ...patch };
    drafts.set(key, next);
    setD(next);
  };
  const raw = store.cos.byProject.value.get(project);
  const cos = cosOf(raw);
  const goal = cos ? goalOf(cos, folder) : undefined;
  const rawGoal = (Array.isArray(raw?.goals) ? (raw.goals as O[]) : []).find((g) => g.slug === goal?.slug);
  const ch = goalChanges(rawGoal ?? {});
  const leeway = cos?.settings.leeway ?? 'ask';
  const lines = goal?.reports.flatMap((r) => r.recent) ?? [];
  const planIds = Array.isArray(plan.changes) ? (plan.changes as O[]).map((c) => String(c.id)) : [];
  const id = nextChangeId([...planIds, ...(ch?.changes.map((c) => c.id) ?? []), ...lines.flatMap((l) => [l.id, (l as { change?: string }).change])]);
  const screens = currentScreens(checkMockups(raw)?.mockups ?? []);
  const tickets = ticketsOf(plan);
  const lead = leadTab(store, project, pc.integration);
  const leadName = store.cos.leads(project)[0]?.lead ?? 'kaava-lead';
  const att = attached(d.rows);
  const pending = d.rows.some((r) => !r.id && !r.refused);
  const lookOnly = d.kind === 'design' && d.look && att.length > 0;
  const send = (): void => {
    const text = changePrompt({
      n: Number(id.slice(1)), kind: d.kind, folder, what: d.what, touched: d.touched, attachments: att, leeway, rev: ch?.spec_rev?.rev ?? 1,
      ...(lookOnly ? { lookOnly: [...new Set(att.map((a) => a.screen))] } : {}),
    });
    onClose();
    fill(store, text, lead);
  };
  const waits = leeway === 'ask' ? 'always waits for your Acknowledge' : leeway === 'plan' ? 'waits for your Acknowledge only if it cancels a ticket or reopens a merged one' : "doesn't wait (budget and outside still do)";
  return (
    <section class="studio" role="dialog" aria-label="Change or add…" tabIndex={-1} onKeyDown={(e) => e.key === 'Escape' && (e.stopPropagation(), onClose())}>
      <header class="st-head">
        <h2>{`Change or add… · ${goal?.slug ?? folder}${ch?.spec_rev ? ` · spec rev ${ch.spec_rev.rev}` : ''} · ${LEEWAY_WORD[leeway]}`}</h2>
      </header>
      <p class="st-row" role="radiogroup" aria-label="Kind">
        {(Object.keys(KIND_WORD) as Kind[]).map((k) => (
          <label key={k}>
            <input type="radio" name="kind" checked={d.kind === k} onChange={() => set({ kind: k })} /> {KIND_WORD[k]}
          </label>
        ))}
      </p>
      <textarea aria-label="What" maxLength={2000} rows={3} placeholder="What to change or add" value={d.what} onInput={(e) => set({ what: e.currentTarget.value })} />
      <Zone project={cos?.project ?? project} rows={d.rows} onRows={(rows) => set({ rows })} screens={screens} />
      {d.kind === 'design' && att.length > 0 && (
        <label class="st-row">
          <input type="checkbox" checked={d.look} onChange={(e) => set({ look: e.currentTarget.checked })} /> Look only (no behaviour changes: one design-pass ticket)
        </label>
      )}
      {tickets.length > 0 && (
        <p class="st-row" aria-label="Touches">
          <span class="st-note">Touches (optional)</span>
          {tickets.map((t) => (
            <label key={t.id}>
              <input type="checkbox" checked={d.touched.includes(t.id)} onChange={(e) => set({ touched: e.currentTarget.checked ? [...d.touched, t.id] : d.touched.filter((x) => x !== t.id) })} /> {`${t.id} ${t.name}`}
            </label>
          ))}
        </p>
      )}
      <p class="st-note">{`${id} goes to ${leadName}. Kaava writes nothing; the lead re-plans. At ${LEEWAY_WORD[leeway]}, its plan ${waits}.`}</p>
      <footer class="st-foot">
        <button type="button" class="btn" onClick={onClose}>
          Cancel
        </button>
        <button type="button" class="btn btn-quiet" disabled={!d.what.trim() || pending} title={pending ? 'Staging the files…' : undefined} onClick={send}>
          Fill the composer
        </button>
      </footer>
    </section>
  );
}

/** The Chief of Staff sheet's Mockups row (§2.1): the zone, at the goal's start. */
export function MockupsRow(p: ZoneProps): JSX.Element {
  return (
    <div class="st-row" aria-label="Mockups">
      <span class="st-note">Mockups</span>
      <Zone {...p} />
    </div>
  );
}
