// The alert surfaces of DESIGN §7: the status pill, the bell, the toast and the attention queue.
// One status model feeds them all (state/status.ts), so they always agree. None takes focus when
// an alert arrives, and nothing loops: the pill's ring plays twice on a new Needs you, the toast
// rises once, and the toast's one timer is armed only while a Done or Failed toast is up.
import { useLayoutEffect, useRef, useState } from 'preact/hooks';
import type { JSX } from 'preact';
import { DELAY_ARRIVAL_GAP, DUR_PULSE } from '../design/tokens';
import type { QueueItem, StatusView } from '../state/status';
import type { Actions, Overlay, QueueTab, Store } from '../state/store';
import { Icon } from './icons';
import { alertLine, clockTime, projectName, sessionName } from './names';
import { Popover, rectOf, type CloseReason } from './Popover';
import { Glyph } from './StateBadge';
// The radar's queue group and pill count: its lazy chunk's (ui/RadarLines.tsx), drawn once it is in.
import { radarChunk } from './radar-lazy';
// The toast's and the queue's CSS: a lazy chunk's (ui/alerts-css.ts), preloaded on idle.
import { loadAlertsCss } from './alerts-lazy';

interface Props {
  store: Store;
  actions: Actions;
}

/** Each count of the pill (across projects), in precedence order. */
function counts(v: StatusView): Array<{ state: 'needsYou' | 'failed' | 'done' | 'working'; n: number; words: string }> {
  const all = [
    { state: 'needsYou' as const, n: v.bell, words: v.bell === 1 ? 'needs you' : 'need you' },
    { state: 'failed' as const, n: v.queue.failed.length, words: 'failed' },
    { state: 'done' as const, n: v.queue.finished.length, words: 'done' },
    { state: 'working' as const, n: v.queue.working.length, words: 'working' },
  ];
  return all.filter((c) => c.n > 0);
}

/** Toggles the queue from a trigger (the pill or the bell). */
function toggleQueue(store: Store, el: Element): void {
  store.overlay.value = store.overlay.peek()?.kind === 'queue' ? null : { kind: 'queue', anchor: rectOf(el), tab: 'needsYou' };
}

/**
 * "3 need you · 1 failed · 2 done · 11 working": non-zero counts only, in precedence order, across
 * projects. Absent when all are zero. Clicking it opens the queue. A new Needs you plays the ring
 * on its glyph twice (a new element each time, so the animation runs once per arrival), at most
 * once per motion.delay.arrivalGap.
 */
export function StatusPill({ store }: Props): JSX.Element | null {
  const v = store.status.value;
  const a = useRef({ seen: v.bell, at: -DELAY_ARRIVAL_GAP }).current;
  // At most one ring per DELAY_ARRIVAL_GAP, however many arrive (a storm never keeps it ringing);
  // the ring's class only while it plays (twice DUR_PULSE), so a glyph that comes back later is still.
  if (v.bell > a.seen && Date.now() - a.at >= DELAY_ARRIVAL_GAP) a.at = Date.now();
  a.seen = v.bell;
  const parts = counts(v);
  const radar = radarChunk.value;
  const collisions = radar ? radar.queueCollisions(store).length : 0;
  if (parts.length === 0 && collisions === 0) return null;
  return (
    <button type="button" class="pill" data-opens="queue" aria-label={`Attention: ${v.pill}`} aria-haspopup="dialog" onClick={(e) => toggleQueue(store, e.currentTarget)}>
      {radar && <radar.PillCollisions n={collisions} />}
      {parts.map((c, i) => (
        <span class="grp" key={c.state}>
          {(i > 0 || collisions > 0) && <span class="dot-sep"> · </span>}
          {c.state === 'needsYou' ? <Glyph key={a.at} state="needsYou" class={Date.now() - a.at < 2 * DUR_PULSE ? 'arrive' : undefined} /> : <Glyph state={c.state} />}
          {`${c.n} ${c.words}`}
        </span>
      ))}
    </button>
  );
}

