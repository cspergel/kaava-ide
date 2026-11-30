// The composer's state (the controller plan, M1.3): who a message goes to, its Mode, its text, and
// each recipient's receipt. Pure apart from its signals: no DOM, no timer. main.ts connects it to
// the supervisor (`connect`) and hands it each `receipt`; the composer's UI (ui/Composer.tsx) reads
// and changes it.
//
// - **To:** the current project's Claude tabs, by chip; or a group (All Claude tabs, All idle,
//   All working), expanded to the Claude tabs in it when it is picked. A shell is never one.
// - **Mode** (MC4) is a visible template around the user's words: switching it swaps the template
//   it put there, and never touches the user's words. If the user edited the template, the new one
//   goes around the whole text (their edit included): nothing they wrote is ever removed.
// - **Send:** to more than one recipient picked one by one, the first Enter asks ("Send to 3
//   tabs?") and the second sends; a group picked as such sends at once. A recipient in a Watch-only
//   pane is skipped here, never sent to the supervisor. Nothing is ever sent but by the user's
//   Enter or click (the plan's hard rule).
// - **A Chief of Staff answer** (`deliver`; the user's decision, 2026-11-30: "Approve/Answer
//   sends"): a question's or offer's Approve or Answer click is the user's send. Its text goes whole
//   to the lead's one tab through the same `compose` (with `hold`), once per card. Skipped at a
//   dialog, it goes again at that tab's next state change (an event, no timer: the user's answer in
//   the tab changes it). Skipped for a draft or a key (the supervisor never holds those: compose.rs
//   rules 10 and 11) it has failed, and its card says why with Retry: at an Idle prompt nothing
//   changes the tab's state until the user acts there, and waiting for that change left the answer
//   at "waiting" for good (the user's run, 2026-11-30: "answers don't reach it").
import { computed, effect, signal, type ReadonlySignal, type Signal } from '@preact/signals';
import { composeMsg, FEATURE_COMPOSE, MAX_RECIPIENTS, type ComposeClientMsg, type ReceiptMsg, type ReceiptReason, type ReceiptState } from '../compose';
import type { SessionFacts } from './store';
import type { SessionView } from './status';

export type Mode = 'ask' | 'plan' | 'delegate' | 'review' | 'relay';
// The Modes' words and templates, the groups' and the receipts' words, and the field's own logic
// (Mode, To, Send) are state/composeLogic.ts's: only the lazy chunks use them (K7).

/** The groups To: offers. */
export type Group = 'all' | 'idle' | 'working';

/** One recipient's receipt, as the receipt row shows it. */
export interface Receipt {
  state: ReceiptState;
  reason?: ReceiptReason;
}

/** A receipt that will not change again. */
export const isFinal = (r: Receipt): boolean => r.state === 'skipped' || r.state === 'cancelled' || r.state === 'started' || r.state === 'not_seen';

/** A Chief of Staff answer sent by its card's click (`deliver`): its message, and its newest receipt (none yet: sending). */
export interface Delivery {
  /** Its `compose` id ('' when it could not go: its receipt says why). */
  id: string;
  to: number;
  text: string;
  receipt?: Receipt;
  /** Skipped at a dialog: goes again once the tab's state is no longer this one. */
  again?: string;
}

/** The reason a skipped answer goes again by itself (`deliver`): a dialog, which the user's answer ends with a state change. */
const PASSES: readonly (ReceiptReason | undefined)[] = ['needs_you'];

