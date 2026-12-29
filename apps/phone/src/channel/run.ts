// The phone's channel, run (the phone companion plan, §2.2, §2.10; Task 6): pairs when there is no
// pairing (from the QR's URL fragment, a QR scanned in the app, or the typed code), connects with
// the kept key when there is, and hands each live channel to the views (`phone.attach`). A
// PC that says it no longer knows this phone (Revoke, Unpair all) is the one thing that erases the
// pairing and brings the pairing screen back, but for Unpair here. Reconnects only while the page is
// shown, at most once per `RETRY_MS[n]`, and never retries an action (that is the views' rule, CP7).
import type { Phone } from '../phone';
import { connect as linkConnect, pair as linkPair, type OpenSocket } from './link';
import type { Bytes, Mode, Suite } from './noise';
import { pairEndWords, parseFragment, suggestedName } from './pairing';
import type { Pairing, PairingStore } from './store';

export type LinkState =
  | { kind: 'loading' }
  /** No pairing: the pairing screen. `words`: why the last try didn't pair, or why the pairing went. */
  | { kind: 'unpaired'; words: string | null }
  | { kind: 'pairing'; sas: string | null }
  | { kind: 'paired'; pcName: string };

/** The waits between reconnects while shown (then the last, again). */
export const RETRY_MS = [1_000, 3_000, 10_000, 30_000];

/** A value that tells who listens, at once and at each change. */
export interface State<T> {
  readonly value: T;
  peek(): T;
  subscribe(fn: (v: T) => void): () => void;
}
function keep<T>(now: T): State<T> & { value: T } {
  const heard = new Set<(v: T) => void>();
  return {
    get value() {
      return now;
    },
    set value(v) {
      now = v;
      for (const f of heard) f(v);
    },
    peek: () => now,
    subscribe: (f) => {
      heard.add(f);
      f(now);
      return () => heard.delete(f);
    },
  };
}

export interface LinkDeps {
  open: OpenSocket;
  store: PairingStore;
  /** The page's URL fragment, read once at start and then cleared (it holds the QR's secret). */
  fragment?: { read(): string; clear(): void };
  userAgent?: string;
  hidden?: () => boolean;
  onVisible?: (fn: () => void) => () => void;
  /** The suite to pair with (default: X25519 where the browser has it). */
  suite?: Suite;
  schedule?: (fn: () => void, ms: number) => () => void;
  /** The link's two calls (tests give their own). */
  pair?: typeof linkPair;
  connect?: typeof linkConnect;
}

export interface Link {
  state: State<LinkState>;
  start(): Promise<void>;
  /** Pairs with the QR's secret or the typed code (already normalized, as ASCII). */
  pairWith(mode: Mode, secret: Bytes): Promise<void>;
  /** Pairs from a scanned or opened URL; false if it holds no pairing fragment. */
  pairWithUrl(url: string): Promise<boolean>;
  /** Unpair on the phone: erases the key and the PC's. False: they could not be erased, and nothing has changed. */
  unpair(): Promise<boolean>;
  dispose(): void;
}

