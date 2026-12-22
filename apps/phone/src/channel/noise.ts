// The phone's side of the channel's Noise (the phone companion plan, CP4, §2.2, §2.3; Task 6), over
// the browser's own WebCrypto: X25519 (or P-256, Task 0's fallback for a browser without it),
// AES-256-GCM, SHA-256 and HMAC. No crypto library of its own: this file is only Noise's state
// machine (rev. 34) for the phone's one role, the initiator, of two patterns:
//
// - `Noise_XXpsk3_<suite>_AESGCM_SHA256` to pair, the PSK from HKDF-SHA-256 of the QR's secret or
//   the typed code (`psk`);
// - `Noise_IK_<suite>_AESGCM_SHA256` for each connection (the phone knows the PC's key).
//
// The framing is the bridge's (crates/kaava-bridge/src/noise.rs): the first frame is a 4-byte header
// (version, kind, suite, mode), which is also in the prologue, then Noise's first message; each
// transport frame is `[flags, length (u16 BE), data, zero padding]` sealed to one of `BUCKETS`.
// Nonces are Noise's counters: a frame that doesn't open under the next one is an error, and the
// connection closes. Held to snow's own bytes by crates/kaava-ipc/fixtures/noise_vectors.json
// (noise.test.ts).
export type Suite = 'x25519' | 'p256';
export type Mode = 'qr' | 'code';
export type Kind = 'pair' | 'connect';
/** Bytes in an ArrayBuffer (what WebCrypto takes). */
export type Bytes = Uint8Array<ArrayBuffer>;

const enc = new TextEncoder();
const subtle = (): SubtleCrypto => globalThis.crypto.subtle;
const bytes = (b: ArrayBuffer): Bytes => new Uint8Array(b);
const concat = (...parts: Bytes[]): Bytes => {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
};

export const VERSION = 1;
export const PROLOGUE = enc.encode('kaava-channel-v1');
export const BUCKETS = [256, 1024, 4096, 16384, 65535] as const;
export const TAG = 16;
export const MAX_NOISE = 65535;
const INNER = 3;
export const MAX_CHUNK = MAX_NOISE - TAG - INNER;
export const MAX_MESSAGE = 2 << 20;

/** The first frame's header: version, kind, suite, mode. */
export function header(kind: Kind, suite: Suite, mode?: Mode): Bytes {
  return Uint8Array.of(VERSION, kind === 'pair' ? 1 : 2, suite === 'x25519' ? 1 : 2, kind === 'pair' ? (mode === 'qr' ? 1 : 2) : 0);
}

export function protocolName(kind: Kind, suite: Suite): string {
  return `Noise_${kind === 'pair' ? 'XXpsk3' : 'IK'}_${suite === 'x25519' ? '25519' : 'P256'}_AESGCM_SHA256`;
}

/** A static or ephemeral key pair: the private key a CryptoKey (non-extractable unless a test imported it). */
export interface KeyPair {
  publicKey: Bytes;
  privateKey: CryptoKey;
}

const algorithm = (suite: Suite): EcKeyGenParams | Algorithm => (suite === 'x25519' ? { name: 'X25519' } : { name: 'ECDH', namedCurve: 'P-256' });
export const publicLength = (suite: Suite): number => (suite === 'x25519' ? 32 : 65);

/** A new key pair whose private key can't be exported (PH12). */
export async function generateKeyPair(suite: Suite): Promise<KeyPair> {
  const k = (await subtle().generateKey(algorithm(suite), false, ['deriveBits'])) as CryptoKeyPair;
  return { publicKey: bytes(await subtle().exportKey('raw', k.publicKey)), privateKey: k.privateKey };
}

