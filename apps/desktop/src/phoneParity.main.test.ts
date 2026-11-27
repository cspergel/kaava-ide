// @vitest-environment jsdom
// The phone shows the PC's words (the phone companion plan, PH8): the same supervisor messages run
// through the real main.ts (the fake supervisor, Tauri mocked, the window not focused: nobody at
// the PC, which is when the phone is looked at) and through the phone's own model
// (apps/phone/src/model.ts, the desktop's status.ts inside). After each step, every tab's chip and
// accessible name ("Fixing the build: Needs you") and every project row's name and counts are the
// same on both.
//
// What the phone can't know, and so isn't compared: which tab the PC shows with its window
// focused (a turn ending there is Idle on the PC, Done on the phone), and a session gone from a
// later list (the PC keeps its tab, ended, after its own supervisor restarted; the phone forgets
// it, as a tab closed on the PC). The PC's own kills are compared: the supervisor marks the exit
// Kaava caused (`exited`'s `killed`), so the phone shows Ended, as the PC does.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { parseInMsg } from '../../phone/src/bridge';
import { PhoneModel } from '../../phone/src/model';
import { FakeSocket, startApp, stubApp } from './testing/fake-socket';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));
const win = vi.hoisted(() => ({
  minimize: async () => {},
  toggleMaximize: async () => {},
  close: async () => {},
  isMaximized: async () => false,
  onResized: async () => () => {},
  listen: async () => () => {},
}));
vi.mock('./appwindow', () => ({ getCurrentWindow: () => win }));

const APP = 'C:\\Work\\App';
const SITE = 'C:\\Work\\Site';
const OTHER_APP = 'D:\\Old\\App'; // a second "App": both sides name it with its parent folder
const key = (n: number): string => `0000000${n}-0000-4000-8000-00000000000${n}`;
const s = (id: number, cwd: string, program: 'claude' | 'shell' = 'claude', extra: object = {}) => ({
  session_id: id, title: `S0${id} · ${program === 'claude' ? 'Claude Code' : 'Shell'}`, program, alive: true, exit_code: null, cwd, key: key(id), ...extra,
});
const sig = (id: number, title: string, hidden = false): object => ({ type: 'signals', session_id: id, title, cursor_hidden: hidden });

/** The desktop's saved tabs, out of list order, with chips for some (a relaunch's). */
const STATE = {
  type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, settings: {},
  tabs: [{ position: 0, session_key: key(3) }, { position: 1, session_key: key(1) }, { position: 2, session_key: key(2) }, { position: 3, session_key: key(6) }],
  layout: { v: 1, preset: 'agents', split: null, shown: null, chips: { [key(3)]: 2, [key(1)]: 2, [key(6)]: 4 } },
};
const SESSIONS = {
  type: 'sessions',
  sessions: [
    s(1, APP), s(2, APP), s(3, APP), s(4, SITE), s(5, SITE, 'shell'), s(7, OTHER_APP),
    // Restored and ended: one the saved tabs name (shown), one they don't (removed by the PC).
    s(6, APP, 'claude', { alive: false, exit_code: null, restored: { screen: 'saved', lost: true } }),
    s(8, SITE, 'claude', { alive: false, exit_code: 0, restored: { screen: 'none', lost: false } }),
  ],
};

/** Each step: messages, both sides fed them, then compared. */
const STEPS: Array<[string, object[]]> = [
  ['the first signals', [sig(1, '◐ Leading the build'), sig(2, '✳ Claude Code'), sig(3, '◐ Running the tests'), sig(4, '✳ Site copy'), sig(5, 'pwsh'), sig(7, '◐ Old work')]],
  ['a permission dialog', [sig(3, '✳ Running the tests', true)]],
  ['a turn ends nobody is looking at', [sig(1, '✳ Leading the build')]],
  ['answered, working again', [sig(3, '◐ Running the tests')]],
  ['the spinner turns', [sig(3, '◑ Running the tests')]],
  ['a crash and a clean exit', [{ type: 'exited', session_id: 4, exit_code: 3 }, { type: 'exited', session_id: 5, exit_code: 0 }]],
  ['a new tab, then its first turn', [{ type: 'spawned', session: s(9, APP) }, sig(9, '◐ New work')]],
  ['Approve on the PC', [{ type: 'reviewed', session_id: 1, at: 1_795_788_000_000 }]],
  ['a bell and progress say nothing alone', [{ type: 'signals', session_id: 2, bell: true, progress: { state: 1, value: 40 } }]],
  ['the same list again changes nothing', [{ ...SESSIONS, sessions: [...SESSIONS.sessions, s(9, APP)] }]],
  ['an exit the list brings', [{ ...SESSIONS, sessions: [...SESSIONS.sessions.map((x) => (x.session_id === 2 ? { ...x, alive: false, exit_code: 1 } : x)), s(9, APP)] }]],
];

