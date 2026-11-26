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
import { computed, effect, signal, type ReadonlySignal, type Signal } from '@preact/signals';
import { composeMsg, FEATURE_COMPOSE, MAX_RECIPIENTS, type ComposeClientMsg, type ReceiptMsg, type ReceiptReason, type ReceiptState } from '../compose';
import type { SessionFacts } from './store';
import type { SessionState, SessionView } from './status';

export type Mode = 'ask' | 'plan' | 'delegate' | 'review';
export const MODES: readonly Mode[] = ['ask', 'plan', 'delegate', 'review'];
export const MODE_LABEL: Record<Mode, string> = { ask: 'Ask', plan: 'Plan first', delegate: 'Delegate', review: 'Review' };

/** Each Mode's words, before and after the user's (MC4; the user's to change). */
export const TEMPLATES: Record<Mode, { before: string; after: string }> = {
  ask: { before: '', after: '' },
  plan: { before: 'Plan this first and wait for my go-ahead before editing: ', after: '' },
  delegate: { before: 'Split this into tasks and use subagents; keep `docs/BUILD-PLAN.md` current: ', after: '' },
  review: { before: 'Review ', after: " for correctness, security and tests; don't edit." },
};

/** `text` with Mode `from`'s template swapped for `to`'s (see the module notes). */
export function applyMode(text: string, from: Mode, to: Mode): string {
  const f = TEMPLATES[from];
  const t = TEMPLATES[to];
  const intact = text.startsWith(f.before) && text.endsWith(f.after) && text.length >= f.before.length + f.after.length;
  const words = intact ? text.slice(f.before.length, text.length - f.after.length) : text;
  return t.before + words + t.after;
}

/** The groups To: offers. */
export type Group = 'all' | 'idle' | 'working';
export const GROUP_LABEL: Record<Group, string> = { all: 'All Claude tabs', idle: 'All idle', working: 'All working' };

/** One recipient's receipt, as the receipt row shows it. */
export interface Receipt {
  state: ReceiptState;
  reason?: ReceiptReason;
}

/** The receipt row's words for a state and reason ("Held: working · sends when idle"). */
export function receiptWords(r: Receipt): string {
  const why: Record<ReceiptReason, string> = {
    not_claude: 'not a Claude tab', ended: 'ended', no_session: 'gone', not_linked: 'not linked to a conversation',
    starting: 'still starting', no_bracketed_paste: "can't take a paste", needs_you: 'needs you first', working: 'working',
    settling: 'changing state', draft: 'you have a draft there', typing: 'you were typing there', command_to_many: 'a command goes to one tab only',
    already_holding: 'another message waits for it', watch_only: 'Watch only', client_gone: 'the window closed',
    on_hold: 'on hold · Release on its tab', not_working: 'not working',
  };
  const reason = r.reason ? why[r.reason] : '';
  switch (r.state) {
    case 'sent': return 'Sent';
    case 'delivered': return 'Delivered';
    case 'started': return 'Started';
    case 'not_seen': return 'Sent · not seen in the transcript';
    case 'cancelled': return 'Cancelled';
    case 'held': return r.reason === 'working' ? 'Held: working · sends when idle' : `Held: ${reason} · sends when it can`;
    case 'skipped': return `Skipped: ${reason}`;
  }
}

/** A receipt that will not change again. */
export const isFinal = (r: Receipt): boolean => r.state === 'skipped' || r.state === 'cancelled' || r.state === 'started' || r.state === 'not_seen';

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
  sent: Signal<{ id: string; receipts: ReadonlyMap<number, Receipt> } | null>;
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
  /** Start (M1.4) is open over the field. */
  startOpen: Signal<boolean>;
  /** Where the field's caret goes after a Start chip filled it (null: where it is). */
  caret: Signal<number | null>;
  /** A new Claude tab was asked for this message and has not appeared yet (MC7). */
  awaitingTab: Signal<boolean>;
  /**
   * A Start chip (M1.4): the field takes its text (`caret`: where the user's words go) and Mode,
   * To the project's lead tab (the Claude tab with the lowest chip). Nothing is sent.
   */
  play(p: { mode: Mode; text: string; caret: number }): void;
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

