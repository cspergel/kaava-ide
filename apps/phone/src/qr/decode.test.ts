// The QR decoder against codes made by `uqr` (what the PC shows), drawn here into RGBA frames the
// way a phone camera sees a monitor: scaled, rotated, a little perspective, blur, noise, inverted,
// among clutter. And the cases that must come back null.
import { encode, QrCodeDataType, type QrCodeGenerateOptions } from 'uqr';
import { describe, expect, it } from 'vitest';
import { decodeQr, rsDecode, type QrImage } from './decode';

/** Seeded PRNG (mulberry32), so every frame is the same run to run. */
const rng = (seed: number) => () => {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_';
/** A pairing URL of the real shape: `https://<host>/#pair=v1.<22 base64url>.ts`. */
const pairUrl = (seed: number, host = 'desk.tail1234.ts.net', tail = 'ts') => {
  const r = rng(seed);
  const tok = Array.from({ length: 22 }, () => B64[(r() * 64) | 0]).join('');
  return `https://${host}/#pair=v1.${tok}.${tail}`;
};
const URLS = [
  pairUrl(1), // 64 chars
  pairUrl(2, 'desk-workstation.tail5f3a9c.ts.net', '1764201600'), // 87
  pairUrl(3, 'a-rather-long-machine-name-for-testing.tailnet-0123abcd.ts.net:8443', 'ts'), // ~110
];

type Look = {
  px: number; // pixels per module
  angle?: number; // degrees
  persp?: [number, number]; // perspective per pixel, x and y
  quiet?: number; // modules
  W?: number;
  H?: number;
  at?: [number, number]; // the code's centre
  blur?: number; // 3×3 box-blur passes
  noise?: number; // salt-and-pepper fraction
  invert?: boolean;
  clutter?: boolean;
  seed?: number;
};
const DARK = 28, LIGHT = 226;

/** Draws a module matrix (true = dark) into an RGBA frame, 2×2 supersampled. */
function draw(m: boolean[][], o: Look): QrImage {
  const n = m.length, q = o.quiet ?? 4, s = o.px, r = rng(o.seed ?? 7);
  const side = (n + 2 * q) * s;
  const W = o.W ?? Math.ceil(side * 1.5 + 16), H = o.H ?? W;
  const [cx, cy] = o.at ?? [W / 2, H / 2];
  const a = ((o.angle ?? 0) * Math.PI) / 180, cos = Math.cos(a), sin = Math.sin(a);
  const [kx, ky] = o.persp ?? [0, 0];
  const bg = new Float32Array(W * H).fill(LIGHT);
  if (o.clutter) {
    const rect = (x0: number, y0: number, w: number, h: number, v: number) => {
      for (let y = Math.max(0, y0); y < Math.min(H, y0 + h); y++) for (let x = Math.max(0, x0); x < Math.min(W, x0 + w); x++) bg[y * W + x] = v;
    };
    for (let i = 0; i < 60; i++) rect((r() * W) | 0, (r() * H) | 0, 4 + ((r() * 60) | 0), 2 + ((r() * 30) | 0), r() < 0.5 ? DARK : 40 + r() * 160);
    for (let i = 0; i < 30; i++) {
      // "text": rows of small dark dashes
      const x0 = (r() * W) | 0, y0 = (r() * H) | 0;
      for (let k = 0; k < 12; k++) rect(x0 + k * 7, y0, 2 + ((r() * 4) | 0), 6, DARK);
    }
    // A decoy finder: one lone 7×7 ring, away from the code.
    const u = Math.max(3, s), dx = cx > W / 2 ? 10 : W - 10 - 7 * u, dy = 10;
    rect(dx, dy, 7 * u, 7 * u, DARK), rect(dx + u, dy + u, 5 * u, 5 * u, LIGHT), rect(dx + 2 * u, dy + 2 * u, 3 * u, 3 * u, DARK);
  }
  const grey = new Float32Array(W * H);
  for (let Y = 0; Y < H; Y++)
    for (let X = 0; X < W; X++) {
      let sum = 0;
      for (const [ox, oy] of [[0.25, 0.25], [0.75, 0.25], [0.25, 0.75], [0.75, 0.75]]) {
        // Image → code: undo the perspective, the rotation, the scale.
        const dx = X + ox - cx, dy = Y + oy - cy, w = 1 / (1 - kx * dx - ky * dy), rx = dx * w, ry = dy * w;
        const u = (cos * rx + sin * ry) / s + n / 2, v = (-sin * rx + cos * ry) / s + n / 2;
        if (u < -q || v < -q || u >= n + q || v >= n + q) sum += bg[Y * W + X];
        else sum += u >= 0 && v >= 0 && u < n && v < n && m[v | 0][u | 0] ? DARK : LIGHT;
      }
      grey[Y * W + X] = sum / 4;
    }
  for (let p = 0; p < (o.blur ?? 0); p++) {
    const src = grey.slice();
    for (let Y = 0; Y < H; Y++)
      for (let X = 0; X < W; X++) {
        let t = 0, c = 0;
        for (let j = -1; j <= 1; j++) for (let i = -1; i <= 1; i++) if (X + i >= 0 && X + i < W && Y + j >= 0 && Y + j < H) (t += src[(Y + j) * W + X + i]), c++;
        grey[Y * W + X] = t / c;
      }
  }
  if (o.noise) for (let i = 0; i < W * H; i++) if (r() < o.noise) grey[i] = r() < 0.5 ? 0 : 255;
  const data = new Uint8ClampedArray(W * H * 4);
  for (let i = 0; i < W * H; i++) {
    const v = o.invert ? 255 - grey[i] : grey[i];
    // A slightly blue-tinted monitor.
    data.set([v * 0.96, v * 0.98, Math.min(255, v + 6), 255], i * 4);
  }
  return { data, width: W, height: H };
}

const qr = (text: string, opts: QrCodeGenerateOptions = {}) => encode(text, { border: 0, ...opts });
const scan = (text: string, look: Look, opts?: QrCodeGenerateOptions) => decodeQr(draw(qr(text, opts).data, look));

describe('decodeQr: what the camera sees', () => {
  it.each([3, 4, 5, 6, 7, 8, 9, 10])('reads a pairing URL at %i px per module', (px) => {
    const url = URLS[px % 3];
    expect(scan(url, { px })).toBe(url);
  });

  it.each([0, 90, 180, 270, 7, 23, 45, 133, 301])('reads it rotated %i°', (angle) => {
    expect(scan(URLS[1], { px: 5, angle })).toBe(URLS[1]);
  });

  it.each(['L', 'M', 'Q', 'H'] as const)('reads ECC level %s', (ecc) => {
    const code = qr(URLS[2], { ecc });
    // The 110-character URL spans versions 6 (L) to 10 (H): version information is read from 7.
    expect(code.version).toBeGreaterThanOrEqual(ecc == 'L' ? 6 : 7);
    expect(decodeQr(draw(code.data, { px: 4, angle: 12 }))).toBe(URLS[2]);
  });

  it.each([0, 1, 2, 3, 4, 5, 6, 7])('unmasks mask pattern %i', (maskPattern) => {
    expect(scan(URLS[0], { px: 4, angle: 3 }, { maskPattern })).toBe(URLS[0]);
  });

  it.each([1, 2, 5, 9, 10, 15, 25])('reads version %i', (minVersion) => {
    const text = minVersion < 5 ? 'kaava' : URLS[0];
    const code = qr(text, { minVersion, ecc: 'M' });
    expect(code.version).toBe(minVersion);
    expect(decodeQr(draw(code.data, { px: minVersion > 10 ? 3 : 4, angle: 5 }))).toBe(text);
  });

  // About ±10–20 % scale across the code: a phone held a little off the monitor's axis.
  it.each([
    [0.0005, -0.0004, 10],
    [-0.0005, 0.0004, -20],
    [0.0006, 0.0006, 40],
    [0, -0.0007, 0],
  ])('reads it in mild perspective (%f, %f, %i°)', (kx, ky, angle) => {
    expect(scan(URLS[1], { px: 5, angle, persp: [kx, ky] })).toBe(URLS[1]);
    expect(scan(URLS[2], { px: 4, angle: angle + 7, persp: [kx, ky] }, { ecc: 'Q' })).toBe(URLS[2]);
  });

  it('reads it blurred', () => {
    expect(scan(URLS[0], { px: 5, blur: 2, angle: 17 })).toBe(URLS[0]);
    expect(scan(URLS[1], { px: 4, blur: 1 })).toBe(URLS[1]);
  });

  it('reads it through salt-and-pepper noise', () => {
    expect(scan(URLS[0], { px: 5, noise: 0.03, angle: 8 }, { ecc: 'M' })).toBe(URLS[0]);
    expect(scan(URLS[1], { px: 6, noise: 0.05, seed: 3 })).toBe(URLS[1]);
    // At 3 px per module a speck is a third of a module: the clamp filter has to take it out.
    for (const seed of [1, 2, 3, 4, 5]) expect(scan(URLS[0], { px: 3, noise: 0.02, angle: 9 * seed, seed })).toBe(URLS[0]);
  });

  it('reads the format information from its second copy when the first is damaged', () => {
    const code = qr(URLS[0]);
    // Copy 1 runs round the top-left finder; flip five of its fifteen modules ([x, y]).
    for (const [x, y] of [[8, 0], [8, 2], [8, 4], [8, 7], [3, 8]]) code.data[y][x] = !code.data[y][x];
    expect(decodeQr(draw(code.data, { px: 5, angle: 4 }))).toBe(URLS[0]);
  });

  it('reads light-on-dark', () => {
    expect(scan(URLS[1], { px: 5, invert: true, angle: 30 })).toBe(URLS[1]);
    expect(scan(URLS[0], { px: 3, invert: true })).toBe(URLS[0]);
  });

  it('finds a small code in a large cluttered frame, past a decoy finder', () => {
    const img = draw(qr(URLS[1]).data, { px: 4, angle: 15, W: 640, H: 480, at: [400, 260], clutter: true });
    expect(decodeQr(img)).toBe(URLS[1]);
  });

  it('reads all of it at once: rotated, warped, blurred, noisy, inverted', () => {
    const img = draw(qr(URLS[2], { ecc: 'M' }).data, { px: 6, angle: 33, persp: [0.0006, 0.0005], blur: 1, noise: 0.02, invert: true, seed: 11 });
    expect(decodeQr(img)).toBe(URLS[2]);
  });

  it('reads numeric, alphanumeric and UTF-8 byte segments', () => {
    for (const text of ['31415926535897932384626433832795', 'HTTPS://DESK.TAIL1234.TS.NET/PAIR', 'héllo – ✓ 日本語', 'ABC123 ' + URLS[0]])
      expect(scan(text, { px: 5, angle: 4 })).toBe(text);
  });
});

describe('decodeQr: null when there is nothing to read', () => {
  const blank = (W: number, H: number, fill: (i: number) => number) => {
    const data = new Uint8ClampedArray(W * H * 4);
    for (let i = 0; i < W * H; i++) data.set([fill(i), fill(i), fill(i), 255], i * 4);
    return { data, width: W, height: H };
  };

  it('a frame with no code', () => {
    expect(decodeQr(blank(320, 240, () => 200))).toBeNull();
    const clutter = draw([[false]], { px: 4, W: 640, H: 480, clutter: true, quiet: 0 });
    expect(decodeQr(clutter)).toBeNull();
  });

  it('a frame of random noise', () => {
    const r = rng(5);
    expect(decodeQr(blank(640, 480, () => r() * 256))).toBeNull();
    const r2 = rng(6);
    expect(decodeQr(blank(400, 400, () => (r2() < 0.5 ? 20 : 230)))).toBeNull();
  });

  it('too small or truncated input', () => {
    expect(decodeQr(blank(10, 10, () => 0))).toBeNull();
    expect(decodeQr({ data: new Uint8ClampedArray(16), width: 100, height: 100 })).toBeNull();
  });

  /** Flips `count` data modules (never function patterns) of a code. */
  const damage = (text: string, count: number, seed: number) => {
    const code = qr(text);
    const r = rng(seed), cells: [number, number][] = [];
    code.types.forEach((row, y) => row.forEach((t, x) => t == QrCodeDataType.Data && cells.push([y, x])));
    for (let i = 0; i < count; i++) {
      const [y, x] = cells.splice((r() * cells.length) | 0, 1)[0];
      code.data[y][x] = !code.data[y][x];
    }
    return { code, cells: cells.length + count };
  };

  it('corrects damaged modules within Reed–Solomon capacity', () => {
    // Version 4-L: one block, 20 EC bytes, so up to 10 bytes wrong; 8 flipped modules touch at most 8 bytes.
    for (const seed of [1, 2, 3, 4]) {
      const { code } = damage(URLS[0], 8, seed);
      expect(code.version).toBe(4);
      expect(decodeQr(draw(code.data, { px: 5, angle: 6 }))).toBe(URLS[0]);
    }
  });

  it('refuses a code damaged beyond capacity rather than return wrong text', () => {
    // 4-L holds 100 codewords in 800 data modules (plus 7 remainder bits): flip 40 or 160 of them.
    for (const [count, seed] of [[40, 1], [40, 2], [40, 3], [160, 4], [160, 5], [160, 6]]) {
      const { code, cells } = damage(URLS[0], count, seed);
      expect(cells).toBe(807);
      expect(decodeQr(draw(code.data, { px: 5, angle: 6 }))).toBeNull();
    }
  });
});

describe('rsDecode', () => {
  // An independent encoder: GF(256) over 0x11d, generator Π(x - α^i), i < ec.
  const exp: number[] = [], log: number[] = [];
  for (let i = 0, x = 1; i < 255; i++, x = (x << 1) ^ (x & 128 ? 0x11d : 0)) (exp[i] = x), (log[x] = i);
  const gmul = (a: number, b: number) => (a && b ? exp[(log[a] + log[b]) % 255] : 0);
  const encodeRs = (msg: number[], ec: number) => {
    let gen = [1];
    for (let i = 0; i < ec; i++) gen = [...gen, 0].map((c, j) => c ^ (j ? gmul(gen[j - 1], exp[i]) : 0));
    const rem = [...msg, ...Array(ec).fill(0)];
    for (let i = 0; i < msg.length; i++) {
      const f = rem[i];
      if (f) for (let j = 0; j <= ec; j++) rem[i + j] ^= gmul(gen[j], f);
    }
    return Uint8Array.from([...msg, ...rem.slice(msg.length)]);
  };
  const corrupt = (cw: Uint8Array, k: number, r: () => number) => {
    const bad = cw.slice(), pos = new Set<number>();
    while (pos.size < k) pos.add((r() * cw.length) | 0);
    for (const p of pos) bad[p] ^= 1 + ((r() * 255) | 0);
    return bad;
  };

  it.each([
    [16, 10],
    [19, 7],
    [24, 26],
    [97, 30],
  ])('a block of %i data bytes, %i EC bytes: corrects up to ec/2 errors, refuses more', (k, ec) => {
    const r = rng(k * 100 + ec), t = ec >> 1;
    for (let trial = 0; trial < 40; trial++) {
      const cw = encodeRs(Array.from({ length: k }, () => (r() * 256) | 0), ec);
      const clean = cw.slice();
      expect(rsDecode(clean, ec)).toBe(true);
      expect(clean).toEqual(cw);
      for (let e = 1; e <= t; e++) {
        const bad = corrupt(cw, e, r);
        expect(rsDecode(bad, ec)).toBe(true);
        expect(bad).toEqual(cw);
      }
      for (let e = t + 1; e <= t + 3; e++) expect(rsDecode(corrupt(cw, e, r), ec)).toBe(false);
    }
  });

  it('corrects errors in the first and last bytes', () => {
    const cw = encodeRs([1, 2, 3, 4, 5, 6, 7, 8, 9], 8), bad = cw.slice();
    bad[0] ^= 0xff;
    bad[bad.length - 1] ^= 0x01;
    expect(rsDecode(bad, 8)).toBe(true);
    expect(bad).toEqual(cw);
  });
});

describe('decodeQr: speed', () => {
  const median = (f: () => void) => {
    f(); // warm-up
    const ts = Array.from({ length: 5 }, () => {
      const t = performance.now();
      f();
      return performance.now() - t;
    });
    return ts.sort((a, b) => a - b)[2];
  };

  it('a 640×480 frame, with a code and without, each in under 300 ms', () => {
    const withCode = draw(qr(URLS[1]).data, { px: 5, angle: 20, W: 640, H: 480, clutter: true, at: [300, 250] });
    const r = rng(9);
    const data = new Uint8ClampedArray(640 * 480 * 4).map((_, i) => (i % 4 == 3 ? 255 : r() * 256));
    const without = { data, width: 640, height: 480 };
    expect(decodeQr(withCode)).toBe(URLS[1]);
    expect(median(() => decodeQr(withCode))).toBeLessThan(300);
    expect(median(() => decodeQr(without))).toBeLessThan(300);
  });
});
