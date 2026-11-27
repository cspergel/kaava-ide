// The PWA's Noise against snow's own bytes (crates/kaava-ipc/fixtures/noise_vectors.json, made by
// crates/kaava-bridge/tests/noise_vectors.rs): given the same fixed keys, the phone's WebCrypto
// initiator writes snow's messages and frames byte for byte, reads the responder's, and agrees on
// the handshake hash and the SAS, for pairing (the typed code and the QR) and connecting, X25519
// and P-256. Then what the channel refuses: a changed byte, a replayed or reordered frame, a frame
// of no bucket, a wrong code.
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { CipherState, Initiator, MAX_CHUNK, Transport, bucket, generateKeyPair, header, importKeyPair, psk, sas, type Bytes, type Kind, type Mode, type Suite } from './noise';

type Frame = string | { len: number; sha256: string };
type Case = {
  protocol: string;
  header: string;
  mode: 'code' | 'qr' | 'connect';
  secret: string | null;
  psk: string | null;
  initiator: Record<'static' | 'static_public' | 'ephemeral' | 'ephemeral_public', string>;
  responder: Record<'static' | 'static_public' | 'ephemeral' | 'ephemeral_public', string>;
  messages: { from: 'initiator' | 'responder'; payload: string; bytes: string }[];
  handshake_hash: string;
  sas: string;
  transport: { from: 'initiator' | 'responder'; text: string | { long: number }; frames: Frame[] }[];
};
const file = JSON.parse(readFileSync(new URL('../../../../crates/kaava-ipc/fixtures/noise_vectors.json', import.meta.url), 'utf8')) as { cases: Case[] };

const unhex = (s: string): Bytes => Uint8Array.from(s.match(/../g) ?? [], (h) => parseInt(h, 16));
const hex = (b: Bytes): string => Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
const enc = new TextEncoder();
const long = (n: number): string => Array.from({ length: n }, (_, i) => String.fromCharCode(97 + (i % 26))).join('');
const text = (t: string | { long: number }): string => (typeof t === 'string' ? t : long(t.long));
const sha = async (b: Bytes): Promise<string> => hex(new Uint8Array(await crypto.subtle.digest('SHA-256', b)));

function shape(c: Case): { kind: Kind; suite: Suite; mode?: Mode } {
  const kind: Kind = c.protocol.includes('XXpsk3') ? 'pair' : 'connect';
  const suite: Suite = c.protocol.includes('P256') ? 'p256' : 'x25519';
  return { kind, suite, mode: c.mode === 'connect' ? undefined : c.mode };
}

async function initiator(c: Case): Promise<Initiator> {
  const { kind, suite, mode } = shape(c);
  const s = await importKeyPair(suite, unhex(c.initiator.static), unhex(c.initiator.static_public));
  const e = await importKeyPair(suite, unhex(c.initiator.ephemeral), unhex(c.initiator.ephemeral_public));
  const secret = c.mode === 'code' ? enc.encode(c.secret!) : c.mode === 'qr' ? unhex(c.secret!) : null;
  const key = secret && mode ? await psk(secret, mode) : undefined;
  if (key) expect(hex(key)).toBe(c.psk);
  return Initiator.create({ kind, suite, mode, s, e, psk: key, rs: kind === 'connect' ? unhex(c.responder.static_public) : undefined });
}

