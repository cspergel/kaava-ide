// @vitest-environment jsdom
// Several folders in one Claude, Mission Control and the Build Map chip with project binders (the
// binders plan, Task 8; PB11, PB13): the real main.ts with the fake supervisor.
// - Give this session the project's other folders…: offered for a linked, Idle Claude tab in a
//   binder of more than one folder; the composer opens to it with one `/add-dir` line per other
//   folder; nothing is sent.
// - The header's chip is the primary folder's plan, also for an explicit binder; Mission Control
//   has one row per binder and a sub-line for each other folder with a plan.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import planFixtures from '../../../crates/kaava-ipc/fixtures/plan_msgs.json';
import { FakeSocket, startApp, stubApp } from './testing/fake-socket';
import type { SessionInfo } from './protocol';
import type { BinderRecord, MembershipEntry } from './binders/proto';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    activate(): void {}
    onContextLoss(): void {}
    dispose(): void {}
  },
}));

const FEATURES = ['focus', 'kitty', 'pause', 'snapshot', 'persist', 'signals', 'agent_link', 'compose', 'plan', 'binders'];
const API = 'C:\\Work\\Shop\\api';
const WEB = 'C:\\Work\\Shop\\web';
const INFRA = 'C:\\My Work\\infra';
const key = (id: number): string => `00000000-0000-4000-8000-${String(id).padStart(12, '0')}`;
const session = (id: number, cwd: string, program: 'shell' | 'claude' = 'shell'): SessionInfo => ({
  session_id: id, title: `S${String(id).padStart(2, '0')} · ${program === 'claude' ? 'Claude' : 'Shell'}`, program, alive: true, exit_code: null, cwd, key: key(id),
});
const SHOP: BinderRecord = { id: 'shop', name: 'Shop', explicit: true, open: true, position: 0, roots: [{ path: API }, { path: WEB }, { path: INFRA }] };
const entry = (session_id: number, binder_id: string): MembershipEntry => ({ session_id, binder_id, via: 'root' });
const PLAN = planFixtures.server.find((f) => f.name === 'plan_full')!.json as Record<string, unknown>;
const types = (ws: FakeSocket): string[] => ws.sent.map((m) => String(m.type));
const waitFor = <T,>(fn: () => T | null | undefined, what: string): Promise<T> => vi.waitFor(() => fn() ?? Promise.reject(new Error(`no ${what} yet`)), { timeout: 1000 });
const FILL = 'Give this session the project’s other folders…';
const fillRow = (): HTMLButtonElement | undefined => [...document.querySelectorAll<HTMLButtonElement>('#overlays [role="menuitem"]')].find((b) => b.querySelector('.lbl')?.textContent === FILL);

async function boot(sessions: SessionInfo[], entries: MembershipEntry[], binders: BinderRecord[] = [SHOP]): Promise<FakeSocket> {
  const ws = await startApp(FEATURES);
  await vi.waitFor(() => expect(types(ws)).toContain('watch_binders'), { timeout: 1000 });
  ws.receive({ type: 'binders', binders });
  ws.receive({ type: 'membership', entries });
  await vi.waitFor(() => expect(types(ws)).toContain('load_state'), { timeout: 1000 });
  ws.receive({ type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, tabs: sessions.map((s, i) => ({ position: i, session_key: s.key!, project: s.cwd })), settings: {} });
  ws.receive({ type: 'sessions', sessions });
  return ws;
}

/** Tab 1, Claude in api, linked and Idle (its first output drawn); its ⋯ menu opened. */
async function idleLinkedClaude(ws: FakeSocket): Promise<void> {
  ws.receive({ type: 'attached', session: session(1, API, 'claude'), kitty_flags: 0, catch_up: true });
  ws.receive({ type: 'link', session_id: 1, link: { state: 'linked' } });
  ws.receiveOutput(1, 'ready\r\n');
  await vi.waitFor(() => expect(document.querySelector('#tabs button.tab .st-idle')).not.toBeNull(), { timeout: 1000 });
  document.querySelector<HTMLButtonElement>('#strip [data-opens="session"]')!.click();
}