interface Sources {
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
  return s.sessions.value.filter((f) => f.program === 'claude' && f.alive && !f.before && f.project === s.current.value).sort((a, b) => a.chip - b.chip);
}

/** The tabs of group `g`, by the status model's states. */
export function groupTabs(src: Sources, g: Group): number[] {
  const want: Partial<Record<Group, SessionState>> = { idle: 'idle', working: 'working' };
  return claudeTabs(src)
    .filter((f) => g === 'all' || src.states.value.get(f.id)?.state === want[g])
    .map((f) => f.id);
}

let counter = 0;
const newId = (): string => `m${Date.now().toString(36)}-${(counter++).toString(36)}`;

export function createComposer(src: Sources): Composer {
  const open = signal(false);
  const to = signal<readonly number[]>([]);
  const group = signal<Group | null>(null);
  const mode = signal<Mode>('ask');
  const text = signal('');
  const confirming = signal(false);
  const sent = signal<{ id: string; receipts: ReadonlyMap<number, Receipt> } | null>(null);
  const ready = signal(false);
  const startOpen = signal(false);
  const caret = signal<number | null>(null);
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
  const words = computed(() => applyMode(text.value, mode.value, 'ask').trim());
  const blocked = computed<string | null>(() => {
    if (!ready.value) return 'The supervisor can’t take messages';
    if (awaitingTab.value) return 'The new Claude tab is starting…';
    if (to.value.length === 0) return 'Pick who it goes to';
    if (words.value.length === 0) return 'Nothing to send yet';
    return null;
  });
  const setReceipt = (session: number, r: Receipt): void => {
    const s = sent.peek();
    if (!s) return;
    const receipts = new Map(s.receipts);
    receipts.set(session, r);
    sent.value = { id: s.id, receipts };
  };
  const c: Composer = {
    open, to, group, mode, text, confirming, sent, ready, blocked, startOpen, caret, awaitingTab,
    play(p) {
      const lead = claudeTabs(src)[0];
      to.value = lead ? [lead.id] : [];
      group.value = null;
      mode.value = p.mode;
      text.value = p.text;
      caret.value = p.caret;
      confirming.value = false;
      startOpen.value = false;
    },
    askFor(session, resume) {
      text.value = '';
      mode.value = 'ask';
      if (resume) {
        c.summon();
        c.newTab(resume);
      } else c.summon([session]);
    },
    newTab(spawn) {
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
      text.value = applyMode(text.peek(), mode.peek(), m);
      mode.value = m;
    },
    add(session) {
      if (to.peek().includes(session) || to.peek().length >= MAX_RECIPIENTS) return;
      if (!claudeTabs(src).some((f) => f.id === session)) return; // only Claude tabs, never a shell
      to.value = [...to.peek(), session];
      group.value = null;
      confirming.value = false;
    },
    remove(session) {
      to.value = to.peek().filter((s) => s !== session);
      group.value = null;
      confirming.value = false;
    },
    groupOf: (g) => groupTabs(src, g),
    pick(g) {
      to.value = groupTabs(src, g);
      group.value = g;
      confirming.value = false;
    },
    submit() {
      if (blocked.peek() !== null || !send) return false;
      const recipients = to.peek();
      if (recipients.length > 1 && group.peek() === null && !confirming.peek()) {
        confirming.value = true;
        return false;
      }
      confirming.value = false;
      const id = newId();
      const receipts = new Map<number, Receipt>();
      const typed: number[] = [];
      for (const r of recipients) {
        if (src.watchOnly(r)) receipts.set(r, { state: 'skipped', reason: 'watch_only' });
        else typed.push(r);
      }
      sent.value = { id, receipts };
      if (typed.length > 0) send(composeMsg.compose(id, typed, text.peek(), true));
      text.value = applyMode('', 'ask', mode.peek());
      return true;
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
      if (sent.peek()?.id !== m.id) return; // an older message's: its row is gone
      setReceipt(m.session_id, m.reason ? { state: m.state, reason: m.reason } : { state: m.state });
    },
    connect(fn, features) {
      send = fn;
      ready.value = fn !== null && features.includes(FEATURE_COMPOSE);
    },
  };
  return c;
}
