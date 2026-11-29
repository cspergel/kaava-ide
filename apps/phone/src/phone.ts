// The phone app's one store and its channel glue: the bridge's messages into the model (model.ts),
// the model's view into signals the views read, and the asks back (§2.9's subset). A view is
// published once per message (the bridge already coalesces, PH3).
//
// - On a channel: `hello_phone`; on `welcome_phone`, the desktop's saved tabs (`load_state`, for
//   the chips), then `list` once they came, and the watches the PC lists in its features. With the
//   Build Map's feature, each project's plan by the folder a session there works in.
// - Peek: one session at a time, 2 frames a second (§2.5), only while its screen is shown and the
//   app is in the foreground; it stops when the screen closes or the app goes to the background.
// - The review: `review_open` while its view is shown, `review_close` when it closes.
// - The offline summary (CP12): the last workspace at Minimal level, kept so the app shows
//   something while the PC sleeps (summary.ts).
// - **The actions** (Task 9; actions.ts) and start from phone (starts.ts) share one confirm sheet:
//   every one takes two taps, the button (`ask…`: the sheet says exactly what will happen) and the
//   sheet's own (`confirm`: the one act, sent once). Each act carries what the sheet was opened on
//   (`based_on`): the review's `to_at` for Approve, the session's state revision for the rest. A
//   sheet whose session moved on before the second tap refuses it here, in the same words the PC
//   would use. Nothing that acts is queued: with no live channel nothing is sent; a channel that
//   drops with an act in flight says "Not sent", and nothing is ever retried (CP7).
// - **Keepalive** (§2.3): a ping every 25 s while the app is in the foreground; no answer within
//   10 s and the channel is taken as gone ("PC unreachable since"). None in the background.
// - **Drafts** stay on the phone, per session, in memory only (CP12 keeps no prompt in storage): a
//   draft survives a dropped channel and is never sent by a reconnect.
import { signal, type ReadonlySignal } from '@preact/signals';
import { acts, ANSWER_MS, actRefusedWords, approveRefusedWords, composeId, messageRefusal, messageWhen, noAnswerWords, notSentWords, offered } from './actions';
import { out, parseInMsg, type InMsg, type OutMsg, type Transport } from './bridge';
import { PhoneModel, tabName, type PhoneSession, type SessionId, type WorkspaceView } from './model';
import { refusedWords, starts, type StartBinder } from './starts';
import { clock as desktopClock, interruptRefusedWords } from './shared';
import { saveSummary, summarize, type KeyValue } from './summary';
import { pushOut, type PushOut, type PushState } from './alerts';

/** Peek's frames a second from a phone, by default (§2.5; the bridge caps it at 4). */
export const PHONE_PEEK_FPS = 2;
/** The keepalive (§2.3): a ping this often while shown, and how long its answer may take. */
export const PING_MS = 25_000;
export const PONG_MS = 10_000;

/** The features that turn each watch on (welcome's list, filtered to the subset by the bridge). */
const WATCHES: ReadonlyArray<[feature: string, msg: OutMsg]> = [
  ['signals', out.watchSignals()],
  ['review', out.watchReviews()],
  ['collisions', out.watchCollisions()],
  ['usage', out.watchUsage()],
  // Phone approvals: what a waiting session waits on ("Waiting: permission · Bash · `…`").
  ['spy', out.watchSpy()],
  // Open in Claude: the sessions' Remote Control links.
  ['remote_link', starts.watchLinks()],
  // Start from phone: what the PC lets this phone start (answered again when the setting changes).
  ['phone_start', starts.options()],
  // Web Push (Task 10): the PC's VAPID key and whether this phone's alerts are on. Nothing is asked of
  // the browser here: the permission only on the user's tap (ui/Alerts.tsx).
  ['phone_push', pushOut.state()],
];

/** Where a confirm sheet is. */
export type SheetStep = { step: 'confirm' } | { step: 'sending'; id: string } | { step: 'done'; words: string } | { step: 'refused'; words: string };

/** The confirm sheet: what will happen, and where it is. */
export type Sheet =
  | { kind: 'start'; binder: StartBinder; profile: string | null; isolated: boolean; rev: number; at: SheetStep }
  | { kind: 'resume'; session: SessionId; tab: string; conversation: string; folder: string; rev: number; at: SheetStep }
  /** Approve: `toAt` is the review's `window.to_at` the phone showed (the PC's `seen_to`). */
  | { kind: 'approve'; session: SessionId; tab: string; toAt: number; review: Record<string, unknown>; at: SheetStep }
  | { kind: 'interrupt'; session: SessionId; tab: string; rev: number; at: SheetStep }
  | { kind: 'hold'; session: SessionId; tab: string; on: boolean; rev: number; at: SheetStep }
  /** A message: the exact text, to one recipient, held; `when` says what Kaava will do with it. */
  | { kind: 'message'; session: SessionId; tab: string; text: string; when: string; rev: number; at: SheetStep }
  | { kind: 'cancel'; session: SessionId; tab: string; message: string; rev: number; at: SheetStep };