beforeEach(() => {
  stubApp();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

describe("Give this session the project's other folders… (PB11)", () => {
  it('fills the composer to that tab with one `/add-dir` per other folder, quoted when it has a space; nothing is sent', async () => {
    const ws = await boot([session(1, API, 'claude')], [entry(1, 'shop')]);
    await idleLinkedClaude(ws);
    const row = await waitFor(fillRow, 'the fill row');
    const from = ws.sent.length;
    row.click();
    const area = await waitFor(() => document.querySelector<HTMLTextAreaElement>('#composer textarea[aria-label="Message"]'), 'the composer');
    expect(area.value).toBe(`/add-dir ${WEB}\n/add-dir "${INFRA}"`);
    await new Promise((r) => setTimeout(r, 200)); // the composer's logic loaded meanwhile: still nothing sent
    expect(ws.sent.slice(from).filter((m) => m.type === 'input' || m.type === 'compose'), 'nothing sent until Enter').toEqual([]);
  });

  it('is not offered while the tab is Working', async () => {
    const ws = await boot([session(1, API, 'claude')], [entry(1, 'shop')]);
    ws.receive({ type: 'attached', session: session(1, API, 'claude'), kitty_flags: 0, catch_up: true });
    ws.receive({ type: 'link', session_id: 1, link: { state: 'linked' } });
    ws.receive({ type: 'signals', session_id: 1, title: '◐ Busy', cursor_hidden: true });
    await vi.waitFor(() => expect(document.querySelector('#tabs button.tab .st-working')).not.toBeNull(), { timeout: 1000 });
    document.querySelector<HTMLButtonElement>('#strip [data-opens="session"]')!.click();
    await new Promise((r) => setTimeout(r, 100)); // the UI chunk's time to draw its rows
    expect(fillRow()).toBeUndefined();
  });

  it('is not offered in a project of one folder', async () => {
    const ws = await boot([session(1, API, 'claude')], [entry(1, 'one')], [{ id: 'one', explicit: false, open: true, roots: [{ path: API }] }]);
    await idleLinkedClaude(ws);
    await new Promise((r) => setTimeout(r, 100));
    expect(fillRow()).toBeUndefined();
  });
});

describe('the Build Map chip and Mission Control (PB13)', () => {
  it("the header's chip is the primary folder's plan, whichever folder the shown tab is in; Mission Control has a sub-line for another folder's plan", async () => {
    const ws = await boot([session(1, API), session(2, WEB)], [entry(1, 'shop'), entry(2, 'shop')]);
    const watched = ws.sent.filter((m) => m.type === 'watch_plan').map((m) => m.path);
    expect(watched.sort(), 'each folder of the binder is watched').toEqual([API, WEB, INFRA].sort());
    ws.receive({ ...PLAN, path: API });
    const chip = await waitFor(() => document.querySelector<HTMLElement>('#header [data-plan-chip=""]'), 'the chip');
    expect(chip.textContent).toBe('Phase 1/2 · 1/2');
    ws.receive({ ...PLAN, path: WEB, plan: { ...(PLAN.plan as Record<string, unknown>), tasks: [{ id: '1.1', phase: '1', name: 'Schema', state: 'working' }] } });
    [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')][1].click(); // web's tab
    expect(document.querySelector('#header [data-plan-chip=""]')!.textContent, 'still the primary folder’s').toBe('Phase 1/2 · 1/2');
    document.querySelector<HTMLButtonElement>('#sidebar [data-mission]')!.click();
    const sub = await waitFor(() => document.querySelector<HTMLElement>('.mc-sub'), 'the sub-line');
    expect([...document.querySelectorAll('.mc-row .mc-name')].map((n) => n.textContent), 'one row for the binder').toEqual(['Shop']);
    expect(sub.textContent).toBe('└ web · Phase 1/2 · 0/1');
    expect(document.querySelectorAll('.mc-sub'), 'infra has no plan: no line').toHaveLength(1);
  });
});
