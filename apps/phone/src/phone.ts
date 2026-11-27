// The phone app's one store and its channel glue: the bridge's messages into the model (model.ts),
// the model's view into signals the views read, and the read-only asks back (§2.9's subset). No
// timer of its own: a view is published once per message (the bridge already coalesces, PH3).
//
// - On a channel: `hello_phone`; on `welcome_phone`, the desktop's saved tabs (`load_state`, for
//   the chips), then `list` once they came, and the watches the PC lists in its features.
// - Peek: one session at a time, 2 frames a second (§2.5), only while its screen is shown and the
//   app is in the foreground; it stops when the screen closes or the app goes to the background.
// - The review: `review_open` while its view is shown, `review_close` when it closes. Read-only
//   here (Approve is Task 9).
// - The offline summary (CP12): the last workspace at Minimal level, kept so the app shows
//   something while the PC sleeps (summary.ts).
// - Start from phone (starts.ts): the PC's options asked for once the list is in (when it lists the
//   feature); a start or a Resume takes two taps, the button (`askStart`, `askResume`: the sheet
//   says exactly what will run) and the sheet's own (`confirm`: the one act, never retried, never
//   queued). The sheet then says the PC's answer, or that none came.
import { signal, type ReadonlySignal } from '@preact/signals';
import { out, parseInMsg, type OutMsg, type Transport } from './bridge';
import { PhoneModel, tabName, type SessionId, type WorkspaceView } from './model';
import { refusedWords, starts, type StartBinder } from './starts';
import { clock as desktopClock } from './shared';
import { saveSummary, summarize, type KeyValue } from './summary';

/** Peek's frames a second from a phone, by default (§2.5; the bridge caps it at 4). */
export const PHONE_PEEK_FPS = 2;

/** The features that turn each watch on (welcome's list, filtered to the subset by the bridge). */
const WATCHES: ReadonlyArray<[feature: string, msg: OutMsg]> = [
  ['signals', out.watchSignals()],
  ['review', out.watchReviews()],
  ['collisions', out.watchCollisions()],
  ['usage', out.watchUsage()],
  // Open in Claude: the sessions' Remote Control links.
  ['remote_link', starts.watchLinks()],
  // Start from phone: what the PC lets this phone start (answered again when the setting changes).
  ['phone_start', starts.options()],
];

/** Where a confirm sheet is. */
export type SheetStep = { step: 'confirm' } | { step: 'sending'; id: string } | { step: 'done'; words: string } | { step: 'refused'; words: string };

/** The confirm sheet: what will start, and where it is. */
export type Sheet =
  | { kind: 'start'; binder: StartBinder; profile: string | null; isolated: boolean; rev: number; at: SheetStep }
  | { kind: 'resume'; session: SessionId; tab: string; conversation: string; folder: string; rev: number; at: SheetStep };

export interface PageVisibility {
  hidden(): boolean;
  onChange(fn: () => void): () => void;
}

export interface PhoneDeps {
  now?: () => number;
  clock?: (at: number) => string;
  storage?: KeyValue | null;
  visibility?: PageVisibility;
}

export interface Phone {
  view: ReadonlySignal<WorkspaceView>;
  /** The session whose screen is open, or null: the workspace. */
  open: ReadonlySignal<SessionId | null>;
  /** The open review's raw body (checked by the review view's chunk), or null. */
  review: ReadonlySignal<{ session: SessionId; raw: Record<string, unknown> } | null>;
  /** The open Peek's latest frame (checked by the Peek view's chunk), or null. */
  peek: ReadonlySignal<{ session: SessionId; screen: unknown } | null>;
  /** Which session's review and Peek are open (null: none). */
  reviewing: ReadonlySignal<SessionId | null>;
  peeking: ReadonlySignal<SessionId | null>;
  model: PhoneModel;
  clock: (at: number) => string;
  /** A channel to the bridge (the real one is Task 6's): the views then show it live. */
  attach(t: Transport): void;
  openSession(id: SessionId): void;
  back(): void;
  showReview(id: SessionId): void;
  hideReview(): void;
  startPeek(id: SessionId): void;
  stopPeek(): void;
  /** Start from phone's confirm sheet (null: none open). */
  sheet: ReadonlySignal<Sheet | null>;
  /** Tap 1: the sheet for a new session in the PC's project `binder`. */
  askStart(binder: string): void;
  /** Tap 1: the sheet for a Resume of ended session `id`. */
  askResume(id: SessionId): void;
  /** The sheet's choices, before its confirm. */
  choose(c: { profile?: string | null; isolated?: boolean }): void;
  /** Tap 2: the sheet's own button. The one act, sent once. */
  confirm(): void;
  closeSheet(): void;
  /** The channel couldn't be opened (Task 6's link): "PC unreachable since". */
  unreachable(): void;
  /** Closes the channel (Unpair on the phone). */
  detach(): void;
  dispose(): void;
}

