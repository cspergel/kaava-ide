// PH11 and the built app (one `vite build`, about 1 s): the first screen within its budget, the
// review and Peek in chunks of their own, one copy of Preact and signals, the desktop's modules
// shared (not copied), and no network in the built files but this origin.
import { beforeAll, describe, expect, it } from 'vitest';
// @ts-expect-error: a plain .mjs script, no types
import { BUDGETS, measure, overBudget } from '../scripts/size.mjs';
import { CSP } from '../vite.config';

type M = { firstScreen: number; chunks: Record<string, number>; modules: Record<string, string[]>; statics: Record<string, string[]>; text: Record<string, string> };
let m: M;
beforeAll(async () => {
  m = await measure();
}, 60_000);

const allModules = (): string[] => Object.values(m.modules).flat();
const appJs = (): Array<[string, string]> => Object.entries(m.text).filter(([f]) => f.startsWith('assets/') && f.endsWith('.js'));

describe('the phone app, built', () => {
  it(`keeps its first screen within ${BUDGETS.firstScreen / 1000} KB gzip, and each lazy chunk within ${BUDGETS.chunk / 1000} KB`, () => {
    expect(overBudget(m)).toEqual([]);
    expect(m.firstScreen).toBeGreaterThan(5_000); // it measured something real
  });

  it('a budget one byte under what it weighs fails', () => {
    expect(overBudget({ ...m, firstScreen: BUDGETS.firstScreen + 1 })).toHaveLength(1);
    expect(overBudget({ ...m, chunks: { ...m.chunks, X: BUDGETS.chunk + 1 } })).toEqual([`X ${((BUDGETS.chunk + 1) / 1000).toFixed(2)} KB > ${(BUDGETS.chunk / 1000).toFixed(2)} KB`]);
  });

  it('loads the scanner and its decoder (and Preact, which only the scanner uses) only when opened', () => {
    const first = ['index', ...m.statics.index].flatMap((c) => m.modules[c]);
    expect(allModules()).toEqual(expect.arrayContaining(['apps/phone/src/ui/QrScan.tsx', 'apps/phone/src/qr/decode.ts']));
    for (const lazy of ['apps/phone/src/ui/QrScan.tsx', 'apps/phone/src/qr/decode.ts']) expect(first).not.toContain(lazy);
    // The channel itself is in the first screen: a kept pairing connects at once.
    expect(first).toContain('apps/phone/src/channel/noise.ts');
  });

  it("carries nothing of the old companion's views, the desktop's, or xterm.js", () => {
    expect(allModules().filter((x) => /apps\/desktop\/|@tauri-apps|@xterm|apps\/phone\/src\/(ui\/App|model|phone)\.tsx?$/.test(x))).toEqual([]);
  });

  it('asks for no style in its markup, which its CSP would refuse', () => {
    for (const [f, js] of appJs()) expect([f, /setAttribute\(["'`]style|<[a-z]+[^>]* style=/.test(js)]).toEqual([f, false]);
  });
});

describe('no network but the bridge (this origin)', () => {
  it('the page allows connections to this origin only (its CSP)', () => {
    const html = m.text['index.html'];
    expect(html).toContain(`<meta http-equiv="Content-Security-Policy" content="${CSP}" />`);
    expect(CSP).toContain("default-src 'none'");
    expect(CSP).toContain("connect-src 'self'");
    expect(CSP.match(/https?:|wss?:|\*/g)).toBeNull();
  });

  it("the app code opens one connection, the channel's WebSocket to this origin's /channel, and nothing else: no fetch, XHR, event source or beacon", () => {
    const sockets: string[] = [];
    for (const [f, js] of appJs()) {
      expect([f, js.match(/\bfetch\(|XMLHttpRequest|EventSource|sendBeacon|importScripts|RTCPeerConnection/g)]).toEqual([f, null]);
      for (const _ of js.matchAll(/new WebSocket\(/g)) sockets.push(f);
      // Its URL is built from this page's own location (channel/link.ts channelUrl), never a literal.
      if (js.includes('new WebSocket(')) expect(js).toMatch(/\/channel`/);
    }
    expect(sockets).toHaveLength(1);
    expect(sockets[0]).toMatch(/^assets\/index-/);
  });

  // CM-A1: `client_features` is the desktop's alone (main.ts, once after `welcome`); the bridge
  // refuses it from the phone (bridge_allow.json), so the phone's code never sends it.
  it('never sends `client_features`: the word is in none of its built files', () => {
    for (const [f, js] of appJs()) expect([f, js.includes('client_features')]).toEqual([f, false]);
  });

  it("names no other origin anywhere in the built files (but Preact's XML namespaces, which are names, not requests)", () => {
    for (const [f, text] of Object.entries(m.text)) {
      const urls = (text.match(/\b(?:https?|wss?):\/\/[^\s"'`)]*/g) ?? []).filter((u) => !/^http:\/\/www\.w3\.org\/(2000\/svg|1999\/xhtml|1999\/xlink|1998\/Math\/MathML)$/.test(u));
      expect([f, urls]).toEqual([f, []]);
    }
  });

  it('the service worker fetches only this origin (see sw.test.ts), and is the only file that fetches', () => {
    expect(m.text['sw.js']).toContain('self.location.origin');
    expect(m.text['sw.js'].match(/\bfetch\(/g)).toHaveLength(1);
  });
});
