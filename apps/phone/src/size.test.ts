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

  it('loads the review and Peek views, the actions, the alerts, the Build Map summary, the start sheet, the pairing screen, the scanner and its decoder only when opened', () => {
    // `review`: the desktop's review card model, shared by the review view and Approve's sheet.
    expect(Object.keys(m.chunks).sort()).toEqual(['Actions', 'Alerts', 'BuildPlans', 'PairScreen', 'PeekPanel', 'QrScan', 'ReviewPanel', 'StartSheet', 'decode', 'review']);
    const first = ['index', ...m.statics.index].flatMap((c) => m.modules[c]);
    for (const lazy of [
      'apps/desktop/src/state/review.ts', 'apps/desktop/src/ui/PeekScreen.ts', 'apps/phone/src/ui/ReviewPanel.tsx', 'apps/phone/src/ui/PeekPanel.tsx', 'apps/phone/src/ui/StartSheet.tsx', 'apps/phone/src/ui/PairScreen.tsx', 'apps/phone/src/ui/QrScan.tsx', 'apps/phone/src/qr/decode.ts',
      'apps/phone/src/ui/Actions.tsx', 'apps/desktop/src/state/composeLogic.ts', 'apps/phone/src/ui/Alerts.tsx', 'apps/phone/src/ui/BuildPlans.tsx', 'apps/desktop/src/state/buildmap.ts',
    ]) expect(first).not.toContain(lazy);
    // The channel itself is in the first screen: a kept pairing connects at once.
    expect(first).toContain('apps/phone/src/channel/noise.ts');
  });

  it("runs the desktop's own modules, from where they live, and one copy of Preact and signals", () => {
    const mods = allModules();
    for (const shared of ['apps/desktop/src/state/status.ts', 'apps/desktop/src/state/agents.ts', 'apps/desktop/src/protocol.ts', 'apps/desktop/src/state/collisions.ts', 'apps/desktop/src/state/review.ts', 'apps/desktop/src/ui/PeekScreen.ts']) expect(mods).toContain(shared);
    expect(mods.filter((x) => x.includes('apps/desktop/node_modules'))).toEqual([]);
    expect(mods.filter((x) => /node_modules\/.*preact\/dist\/preact\.mjs$/.test(x))).toHaveLength(1);
    expect(mods.filter((x) => /signals-core\/dist\/signals-core\.module\.js$/.test(x))).toHaveLength(1);
    expect(mods.filter((x) => /@preact\/signals\/dist\/signals\.module\.js$/.test(x))).toHaveLength(1);
    // Nothing of the desktop's DOM glue, Tauri or xterm.js.
    expect(mods.filter((x) => /apps\/desktop\/src\/main\.ts$|@tauri-apps|@xterm/.test(x))).toEqual([]);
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
