// Pairing on the phone (Task 6): the typed code and the QR's fragment read as the PC reads them
// (crates/kaava-ipc/fixtures/pair_codes.json), and the link's run: the QR's link pairs at once and
// leaves the address bar; a kept pairing connects; a refused handshake erases the pairing; an
// unreachable PC is tried again, boundedly, and only while the page is shown; Unpair erases.
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { createPhone } from '../phone';
import { FakeTransport } from '../fake';
import { connect, NOT_PAIRED, REPLACED, type Connected, type PairOptions, type PairResult, type Socket } from './link';
import { formatCode, normalizeCode, pairEndWords, parseFragment, suggestedName } from './pairing';
import { bestSuite, generateKeyPair, Initiator } from './noise';
import { createLink, RETRY_MS, type LinkDeps } from './run';
import { indexedDbStore, memoryStore, type Pairing } from './store';

const fixture = JSON.parse(readFileSync(new URL('../../../../crates/kaava-ipc/fixtures/pair_codes.json', import.meta.url), 'utf8')) as {
  codes: { typed: string; code: string | null }[];
  fragments: { hash: string; secret: string | null; hint: string | null }[];
};
const hex = (b: Uint8Array): string => Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');

describe('the typed code and the QR fragment', () => {
  it('reads every code as the PC does', () => {
    expect(fixture.codes.length).toBeGreaterThanOrEqual(10);
    for (const c of fixture.codes) expect([c.typed, normalizeCode(c.typed)]).toEqual([c.typed, c.code]);
    expect(formatCode('ABCDEFGHJK')).toBe('ABCDE-FGHJK');
  });

  it('reads the fragment strictly: v1, 16 bytes, base64url', () => {
    for (const f of fixture.fragments) {
      const p = parseFragment(f.hash);
      expect([f.hash, p ? hex(p.secret) : null, p?.hint ?? null]).toEqual([f.hash, f.secret, f.hint]);
    }
  });

  it('words every end, and suggests a plain name', () => {
    for (const r of ['expired', 'tries', 'cancelled', 'replaced', 'left', 'failed', 'wrong_code', 'unreachable'] as const) expect(pairEndWords(r).length).toBeGreaterThan(10);
    expect(suggestedName('Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148')).toBe('iPhone (app)');
    expect(suggestedName('Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.7 Mobile/15E148 Safari/604.1')).toBe('iPhone (Safari)');
    expect(suggestedName('Mozilla/5.0 (Linux; Android 15) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Mobile Safari/537.36')).toBe('Android (Chrome)');
  });
});

const PAIRING = { v: 1, deviceId: 'ph-1', suite: 'x25519', key: { publicKey: new Uint8Array(32), privateKey: {} as CryptoKey }, pcPublic: new Uint8Array(32), pcName: 'DESK', pairedAt: 1 } as Pairing;

function harness(o: { connect?: Connected[]; pair?: PairResult; hidden?: boolean; kept?: Pairing | null; hash?: string } = {}) {
  const store = memoryStore();
  store.value = o.kept === undefined ? PAIRING : o.kept;
  const phone = createPhone({ now: () => 1_000 });
  const timers: Array<{ fn: () => void; ms: number }> = [];
  const calls = { connect: 0, pair: [] as PairOptions[], cleared: 0 };
  let visible: (() => void) | null = null;
  let hidden = o.hidden ?? false;
  let hash = o.hash ?? '';
  const connects = [...(o.connect ?? [])];
  const deps: LinkDeps = {
    open: () => {
      throw new Error('no socket in this test');
    },
    store,
    fragment: {
      read: () => hash,
      clear: () => {
        hash = '';
        calls.cleared += 1;
      },
    },
    hidden: () => hidden,
    onVisible: (fn) => {
      visible = fn;
      return () => {};
    },
    schedule: (fn, ms) => {
      timers.push({ fn, ms });
      return () => {};
    },
    connect: async () => {
      calls.connect += 1;
      return connects.shift() ?? { kind: 'unreachable' };
    },
    pair: async (_open, p) => {
      calls.pair.push(p);
      p.onSas('482917');
      if (o.pair?.ok) await p.store.save(o.pair.pairing);
      return o.pair ?? { ok: false, reason: 'wrong_code' };
    },
  };
  const link = createLink(phone, deps);
  return {
    link, phone, store, timers, calls,
    show: () => {
      hidden = false;
      visible?.();
    },
    hide: () => {
      hidden = true;
    },
  };
}