export interface Composer {
  open: Signal<boolean>;
  to: Signal<readonly number[]>;
  /** `to` came from a group picked as such: no confirmation for many. */
  group: Signal<Group | null>;
  mode: Signal<Mode>;
  text: Signal<string>;
  /** "Send to 3 tabs?" is showing: the next Enter sends. */
  confirming: Signal<boolean>;
  /** The last message's id and each recipient's receipt, in `to` order. */
  sent: Signal<{ id: string; receipts: ReadonlyMap<number, Receipt>; text?: string } | null>;
  /** The supervisor understands `compose` (its welcome lists FEATURE_COMPOSE), and the link is open. */
  ready: Signal<boolean>;
  /** Why Send is not possible now (null: it is). */
  blocked: ReadonlySignal<string | null>;
  summon(to?: readonly number[]): void;
  close(): void;
  setMode(m: Mode): void;
  add(session: number): void;
  remove(session: number): void;
  pick(g: Group): void;
  /** The tabs group `g` holds now. */
  groupOf(g: Group): number[];
  /** Enter, or the ➤ button: asks for many, else sends. True if it sent. */
  submit(): boolean;
  cancelHeld(session: number): void;
  sendNow(session: number): void;
  /** A receipt from the supervisor. */
  receipt(m: ReceiptMsg): void;
  /** The Chief of Staff answers sent by their card's click (`deliver`), by the card's key. */
  delivered: Signal<ReadonlyMap<string, Delivery>>;
  /**
   * A Chief of Staff question's or offer's Approve or Answer (the user's decision, 2026-11-30: the
   * click is the user's send): `text`, exactly, to the one tab `to`, as Send does (`compose`, `hold`:
   * it waits while the tab works). Once per `key`: false if that key's answer is typed, on its way
   * or held by the supervisor; one skipped (waiting to go again or not) or cancelled may go again
   * (Retry). A tab that is gone, or no supervisor, fails it at once.
   */
  deliver(key: string, to: number, text: string): boolean;
  /** Start (M1.4) is open over the field. */
  startOpen: Signal<boolean>;
  /** What the field selects after a Start chip filled it: its placeholder (null: as it is). */
  caret: Signal<readonly [number, number] | null>;
  /** A new Claude tab was asked for this message and has not appeared yet (MC7). */
  awaitingTab: Signal<boolean>;
  /**
   * A Start chip (M1.4): the field takes its text (`caret`: its placeholder, selected, so typing
   * replaces it) and Mode, To the project's lead tab (the Claude tab with the lowest chip).
   * Nothing is sent. A run's step (M2.4) gives its own To and its `compose_id`.
   */
  play(p: { mode: Mode; text: string; caret: readonly [number, number]; to?: readonly number[]; id?: string }): void;
  /**
   * The id the next Send carries: a run step's `compose_id` (state/runs.ts), so the runner links
   * the send to its step; null: a new one. Set by `play` (its `id`), cleared by each other fill.
   */
  next: string | null;
  /**
   * "Start a new Claude tab for this" (MC7): `spawn` starts a plain Claude tab (the user's click),
   * and To becomes that tab once it appears. Its message, when the user sends it, is held by the
   * supervisor until the tab is linked and Idle.
   */
  newTab(spawn: () => void): void;
  /**
   * The review card's "Ask for changes" (its plan's RV7): the field empty, Mode Ask, To the
   * session. With `resume` (the tab has ended: "Resume and send"), `resume` resumes it in a
   * fresh tab (the user's click) and To becomes that tab once it appears; the supervisor holds the
   * message until it is linked and Idle (MC7).
   */
  askFor(session: number, resume?: () => void): void;
  /** main.ts: how to send, and the welcome's features (both again at each reconnect). */
  connect(send: ((m: ComposeClientMsg) => void) | null, features: readonly string[]): void;
}

export interface Sources {
  sessions: ReadonlySignal<readonly SessionFacts[]>;
  current: ReadonlySignal<string | null>;
  shown: ReadonlySignal<number | null>;
  /** The status model's view of each session. */
  states: ReadonlySignal<ReadonlyMap<number, SessionView>>;
  /** Whether a session is in a Watch-only pane (main.ts's split). */
  watchOnly: (session: number) => boolean;
}

/** The current project's Claude tabs, live ones, in chip order. */
export function claudeTabs(s: Pick<Sources, 'sessions' | 'current'>): SessionFacts[] {
  return s.sessions.value.filter((f) => f.program === 'claude' && f.alive && f.project === s.current.value).sort((a, b) => a.chip - b.chip);
}

let counter = 0;
/** A new message's id. */
export const newId = (): string => `m${Date.now().toString(36)}-${(counter++).toString(36)}`;

