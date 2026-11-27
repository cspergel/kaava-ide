// What pairing reads and says (the phone companion plan, §2.2, CP5; Task 6), pure:
// - the QR's URL fragment, `#pair=v1.<secret, 16 bytes, base64url>.<transport hint>`: a browser never
//   sends a fragment to the server, so neither the Tailscale host nor any static host sees it;
// - the typed code, read as Crockford's base 32 (crates/kaava-ipc/src/phone_pair.rs normalize_code;
//   both held to crates/kaava-ipc/fixtures/pair_codes.json);
// - the words for each way a pairing ends, and the name the phone suggests for itself.
//
// Task 0's spike (2026-11-27): the user's iPhone runs the app in an in-app browser (WKWebView) with
// no BarcodeDetector and storage that "may be cleared", so the typed code is always offered, and
// pairing again must take seconds.

import type { Bytes } from './noise';

export const CODE_LENGTH = 10;
const ALPHABET = '0123456789ABCDEFGHJKMNPQRSTVWXYZ';

/** A typed code, or null unless exactly 10 characters of the alphabet are left. */
export function normalizeCode(typed: string): string | null {
  let out = '';
  for (const ch of typed) {
    let c = ch.toUpperCase();
    if (c === ' ' || c === '-') continue;
    if (c === 'O') c = '0';
    else if (c === 'I' || c === 'L') c = '1';
    if (c.length !== 1 || !ALPHABET.includes(c)) return null;
    out += c;
  }
  return out.length === CODE_LENGTH ? out : null;
}

/** `ABCDE-FGHJK`. */
export const formatCode = (code: string): string => (code.length === CODE_LENGTH ? `${code.slice(0, 5)}-${code.slice(5)}` : code);

function fromB64url(s: string): Bytes | null {
  if (!/^[A-Za-z0-9_-]*$/.test(s)) return null;
  try {
    const bin = atob(s.replace(/-/g, '+').replace(/_/g, '/') + '='.repeat((4 - (s.length % 4)) % 4));
    return Uint8Array.from(bin, (c) => c.charCodeAt(0));
  } catch {
    return null;
  }
}

/** The QR's fragment: its 16-byte secret and transport hint, or null for anything else. */
export function parseFragment(hash: string): { secret: Bytes; hint: string | null } | null {
  const m = /^#pair=v1\.([A-Za-z0-9_-]{22})(?:\.([a-z]{1,8}))?$/.exec(hash);
  if (!m) return null;
  const secret = fromB64url(m[1]);
  return secret && secret.length === 16 ? { secret, hint: m[2] ?? null } : null;
}

/** Why a pairing ended (the bridge's `pair_refused` reasons, and the phone's own). */
export type PairEnd = 'expired' | 'tries' | 'cancelled' | 'replaced' | 'left' | 'failed' | 'paired';

/** The words for a pairing that didn't happen: what happened, and what to do. */
export function pairEndWords(reason: PairEnd | 'wrong_code' | 'unreachable'): string {
  switch (reason) {
    case 'expired':
      return 'The code expired. On the PC, choose Pair a phone again for a new one.';
    case 'tries':
      return 'Too many tries: that code no longer works. Make a new one on the PC.';
    case 'cancelled':
      return 'Cancelled on the PC.';
    case 'replaced':
      return 'A newer code was made on the PC: use that one.';
    case 'left':
    case 'failed':
      return 'The pairing stopped before it finished. Try again with a new code.';
    case 'wrong_code':
      return "The PC didn't take that code. Check it, or make a new one on the PC.";
    case 'unreachable':
      return "Can't reach Kaava on the PC. Is Phone on in Customize, and is this page open through the PC's address?";
    case 'paired':
      return 'Paired.';
  }
}

/** A name for this phone the user can change on the PC: its kind and browser, from the user agent. */
export function suggestedName(ua: string): string {
  const os = /iPhone/.test(ua) ? 'iPhone' : /iPad/.test(ua) ? 'iPad' : /Android/.test(ua) ? 'Android' : /Windows/.test(ua) ? 'Windows' : /Mac OS X/.test(ua) ? 'Mac' : 'Phone';
  const browser = /CriOS|Chrome\//.test(ua) && !/Edg/.test(ua) ? 'Chrome' : /Edg/.test(ua) ? 'Edge' : /FxiOS|Firefox\//.test(ua) ? 'Firefox' : /Safari\//.test(ua) ? 'Safari' : /AppleWebKit/.test(ua) ? 'app' : '';
  return browser ? `${os} (${browser})` : os;
}