describe('a browser that loses its keys (Safari on an iPhone)', () => {
  it('pairs with the kind of key it keeps', async () => {
    const kinds: string[] = [];
    const safari = async (k: { privateKey: CryptoKey }): Promise<boolean> => (kinds.push(k.privateKey.algorithm.name), k.privateKey.algorithm.name !== 'X25519');
    expect(await bestSuite(safari)).toBe('p256');
    expect(kinds).toEqual(['X25519']);
    expect(await bestSuite(async () => true)).toBe('x25519');
  });

  it('stays paired this run when the pairing reads back as nothing, until the PC refuses it', async () => {
    const h = harness({ kept: null, hash: '#pair=v1.pc3hxgTOHIqP9Rw3ZkwZ9A.ts', pair: { ok: true, pairing: PAIRING }, connect: [{ kind: 'unreachable' }, { kind: 'refused' }] });
    h.store.load = async () => null;
    await h.link.start();
    expect(h.calls.connect).toBe(1);
    expect(h.link.state.value).toEqual({ kind: 'paired', pcName: 'DESK' });
    h.timers[0].fn();
    await new Promise((r) => setTimeout(r));
    expect(h.link.state.value.kind).toBe('unpaired');
    h.show();
    await new Promise((r) => setTimeout(r));
    expect(h.calls.connect).toBe(2);
  });
});

describe('a connection that ends before the PC has answered', () => {
  /** Connects with a socket that opens, takes the first message, and closes with `code`. */
  async function ended(code: number | undefined): Promise<string> {
    const [phone, pc] = [await generateKeyPair('p256'), await generateKeyPair('p256')];
    await Initiator.create({ kind: 'connect', suite: 'p256', s: phone, rs: pc.publicKey });
    const ws: Socket = { binaryType: '', onopen: null, onmessage: null, onclose: null, onerror: null, send: () => queueMicrotask(() => ws.onclose?.(code === undefined ? undefined : { code })), close: () => {} };
    const r = connect(() => (setTimeout(() => ws.onopen?.()), ws), { ...PAIRING, suite: 'p256', key: phone, pcPublic: pc.publicKey });
    return (await r).kind;
  }

  it("is only the network's or the PC's going, unless the PC says it doesn't have this phone", async () => {
    expect(await ended(undefined)).toBe('unreachable');
    for (const code of [1000, 1006, 1011, REPLACED]) expect([code, await ended(code)]).toEqual([code, 'unreachable']);
    expect(await ended(NOT_PAIRED)).toBe('refused');
  });
});

describe('the kept pairing', () => {
  /** An IndexedDB with one row, that fails to open `bad` times. */
  function idb(row: unknown, bad: number): { factory: IDBFactory; row: () => unknown } {
    const later = (r: any, how: string): any => (queueMicrotask(() => r[how]?.()), r);
    const factory = {
      open: () => {
        if (bad > 0) return (bad -= 1), later({ error: new Error('lost') }, 'onerror');
        const db = {
          close: () => {},
          transaction: () => {
            const tx: any = { objectStore: () => ({ get: () => later({ result: row }, 'onsuccess'), delete: () => ((row = undefined), later({}, 'onsuccess')) }) };
            setTimeout(() => tx.oncomplete?.());
            return tx;
          },
        };
        return later({ result: db }, 'onsuccess');
      },
    };
    return { factory: factory as unknown as IDBFactory, row: () => row };
  }

  it('is read again when the browser loses its database for a moment; one that cannot be read is not none', async () => {
    const p = { ...PAIRING, key: await generateKeyPair('p256') };
    expect(await indexedDbStore(idb(p, 2).factory).load()).toEqual(p);
    await expect(indexedDbStore(idb(p, 99).factory).load()).rejects.toThrow();
    expect(await indexedDbStore(idb(undefined, 0).factory).load()).toBeNull();
  });

  it('says so when it cannot be erased', async () => {
    const kept = idb('it', 99);
    await expect(indexedDbStore(kept.factory).clear()).rejects.toThrow();
    const gone = idb('it', 1);
    await indexedDbStore(gone.factory).clear();
    expect([kept.row(), gone.row()]).toEqual(['it', undefined]);
  });
});

