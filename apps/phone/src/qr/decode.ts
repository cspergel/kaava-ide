/**
 * A small QR-code decoder (ISO/IEC 18004, model 2) for the pairing scan, for browsers without
 * `BarcodeDetector`: a camera frame's RGBA pixels in, the text out, or null. No DOM, no dependencies.
 *
 * Handles: versions 1–40 (tested 1–25; version information read from 7 up), ECC L/M/Q/H, all eight
 * masks; dark-on-light and light-on-dark; any rotation, mild perspective (through the bottom-right
 * alignment pattern), scale, a little blur and pixel noise, clutter around the code; numeric,
 * alphanumeric and byte segments (the bytes read as UTF-8, else Latin-1). ECI, FNC1 and
 * structured-append headers are skipped.
 * Not handled: Kanji segments (null), mirrored codes, Micro QR and rMQR, several codes in one frame
 * (one is returned), strong perspective or a curved surface on large versions (only one alignment
 * pattern is used), finders cut off by the frame's edge.
 */

export type QrImage = { data: Uint8ClampedArray; width: number; height: number };
type Finder = { x: number; y: number; m: number; n: number };

// --- GF(256), primitive polynomial x^8 + x^4 + x^3 + x^2 + 1 (§7.5.2) ---
const EXP = new Uint8Array(512);
const LOG = new Uint8Array(256);
for (let i = 0, x = 1; i < 255; i++) {
  EXP[i] = EXP[i + 255] = x;
  LOG[x] = i;
  x = (x << 1) ^ (x & 128 ? 0x11d : 0);
}
const mul = (a: number, b: number) => (a && b ? EXP[LOG[a] + LOG[b]] : 0);
const div = (a: number, b: number) => (a ? EXP[LOG[a] + 255 - LOG[b]] : 0);

/** Syndromes S_i = r(α^i), i < ec: the generator's roots are α^0..α^(ec-1); the first byte is the highest power. */
const syndromes = (cw: Uint8Array, ec: number) => {
  const s: number[] = [];
  for (let i = 0; i < ec; i++) {
    let v = 0;
    for (const c of cw) v = mul(v, EXP[i]) ^ c;
    s.push(v);
  }
  return s;
};

/**
 * Reed–Solomon error correction of one block in place (`ec` error-correction bytes at its end):
 * Berlekamp–Massey, Chien search, Forney. True when the block is (now) a codeword; false when it
 * holds more errors than ec/2 can fix (as far as the code can tell).
 */
export function rsDecode(cw: Uint8Array, ec: number): boolean {
  const n = cw.length;
  const S = syndromes(cw, ec);
  if (!S.some(Boolean)) return true;
  // Berlekamp–Massey: the error locator Λ(x) = Π(1 - X_k x), coefficients from degree 0.
  let C = new Uint8Array(ec + 1), B = new Uint8Array(ec + 1), L = 0, m = 1, b = 1;
  C[0] = B[0] = 1;
  for (let k = 0; k < ec; k++) {
    let d = S[k];
    for (let i = 1; i <= L; i++) d ^= mul(C[i], S[k - i]);
    if (!d) {
      m++;
      continue;
    }
    const T = C.slice(), f = div(d, b);
    for (let i = 0; i + m <= ec; i++) C[i + m] ^= mul(f, B[i]);
    if (2 * L <= k) [L, B, b, m] = [k + 1 - L, T, d, 1];
    else m++;
  }
  if (2 * L > ec) return false;
  // Chien search: an error at byte n-1-p has X = α^p, a root of Λ at α^-p.
  const at: number[] = [];
  for (let p = 0; p < n; p++) {
    let v = 0;
    for (let i = L; i >= 0; i--) v = mul(v, EXP[255 - p]) ^ C[i];
    if (!v) at.push(p);
  }
  if (at.length !== L) return false;
  // Forney: Ω(x) = S(x)Λ(x) mod x^ec; the error is X·Ω(X^-1)/Λ'(X^-1) (Λ' keeps odd terms, characteristic 2).
  for (const p of at) {
    const xi = EXP[255 - p], x2 = mul(xi, xi);
    let o = 0, dl = 0;
    for (let i = ec - 1; i >= 0; i--) {
      let oi = 0;
      for (let j = 0; j <= Math.min(i, L); j++) oi ^= mul(S[i - j], C[j]);
      o = mul(o, xi) ^ oi;
    }
    for (let i = 1, pw = 1; i <= L; i += 2, pw = mul(pw, x2)) dl ^= mul(C[i], pw);
    if (!dl) return false;
    cw[n - 1 - p] ^= mul(EXP[p], div(o, dl));
  }
  return !syndromes(cw, ec).some(Boolean);
}

