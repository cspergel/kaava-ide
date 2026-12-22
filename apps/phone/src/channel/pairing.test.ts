// Pairing on the phone (Task 6): the typed code and the QR's fragment read as the PC reads them
// (crates/kaava-ipc/fixtures/pair_codes.json), and the link's run: the QR's link pairs at once and
// leaves the address bar; a kept pairing connects; a refused handshake erases the pairing; an
// unreachable PC is tried again, boundedly, and only while the page is shown; Unpair erases.
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { createPhone } from '../phone';
import { FakeTransport } from '../fake';
import type { Connected, PairOptions, PairResult } from './link';
import { formatCode, normalizeCode, pairEndWords, parseFragment, suggestedName } from './pairing';
import { bestSuite } from './noise';
import { createLink, RETRY_MS, type LinkDeps } from './run';
import { memoryStore, type Pairing } from './store';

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
  });
});
