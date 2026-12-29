// The phone's channel over the bridge's WebSocket (the phone companion plan, §2.2, §2.3; Task 6):
// pairing (`pair`: Noise XXpsk3 with the QR's secret or the typed code, the SAS, then Pair on the
// PC) and each connection (`connect`: Noise IK with the kept key), giving the views a `Transport` of
// JSON text (bridge.ts). The socket is this origin's `/channel` only (the page's CSP allows nothing
// else). Every wait is bounded; anything that fails to open closes the channel, and nothing is
// retried here.
import type { Transport as TextTransport } from '../bridge';
import { Initiator, bestSuite, generateKeyPair, header, psk as derivePsk, sas as deriveSas, type Bytes, type Mode, type Suite, type Transport } from './noise';
import type { PairEnd } from './pairing';
import type { Pairing, PairingStore } from './store';

/** What the channel needs of a WebSocket (the browser's own, or a test's). */
export interface Socket {
  binaryType: string;
  onopen: (() => void) | null;
  onmessage: ((e: { data: unknown }) => void) | null;
  onclose: ((e?: { code?: number }) => void) | null;
  onerror: (() => void) | null;
  send(data: Bytes): void;
  close(): void;
}
export type OpenSocket = () => Socket;

/** The PC's two words as it closes the socket (crates/kaava-bridge/src/channel.rs): it doesn't have this
 *  phone; and this phone has connected again elsewhere (another page of it). */
export const NOT_PAIRED = 4403;
export const REPLACED = 4409;

/** How long a handshake's reply may take. */
export const HANDSHAKE_MS = 15_000;
/** How long the socket may take to open: iOS can leave one hanging, and the next opens at once. */
export const OPEN_MS = 8_000;
/** How long the phone waits for Pair on the PC (its 2 minutes, and a little). */
export const PAIR_WAIT_MS = 130_000;

/** This origin's channel: `wss://<host>/channel` (Tailscale Serve's https), `ws://` on a loopback page. */
export function channelUrl(loc: { protocol: string; host: string }): string {
  return `${loc.protocol === 'https:' ? 'wss' : 'ws'}://${loc.host}/channel`;
}

/** The browser's WebSocket to this origin's channel. */
export function browserSocket(loc: Location = location): OpenSocket {
  return () => new WebSocket(channelUrl(loc)) as unknown as Socket;
}

/** A socket's frames, in order, one at a time; null once it closed (or the wait ran out). */
class Frames {
  private queue: Bytes[] = [];
  private waiting: ((f: Bytes | null) => void) | null = null;
  closed = false;
  /** The code the socket closed with. */
  code = 0;
  constructor(private readonly ws: Socket) {
    ws.binaryType = 'arraybuffer';
    ws.onmessage = (e) => {
      if (!(e.data instanceof ArrayBuffer)) return;
      const f = new Uint8Array(e.data);
      if (this.waiting) {
        const w = this.waiting;
        this.waiting = null;
        w(f);
      } else this.queue.push(f);
    };
    ws.onclose = (e) => {
      this.code = e?.code ?? 0;
      this.end();
    };
    ws.onerror = () => this.end();
  }

  private end(): void {
    this.closed = true;
    const w = this.waiting;
    this.waiting = null;
    w?.(null);
  }

  next(ms: number): Promise<Bytes | null> {
    const f = this.queue.shift();
    if (f) return Promise.resolve(f);
    if (this.closed) return Promise.resolve(null);
    return new Promise((ok) => {
      const timer = setTimeout(() => {
        this.waiting = null;
        ok(null);
      }, ms);
      this.waiting = (got) => {
        clearTimeout(timer);
        ok(got);
      };
    });
  }
}

function opened(ws: Socket): Promise<boolean> {
  return new Promise((ok) => {
    const timer = setTimeout(() => ok(false), OPEN_MS);
    ws.onopen = () => {
      clearTimeout(timer);
      ok(true);
    };
    ws.onerror = ws.onclose = () => {
      clearTimeout(timer);
      ok(false);
    };
  });
}

const enc = new TextEncoder();
const dec = new TextDecoder();
const concat = (a: Bytes, b: Bytes): Bytes => {
  const out = new Uint8Array(a.length + b.length);
  out.set(a);
  out.set(b, a.length);
  return out;
};

/** One whole message from the channel, as JSON, or null (closed, timed out, or failed to open). */
async function message(frames: Frames, t: Transport, ms: number): Promise<Record<string, unknown> | null> {
  const end = Date.now() + ms;
  for (;;) {
    const f = await frames.next(Math.max(0, end - Date.now()));
    if (!f) return null;
    const m = await t.open(f).catch(() => undefined);
    if (m === undefined) return null;
    if (m === null) continue;
    try {
      const v: unknown = JSON.parse(dec.decode(m));
      return typeof v === 'object' && v !== null ? (v as Record<string, unknown>) : null;
    } catch {
      return null;
    }
  }
}

export type PairResult = { ok: true; pairing: Pairing } | { ok: false; reason: PairEnd | 'wrong_code' | 'unreachable' };