describe("the PWA's Noise is snow's, byte for byte", () => {
  it('holds six cases: pairing by code and by QR, and connecting, in X25519 and P-256', () => {
    expect(file.cases.map((c) => `${c.protocol} ${c.mode}`)).toEqual([
      'Noise_XXpsk3_25519_AESGCM_SHA256 code',
      'Noise_XXpsk3_25519_AESGCM_SHA256 qr',
      'Noise_IK_25519_AESGCM_SHA256 connect',
      'Noise_XXpsk3_P256_AESGCM_SHA256 code',
      'Noise_XXpsk3_P256_AESGCM_SHA256 qr',
      'Noise_IK_P256_AESGCM_SHA256 connect',
    ]);
  });

  for (const c of file.cases) {
    it(`${c.protocol} (${c.mode}): the same messages, hash, SAS and frames`, async () => {
      const { kind, suite, mode } = shape(c);
      expect(hex(header(kind, suite, mode))).toBe(c.header);
      const i = await initiator(c);
      for (const m of c.messages) {
        if (m.from === 'initiator') expect(hex(await i.writeMessage(unhex(m.payload)))).toBe(m.bytes);
        else expect(hex(await i.readMessage(unhex(m.bytes)))).toBe(m.payload);
      }
      expect(i.finished).toBe(true);
      expect(hex(i.handshakeHash)).toBe(c.handshake_hash);
      expect(await sas(i.handshakeHash)).toBe(c.sas);
      expect(hex(i.remoteStatic!)).toBe(c.responder.static_public);
      // The responder's side, for the frames given only by their hash: the same keys, swapped.
      const [send, recv] = await i.splitKeys();
      const phone = new Transport(await CipherState.from(send), await CipherState.from(recv));
      const pc = new Transport(await CipherState.from(recv), await CipherState.from(send));
      for (const m of c.transport) {
        const sealed = await (m.from === 'initiator' ? phone : pc).seal(enc.encode(text(m.text)));
        expect(sealed).toHaveLength(m.frames.length);
        for (const [n, f] of m.frames.entries()) {
          if (typeof f === 'string') expect(hex(sealed[n])).toBe(f);
          else expect([sealed[n].length, await sha(sealed[n])]).toEqual([f.len, f.sha256]);
        }
        if (m.from === 'responder') {
          let got: Bytes | null = null;
          for (const f of sealed) got = await phone.open(f);
          expect(new TextDecoder().decode(got!)).toBe(text(m.text));
        }
      }
    });
  }

  it('a wrong code fails the pairing at the PC: its third message no longer matches, and a changed second message fails at the phone', async () => {
    const c = file.cases[0];
    const i = await initiator(c);
    await i.writeMessage();
    const m2 = unhex(c.messages[1].bytes);
    m2[m2.length - 1] ^= 1;
    await expect(i.readMessage(m2)).rejects.toThrow();
    const { suite } = shape(c);
    const wrong = await Initiator.create({
      kind: 'pair',
      suite,
      mode: 'code',
      s: await importKeyPair(suite, unhex(c.initiator.static), unhex(c.initiator.static_public)),
      e: await importKeyPair(suite, unhex(c.initiator.ephemeral), unhex(c.initiator.ephemeral_public)),
      psk: await psk(enc.encode('ABCDEFGHJM'), 'code'),
    });
    expect(hex(await wrong.writeMessage())).toBe(c.messages[0].bytes); // message 1 has no PSK yet
    await wrong.readMessage(unhex(c.messages[1].bytes));
    expect(hex(await wrong.writeMessage(unhex(c.messages[2].payload)))).not.toBe(c.messages[2].bytes);
  });
});

describe('the transport refuses what it should', () => {
  async function pair(): Promise<[Transport, Transport]> {
    const k1 = crypto.getRandomValues(new Uint8Array(32));
    const k2 = crypto.getRandomValues(new Uint8Array(32));
    return [new Transport(await CipherState.from(k1), await CipherState.from(k2)), new Transport(await CipherState.from(k2), await CipherState.from(k1))];
  }

  it('pads each frame to a bucket and splits a long message', async () => {
    const [a, b] = await pair();
    for (const [len, size] of [[0, 256], [237, 256], [238, 1024], [MAX_CHUNK, 65535]]) {
      const f = await a.seal(new Uint8Array(len));
      expect(f.map((x) => x.length)).toEqual([size]);
      expect((await b.open(f[0]))!.length).toBe(len);
    }
    const big = await a.seal(new Uint8Array(MAX_CHUNK * 2 + 10).fill(7));
    expect(big.map((x) => x.length)).toEqual([65535, 65535, 256]);
    expect(await b.open(big[0])).toBeNull();
    expect(await b.open(big[1])).toBeNull();
    expect((await b.open(big[2]))!.length).toBe(MAX_CHUNK * 2 + 10);
    expect(bucket(1005 + 3)).toBe(1024);
  });

  it('refuses a replayed, reordered, changed or unbucketed frame', async () => {
    let [a, b] = await pair();
    const one = (await a.seal(enc.encode('one')))[0];
    const two = (await a.seal(enc.encode('two')))[0];
    await expect(b.open(two)).rejects.toThrow(); // reordered
    [a, b] = await pair();
    const x = (await a.seal(enc.encode('x')))[0];
    expect(await b.open(x)).not.toBeNull();
    await expect(b.open(x)).rejects.toThrow(); // replayed: a reused nonce
    const y = (await a.seal(enc.encode('y')))[0];
    y[30] ^= 1;
    await expect(b.open(y)).rejects.toThrow(); // a flipped bit
    await expect(b.open(new Uint8Array(300))).rejects.toThrow(); // no bucket
    void one;
  });

  it("a phone's key can't be exported (PH12), in both suites", async () => {
    for (const suite of ['x25519', 'p256'] as const) {
      const k = await generateKeyPair(suite);
      expect(k.privateKey.extractable).toBe(false);
      await expect(crypto.subtle.exportKey('pkcs8', k.privateKey)).rejects.toThrow();
      await expect(crypto.subtle.exportKey('jwk', k.privateKey)).rejects.toThrow();
      expect(k.publicKey.length).toBe(suite === 'x25519' ? 32 : 65);
    }
  });
});