describe("the link's run", () => {
  it("the QR's link pairs at once with its secret, and leaves the address bar first", async () => {
    const h = harness({ kept: null, hash: '#pair=v1.pc3hxgTOHIqP9Rw3ZkwZ9A.ts', pair: { ok: true, pairing: PAIRING }, connect: [{ kind: 'open', transport: new FakeTransport() }] });
    await h.link.start();
    expect(h.calls.cleared).toBe(1);
    expect(h.calls.pair).toHaveLength(1);
    expect(h.calls.pair[0].mode).toBe('qr');
    expect(h.calls.connect).toBe(1);
    expect(h.link.state.value).toEqual({ kind: 'paired', pcName: 'DESK' });
    expect(h.phone.view.value.link.kind).toBe('connecting');
  });

  it('a fragment that is no pairing is cleared too, and pairs nothing', async () => {
    const h = harness({ kept: null, hash: '#pair=v1.short.ts' });
    await h.link.start();
    expect([h.calls.cleared, h.calls.pair.length]).toEqual([1, 0]);
    expect(h.link.state.value).toEqual({ kind: 'unpaired', words: null });
  });

  it('a wrong code says so and keeps nothing; the SAS shows while it waits', async () => {
    const h = harness({ kept: null });
    await h.link.start();
    const seen: unknown[] = [];
    const stop = h.link.state.subscribe((s) => seen.push(s));
    await h.link.pairWith('code', new TextEncoder().encode('ABCDEFGHJK'));
    stop();
    expect(seen).toContainEqual({ kind: 'pairing', sas: '482917' });
    expect(h.link.state.value).toEqual({ kind: 'unpaired', words: pairEndWords('wrong_code') });
    expect(h.store.value).toBeNull();
  });

  it('a handshake the PC refuses (Revoke) erases the pairing and shows the pairing screen', async () => {
    const h = harness({ connect: [{ kind: 'refused' }] });
    await h.link.start();
    expect(h.store.value).toBeNull();
    expect(h.link.state.value.kind).toBe('unpaired');
    expect(h.timers).toHaveLength(0);
  });

  it('an unreachable PC keeps the pairing and is tried again with growing, bounded waits, only while shown', async () => {
    const h = harness({ connect: [{ kind: 'unreachable' }, { kind: 'unreachable' }] });
    await h.link.start();
    expect(h.store.value).not.toBeNull();
    expect(h.phone.view.value.link.kind).toBe('unreachable');
    expect(h.timers.map((t) => t.ms)).toEqual([RETRY_MS[0]]);
    h.hide();
    h.timers[0].fn();
    await new Promise((r) => setTimeout(r, 0));
    expect(h.timers).toHaveLength(1); // hidden: no new timer
    const before = h.calls.connect;
    h.show();
    await new Promise((r) => setTimeout(r, 0));
    expect(h.calls.connect).toBe(before + 1);
    expect(Math.max(...RETRY_MS)).toBeLessThanOrEqual(30_000);
  });

  it('a live channel goes to the views, and its drop is tried again', async () => {
    const t = new FakeTransport();
    const h = harness({ connect: [{ kind: 'open', transport: t }] });
    await h.link.start();
    expect(t.sent[0]?.type).toBe('hello_phone');
    t.drop();
    expect(h.phone.view.value.link.kind).toBe('unreachable');
    expect(h.timers).toHaveLength(1);
  });

  it('Unpair on the phone erases the pairing and closes the channel', async () => {
    const t = new FakeTransport();
    const h = harness({ connect: [{ kind: 'open', transport: t }] });
    await h.link.start();
    await h.link.unpair();
    expect([h.store.value, t.closed, h.link.state.value.kind]).toEqual([null, true, 'unpaired']);
    expect(h.timers).toHaveLength(0);
  });

  it('an Unpair that could not erase it says so, changes nothing, and works again', async () => {
    const t = new FakeTransport();
    const h = harness({ connect: [{ kind: 'open', transport: t }] });
    await h.link.start();
    const clear = h.store.clear;
    h.store.clear = async () => {
      throw new Error('locked');
    };
    expect(await h.link.unpair()).toBe(false);
    expect([h.store.value, t.closed, h.link.state.value.kind]).toEqual([PAIRING, false, 'paired']);
    h.store.clear = clear;
    expect(await h.link.unpair()).toBe(true);
    expect([h.store.value, h.link.state.value.kind]).toEqual([null, 'unpaired']);
  });

  it('an Unpair while it connects is not undone by the connection', async () => {
    const t = new FakeTransport();
    const h = harness({ connect: [{ kind: 'open', transport: t }] });
    const going = h.link.start();
    while (h.calls.connect === 0) await Promise.resolve();
    expect(await h.link.unpair()).toBe(true);
    await going;
    expect([t.closed, h.link.state.value.kind, h.store.value]).toEqual([true, 'unpaired', null]);
  });

  it('a pairing that cannot be read now is the one already read, and never erased', async () => {
    const h = harness({ connect: [{ kind: 'unreachable' }, { kind: 'unreachable' }] });
    await h.link.start();
    h.store.load = async () => {
      throw new Error('lost');
    };
    h.timers[0].fn();
    await new Promise((r) => setTimeout(r));
    expect([h.calls.connect, h.link.state.value.kind]).toEqual([2, 'paired']);
    const first = harness();
    first.store.load = h.store.load;
    await first.link.start();
    expect(first.link.state.value).toMatchObject({ kind: 'unpaired', words: expect.stringContaining('open it again') });
    expect(first.store.value).toBe(PAIRING);
  });

  it('an old code opened again leaves a paired phone paired', async () => {
    const h = harness({ hash: '#pair=v1.pc3hxgTOHIqP9Rw3ZkwZ9A.ts', connect: [{ kind: 'open', transport: new FakeTransport() }] });
    await h.link.start();
    expect([h.calls.pair.length, h.calls.connect, h.link.state.value.kind]).toEqual([1, 1, 'paired']);
  });

  it('a page whose place another took does not take it back until it is shown again', async () => {
    const t = new FakeTransport();
    const h = harness({ connect: [{ kind: 'open', transport: t, replaced: () => true }] });
    await h.link.start();
    t.drop();
    expect(h.timers).toHaveLength(0);
    h.show();
    await new Promise((r) => setTimeout(r));
    expect(h.calls.connect).toBe(2);
  });
});