export interface PairOptions {
  mode: Mode;
  /** The QR's 16 bytes, or the typed code's ASCII (normalized). */
  secret: Bytes;
  /** The name the phone suggests (the PC may change it). */
  name: string;
  /** The suite to use (default: X25519 if this browser has it and keeps its keys, else P-256). */
  suite?: Suite;
  /** The handshake finished: show these six digits, which the PC shows too. */
  onSas: (sas: string) => void;
  store: PairingStore;
  now?: () => number;
}

/**
 * Pairs this phone: a new non-extractable key, the handshake, the SAS, then the PC's Pair. Kept
 * only once the PC said `paired`. The socket is closed whatever happens.
 */
export async function pair(open: OpenSocket, o: PairOptions): Promise<PairResult> {
  const suite = o.suite ?? (await bestSuite((k) => o.store.keeps(k)));
  const key = await generateKeyPair(suite);
  const hs = await Initiator.create({ kind: 'pair', suite, mode: o.mode, s: key, psk: await derivePsk(o.secret, o.mode) });
  const ws = open();
  const ready = opened(ws);
  try {
    if (!(await ready)) return { ok: false, reason: 'unreachable' };
    const f = new Frames(ws);
    ws.send(concat(header('pair', suite, o.mode), await hs.writeMessage()));
    const m2 = await f.next(HANDSHAKE_MS);
    // Closed at the first message: the code isn't (or no longer) one the PC has open.
    if (!m2) return { ok: false, reason: 'wrong_code' };
    try {
      await hs.readMessage(m2);
    } catch {
      return { ok: false, reason: 'failed' };
    }
    ws.send(await hs.writeMessage(enc.encode(JSON.stringify({ name: o.name }))));
    const t = await hs.transport();
    const wait = await message(f, t, HANDSHAKE_MS);
    // Closed at the third message: the PSK differed (a wrong code).
    if (!wait || wait.type !== 'pair_wait') return { ok: false, reason: 'wrong_code' };
    o.onSas(await deriveSas(hs.handshakeHash));
    const out = await message(f, t, PAIR_WAIT_MS);
    if (out?.type === 'paired' && typeof out.device_id === 'string' && hs.remoteStatic) {
      const pairing: Pairing = { v: 1, deviceId: out.device_id, suite, key, pcPublic: hs.remoteStatic, pcName: typeof out.pc_name === 'string' ? out.pc_name : '', pairedAt: (o.now ?? Date.now)() };
      // The PC has paired: a store that fails must not lose that (the caller holds it for this run).
      await o.store.save(pairing).catch(() => {});
      return { ok: true, pairing };
    }
    const reason = out?.type === 'pair_refused' && typeof out.reason === 'string' ? (out.reason as PairEnd) : 'failed';
    return { ok: false, reason };
  } finally {
    ws.close();
  }
}

export type Connected = { kind: 'open'; transport: TextTransport; /** It ended because another page of this phone took its place. */ replaced?: () => boolean } | { kind: 'refused' } | { kind: 'unreachable' };

/**
 * Connects as the paired device. `refused`: the PC said it no longer knows this phone (Revoke, or
 * Unpair all); the caller erases the pairing. A socket that only closed says nothing of the kind: the
 * network went, or the PC did.
 */
export async function connect(open: OpenSocket, p: Pairing): Promise<Connected> {
  const hs = await Initiator.create({ kind: 'connect', suite: p.suite, s: p.key, rs: p.pcPublic });
  const ws = open();
  const ready = opened(ws);
  if (!(await ready)) {
    ws.close();
    return { kind: 'unreachable' };
  }
  const f = new Frames(ws);
  ws.send(concat(header('connect', p.suite), await hs.writeMessage()));
  const m2 = await f.next(HANDSHAKE_MS);
  if (!m2) {
    ws.close();
    return f.code === NOT_PAIRED ? { kind: 'refused' } : { kind: 'unreachable' };
  }
  try {
    await hs.readMessage(m2);
  } catch {
    ws.close();
    return { kind: 'unreachable' };
  }
  return { kind: 'open', transport: textTransport(ws, f, await hs.transport()), replaced: () => f.code === REPLACED };
}

/** The views' channel over a finished handshake: JSON text in order both ways, closed once on any failure. */
function textTransport(ws: Socket, frames: Frames, t: Transport): TextTransport {
  let onMessage: (text: string) => void = () => {};
  let onClose: () => void = () => {};
  let done = false;
  const close = (): void => {
    if (done) return;
    done = true;
    ws.close();
    onClose();
  };
  // Sealing is async: one chain keeps the frames in order.
  let out: Promise<void> = Promise.resolve();
  void (async () => {
    for (;;) {
      const f = await frames.next(2 ** 31 - 1);
      if (!f || done) break;
      let m: Bytes | null;
      try {
        m = await t.open(f);
      } catch {
        break;
      }
      if (m) onMessage(dec.decode(m));
    }
    close();
  })();
  return {
    send: (text) => {
      out = out.then(async () => {
        if (done) return;
        try {
          for (const f of await t.seal(enc.encode(text))) ws.send(f);
        } catch {
          close();
        }
      });
    },
    onMessage: (fn) => {
      onMessage = fn;
    },
    onClose: (fn) => {
      onClose = fn;
    },
    close,
  };
}