/** The bell: its badge counts Needs you only. */
export function Bell({ store }: Props): JSX.Element {
  const n = store.status.value.bell;
  return (
    <button
      type="button"
      class="icon-btn bell"
      data-opens="queue"
      aria-haspopup="dialog"
      aria-label={n === 0 ? 'Attention: nothing needs you' : `Attention: ${n} ${n === 1 ? 'needs' : 'need'} you`}
      title="Attention"
      onClick={(e) => toggleQueue(store, e.currentTarget)}
    >
      <Icon name="bell" />
      {n > 0 && (
        <span class="badge" aria-hidden="true">
          {n}
        </span>
      )}
    </button>
  );
}

const TOAST_WORD = { needsYou: 'needs you', failed: 'failed', done: 'finished' } as const;

/**
 * The toast (bottom right): one alert at a time with "+n more"; never takes focus. Done and Failed
 * fold into the bell when the model says (its `until`), by this component's one timer; Needs you
 * stays until handled. View opens the queue at the item; Later keeps it in the queue.
 */
export function Toast({ store, actions }: Props): JSX.Element {
  const t = store.status.value.toast;
  // Its CSS (toast.css) is a lazy chunk's: in by now (preloaded on idle), else asked for here.
  useLayoutEffect(() => {
    if (t) void loadAlertsCss();
  }, [t !== null]);
  useLayoutEffect(() => {
    if (!t || t.until === null) return;
    const timer = setTimeout(() => actions.feed({ type: 'toastTimeout', at: Date.now() }), Math.max(0, t.until - Date.now()));
    return () => clearTimeout(timer);
  }, [t?.item.session, t?.item.kind, t?.until]);
  return (
    <div class="toast-region" role="status" aria-live="polite">
      {t && (
        // One element while a toast is up: it rises when it appears, and a new toast in its place
        // (a storm of them included) changes its words without rising again.
        <div class={`toast ${t.item.kind}`}>
          <span class={`toast-ico ${t.item.kind}`} aria-hidden="true">
            {t.item.kind === 'needsYou' ? <Icon name="bell" /> : t.item.kind === 'done' ? <Icon name="check" /> : <Glyph state="failed" />}
          </span>
          <span class="tx">
            <b>{`${projectName(store, t.item.project)} · ${sessionName(store, t.item.session)} ${TOAST_WORD[t.item.kind]}`}</b>
            <small>{alertLine(store, t.item)}</small>
          </span>
          <span class="acts">
            <button
              type="button"
              class="btn btn-quiet"
              data-opens="queue"
              onClick={() => (store.overlay.value = { kind: 'queue', anchor: null, tab: 'needsYou', at: t.item.session })}
            >
              View
            </button>
            <button type="button" class="btn btn-ghost" onClick={() => actions.feed({ type: 'toastLater', at: Date.now(), session: t.item.session })}>
              Later
            </button>
            {t.more > 0 && <span class="more">+{t.more} more</span>}
          </span>
        </div>
      )}
    </div>
  );
}

const TABS: Array<{ tab: QueueTab; label: string }> = [
  { tab: 'needsYou', label: 'Needs you' },
  { tab: 'finished', label: 'Finished' },
  { tab: 'working', label: 'Working' },
];

/**
 * The attention queue: a 420 px dialog with the tabs Needs you · Finished · Working, the groups
 * Needs you (newest first), Failed and Finished while you were away, each item with Open session
 * and Later, and Mark all seen. Times are clock times, so nothing ticks while it is open.
 */