interface Seen {
  tabs: string[];
  rows: string[];
}

const desktop = (): Seen => ({
  tabs: [...document.querySelectorAll<HTMLElement>('#tabs button.tab')].map((b) => `${b.querySelector('.chip')!.textContent} ${b.getAttribute('aria-label')}`),
  rows: [...document.querySelectorAll<HTMLElement>('.proj')].map((r) => r.getAttribute('aria-label')!),
});

/** The phone's in the desktop's tab order (its chips' order within a project, projects as first seen). */
function phone(m: PhoneModel, order: number[]): Seen {
  const v = m.view();
  return {
    tabs: order.filter((id) => v.sessions.has(id)).map((id) => `${v.sessions.get(id)!.chip} ${v.sessions.get(id)!.label}`),
    rows: v.projects.map((p) => p.label),
  };
}

let focused = false;
beforeEach(() => {
  stubApp();
  focused = false;
  vi.spyOn(document, 'hasFocus').mockImplementation(() => focused);
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

async function same(m: PhoneModel, what: string): Promise<void> {
  // The desktop publishes within 250 ms (store.ts PUBLISH_MS): bounded at 1 s.
  const tabOrder = (): number[] => {
    // The desktop's tabs carry no id; the phone's order is its sessions' as the desktop created them.
    return [...m.view().sessions.keys()];
  };
  await vi
    .waitFor(() => {
      const d = desktop();
      const p = phone(m, tabOrder());
      return JSON.stringify(d) === JSON.stringify(p) ? true : Promise.reject(new Error('not yet'));
    }, { timeout: 1000, interval: 10 })
    .catch(() => {});
  expect([what, phone(m, tabOrder())]).toEqual([what, desktop()]);
  seen.push(...desktop().tabs);
}
const seen: string[] = [];

describe("the phone's words are the PC's", () => {
  it('for the same messages: every tab (chip and name) and every project row, step by step', async () => {
    const ws: FakeSocket = await startApp(['focus', 'kitty', 'pause', 'snapshot', 'persist', 'signals', 'review']);
    window.dispatchEvent(new Event('blur')); // nobody at the PC
    const m = new PhoneModel();
    let at = 1_795_788_000_000;
    const both = (msg: object): void => {
      ws.receive(msg);
      m.take(parseInMsg(JSON.stringify(msg))!, (at += 1000));
    };
    m.take(parseInMsg(JSON.stringify({ type: 'welcome_phone', v: 1, pc_name: 'Desk', features: ['signals', 'review'], transport: 'tailscale', pc: 'awake' }))!, at);
    both(STATE);
    both(SESSIONS);
    await vi.waitFor(() => (document.querySelectorAll('#tabs button.tab').length === 7 ? true : Promise.reject(new Error('no tabs yet'))), { timeout: 5000, interval: 5 });
    await same(m, 'restored');
    // The restored tab no saved tab named is not shown on either.
    expect(m.view().sessions.has(8)).toBe(false);
    for (const [what, msgs] of STEPS) {
      for (const x of msgs) both(x);
      await same(m, what);
    }
    // The PC kills a working tab (its close button): main.ts sends `kill`, and the supervisor's
    // `exited` says Kaava ended it. A killed Claude exits with a non-zero code: Ended on both, not
    // Failed on the phone.
    const old = [...document.querySelectorAll<HTMLElement>('#tabs button.tab')].find((b) => b.getAttribute('aria-label')?.startsWith('Old work'));
    expect(old?.getAttribute('aria-label')).toBe('Old work: Working');
    const sentBefore = ws.sent.length;
    old!.querySelector<HTMLElement>('.close')!.click();
    expect(ws.sent.slice(sentBefore)).toContainEqual({ type: 'kill', session_id: 7 });
    both({ type: 'exited', session_id: 7, exit_code: 3221225786, killed: true });
    await same(m, 'the PC kills a working tab');
    expect(m.view().sessions.get(7)!.label).toBe('Old work: Ended');
    // It compared something real: every state on the way, and the chips the layout kept.
    const words = seen.join('\n');
    for (const w of ['Needs you', 'Done', 'Working', 'Failed', 'Ended when Kaava closed']) expect(words).toContain(w);
    expect(desktop().tabs[0]).toMatch(/^2 /);
  }, 30_000);
});
