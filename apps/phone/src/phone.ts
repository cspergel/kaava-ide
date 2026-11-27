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
import { signal, type ReadonlySignal } from '@preact/signals';
import { out, parseInMsg, type OutMsg, type Transport } from './bridge';
import { PhoneModel, type SessionId, type WorkspaceView } from './model';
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
];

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

  const onText = (text: string): void => {
    const m = parseInMsg(text);
    if (!m) return;
    model.take(m, now());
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