export function createLink(phone: Phone, deps: LinkDeps): Link {
  const state = keep<LinkState>({ kind: 'loading' });
  const schedule = deps.schedule ?? ((fn, ms) => {
    const t = setTimeout(fn, ms);
    return () => clearTimeout(t);
  });
  let retries = 0;
  let cancelRetry: (() => void) | null = null;
  let disposed = false;
  let connecting = false;
  let live = false;
  /** Another page of this phone is connected in this one's place: it waits until it is shown again. */
  let aside = false;
  /** This run's pairing: used if the browser didn't keep it, or can't read it now, so pairing never just asks again. */
  let held: Pairing | null = null;

  const reconnectLater = (): void => {
    if (disposed || cancelRetry || state.peek().kind !== 'paired') return;
    if (deps.hidden?.()) return; // shown again: onVisible reconnects
    const ms = RETRY_MS[Math.min(retries, RETRY_MS.length - 1)];
    retries += 1;
    cancelRetry = schedule(() => {
      cancelRetry = null;
      void connectNow();
    }, ms);
  };

  const connectNow = async (): Promise<void> => {
    if (connecting || live || disposed) return;
    connecting = true;
    let unread = false;
    const p =
      (await deps.store.load().catch(() => {
        unread = true;
        return null;
      })) ?? held;
    if (!p || disposed) {
      connecting = false;
      if (!disposed) state.value = { kind: 'unpaired', words: unread ? "This phone couldn't read its pairing. Close Kaava and open it again." : null };
      return;
    }
    held = p;
    aside = false;
    state.value = { kind: 'paired', pcName: p.pcName };
    const r = await (deps.connect ?? linkConnect)(deps.open, p).finally(() => {
      connecting = false;
    });
    if (disposed) {
      if (r.kind === 'open') r.transport.close();
      return;
    }
    if (held !== p) {
      // Unpaired (or paired anew) while it was connecting: this one is not to be used.
      if (r.kind === 'open') r.transport.close();
      if (held) await connectNow();
      return;
    }
    if (r.kind === 'refused') {
      held = null;
      // One that stays is only refused again.
      await deps.store.clear().catch(() => {});
      phone.unreachable();
      state.value = { kind: 'unpaired', words: 'The PC no longer knows this phone (it was unpaired there). Pair it again.' };
      return;
    }
    if (r.kind === 'unreachable') {
      phone.unreachable();
      reconnectLater();
      return;
    }
    retries = 0;
    live = true;
    // The views' close, then this link's: a channel has one close handler, so it is shared here.
    const t = r.transport;
    let viewsClose: () => void = () => {};
    t.onClose(() => {
      live = false;
      aside = r.replaced?.() === true;
      viewsClose();
      if (!aside) reconnectLater();
    });
    phone.attach({ send: (x) => t.send(x), onMessage: (fn) => t.onMessage(fn), onClose: (fn) => (viewsClose = fn), close: () => t.close() });
  };

  const pairWith = async (mode: Mode, secret: Bytes): Promise<void> => {
    if (state.peek().kind === 'pairing') return;
    state.value = { kind: 'pairing', sas: null };
    const r = await (deps.pair ?? linkPair)(deps.open, {
      mode,
      secret,
      suite: deps.suite,
      name: suggestedName(deps.userAgent ?? ''),
      store: deps.store,
      onSas: (sas) => {
        state.value = { kind: 'pairing', sas };
      },
    });
    secret.fill(0);
    if (!r.ok) {
      state.value = { kind: 'unpaired', words: pairEndWords(r.reason) };
      return;
    }
    held = r.pairing;
    state.value = { kind: 'paired', pcName: r.pairing.pcName };
    await connectNow();
  };

  const offVisible = deps.onVisible?.(() => {
    if (!deps.hidden?.() && state.peek().kind === 'paired' && !live) {
      cancelRetry?.();
      cancelRetry = null;
      void connectNow();
    }
  });

  return {
    state,
    start: async () => {
      const hash = deps.fragment?.read() ?? '';
      // The secret leaves the address bar (and the history) at once, whatever happens next.
      if (hash) deps.fragment?.clear();
      const fromQr = parseFragment(hash);
      if (fromQr) {
        await pairWith('qr', fromQr.secret);
        // An old link opened again: this phone may be paired already.
        const s = state.peek();
        if (s.kind === 'unpaired' && (await deps.store.load().catch(() => null))) await connectNow();
        return;
      }
      await connectNow();
    },
    pairWith,
    pairWithUrl: async (url) => {
      let hash = '';
      try {
        hash = new URL(url).hash;
      } catch {
        return false;
      }
      const p = parseFragment(hash);
      if (!p) return false;
      await pairWith('qr', p.secret);
      return true;
    },
    unpair: async () => {
      try {
        await deps.store.clear();
      } catch {
        return false;
      }
      cancelRetry?.();
      cancelRetry = null;
      held = null;
      // First, or the channel's end would be tried again.
      state.value = { kind: 'unpaired', words: null };
      phone.detach();
      live = false;
      return true;
    },
    dispose: () => {
      disposed = true;
      cancelRetry?.();
      offVisible?.();
    },
  };
}