export function createPhone(deps: PhoneDeps = {}): Phone {
  const now = deps.now ?? Date.now;
  const clock = deps.clock ?? desktopClock;
  const model = new PhoneModel(clock);
  const view = signal<WorkspaceView>(model.view());
  const open = signal<SessionId | null>(null);
  const review = signal<Phone['review']['value']>(null);
  const peek = signal<Phone['peek']['value']>(null);
  const reviewing = signal<SessionId | null>(null);
  const peeking = signal<SessionId | null>(null);
  const sheet = signal<Sheet | null>(null);
  let acts = 0;
  let transport: Transport | null = null;
  let live = false;
  let stateAsked = false;
  /** The Peek the user has open, kept while the app is in the background (restarted when shown). */
  let wantPeek: SessionId | null = null;
  let savedSummary = '';

  const send = (m: OutMsg): void => {
    if (transport && live) transport.send(JSON.stringify(m));
  };

  const publish = (): void => {
    const v = model.view();
    view.value = v;
    review.value = model.review;
    peek.value = model.peekFrame;
    if (deps.storage && v.link.kind === 'live') {
      const text = JSON.stringify(summarize(v));
      if (text !== savedSummary) {
        savedSummary = text;
        saveSummary(deps.storage, text);
      }
    }
  };

  const syncPeek = (): void => {
    const target = wantPeek !== null && live && !(deps.visibility?.hidden() ?? false) ? wantPeek : null;
    if (model.peekOpen === target) return;
    if (model.peekOpen !== null) send(out.peekStop(model.peekOpen));
    model.peekOpen = target;
    model.peekFrame = null;
    peeking.value = target;
    if (target !== null) send(out.peekStart(target, PHONE_PEEK_FPS));
    publish();
  };

  const unwatch = deps.visibility?.onChange(syncPeek) ?? (() => {});

  /** The sheet's step, if one is open. */
  const step = (at: SheetStep): void => {
    const s = sheet.peek();
    if (s) sheet.value = { ...s, at };
  };

  /** The PC's answer to the act the sheet sent, in words. */
  const answered = (m: ReturnType<typeof parseInMsg>): void => {
    const s = sheet.peek();
    if (!m || !s || s.at.step !== 'sending') return;
    if (m.type === 'phone_started') {
      const chip = model.chipOf(m.session.session_id);
      const tab = chip === undefined ? 'it' : tabName(chip);
      step({ step: 'done', words: `${s.kind === 'resume' ? 'Resumed' : 'Started'} on the PC: ${tab}. Open in Claude shows on its screen once Claude prints its Remote Control link.` });
    } else if (m.type === 'start_refused' || (m.type === 'act_refused' && m.id === s.at.id)) {
      step({ step: 'refused', words: refusedWords(m, clock) });
    }
  };

  const onText = (text: string): void => {
    const m = parseInMsg(text);
    if (!m) return;
    model.take(m, now());
    answered(m);
    // Turned off on the PC: an unconfirmed sheet goes (nothing would be taken).
    if (m.type === 'start_options' && !m.on && sheet.peek()?.at.step === 'confirm') sheet.value = null;
    if (m.type === 'welcome_phone' && model.link.kind === 'live') {
      live = true;
      stateAsked = true;
      send(out.loadState());
    } else if (stateAsked && (m.type === 'state' || m.type === 'error')) {
      // The desktop's chips first, then the sessions (as main.ts orders them); then the watches.
      stateAsked = false;
      send(out.list());
      for (const [feature, msg] of WATCHES) if (model.features.includes(feature)) send(msg);
      if (reviewing.peek() !== null) send(out.reviewOpen(reviewing.peek()!));
      syncPeek();
    }
    publish();
  };

  const attach = (t: Transport): void => {
    transport?.close();
    transport = t;
    live = false;
    model.connecting();
    t.onMessage((text) => {
      if (transport === t) onText(text);
    });
    t.onClose(() => {
      if (transport !== t) return;
      transport = null;
      live = false;
      stateAsked = false;
      model.closed(now());
      peeking.value = null;
      // An act in flight: the PC may or may not have it. Said, never retried.
      if (sheet.peek()?.at.step === 'sending') step({ step: 'refused', words: 'No answer from the PC: check its tabs before trying again.' });
      publish();
    });
    t.send(JSON.stringify(out.hello()));
    publish();
  };

  const hideReview = (): void => {
    const id = reviewing.peek();
    if (id === null) return;
    send(out.reviewClose(id));
    reviewing.value = null;
    model.reviewOpen = null;
    model.review = null;
    publish();
  };

  const stopPeek = (): void => {
    wantPeek = null;
    syncPeek();
  };

  return {
    view, open, review, peek, reviewing, peeking, model, clock, attach,
    openSession: (id) => {
      open.value = id;
    },
    back: () => {
      hideReview();
      stopPeek();
      open.value = null;
    },
    showReview: (id) => {
      if (reviewing.peek() === id) return;
      hideReview();
      reviewing.value = id;
      model.reviewOpen = id;
      send(out.reviewOpen(id));
      publish();
    },
    hideReview,
    startPeek: (id) => {
      wantPeek = id;
      syncPeek();
    },
    stopPeek,
    sheet,
    askStart: (id) => {
      const binder = model.starts?.on ? model.starts.binders.find((b) => b.id === id) : undefined;
      if (!binder || !live) return;
      sheet.value = { kind: 'start', binder, profile: null, isolated: false, rev: model.optionsRev, at: { step: 'confirm' } };
    },
    askResume: (id) => {
      const s = view.peek().sessions.get(id);
      if (!s?.resume || !live) return;
      sheet.value = { kind: 'resume', session: id, tab: `${s.projectName} · ${s.tab}`, conversation: s.resume.conversation, folder: s.resume.folder, rev: s.rev ?? 0, at: { step: 'confirm' } };
    },
    choose: (c) => {
      const s = sheet.peek();
      if (s?.kind !== 'start' || s.at.step !== 'confirm') return;
      sheet.value = { ...s, ...(c.profile !== undefined ? { profile: c.profile } : {}), ...(c.isolated !== undefined ? { isolated: c.isolated && s.binder.isolate === true } : {}) };
    },
    confirm: () => {
      const s = sheet.peek();
      if (!s || s.at.step !== 'confirm' || !live) return;
      const id = `ps${++acts}`;
      send(s.kind === 'start' ? starts.start(id, s.rev, s.binder.id, s.profile, s.isolated) : starts.resume(id, s.rev, s.session));
      step({ step: 'sending', id });
    },
    closeSheet: () => {
      sheet.value = null;
    },
    unreachable: () => {
      if (transport) return;
      model.closed(now());
      publish();
    },
    detach: () => {
      const t = transport;
      transport = null;
      live = false;
      t?.close();
      model.closed(now());
      publish();
    },
    dispose: () => {
      unwatch();
      transport?.close();
      transport = null;
    },
  };
}

/** The page's visibility, as the browser tells it. */
export function documentVisibility(doc: Document): PageVisibility {
  return {
    hidden: () => doc.visibilityState === 'hidden',
    onChange: (fn) => {
      doc.addEventListener('visibilitychange', fn);
      return () => doc.removeEventListener('visibilitychange', fn);
    },
  };
}