export function AttentionQueue({ store, actions, overlay, onClose }: Props & { overlay: Extract<Overlay, { kind: 'queue' }>; onClose: (reason: CloseReason) => void }): JSX.Element {
  const [tab, setTab] = useState<QueueTab>(overlay.tab);
  // Its CSS (queue.css) is a lazy chunk's: in by now (preloaded on idle), else asked for here.
  useLayoutEffect(() => void loadAlertsCss(), []);
  const q = store.status.value.queue;
  const radar = radarChunk.value;
  const colls = radar ? radar.queueCollisions(store).length : 0;
  const n: Record<QueueTab, number> = { needsYou: q.needsYou.length + colls, finished: q.failed.length + q.finished.length, working: q.working.length };
  const groups: Array<[string, QueueItem[]]> =
    tab === 'needsYou'
      ? [['Needs you', q.needsYou], ['Failed', q.failed], ['Finished while you were away', q.finished]]
      : tab === 'finished'
        ? [['Failed', q.failed], ['Finished while you were away', q.finished]]
        : [['Working', q.working]];
  const shown = groups.filter(([, items]) => items.length > 0);
  const open = (item: QueueItem): void => {
    onClose('done');
    actions.activate(item.session);
  };
  // Ctrl+Shift+J in the queue (DESIGN §9): the keyboard to the next item's Open session, around.
  // Registered with the render (not after the next frame), so a key right after opening counts.
  useLayoutEffect(() => {
    const next = (ev: KeyboardEvent): void => {
      if (ev.keyCode !== 0x4a || !ev.ctrlKey || !ev.shiftKey || ev.altKey || ev.metaKey) return;
      const items = [...document.querySelectorAll<HTMLButtonElement>('.queue .q-item .acts button:first-child')];
      if (items.length === 0) return;
      ev.preventDefault();
      ev.stopPropagation();
      const at = items.indexOf(document.activeElement as HTMLButtonElement);
      items[(at + 1) % items.length].focus();
    };
    document.addEventListener('keydown', next, true);
    return () => document.removeEventListener('keydown', next, true);
  }, []);
  return (
    <Popover anchor={overlay.anchor} align="end" role="dialog" label="Attention" class="queue" trigger="queue" onClose={onClose}>
      <div class="q-head">
        <h4>Attention</h4>
        <div role="tablist" aria-label="Attention lists" class="q-tabs">
          {TABS.map((t) => (
            <button type="button" role="tab" class="q-tab" aria-selected={tab === t.tab} onClick={() => setTab(t.tab)} key={t.tab}>
              {t.label} <span class="n">{n[t.tab]}</span>
            </button>
          ))}
        </div>
        <button type="button" class="icon-btn q-close" aria-label="Close" onClick={() => onClose('escape')}>
          <Icon name="x" />
        </button>
      </div>
      <div class="q-body" role="tabpanel">
        {tab === 'needsYou' && radar && <radar.QueueCollisions store={store} actions={actions} done={() => onClose('done')} />}
        {shown.length === 0 && !(tab === 'needsYou' && colls > 0) && <p class="q-empty">{tab === 'working' ? 'No agent is working.' : 'Nothing needs you.'}</p>}
        {shown.map(([title, items]) => (
          <section key={title} aria-label={title}>
            <h5 class="q-group">{title}</h5>
            <ul class="q-list">
              {items.map((item) => (
                <li class={`q-item ${item.kind}`} key={`${item.kind}:${item.session}`} data-session={item.session}>
                  <Glyph state={item.kind} />
                  <span class="t">
                    {projectName(store, item.project)} <span>· {sessionName(store, item.session)}</span>
                  </span>
                  {item.kind !== 'working' ? <time dateTime={new Date(item.at).toISOString()}>{clockTime(item.at)}</time> : <span />}
                  <span class="d">{alertLine(store, item)}</span>
                  <span class="acts">
                    <button type="button" class="btn" data-autofocus={overlay.at === item.session ? '' : undefined} onClick={() => open(item)}>
                      Open session
                    </button>
                    {item.kind !== 'working' && (
                      <button
                        type="button"
                        class="btn btn-ghost"
                        onClick={() => {
                          actions.feed({ type: 'toastLater', at: Date.now(), session: item.session });
                          onClose('escape');
                        }}
                      >
                        Later
                      </button>
                    )}
                  </span>
                </li>
              ))}
            </ul>
          </section>
        ))}
      </div>
      <div class="q-foot">
        <span class="q-hint">
          <kbd>Ctrl+Shift+J</kbd> next item
        </span>
        <button type="button" class="btn btn-ghost" onClick={() => actions.feed({ type: 'markAllSeen', at: Date.now() })}>
          Mark all seen
        </button>
      </div>
    </Popover>
  );
}