const b64url = (b: Bytes): string => btoa(String.fromCharCode(...b)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');

/** A key pair from its raw bytes: the interop vectors only (fixed keys). */
export async function importKeyPair(suite: Suite, privateKey: Bytes, publicKey: Bytes): Promise<KeyPair> {
  const jwk: JsonWebKey =
    suite === 'x25519'
      ? { kty: 'OKP', crv: 'X25519', d: b64url(privateKey), x: b64url(publicKey) }
      : { kty: 'EC', crv: 'P-256', d: b64url(privateKey), x: b64url(publicKey.slice(1, 33)), y: b64url(publicKey.slice(33, 65)) };
  const priv = await subtle().importKey('jwk', jwk, algorithm(suite), false, ['deriveBits']);
  return { publicKey, privateKey: priv };
}

async function dh(suite: Suite, mine: CryptoKey, theirs: Bytes): Promise<Bytes> {
  if (theirs.length !== publicLength(suite)) throw new Error('a public key of the wrong length');
  const pub = await subtle().importKey('raw', theirs, algorithm(suite), true, []);
  return bytes(await subtle().deriveBits({ name: suite === 'x25519' ? 'X25519' : 'ECDH', public: pub } as EcdhKeyDeriveParams, mine, 256));
}

const sha256 = async (data: Bytes): Promise<Bytes> => bytes(await subtle().digest('SHA-256', data));

async function hmac(key: Bytes, data: Bytes): Promise<Bytes> {
  const k = await subtle().importKey('raw', key, { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  return bytes(await subtle().sign('HMAC', k, data));
}

/** Noise's HKDF (§4.3): two or three outputs of 32 bytes. */
async function hkdf(ck: Bytes, ikm: Bytes, n: 2 | 3): Promise<Bytes[]> {
  const temp = await hmac(ck, ikm);
  const o1 = await hmac(temp, Uint8Array.of(1));
  const o2 = await hmac(temp, concat(o1, Uint8Array.of(2)));
  if (n === 2) return [o1, o2];
  return [o1, o2, await hmac(temp, concat(o2, Uint8Array.of(3)))];
}

/** RFC 5869's HKDF-SHA-256, as the bridge's `hkdf` crate computes it. */
async function rfcHkdf(ikm: Bytes, salt: Bytes, info: Bytes, length: number): Promise<Bytes> {
  const k = await subtle().importKey('raw', ikm, 'HKDF', false, ['deriveBits']);
  return bytes(await subtle().deriveBits({ name: 'HKDF', hash: 'SHA-256', salt, info }, k, length * 8));
}

/** The pairing PSK: HKDF-SHA-256 (salt `kaava-pair-v1`) of the QR's secret or the typed code's ASCII. */
export function psk(secret: Bytes, mode: Mode): Promise<Bytes> {
  return rfcHkdf(secret, enc.encode('kaava-pair-v1'), enc.encode(mode === 'qr' ? 'psk:qr' : 'psk:code'), 32);
}

/** The six digits both screens show: HKDF-SHA-256 of the handshake hash (`kaava-sas-v1`), mod a million. */
export async function sas(handshakeHash: Bytes): Promise<string> {
  const b = await rfcHkdf(handshakeHash, new Uint8Array(0), enc.encode('kaava-sas-v1'), 4);
  const n = ((b[0] << 24) >>> 0) + (b[1] << 16) + (b[2] << 8) + b[3];
  return String(n % 1_000_000).padStart(6, '0');
}

/** One direction's key and nonce (§5.1). The nonce never repeats: it only counts up, and stops before 2^53. */
export class CipherState {
  private n = 0;
  private constructor(private readonly k: CryptoKey) {}

  static async from(raw: Bytes): Promise<CipherState> {
    return new CipherState(await subtle().importKey('raw', raw, 'AES-GCM', false, ['encrypt', 'decrypt']));
  }

  get nonce(): number {
    return this.n;
  }

  private iv(): Bytes {
    if (this.n >= Number.MAX_SAFE_INTEGER) throw new Error('nonces used up');
    const iv = new Uint8Array(12);
    new DataView(iv.buffer).setBigUint64(4, BigInt(this.n));
    return iv;
  }

  async encrypt(ad: Bytes, plain: Bytes): Promise<Bytes> {
    const out = bytes(await subtle().encrypt({ name: 'AES-GCM', iv: this.iv(), additionalData: ad, tagLength: 128 }, this.k, plain));
    this.n += 1;
    return out;
  }

  async decrypt(ad: Bytes, cipher: Bytes): Promise<Bytes> {
    const out = bytes(await subtle().decrypt({ name: 'AES-GCM', iv: this.iv(), additionalData: ad, tagLength: 128 }, this.k, cipher));
    this.n += 1;
    return out;
  }
}

const PATTERNS: Record<Kind, string[][]> = {
  pair: [['e'], ['e', 'ee', 's', 'es'], ['s', 'se', 'psk']],
  connect: [['e', 'es', 's', 'ss'], ['e', 'ee', 'se']],
};

export interface InitiatorOptions {
  kind: Kind;
  suite: Suite;
  mode?: Mode;
  /** The phone's static key. */
  s: KeyPair;
  /** The PC's static key (connect). */
  rs?: Bytes;
  /** The pairing PSK. */
  psk?: Bytes;
  /** A fixed ephemeral key: the interop vectors only. */
  e?: KeyPair;
}

/** The phone's handshake (§5.3, initiator only). */
export class Initiator {
  private h = new Uint8Array(32);
  private ck = new Uint8Array(32);
  private k: CipherState | null = null;
  private e: KeyPair | null = null;
  private re: Bytes | null = null;
  private rs: Bytes | null;
  private step = 0;
  private constructor(private readonly o: InitiatorOptions) {
    this.rs = o.rs ?? null;
  }

  static async create(o: InitiatorOptions): Promise<Initiator> {
    const i = new Initiator(o);
    const name = enc.encode(protocolName(o.kind, o.suite));
    i.h = name.length <= 32 ? concat(name, new Uint8Array(32 - name.length)) : await sha256(name);
    i.ck = i.h.slice();
    await i.mixHash(concat(PROLOGUE, header(o.kind, o.suite, o.mode)));
    if (o.kind === 'connect') {
      if (!o.rs) throw new Error("connecting needs the PC's key");
      await i.mixHash(o.rs);
    } else if (!o.psk) throw new Error('pairing needs a PSK');
    return i;
  }

  private async mixHash(data: Bytes): Promise<void> {
    this.h = await sha256(concat(this.h, data));
  }

  private async mixKey(ikm: Bytes): Promise<void> {
    const [ck, k] = await hkdf(this.ck, ikm, 2);
    this.ck = ck;
    this.k = await CipherState.from(k);
  }

  private async mixKeyAndHash(ikm: Bytes): Promise<void> {
    const [ck, th, k] = await hkdf(this.ck, ikm, 3);
    this.ck = ck;
    await this.mixHash(th);
    this.k = await CipherState.from(k);
  }

  private async encryptAndHash(p: Bytes): Promise<Bytes> {
    const c = this.k ? await this.k.encrypt(this.h, p) : p;
    await this.mixHash(c);
    return c;
  }

  private async decryptAndHash(c: Bytes): Promise<Bytes> {
    const p = this.k ? await this.k.decrypt(this.h, c) : c;
    await this.mixHash(c);
    return p;
  }

  private async token(t: string): Promise<void> {
    const { suite, s } = this.o;
    const need = (k: Bytes | null | KeyPair): never | void => {
      if (!k) throw new Error(`no key for ${t}`);
    };
    switch (t) {
      case 'ee':
        need(this.e), need(this.re);
        return this.mixKey(await dh(suite, this.e!.privateKey, this.re!));
      case 'es':
        need(this.e), need(this.rs);
        return this.mixKey(await dh(suite, this.e!.privateKey, this.rs!));
      case 'se':
        need(this.re);
        return this.mixKey(await dh(suite, s.privateKey, this.re!));
      case 'ss':
        need(this.rs);
        return this.mixKey(await dh(suite, s.privateKey, this.rs!));
      case 'psk':
        return this.mixKeyAndHash(this.o.psk!);
    }
  }

  get finished(): boolean {
    return this.step >= PATTERNS[this.o.kind].length;
  }

  /** The handshake's next message, the phone's, with `payload`. */
  async writeMessage(payload: Bytes = new Uint8Array(0)): Promise<Bytes> {
    const tokens = PATTERNS[this.o.kind][this.step];
    if (this.step % 2 !== 0 || !tokens) throw new Error("not the phone's turn");
    const out: Bytes[] = [];
    for (const t of tokens) {
      if (t === 'e') {
        this.e = this.o.e ?? (await generateKeyPair(this.o.suite));
        out.push(this.e.publicKey);
        await this.mixHash(this.e.publicKey);
        if (this.o.kind === 'pair') await this.mixKey(this.e.publicKey);
      } else if (t === 's') out.push(await this.encryptAndHash(this.o.s.publicKey));
      else await this.token(t);
    }
    out.push(await this.encryptAndHash(payload));
    this.step += 1;
    return concat(...out);
  }

  /** The PC's next message: its payload. Throws if it doesn't open (a wrong code, a changed byte). */
  async readMessage(message: Bytes): Promise<Bytes> {
    const tokens = PATTERNS[this.o.kind][this.step];
    if (this.step % 2 !== 1 || !tokens) throw new Error("not the PC's turn");
    const len = publicLength(this.o.suite);
    let at = 0;
    const take = (n: number): Bytes => {
      if (at + n > message.length) throw new Error('a handshake message too short');
      const b = message.slice(at, at + n);
      at += n;
      return b;
    };
    for (const t of tokens) {
      if (t === 'e') {
        this.re = take(len);
        await this.mixHash(this.re);
        if (this.o.kind === 'pair') await this.mixKey(this.re);
      } else if (t === 's') this.rs = await this.decryptAndHash(take(len + (this.k ? TAG : 0)));
      else await this.token(t);
    }
    const payload = await this.decryptAndHash(message.slice(at));
    this.step += 1;
    return payload;
  }

  get handshakeHash(): Bytes {
    return this.h;
  }

  /** The PC's static key, once known. */
  get remoteStatic(): Bytes | null {
    return this.rs;
  }

  /** The split's two keys' bytes (§5.2): the phone's sending key first. */
  async splitKeys(): Promise<[Bytes, Bytes]> {
    if (!this.finished) throw new Error('the handshake is not finished');
    const [k1, k2] = await hkdf(this.ck, new Uint8Array(0), 2);
    return [k1, k2];
  }

  /** The finished handshake's transport. */
  async transport(): Promise<Transport> {
    const [send, recv] = await this.splitKeys();
    return new Transport(await CipherState.from(send), await CipherState.from(recv));
  }
}

/** The smallest bucket a frame with `plain` bytes of plaintext fits. */
export const bucket = (plain: number): number => BUCKETS.find((b) => b >= plain + TAG) ?? MAX_NOISE;

/** A finished handshake's transport: messages to bucketed frames and back. */
export class Transport {
  private partial: Bytes[] = [];
  private partialLength = 0;
  constructor(
    private readonly send: CipherState,
    private readonly recv: CipherState,
  ) {}

  /** One message as its frames, each under the next nonce. */
  async seal(message: Bytes): Promise<Bytes[]> {
    if (message.length > MAX_MESSAGE) throw new Error('a message too long');
    const frames: Bytes[] = [];
    let at = 0;
    do {
      const chunk = message.slice(at, at + MAX_CHUNK);
      at += chunk.length;
      const plain = new Uint8Array(bucket(INNER + chunk.length) - TAG);
      plain[0] = at < message.length ? 1 : 0;
      new DataView(plain.buffer).setUint16(1, chunk.length);
      plain.set(chunk, INNER);
      frames.push(await this.send.encrypt(new Uint8Array(0), plain));
    } while (at < message.length);
    return frames;
  }

  /** One frame: the message when it was its last, null when more are to come. Throws for any frame that doesn't open, or isn't of its shape. */
  async open(frame: Bytes): Promise<Bytes | null> {
    if (!(BUCKETS as readonly number[]).includes(frame.length)) throw new Error('a frame of no bucket');
    const plain = await this.recv.decrypt(new Uint8Array(0), frame);
    if (plain.length < INNER || plain[0] > 1) throw new Error('a frame of another shape');
    const len = new DataView(plain.buffer, plain.byteOffset).getUint16(1);
    if (INNER + len > plain.length || this.partialLength + len > MAX_MESSAGE) throw new Error('a frame of another shape');
    this.partial.push(plain.slice(INNER, INNER + len));
    this.partialLength += len;
    if (plain[0] === 1) return null;
    const out = concat(...this.partial);
    this.partial = [];
    this.partialLength = 0;
    return out;
  }
}

/** X25519 if this browser has it in WebCrypto and `keeps` its keys (iPhones have it but lose them), else P-256. */
export async function bestSuite(keeps: (key: KeyPair) => Promise<boolean>): Promise<Suite> {
  try {
    return (await keeps(await generateKeyPair('x25519'))) ? 'x25519' : 'p256';
  } catch {
    return 'p256';
  }
}
