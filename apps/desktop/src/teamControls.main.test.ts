// @vitest-environment jsdom
// Team controls (the controller plan, M3.2) on the real main.ts with the fake supervisor: Mission
// Control's row of a running team sends nothing on its first tap; its second sends exactly one
// `interrupt` (Esc, the radar's message) per tab chosen and nothing else, and Stop's closes each
// tab as the user's own close does (`kill` for a live one). No `interrupt` without the feature.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import planFixtures from '../../../crates/kaava-ipc/fixtures/plan_msgs.json';
import runFixtures from '../../../crates/kaava-ipc/fixtures/playbooks_msgs.json';
import { FakeSocket, session, startApp, stubApp } from './testing/fake-socket';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    activate(): void {}
    onContextLoss(): void {}
    dispose(): void {}
  },
}));

const APP = 'C:\\Work\\App';
const PLAN = planFixtures.server.find((f) => f.name === 'plan_full')!.json as Record<string, unknown>;
const RUN = (runFixtures.server.find((e) => e.name === 'run')!.json as { run: Record<string, unknown> & { steps: Array<Record<string, unknown>> } }).run;
const BUSY = '✶ Claude Code';
const waitFor = <T,>(fn: () => T | null | undefined | false, what: string): Promise<T> => vi.waitFor(() => fn() || Promise.reject(new Error(`no ${what} yet`)), { timeout: 5000, interval: 5 }) as Promise<T>;
const button = (label: string): HTMLButtonElement | undefined => [...document.querySelectorAll<HTMLButtonElement>('.mc-run button')].find((b) => b.textContent === label);
const acts = (ws: FakeSocket, from: number): string[] => ws.since(from).filter((m) => /^(interrupt|kill|close|input|compose|set_hold)\b/.test(m));

/** Tabs 2 and 3 (Claude, in App), a run of App's that went to both, 3 Working; Mission Control open. */
async function team(features: string[]): Promise<FakeSocket> {
  const ws = await startApp(['focus', 'kitty', 'pause', 'snapshot', 'signals', 'plan', 'playbooks', ...features]);
  await waitFor(() => ws.sent.some((m) => m.type === 'watch_runs'), 'the runs chunk');
  ws.receive({ type: 'sessions', sessions: [session(2, APP, 'claude'), session(3, APP, 'claude')] });
  ws.receive({ ...PLAN, path: APP });
  ws.receive({ type: 'run', run: { ...RUN, project: APP, steps: RUN.steps.map((s, i) => ({ ...s, sessions: i === 0 ? [2, 3] : [] })) } });
  ws.receive({ type: 'signals', session_id: 3, title: BUSY, cursor_hidden: false });
  (await waitFor(() => document.querySelector<HTMLButtonElement>('#sidebar [data-mission]'), 'Mission Control')).click();
  await waitFor(() => button('Stop…'), 'the team row');
  return ws;
}

beforeEach(() => {
  stubApp();
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("main.ts's team controls", () => {
  it('Interrupt: nothing on the first tap; exactly one `interrupt` for the Working tab on the second', async () => {
    const ws = await team(['interrupt']);
    const from = ws.sent.length;
    const interrupt = await waitFor(() => !button('Interrupt…')?.disabled && button('Interrupt…'), 'Interrupt enabled');
    interrupt.click();
    expect(acts(ws, from)).toEqual([]);
    button('Interrupt S03')!.click();
    expect(acts(ws, from)).toEqual(['interrupt 3']);
  });

  it("Stop: nothing on the first tap; the chosen tabs closed as the user's own close", async () => {
    const ws = await team(['interrupt']);
    const from = ws.sent.length;
    button('Stop…')!.click();
    expect(acts(ws, from)).toEqual([]);
    button('Stop S02 and S03')!.click();
    expect(acts(ws, from)).toEqual(['kill 2', 'kill 3']);
  });

  it('sends no `interrupt` without the feature', async () => {
    const ws = await team([]);
    const from = ws.sent.length;
    expect(button('Interrupt…')!.disabled).toBe(true);
    button('Interrupt…')!.click();
    expect(acts(ws, from)).toEqual([]);
  });
});