export function createComposer(src: Sources): Composer {
  const open = signal(false);
  const to = signal<readonly number[]>([]);
  const group = signal<Group | null>(null);
  const mode = signal<Mode>('ask');
  const text = signal('');
  const confirming = signal(false);
  const sent = signal<{ id: string; receipts: ReadonlyMap<number, Receipt>; text?: string } | null>(null);
  const ready = signal(false);
  const startOpen = signal(false);
  const caret = signal<readonly [number, number] | null>(null);
  const awaitingTab = signal(false);
  /** The Claude tabs there were when a new one was asked for. */
  let before = new Set<number>();
  // The new tab, once it appears: the message's one recipient. Runs only while one is awaited.
  effect(() => {
    if (!awaitingTab.value) return;
    const fresh = claudeTabs(src).find((f) => !before.has(f.id));
    if (!fresh) return;
    awaitingTab.value = false;
    to.value = [fresh.id];
    group.value = null;
  });
  let send: ((m: ComposeClientMsg) => void) | null = null;
  // The field's logic, once a lazy chunk has given it (it is only ever called from them).
  const core: ComposeCore = {
    c: undefined as unknown as Composer,
    src,
    get send() {
      return send;
    },
  };
  const blocked = computed<string | null>(() => {
    const logic = composeLogic.value;
    return logic ? logic.blocked(core) : 'The composer is loading';
  });
  const delivered = signal<ReadonlyMap<string, Delivery>>(new Map());
  const put = (key: string, d: Delivery): void => {
    delivered.value = new Map(delivered.peek()).set(key, d);
  };
  // One answer's `compose`, or why it can't go (its receipt, with no id).
  const post = (key: string, d: Delivery): void => {
    const tab = src.sessions.peek().find((f) => f.id === d.to);
    const why = !tab ? 'no_session' : !tab.alive ? 'ended' : src.watchOnly(d.to) ? 'watch_only' : !send || !ready.peek() ? null : '';
    if (why !== '') return put(key, { id: '', to: d.to, text: d.text, receipt: why ? { state: 'skipped', reason: why } : { state: 'skipped' } });
    const id = `cos-${newId()}`;
    put(key, { id, to: d.to, text: d.text });
    send!(composeMsg.compose(id, [d.to], d.text, true));
  };
  // A skipped answer that may pass goes again at its tab's next state change (never on a timer).
  effect(() => {
    const states = src.states.value;
    for (const [k, d] of delivered.peek()) if (d.again !== undefined && (states.get(d.to)?.state ?? '') !== d.again) post(k, d);
  });
  const setReceipt = (session: number, r: Receipt): void => {
    const s = sent.peek();
    if (!s) return;
    const receipts = new Map(s.receipts);
    receipts.set(session, r);
    sent.value = { ...s, receipts };
  };
  const c: Composer = {
    open, to, group, mode, text, confirming, sent, ready, blocked, startOpen, caret, awaitingTab, delivered,
    next: null,
    deliver(key, session, words) {
      const d = delivered.peek().get(key);
      if (d && !(d.receipt?.state === 'cancelled' || d.receipt?.state === 'skipped')) return false;
      post(key, { id: '', to: session, text: words });
      return true;
    },
    play(p) {
      const lead = claudeTabs(src)[0];
      to.value = p.to ? [...p.to] : lead ? [lead.id] : [];
      c.next = p.id ?? null;
      group.value = null;
      mode.value = p.mode;
      text.value = p.text;
      caret.value = p.caret;
      confirming.value = false;
      startOpen.value = false;
    },
    askFor(session, resume) {
      c.next = null;
      text.value = '';
      mode.value = 'ask';
      if (resume) {
        c.summon();
        c.newTab(resume);
      } else c.summon([session]);
    },
    newTab(spawn) {
      c.next = null;
      before = new Set(src.sessions.peek().map((f) => f.id));
      to.value = [];
      group.value = null;
      awaitingTab.value = true;
      startOpen.value = false;
      spawn();
    },
    summon(initial) {
      if (initial) {
        to.value = initial.slice(0, MAX_RECIPIENTS);
        group.value = null;
      } else if (to.peek().length === 0 && src.shown.peek() !== null && claudeTabs(src).some((f) => f.id === src.shown.peek())) {
        to.value = [src.shown.peek()!];
      }
      confirming.value = false;
      // The receipt row stays until the field is summoned again, or every receipt is final.
      const s = sent.peek();
      if (s && [...s.receipts.values()].every(isFinal)) sent.value = null;
      open.value = true;
    },
    close() {
      open.value = false;
      confirming.value = false;
      startOpen.value = false;
    },
    setMode(m) {
      composeLogic.peek()?.setMode(core, m);
    },
    add(session) {
      composeLogic.peek()?.add(core, session);
    },
    remove(session) {
      composeLogic.peek()?.remove(core, session);
    },
    groupOf: (g) => composeLogic.peek()?.groupOf(core, g) ?? [],
    pick(g) {
      composeLogic.peek()?.pick(core, g);
    },
    submit() {
      return composeLogic.peek()?.submit(core) ?? false;
    },
    cancelHeld(session) {
      const s = sent.peek();
      if (s && send) send(composeMsg.cancelHeld(s.id, session));
    },
    sendNow(session) {
      const s = sent.peek();
      if (s && send) send(composeMsg.sendHeld(s.id, session));
    },
    receipt(m) {
      for (const [k, d] of delivered.peek()) {
        if (d.id !== m.id || d.to !== m.session_id) continue;
        const again = m.state === 'skipped' && PASSES.includes(m.reason) ? (src.states.peek().get(d.to)?.state ?? '') : undefined;
        put(k, { id: d.id, to: d.to, text: d.text, receipt: m.reason ? { state: m.state, reason: m.reason } : { state: m.state }, ...(again !== undefined ? { again } : {}) });
      }
      if (sent.peek()?.id !== m.id) return; // an older message's: its row is gone
      setReceipt(m.session_id, m.reason ? { state: m.state, reason: m.reason } : { state: m.state });
    },
    connect(fn, features) {
      send = fn;
      ready.value = fn !== null && features.includes(FEATURE_COMPOSE);
    },
  };
  core.c = c;
  return c;
}

/** What the composer hands its field's logic: itself, its sources, and how to send (null: it can't). */
export interface ComposeCore {
  c: Composer;
  src: Sources;
  readonly send: ((m: ComposeClientMsg) => void) | null;
}

/** The field's logic (state/composeLogic.ts): called only from the lazy chunks that import it. */
export interface ComposeLogic {
  blocked(core: ComposeCore): string | null;
  setMode(core: ComposeCore, m: Mode): void;
  add(core: ComposeCore, session: number): void;
  remove(core: ComposeCore, session: number): void;
  groupOf(core: ComposeCore, g: Group): number[];
  pick(core: ComposeCore, g: Group): void;
  submit(core: ComposeCore): boolean;
}

/** The field's logic, once state/composeLogic.ts has been evaluated (a signal: `blocked` follows it). */
const composeLogic = signal<ComposeLogic | null>(null);
/** state/composeLogic.ts gives its logic here as it is evaluated. */
export const giveComposeLogic = (logic: ComposeLogic): void => {
  composeLogic.value = logic;
};