/** Start from phone's sheets. */
export type StartSheet = Extract<Sheet, { kind: 'start' | 'resume' }>;
/** The sheets of Task 9's actions (a session's own). */
export type ActionSheet = Extract<Sheet, { kind: 'approve' | 'interrupt' | 'hold' | 'message' | 'cancel' }>;
const isAction = (s: Sheet): s is ActionSheet => s.kind !== 'start' && s.kind !== 'resume';

export interface PageVisibility {
  hidden(): boolean;
  onChange(fn: () => void): () => void;
}

export interface PhoneDeps {
  now?: () => number;
  clock?: (at: number) => string;
  storage?: KeyValue | null;
  visibility?: PageVisibility;
  /** Runs `fn` once after `ms`; returns its cancel (tests give their own clock). */
  schedule?: (fn: () => void, ms: number) => () => void;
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
  /** A channel to the bridge: the views then show it live. */
  attach(t: Transport): void;
  openSession(id: SessionId): void;
  back(): void;
  showReview(id: SessionId): void;
  hideReview(): void;
  startPeek(id: SessionId): void;
  stopPeek(): void;
  /** The confirm sheet (null: none open). */
  sheet: ReadonlySignal<Sheet | null>;
  /** Tap 1: the sheet for a new session in the PC's project `binder`. */
  askStart(binder: string): void;
  /** Tap 1: the sheet for a Resume of ended session `id`. */
  askResume(id: SessionId): void;
  /** The start sheet's choices, before its confirm. */
  choose(c: { profile?: string | null; isolated?: boolean }): void;
  /** Tap 1 of each action: its sheet, on what the phone shows now. */
  askApprove(id: SessionId): void;
  askInterrupt(id: SessionId): void;
  askHold(id: SessionId, on: boolean): void;
  /** Tap 1 of a message: the sheet with session `id`'s draft, exactly as typed. */
  askMessage(id: SessionId): void;
  /** Tap 1 of Cancel: the message this phone sent `id` that waits there. */
  askCancel(id: SessionId): void;
  /** Whether the open sheet's session moved on since it opened (its confirm is then refused). */
  sheetStale(): boolean;
  /** Tap 2: the sheet's own button. The one act, sent once. */
  confirm(): void;
  closeSheet(): void;
  /** Each session's draft message (kept on the phone, never sent by itself). */
  drafts: ReadonlySignal<ReadonlyMap<SessionId, string>>;
  setDraft(id: SessionId, text: string): void;
  /** Web Push (Task 10): the PC's last `phone_push` on this channel (null: none yet, or no channel). */
  push: ReadonlySignal<PushState | null>;
  /** Sends one `phone_push` while the channel is live; false (nothing sent) otherwise. */
  sendPush(m: PushOut): boolean;
  /**
   * A tapped notification asks for session `id`: its screen opens once the PC has named it.
   * `claude`: a Needs you's tap that didn't hand off to Claude: its screen shows Open in Claude first.
   */
  openWhenKnown(id: SessionId, claude?: boolean): void;
  /** The session whose screen shows Open in Claude first and focused (a Needs you's tap), or null. */
  claudeFirst: ReadonlySignal<SessionId | null>;
  /** The channel couldn't be opened: "PC unreachable since". */
  unreachable(): void;
  /** Closes the channel (Unpair on the phone). */
  detach(): void;
  dispose(): void;
}

const defaultSchedule = (fn: () => void, ms: number): (() => void) => {
  const t = setTimeout(fn, ms);
  return () => clearTimeout(t);
};