// --- Tables (§7.5, Table 9): EC bytes per block and number of blocks, by level L/M/Q/H and version 1..40 ---
const EC = [
  [7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28, 28, 28, 30, 30, 26, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
  [10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28],
  [13, 22, 18, 26, 18, 24, 18, 22, 20, 24, 28, 26, 24, 20, 30, 24, 28, 28, 26, 30, 28, 30, 30, 30, 30, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
  [17, 28, 22, 16, 22, 28, 26, 26, 24, 28, 24, 28, 22, 24, 24, 30, 28, 28, 26, 28, 30, 24, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
];
const NB = [
  [1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8, 8, 9, 9, 10, 12, 12, 12, 13, 14, 15, 16, 17, 18, 19, 19, 20, 21, 22, 24, 25],
  [1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49],
  [1, 1, 2, 2, 4, 4, 6, 6, 8, 8, 8, 10, 12, 16, 12, 17, 16, 18, 21, 20, 23, 23, 25, 27, 29, 34, 34, 35, 38, 40, 43, 45, 48, 51, 53, 56, 59, 62, 65, 68],
  [1, 1, 2, 4, 4, 4, 5, 6, 8, 8, 11, 11, 16, 16, 18, 16, 19, 21, 25, 25, 25, 34, 30, 32, 35, 37, 40, 42, 45, 48, 51, 54, 57, 60, 63, 66, 70, 74, 77, 81],
];

/** BCH codes: data d → (d << bits) | remainder by the generator (format §7.9.1, version §7.10). */
const bch = (d: number, bits: number, gen: number) => {
  let r = d;
  for (let i = 0; i < bits; i++) r = (r << 1) ^ ((r >> (bits - 1)) * gen);
  return (d << bits) | r;
};
const FORMATS = Array.from({ length: 32 }, (_, d) => bch(d, 10, 0x537) ^ 0x5412);
const VERSIONS = Array.from({ length: 34 }, (_, i) => bch(i + 7, 12, 0x1f25));
const popcount = (x: number) => {
  let c = 0;
  for (; x; x &= x - 1) c++;
  return c;
};
/** The index of the code nearest one of the reads, within Hamming distance 3; -1 when none is. */
const nearest = (codes: number[], reads: number[]) => {
  let best = -1, bd = 4;
  codes.forEach((c, i) => {
    for (const r of reads) if (popcount(c ^ r) < bd) [best, bd] = [i, popcount(c ^ r)];
  });
  return best;
};

// Data masks (§7.8.2, Table 10), x the column, y the row: true flips the module.
const MASKS: ((x: number, y: number) => boolean)[] = [
  (x, y) => (x + y) % 2 == 0,
  (_, y) => y % 2 == 0,
  (x) => x % 3 == 0,
  (x, y) => (x + y) % 3 == 0,
  (x, y) => (((x / 3) | 0) + ((y / 2) | 0)) % 2 == 0,
  (x, y) => ((x * y) % 2) + ((x * y) % 3) == 0,
  (x, y) => (((x * y) % 2) + ((x * y) % 3)) % 2 == 0,
  (x, y) => (((x + y) % 2) + ((x * y) % 3)) % 2 == 0,
];

/** Alignment pattern centre coordinates (Annex E). */
const alignments = (ver: number) => {
  if (ver < 2) return [];
  const n = ((ver / 7) | 0) + 2, step = ver == 32 ? 26 : Math.ceil((ver * 4 + 4) / (n * 2 - 2)) * 2;
  const r = [6];
  for (let p = ver * 4 + 10; r.length < n; p -= step) r.splice(1, 0, p);
  return r;
};

/** Function modules (finders + separators + format areas, timing, alignment, version), 1 = function. */
const functionMap = (dim: number, ver: number) => {
  const f = new Uint8Array(dim * dim);
  const rect = (x: number, y: number, w: number, h: number) => {
    for (let i = y; i < y + h; i++) for (let j = x; j < x + w; j++) f[i * dim + j] = 1;
  };
  rect(0, 0, 9, 9);
  rect(dim - 8, 0, 8, 9);
  rect(0, dim - 8, 9, 8);
  const al = alignments(ver);
  for (const a of al) for (const b of al) if (!f[a * dim + b]) rect(b - 2, a - 2, 5, 5);
  rect(6, 0, 1, dim);
  rect(0, 6, dim, 1);
  if (ver >= 7) rect(dim - 11, 0, 3, 6), rect(0, dim - 11, 6, 3);
  return f;
};

const ALNUM = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:';

/** Decodes a sampled module grid (1 = dark). A number is the dimension the version information names instead. */
function readGrid(g: Uint8Array, dim: number): string | number | null {
  const ver = (dim - 17) / 4, at = (x: number, y: number) => g[y * dim + x];
  // Format information, both copies (§7.9): EC level and mask.
  let fa = 0, fb = 0;
  for (let i = 0; i < 15; i++) {
    const [x, y] = i < 6 ? [8, i] : i < 8 ? [8, i + 1] : i < 9 ? [7, 8] : [14 - i, 8];
    fa |= at(x, y) << i;
    fb |= (i < 8 ? at(dim - 1 - i, 8) : at(8, dim - 15 + i)) << i;
  }
  const fmt = nearest(FORMATS, [fa, fb]);
  if (fmt < 0) return null;
  // Version information, both copies (§7.10), versions 7+; when unreadable, the estimate stands.
  if (ver >= 7) {
    let va = 0, vb = 0;
    for (let i = 0; i < 18; i++) {
      const a = dim - 11 + (i % 3), b = (i / 3) | 0;
      va |= at(a, b) << i;
      vb |= at(b, a) << i;
    }
    const v = nearest(VERSIONS, [va, vb]) + 7;
    if (v >= 7 && v != ver) return v * 4 + 17;
  }
  const level = (fmt >> 3) ^ 1, mask = MASKS[fmt & 7], f = functionMap(dim, ver);
  let raw = 0;
  for (const v of f) raw += 1 - v;
  const total = raw >> 3, cw = new Uint8Array(total);
  // The zig-zag (§7.7.3): two-module columns from the right, alternately upward and downward, skipping column 6.
  for (let right = dim - 1, k = 0; right >= 1; right -= 2) {
    if (right == 6) right = 5;
    for (let vert = 0; vert < dim; vert++)
      for (let j = 0; j < 2; j++) {
        const x = right - j, y = (right + 1) & 2 ? vert : dim - 1 - vert;
        if (!f[y * dim + x] && k < total * 8) {
          if (at(x, y) ^ +mask(x, y)) cw[k >> 3] |= 0x80 >> (k & 7);
          k++;
        }
      }
  }
  // De-interleave the blocks (§7.6): the short blocks first, a long block has one more data byte.
  const nb = NB[level][ver - 1], ec = EC[level][ver - 1], sl = (total / nb) | 0, ns = nb - (total % nb), sd = sl - ec;
  const blocks = Array.from({ length: nb }, () => new Uint8Array(sl + 1));
  for (let i = 0, k = 0; i <= sl; i++) for (let j = 0; j < nb; j++) if (i != sd || j >= ns) blocks[j][i] = cw[k++];
  const data: number[] = [];
  for (let j = 0; j < nb; j++) {
    let b = blocks[j];
    if (j < ns) b.copyWithin(sd, sd + 1), (b = b.subarray(0, sl));
    if (!rsDecode(b, ec)) return null;
    data.push(...b.subarray(0, b.length - ec));
  }
  // Segments (§7.4): mode indicator, character count, payload.
  let bp = 0;
  const bits = (n: number) => {
    if (bp + n > data.length * 8) throw 0;
    let v = 0;
    for (; n--; bp++) v = (v << 1) | ((data[bp >> 3] >> (7 - (bp & 7))) & 1);
    return v;
  };
  const out: number[] = [], cc = ver < 10 ? 0 : ver < 27 ? 1 : 2;
  while (bp + 4 <= data.length * 8) {
    const mode = bits(4);
    if (!mode) break;
    if (mode == 7) {
      const a = bits(8); // ECI designator, 1–3 bytes: ignored
      if (a & 0x80) bits(a & 0x40 ? 16 : 8);
    } else if (mode == 3) bits(16); // structured append
    else if (mode == 9) bits(8); // FNC1, second position
    else if (mode != 5) {
      const ci = [-1, 0, 1, -1, 2][mode] ?? -1; // numeric, alphanumeric, byte
      if (ci < 0) return null; // Kanji and the rest
      let n = bits([[10, 12, 14], [9, 11, 13], [8, 16, 16]][ci][cc]);
      if (mode == 1) {
        for (; n > 0; n -= 3) {
          const k = Math.min(n, 3), v = bits([0, 4, 7, 10][k]);
          if (v >= 10 ** k) return null;
          for (const c of String(v).padStart(k, '0')) out.push(c.charCodeAt(0));
        }
      } else if (mode == 2) {
        for (; n > 1; n -= 2) {
          const v = bits(11);
          if (v >= 45 * 45) return null;
          out.push(ALNUM.charCodeAt((v / 45) | 0), ALNUM.charCodeAt(v % 45));
        }
        if (n) {
          const v = bits(6);
          if (v >= 45) return null;
          out.push(ALNUM.charCodeAt(v));
        }
      } else while (n--) out.push(bits(8));
    }
  }
  if (!out.length) return null;
  try {
    return decodeURIComponent(out.map((b) => '%' + b.toString(16).padStart(2, '0')).join(''));
  } catch {
    return String.fromCharCode(...out);
  }
}

/** 3×3 homography as a row-major array; maps (u, v) to ((m0u+m1v+m2)/(m6u+m7v+m8), (m3u+m4v+m5)/(…)). */
type M3 = number[];
/** The unit square's corners (0,0), (1,0), (1,1), (0,1) to the quad p (8 numbers). */
const squareToQuad = ([x0, y0, x1, y1, x2, y2, x3, y3]: number[]): M3 => {
  const dx3 = x0 - x1 + x2 - x3, dy3 = y0 - y1 + y2 - y3;
  if (!dx3 && !dy3) return [x1 - x0, x2 - x1, x0, y1 - y0, y2 - y1, y0, 0, 0, 1];
  const dx1 = x1 - x2, dx2 = x3 - x2, dy1 = y1 - y2, dy2 = y3 - y2, den = dx1 * dy2 - dx2 * dy1;
  const g = (dx3 * dy2 - dx2 * dy3) / den, h = (dx1 * dy3 - dx3 * dy1) / den;
  return [x1 - x0 + g * x1, x3 - x0 + h * x3, x0, y1 - y0 + g * y1, y3 - y0 + h * y3, y0, g, h, 1];
};
const adjugate = ([a, b, c, d, e, f, g, h, i]: M3): M3 =>
  [e * i - f * h, c * h - b * i, b * f - c * e, f * g - d * i, a * i - c * g, c * d - a * f, d * h - e * g, b * g - a * h, a * e - b * d];
const times = (a: M3, b: M3): M3 => a.map((_, k) => a[k - (k % 3)] * b[k % 3] + a[k - (k % 3) + 1] * b[(k % 3) + 3] + a[k - (k % 3) + 2] * b[(k % 3) + 6]);

/** A finder pattern's run lengths match 1:1:3:1:1 (each within half a module): the module size, else 0. */
const ratio = (c: number[]) => {
  const t = c[0] + c[1] + c[2] + c[3] + c[4], m = t / 7, v = m * 0.6;
  return t >= 7 && [1, 1, 3, 1, 1].every((k, i) => Math.abs(c[i] - k * m) < k * v) ? m : 0;
};

/** Finds and decodes a code in a binarized image (1 = dark). */
function locate(b: Uint8Array, w: number, h: number): string | null {
  const dark = (x: number, y: number) => (x >= 0 && y >= 0 && x < w && y < h ? b[(y | 0) * w + (x | 0)] : 0);

  /** Cross-check through (x, y) along (dx, dy): the centre's offset in steps and the pattern's length, or null. */
  const cross = (x: number, y: number, dx: number, dy: number, max: number) => {
    if (!dark(x, y)) return null;
    const c = [0, 0, 0, 0, 0];
    let back = 0;
    for (const s of [-1, 1]) {
      for (let i = 2, k = s < 0 ? 0 : 1; i >= 0 && i <= 4; ) {
        if (dark(x + k * s * dx, y + k * s * dy) === (~i & 1)) {
          if (++c[i] > max) return null;
          k++;
        } else i += s;
      }
      if (s < 0) back = c[2];
    }
    return ratio(c) ? { t: (c[2] - 2 * back + 1) / 2, n: c[0] + c[1] + c[2] + c[3] + c[4] } : null;
  };

  // Finder candidates (§12, step 1): scan each row for 1:1:3:1:1, cross-check down, across, diagonally.
  const found: Finder[] = [];
  for (let y = 0; y < h; y++) {
    const r = [0, 0, 0, 0, 0];
    for (let x = 0, len = 0, prev = b[y * w]; x <= w; x++) {
      const v = x < w ? b[y * w + x] : prev ^ 1;
      if (v == prev) {
        len++;
        continue;
      }
      r.shift();
      r.push(len);
      [prev, len] = [v, 1];
      if (v || !ratio(r)) continue;
      const tot = r[0] + r[1] + r[2] + r[3] + r[4], x0 = (x - r[4] - r[3] - r[2] / 2) | 0;
      const vc = cross(x0, y, 0, 1, tot);
      if (!vc) continue;
      const cy = y + 0.5 + vc.t, hc = cross(x0, cy | 0, 1, 0, tot);
      if (!hc) continue;
      const cx = x0 + 0.5 + hc.t;
      if (!cross(cx | 0, cy | 0, 1, 1, tot)) continue;
      const m = (vc.n + hc.n) / 14, p = found.find((p) => Math.abs(p.x - cx) < 2 * p.m && Math.abs(p.y - cy) < 2 * p.m && Math.abs(p.m - m) < p.m / 2);
      if (!p) found.push({ x: cx, y: cy, m, n: 1 });
      else {
        const n = p.n + 1;
        [p.x, p.y, p.m, p.n] = [(p.x * p.n + cx) / n, (p.y * p.n + cy) / n, (p.m * p.n + m) / n, n];
      }
    }
  }

  // Choose three (step 2): near-equal sizes, a right angle at the top-left, legs of near-equal length.
  const len = (p: Finder, q: Finder) => Math.hypot(q.x - p.x, q.y - p.y);
  const pool = found.filter((p) => p.n > 1).sort((a, b) => b.n - a.n).slice(0, 8);
  const triples: [number, Finder, Finder, Finder][] = [];
  for (let i = 0; i < pool.length; i++)
    for (let j = i + 1; j < pool.length; j++)
      for (let k = j + 1; k < pool.length; k++) {
        const t = [pool[i], pool[j], pool[k]];
        // The top-left is the corner opposite the longest side; then top-right, bottom-left clockwise.
        const o = [len(t[1], t[2]), len(t[0], t[2]), len(t[0], t[1])];
        const a = o.indexOf(Math.max(...o)), tl = t[a];
        let [tr, bl] = t.filter((_, q) => q != a);
        const ux = tr.x - tl.x, uy = tr.y - tl.y, vx = bl.x - tl.x, vy = bl.y - tl.y;
        if (ux * vy - uy * vx < 0) [tr, bl] = [bl, tr];
        const l1 = len(tl, tr), l2 = len(tl, bl), cos = Math.abs(ux * vx + uy * vy) / (l1 * l2);
        const ms = t.map((p) => p.m), spread = Math.max(...ms) / Math.min(...ms);
        if (spread < 1.7 && Math.max(l1 / l2, l2 / l1) < 1.6 && cos < 0.4 && Math.min(l1, l2) > 9 * Math.max(...ms))
          triples.push([cos + Math.abs(l1 - l2) / (l1 + l2) + spread - 1, tl, tr, bl]);
      }
  triples.sort((a, b) => a[0] - b[0]);

  /** From the centre (x, y) along (dx, dy): steps to the end of its dark–light–dark run, 3.5 modules from a finder's centre. */
  const run = (x: number, y: number, dx: number, dy: number, max: number) => {
    for (let k = 0, st = 0; k < max; k++) if ((st & 1) === dark(x + dx * k, y + dy * k) && ++st == 3) return k;
    return NaN;
  };
  const mean = (xs: number[], dflt: number) => {
    const ok = xs.filter((x) => x > 0);
    return ok.length ? ok.reduce((a, b) => a + b) / ok.length : dflt;
  };

  for (const [, tl, tr, bl] of triples.slice(0, 5)) {
    // Module size measured along each axis through the finders (both ways from both ends), then the dimension.
    const along = (p: Finder, q: Finder) => {
      const l = len(p, q), dx = (q.x - p.x) / l, dy = (q.y - p.y) / l;
      return (run(p.x, p.y, dx, dy, p.m * 8) + run(p.x, p.y, -dx, -dy, p.m * 8)) / 7;
    };
    const mx = mean([along(tl, tr), along(tr, tl)], tl.m), my = mean([along(tl, bl), along(bl, tl)], tl.m);
    const d0 = Math.round(((len(tl, tr) / mx + len(tl, bl) / my) / 2 + 7 - 17) / 4) * 4 + 17;
    const queue = [d0, d0 - 4, d0 + 4], tried: number[] = [];
    while (queue.length) {
      const dim = queue.shift()!;
      if (dim < 21 || dim > 177 || tried.includes(dim)) continue;
      tried.push(dim);
      const s = dim - 7, ux = (tr.x - tl.x) / s, uy = (tr.y - tl.y) / s, vx = (bl.x - tl.x) / s, vy = (bl.y - tl.y) / s;
      // Fourth point: the bottom-right alignment pattern's centre (dim-6.5) if found within 8 modules of where the
      // finders put it (a 5×5 template, scaled by the finders' size change for perspective), then the parallelogram's corner (dim-3.5).
      const corners: number[][] = [];
      if (dim > 21) {
        const ex = tl.x + (s - 3) * (ux + vx), ey = tl.y + (s - 3) * (uy + vy), R = Math.ceil(8 * Math.max(Math.hypot(ux, uy), Math.hypot(vx, vy)));
        let best = 23, sx = 0, sy = 0, sn = 0, z = Math.sqrt(tr.m * bl.m) / tl.m;
        for (let y = ey - R; y <= ey + R; y++)
          for (let x = ex - R; x <= ex + R; x++) {
            let sc = 0; // 5×5 template: dark ring, light ring, dark centre
            for (let i = -2; i <= 2; i++) for (let j = -2; j <= 2; j++) sc += +(dark(x + z * (j * ux + i * vx), y + z * (j * uy + i * vy)) == +(Math.max(Math.abs(i), Math.abs(j)) != 1));
            if (sc > best) [best, sx, sy, sn] = [sc, 0, 0, 0];
            if (sc == best) (sx += x), (sy += y), sn++;
          }
        if (sn) corners.push([sx / sn, sy / sn, dim - 6.5]);
      }
      corners.push([tr.x + bl.x - tl.x, tr.y + bl.y - tl.y, dim - 3.5]);
      for (const [x, y, k] of corners) {
        // Perspective transform (§12, step 6): module space to image, through the quad of the four points.
        const T = times(squareToQuad([tl.x, tl.y, tr.x, tr.y, x, y, bl.x, bl.y]), adjugate(squareToQuad([3.5, 3.5, dim - 3.5, 3.5, k, k, 3.5, dim - 3.5])));
        const g = new Uint8Array(dim * dim);
        for (let i = 0; i < dim; i++)
          for (let j = 0; j < dim; j++) {
            const u = j + 0.5, v = i + 0.5, z = T[6] * u + T[7] * v + T[8];
            g[i * dim + j] = dark(Math.floor((T[0] * u + T[1] * v + T[2]) / z), Math.floor((T[3] * u + T[4] * v + T[5]) / z));
          }
        let r: string | number | null = null;
        try {
          r = readGrid(g, dim);
        } catch {
          // ran out of bits: not this grid
        }
        if (typeof r == 'string') return r;
        if (r) {
          queue.unshift(r);
          break;
        }
      }
    }
  }
  return null;
}

/**
 * Hybrid binarizer: an 8×8 block's black point is its mean, or for a flat block half its minimum
 * (or its neighbours' when darker than them); a pixel is dark at or below the mean of the 5×5
 * blocks around its own.
 */
function binarize(g: Uint8Array, w: number, h: number) {
  const bw = (w + 7) >> 3, bh = (h + 7) >> 3, bp = new Float64Array(bw * bh), out = new Uint8Array(w * h);
  for (let by = 0; by < bh; by++)
    for (let bx = 0; bx < bw; bx++) {
      let s = 0, lo = 255, hi = 0, c = 0;
      for (let y = by * 8; y < Math.min(by * 8 + 8, h); y++)
        for (let x = bx * 8; x < Math.min(bx * 8 + 8, w); x++) {
          const v = g[y * w + x];
          s += v;
          c++;
          lo = Math.min(lo, v);
          hi = Math.max(hi, v);
        }
      let a = s / c;
      if (hi - lo <= 24) {
        a = lo / 2;
        if (by && bx) {
          const nb = (bp[(by - 1) * bw + bx] + 2 * bp[by * bw + bx - 1] + bp[(by - 1) * bw + bx - 1]) / 4;
          if (lo < nb) a = nb;
        }
      }
      bp[by * bw + bx] = a;
    }
  for (let by = 0; by < bh; by++)
    for (let bx = 0; bx < bw; bx++) {
      let s = 0, c = 0;
      for (let y = Math.max(0, by - 2); y <= Math.min(bh - 1, by + 2); y++)
        for (let x = Math.max(0, bx - 2); x <= Math.min(bw - 1, bx + 2); x++) (s += bp[y * bw + x]), c++;
      const t = s / c;
      for (let y = by * 8; y < Math.min(by * 8 + 8, h); y++)
        for (let x = bx * 8; x < Math.min(bx * 8 + 8, w); x++) out[y * w + x] = +(g[y * w + x] <= t);
    }
  return out;
}

/** Decodes the QR code in an RGBA image (as from `getImageData`), or returns null. */
export function decodeQr(image: QrImage): string | null {
  const { data, width: w, height: h } = image, n = w * h;
  if (w < 21 || h < 21 || data.length < n * 4) return null;
  // Greyscale (luma); a pixel brighter or darker than all eight neighbours is clamped to them (an
  // isolated speck), then a 3×3 box blur damps what noise is left.
  const g = new Uint8Array(n), src = new Uint8Array(n), t = new Uint16Array(n), off = [-w - 1, -w, -w + 1, -1, 1, w - 1, w, w + 1];
  for (let i = 0; i < n; i++) src[i] = g[i] = (data[i * 4] * 77 + data[i * 4 + 1] * 150 + data[i * 4 + 2] * 29) >> 8;
  for (let y = 1; y < h - 1; y++)
    for (let i = y * w + 1; i < y * w + w - 1; i++) {
      let lo = 255, hi = 0;
      for (const o of off) (lo = Math.min(lo, src[i + o])), (hi = Math.max(hi, src[i + o]));
      g[i] = Math.min(hi, Math.max(lo, src[i]));
    }
  for (let i = 0; i < n; i++) t[i] = g[i % w ? i - 1 : i] + g[i] + g[(i + 1) % w ? i + 1 : i];
  for (let i = 0; i < n; i++) g[i] = (t[i < w ? i : i - w] + t[i] + t[i + w < n ? i + w : i] + 4) / 9;
  // Dark-on-light first, then light-on-dark.
  for (let pass = 0; pass < 2; pass++) {
    if (pass) for (let i = 0; i < n; i++) g[i] = 255 - g[i];
    const r = locate(binarize(g, w, h), w, h);
    if (r != null) return r;
  }
  return null;
}