export function createPhone(deps: PhoneDeps = {}): Phone {
  const now = deps.now ?? Date.now;
  const clock = deps.clock ?? desktopClock;
  const schedule = deps.schedule ?? defaultSchedule;
  const model = new PhoneModel(clock);
  const view = signal<WorkspaceView>(model.view());
  const open = signal<SessionId | null>(null);
  const review = signal<Phone['review']['value']>(null);
  const peek = signal<Phone['peek']['value']>(null);
  const reviewing = signal<SessionId | null>(null);
  const peeking = signal<SessionId | null>(null);
  const sheet = signal<Sheet | null>(null);
  const drafts = signal<ReadonlyMap<SessionId, string>>(new Map());
  const push = signal<PushState | null>(null);
  const claudeFirst = signal<SessionId | null>(null);
  /** A tapped notification's session, until the PC names it. */
  let wantOpen: SessionId | null = null;
  let acted = 0;
  let transport: Transport | null = null;
  let live = false;
  let stateAsked = false;
  /** The Peek the user has open, kept while the app is in the background (restarted when shown). */
  let wantPeek: SessionId | null = null;
  let savedSummary = '';
  /** The plans watched on this channel, by project. */
  const planWatched = new Map<string, string>();
  /** The act in flight's deadline, and the keepalive's timers. */
  let cancelAnswer: (() => void) | null = null;
  let cancelPing: (() => void) | null = null;
  let cancelPong: (() => void) | null = null;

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

  /** The Build Map's plans: one watch per project shown, by a session's folder there. */
  const syncPlans = (): void => {
    if (!live || stateAsked || !model.features.includes('plan')) return;
    const want = model.planFolders();
    for (const [k, path] of planWatched) {
      if (want.get(k) === path) continue;
      send(out.unwatchPlan(path));
      planWatched.delete(k);
    }
    for (const [k, path] of want) {
      if (planWatched.has(k)) continue;
      send(out.watchPlan(path));
      planWatched.set(k, path);
    }
  };

  // ---- The keepalive (§2.3) ----
  const stopPing = (): void => {
    cancelPing?.();
    cancelPong?.();
    cancelPing = cancelPong = null;
  };
  const armPing = (): void => {
    stopPing();
    if (!live || (deps.visibility?.hidden() ?? false)) return;
    cancelPing = schedule(() => {
      cancelPing = null;
      if (!live) return;
      send(out.ping());
      const t = transport;
      cancelPong = schedule(() => {
        cancelPong = null;
        // No word from the PC for 10 s after a ping: the channel is gone (asleep, offline).
        if (t && transport === t) {
          t.close();
          closed(t);
        }
      }, PONG_MS);
    }, PING_MS);
  };

  const onVisibility = (): void => {
    syncPeek();
    armPing();
  };
  const unwatch = deps.visibility?.onChange(onVisibility) ?? (() => {});

  /** The sheet's step, if one is open. */
  const step = (at: SheetStep): void => {
    const s = sheet.peek();
    if (!s) return;
    if (at.step !== 'sending') {
      cancelAnswer?.();
      cancelAnswer = null;
    }
    sheet.value = { ...s, at };
  };

  const sessionOf = (id: SessionId): PhoneSession | undefined => view.peek().sessions.get(id);

  /** The PC's answer to an action's act, in words (after the model took it, so `held` is current). */
  const answeredAction = (m: InMsg, s: ActionSheet, id: string): void => {
    if (m.type === 'act_refused') {
      if (m.id === id) step({ step: 'refused', words: actRefusedWords(s.tab, m.reason) });
      return;
    }
    if (m.type === 'error') {
      // The role's refusal comes as `error` (reduced by the bridge to a fixed reason).
      step({ step: 'refused', words: m.message.startsWith('not allowed for this role') ? 'Not allowed from the phone.' : 'The PC refused this.' });
      return;
    }
    switch (s.kind) {
      case 'approve':
        if (m.type === 'reviewed' && m.session_id === s.session) step({ step: 'done', words: `Approved at ${clock(m.at)}: Kaava's own mark. Nothing was committed, merged or pushed.` });
        else if (m.type === 'review_refused' && m.session_id === s.session) step({ step: 'refused', words: approveRefusedWords(s.tab, m.reason) });
        return;
      case 'interrupt':
        if (m.type === 'interrupted' && m.session_id === s.session) step({ step: 'done', words: `Esc typed into ${s.tab}: its turn stops.` });
        else if (m.type === 'interrupt_refused' && m.session_id === s.session) step({ step: 'refused', words: `Not typed. ${interruptRefusedWords(s.tab, m.reason)}` });
        return;
      case 'hold':
        if ((m.type === 'sessions' || m.type === 'spawned') && sessionOf(s.session)?.held === s.on) step({ step: 'done', words: s.on ? `${s.tab} is held: Kaava types nothing more to it until you Release it.` : `${s.tab} is released.` });
        return;
      case 'message':
      case 'cancel': {
        const want = s.kind === 'message' ? composeId(id) : s.message;
        if (m.type !== 'receipt' || m.id !== want || m.session_id !== s.session) return;
        if (s.kind === 'cancel') step(m.state === 'cancelled' ? { step: 'done', words: 'Cancelled: it won’t be typed.' } : { step: 'refused', words: 'Too late to cancel: its receipt says where it is.' });
        else step(m.state === 'skipped' ? { step: 'refused', words: 'The PC didn’t type it: its receipt says why.' } : { step: 'done', words: m.state === 'held' ? 'Waiting on the PC: its receipt shows on the session’s screen.' : 'Typed on the PC: its receipts show on the session’s screen.' });
        return;
      }
    }
  };

  /** The PC's answer to the act the sheet sent, in words. */
  const answered = (m: InMsg): void => {
    const s = sheet.peek();
    if (!s || s.at.step !== 'sending') return;
    if (isAction(s)) {
      answeredAction(m, s, s.at.id);
      return;
    }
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
    // Any word from the PC answers the keepalive.
    armPing();
    if (!m) return;
    model.take(m, now());
    if (m.type === 'phone_push') push.value = m;
    // Turned off on the PC: an unconfirmed start sheet goes (nothing would be taken).
    if (m.type === 'start_options' && !m.on && sheet.peek()?.at.step === 'confirm' && !isAction(sheet.peek()!)) sheet.value = null;
    if (m.type === 'welcome_phone' && model.link.kind === 'live') {
      live = true;
      stateAsked = true;
      send(out.loadState());
      armPing();
    } else if (stateAsked && (m.type === 'state' || m.type === 'error')) {
      // The desktop's chips first, then the sessions (as main.ts orders them); then the watches.
      stateAsked = false;
      send(out.list());
      for (const [feature, msg] of WATCHES) if (model.features.includes(feature)) send(msg);
      if (reviewing.peek() !== null) send(out.reviewOpen(reviewing.peek()!));
      syncPeek();
    }
    publish();
    if (wantOpen !== null && view.peek().sessions.has(wantOpen)) {
      open.value = wantOpen;
      wantOpen = null;
    }
    answered(m);
    if (m.type === 'sessions' || m.type === 'spawned' || m.type === 'phone_started' || m.type === 'exited') syncPlans();
  };

  /** Channel `t` ended (dropped, closed, or the keepalive found it gone). */
  const closed = (t: Transport): void => {
    if (transport !== t) return;
    transport = null;
    live = false;
    stateAsked = false;
    stopPing();
    planWatched.clear();
    push.value = null;
    model.closed(now());
    peeking.value = null;
    // An act in flight: the PC may or may not have it. Said, never retried.
    const s = sheet.peek();
    if (s?.at.step === 'sending') step({ step: 'refused', words: isAction(s) ? notSentWords(s.tab) : 'No answer from the PC: check its tabs before trying again.' });
    publish();
  };

  const attach = (t: Transport): void => {
    if (transport) {
      const old = transport;
      transport = null;
      old.close();
    }
    transport = t;
    live = false;
    planWatched.clear();
    model.forgetPlans();
    push.value = null;
    model.connecting();
    t.onMessage((text) => {
      if (transport === t) onText(text);
    });
    t.onClose(() => closed(t));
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

  /** Opens an action's sheet on live, current state only. */
  const ask = (s: ActionSheet): void => {
    if (!live) return;
    sheet.value = s;
  };

  /** Whether the open action sheet's session moved on since it was opened. */
  const sheetStale = (): boolean => {
    const s = sheet.peek();
    if (!s || !isAction(s)) return false;
    if (s.kind === 'approve') return model.reviewBasis()?.session !== s.session || model.reviewBasis()?.rev !== s.toAt;
    return (sessionOf(s.session)?.rev ?? -1) !== s.rev;
  };

  const actFor = (s: ActionSheet, id: string): OutMsg => {
    switch (s.kind) {
      case 'approve':
        return acts.approve(id, s.toAt, s.session);
      case 'interrupt':
        return acts.interrupt(id, s.rev, s.session);
      case 'hold':
        return acts.hold(id, s.rev, s.session, s.on);
      case 'message':
        return acts.compose(id, s.rev, s.session, s.text);
      case 'cancel':
        return acts.cancel(id, s.rev, s.session, s.message);
    }
  };

  return {
    view, open, review, peek, reviewing, peeking, model, clock, attach, sheet, drafts, sheetStale, push, claudeFirst,
    sendPush: (m) => {
      if (!transport || !live) return false;
      send(m);
      return true;
    },
    openWhenKnown: (id, claude = false) => {
      claudeFirst.value = claude ? id : null;
      if (view.peek().sessions.has(id)) {
        open.value = id;
        wantOpen = null;
      } else wantOpen = id;
    },
    openSession: (id) => {
      if (claudeFirst.peek() !== id) claudeFirst.value = null;
      open.value = id;
    },
    back: () => {
      hideReview();
      stopPeek();
      claudeFirst.value = null;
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
    askStart: (id) => {
      const binder = model.starts?.on ? model.starts.binders.find((b) => b.id === id) : undefined;
      if (!binder || !live) return;
      sheet.value = { kind: 'start', binder, profile: null, isolated: false, rev: model.optionsRev, at: { step: 'confirm' } };
    },
    askResume: (id) => {
      const s = sessionOf(id);
      if (!s?.resume || !live) return;
      sheet.value = { kind: 'resume', session: id, tab: `${s.projectName} · ${s.tab}`, conversation: s.resume.conversation, folder: s.resume.folder, rev: s.rev ?? 0, at: { step: 'confirm' } };
    },
    choose: (c) => {
      const s = sheet.peek();
      if (s?.kind !== 'start' || s.at.step !== 'confirm') return;
      sheet.value = { ...s, ...(c.profile !== undefined ? { profile: c.profile } : {}), ...(c.isolated !== undefined ? { isolated: c.isolated && s.binder.isolate === true } : {}) };
    },
    askApprove: (id) => {
      const basis = model.reviewBasis();
      const s = sessionOf(id);
      if (!s || !basis || basis.session !== id || !model.review || !model.features.includes('bridge_role')) return;
      ask({ kind: 'approve', session: id, tab: s.tab, toAt: basis.rev, review: model.review.raw, at: { step: 'confirm' } });
    },
    askInterrupt: (id) => {
      const s = sessionOf(id);
      if (!s || s.rev === undefined || !offered(s, model.features).interrupt) return;
      ask({ kind: 'interrupt', session: id, tab: s.tab, rev: s.rev, at: { step: 'confirm' } });
    },
    askHold: (id, on) => {
      const s = sessionOf(id);
      if (!s || s.rev === undefined || offered(s, model.features).hold !== (on ? 'on' : 'off')) return;
      ask({ kind: 'hold', session: id, tab: s.tab, on, rev: s.rev, at: { step: 'confirm' } });
    },
    askMessage: (id) => {
      const s = sessionOf(id);
      const text = drafts.peek().get(id) ?? '';
      if (!s || s.rev === undefined || offered(s, model.features).message?.ok !== true || messageRefusal(text) !== null) return;
      ask({ kind: 'message', session: id, tab: s.tab, text, when: messageWhen(s), rev: s.rev, at: { step: 'confirm' } });
    },
    askCancel: (id) => {
      const s = sessionOf(id);
      if (!s || s.rev === undefined || s.message?.state !== 'held' || !model.features.includes('compose')) return;
      ask({ kind: 'cancel', session: id, tab: s.tab, message: s.message.id, rev: s.rev, at: { step: 'confirm' } });
    },
    confirm: () => {
      const s = sheet.peek();
      if (!s || s.at.step !== 'confirm' || !live) return;
      const id = `${isAction(s) ? 'a' : 'ps'}${++acted}`;
      if (isAction(s)) {
        // Moved on since the sheet opened: refused here, as the PC would refuse it.
        if (sheetStale()) {
          step({ step: 'refused', words: s.kind === 'approve' ? approveRefusedWords(s.tab, 'stale') : actRefusedWords(s.tab, 'stale') });
          return;
        }
        send(actFor(s, id));
        // Hold has no reply of its own (`SessionInfo.held` carries it): the list, asked right
        // after it on the same connection, says whether it was taken.
        if (s.kind === 'hold') send(out.list());
        if (s.kind === 'message') {
          // Sent: the draft is the message now (a new one starts empty).
          const d = new Map(drafts.peek());
          d.delete(s.session);
          drafts.value = d;
        }
      } else {
        send(s.kind === 'start' ? starts.start(id, s.rev, s.binder.id, s.profile, s.isolated) : starts.resume(id, s.rev, s.session));
      }
      step({ step: 'sending', id });
      cancelAnswer = schedule(() => {
        cancelAnswer = null;
        const now_ = sheet.peek();
        if (now_?.at.step === 'sending' && now_.at.id === id) step({ step: 'refused', words: isAction(now_) ? noAnswerWords(now_.tab) : 'No answer from the PC: check its tabs before trying again.' });
      }, ANSWER_MS);
    },
    closeSheet: () => {
      cancelAnswer?.();
      cancelAnswer = null;
      sheet.value = null;
    },
    setDraft: (id, text) => {
      const d = new Map(drafts.peek());
      if (text === '') d.delete(id);
      else d.set(id, text);
      drafts.value = d;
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
      stopPing();
      t?.close();
      model.closed(now());
      publish();
    },
    dispose: () => {
      unwatch();
      stopPing();
      cancelAnswer?.();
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
