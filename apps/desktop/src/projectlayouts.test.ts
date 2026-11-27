// @vitest-environment jsdom
// Each project keeps its own layout (DESIGN §7b, "Saved per project"; §4): the real main.ts in the
// real index.html with the fake supervisor. Leaving a project parks its split as it is (the panes,
// which tab is in which, the typing pane, Watch only); coming back brings it back, resuming only
// its panes and fitting only them; the other project's tabs stay paused. Each project's preset
// likewise. Both are kept in `save_layout` (`projects`) and come back on a relaunch.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, session, startApp, stubApp } from './testing/fake-socket';
import type { SessionInfo, TabRecord } from './protocol';
import { parseLayout } from './state/persist';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    activate(): void {}
    onContextLoss(): void {}
    dispose(): void {}
  },
}));

const A = 'C:\\Work\\Alpha';
const B = 'C:\\Work\\Beta';
const FEATURES = ['focus', 'kitty', 'pause', 'snapshot', 'persist'];
const key = (id: number): string => `00000000-0000-4000-8000-${String(id).padStart(12, '0')}`;

const panes = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('#panes .pane:not(.measure)')];
const tabs = (): HTMLButtonElement[] => [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')];
const cells = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('#paneheads .cell')];
const arrangement = (): string | undefined => document.querySelector<HTMLElement>('#panes')!.dataset.split;
/** The sessions on screen, pane by pane (sessions are created in id order: a pane's index + 1 is its id). */
const onScreen = (): number[] => ['a', 'b', 'c', 'd'].flatMap((l) => {
  const p = document.querySelector<HTMLElement>(`#panes .pane.active.split-${l}`);
  return p ? [panes().indexOf(p) + 1] : [];
});
/** Each pane header: [typing, Watch only]. */
const heads = (): boolean[][] => cells().map((c) => [c.classList.contains('typing'), c.classList.contains('watch')]);
const sent = (ws: FakeSocket, from: number): string[] => ws.since(from).filter((m) => !m.startsWith('resize'));
const menuRow = (label: string): HTMLButtonElement => {
  const row = [...document.querySelectorAll<HTMLButtonElement>('#overlays [role^="menuitem"]')].find((b) => b.querySelector('.lbl')?.firstChild?.textContent === label);
  // What the page was like, for a failure seen once under load: the Split button disabled (no tab
  // shown yet), the menu not open, or open without the row.
  if (!row) {
    const btn = document.querySelector<HTMLButtonElement>('#tab-actions .split-btn');
    const rows = [...document.querySelectorAll('#overlays [role^="menuitem"] .lbl')].map((l) => l.textContent).join(' | ');
    throw new Error(`no menu row ${label}: Split button ${btn ? (btn.disabled ? 'disabled' : 'enabled') : 'missing'}, tabs ${tabs().length}, active ${tabs().filter((t) => t.classList.contains('active')).length}, rows [${rows}]`);
  }
  return row;
};
const split = (label: string): void => {
  document.querySelector<HTMLButtonElement>('#tab-actions .split-btn')!.click();
  menuRow(label).click();
};
const lock = (pane: number): void => cells()[pane].querySelector<HTMLButtonElement>('[aria-label="Watch only: refuse typing in this pane"]')!.click();
/** A project's row in the sidebar clicked (by its key: the row has no words while Focus collapses it). */
const project = (name: string): void => [...document.querySelectorAll<HTMLElement>('#sidebar [data-project]')].find((el) => el.dataset.project === `c:\\work\\${name.toLowerCase()}`)!.click();
const preset = (layout: 'focus' | 'agents'): void => document.querySelector<HTMLButtonElement>(`[data-layout-option="${layout}"]`)!.click();
const layout = (): string | undefined => document.querySelector<HTMLElement>('#app')!.dataset.layout;
const attached = (ws: FakeSocket, ids: number[], cwd: string): void => {
  for (const id of ids) ws.receive({ type: 'attached', session: { ...session(id, cwd), key: key(id) }, kitty_flags: 0, catch_up: true });
};

let idle: { runIdle: () => void };
beforeEach(() => {
  idle = stubApp();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

/**
 * Alpha (sessions 1, 2, 3) stacked: 1 Watch only in the top pane, 2 typing below; Beta (4, 5) not
 * on screen.
 */
async function alphaStacked(ws?: FakeSocket): Promise<FakeSocket> {
  if (!ws) {
    ws = await startApp();
    ws.receive({ type: 'sessions', sessions: [session(1, A), session(2, A), session(3, A), session(4, B), session(5, B)] });
  }
  // As the supervisor sends it, with the session's key (a relaunch saves the panes by it).
  ws.receive({ type: 'attached', session: { ...session(1, A), key: key(1) }, kitty_flags: 0, cols: 80, rows: 24 });
  split('Stacked');
  attached(ws, [2], A);
  lock(0); // the typing pane locked: the keyboard goes to pane 2 (session 2)
  expect([arrangement(), onScreen(), heads()]).toEqual(['stacked', [1, 2], [[false, true], [true, false]]]);
  return ws;
}

describe('each project keeps its own split', () => {
  it('leaving a project parks its split (its panes paused); coming back brings it back as it was, resuming and fitting only its panes', async () => {
    const ws = await alphaStacked();
    let from = ws.sent.length;
    project('Beta');
    expect(sent(ws, from), 'Alpha paused, Beta shown alone').toEqual(['pause 1', 'pause 2', 'resume 4', 'focus 4']);
    expect(arrangement()).toBeUndefined();
    attached(ws, [4], B);
    // Beta's own split: side by side, 4 and 5.
    split('Side by side');
    attached(ws, [5], B);
    expect([arrangement(), onScreen()]).toEqual(['side', [4, 5]]);

    const { FitAddon } = await import('@xterm/addon-fit');
    const fits: number[] = [];
    vi.spyOn(FitAddon.prototype, 'fit').mockImplementation(function (this: { _terminal?: { element?: HTMLElement } }) {
      fits.push(panes().indexOf(this._terminal!.element!.parentElement!) + 1);
    });
    // A hidden tab of Alpha at another size (its snapshot drawn in the background at 100 x 30): an
    // idle refit of the hidden tabs would resize it, and count.
    ws.receive({ type: 'attached', session: { ...session(3, A), key: key(3) }, kitty_flags: 0, cols: 100, rows: 30 });
    ws.receiveOutput(3, 'its snapshot');
    await new Promise((r) => setTimeout(r, 50)); // the snapshot's size is taken once xterm.js has parsed it
    // Every fit and every hidden tab's resize to the shown one's size (the perf harness's count).
    const { counters } = await import('./state/store');
    const fitCount = counters.fit;
    from = ws.sent.length;
    project('Alpha');
    // Beta's panes paused, Alpha's two resumed (not 3, which is in neither), the typing pane focused.
    expect(sent(ws, from)).toEqual(['pause 4', 'pause 5', 'resume 1', 'resume 2', 'focus 2']);
    expect([arrangement(), onScreen(), heads()]).toEqual(['stacked', [1, 2], [[false, true], [true, false]]]);
    expect(document.activeElement).toBe(panes()[1].querySelector('textarea'));
    idle.runIdle();
    expect(fits.sort(), 'only the panes that came on screen').toEqual([1, 2]);
    expect(counters.fit - fitCount, 'and nothing refitted in idle time').toBe(2);
    attached(ws, [1, 2], A);

    from = ws.sent.length;
    fits.length = 0;
    project('Beta');
    expect(sent(ws, from)).toEqual(['pause 1', 'pause 2', 'resume 4', 'resume 5', 'focus 4']);
    expect([arrangement(), onScreen(), heads()]).toEqual(['side', [4, 5], [[true, false], [false, false]]]);
    idle.runIdle();
    expect(fits.sort()).toEqual([4, 5]);
  });

  it("a project's tab activated from elsewhere brings its split back: in it, it takes the keyboard (not a Watch-only pane); off it, it goes into the typing pane", async () => {
    const ws = await alphaStacked();
    project('Beta');
    attached(ws, [4], B);
    // Session 1, the Watch-only pane's (a hidden tab's button, as the queue or a toast activates it).
    let from = ws.sent.length;
    tabs()[0].click();
    expect(sent(ws, from)).toEqual(['pause 4', 'resume 1', 'resume 2', 'focus 2']);
    expect([onScreen(), heads()], 'the keyboard stays in the pane that types').toEqual([[1, 2], [[false, true], [true, false]]]);
    attached(ws, [1, 2], A);
    project('Beta');
    attached(ws, [4], B);
    // Session 3, in no pane: it takes the typing pane's place (2 stays paused).
    from = ws.sent.length;
    tabs()[2].click();
    expect(sent(ws, from)).toEqual(['pause 4', 'resume 1', 'resume 3', 'focus 3']);
    expect([arrangement(), onScreen(), heads()]).toEqual(['stacked', [1, 3], [[false, true], [true, false]]]);
  });

  it("a tab closed while its project is away leaves that project's split; with one pane left there is none", async () => {
    const ws = await startApp();
    ws.receive({ type: 'sessions', sessions: [session(1, A), session(2, A), session(3, A), session(4, B)] });
    ws.receive({ type: 'attached', session: session(1, A), kitty_flags: 0, cols: 80, rows: 24 });
    split('One + two');
    attached(ws, [2, 3], A);
    project('Beta');
    attached(ws, [4], B);
    const close = (id: number): void => {
      tabs()[id - 1].querySelector<HTMLElement>('.close')!.click();
      ws.receive({ type: 'exited', session_id: id, exit_code: 0 });
      tabs()[id - 1].querySelector<HTMLElement>('.close')!.click();
    };
    close(3);
    let from = ws.sent.length;
    project('Alpha');
    expect(sent(ws, from)).toEqual(['pause 4', 'resume 1', 'resume 2', 'focus 1']);
    expect([arrangement(), onScreen()]).toEqual(['side', [1, 2]]);
    attached(ws, [1, 2], A);
    project('Beta');
    close(2);
    from = ws.sent.length;
    project('Alpha');
    expect(sent(ws, from)).toEqual(['pause 4', 'resume 1', 'focus 1']);
    expect(arrangement()).toBeUndefined();
  });
});

describe('each project keeps its own preset', () => {
  it('a preset chosen in a project comes back with it; a project with none keeps the one on screen', async () => {
    const ws = await startApp();
    ws.receive({ type: 'sessions', sessions: [session(1, A), session(4, B), session(6, 'C:\\Work\\Gamma')] });
    ws.receive({ type: 'attached', session: session(1, A), kitty_flags: 0, cols: 80, rows: 24 });
    expect(layout()).toBe('agents');
    preset('focus');
    project('Beta');
    expect(layout(), 'Beta has none of its own').toBe('focus');
    preset('agents');
    project('Alpha');
    expect(layout()).toBe('focus');
    project('Gamma');
    expect(layout()).toBe('focus');
    project('Beta');
    expect(layout()).toBe('agents');
  });
});

describe('kept with the layout, and brought back on a relaunch', () => {
  const live = (id: number, cwd: string): SessionInfo => ({ ...session(id, cwd), key: key(id) });
  const tab = (id: number, position: number, cwd: string): TabRecord => ({ position, session_key: key(id), project: cwd });
  const all = (): SessionInfo[] => [live(1, A), live(2, A), live(3, A), live(4, B), live(5, B)];
  const keptTabs = (): TabRecord[] => [tab(1, 0, A), tab(2, 1, A), tab(3, 2, A), tab(4, 3, B), tab(5, 4, B)];
  async function relaunch(layoutRecord?: unknown): Promise<FakeSocket> {
    const ws = await startApp(FEATURES);
    ws.receive({ type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, tabs: keptTabs(), settings: {}, ...(layoutRecord ? { layout: layoutRecord } : {}) });
    ws.receive({ type: 'sessions', sessions: all() });
    return ws;
  }
  const lastLayout = (ws: FakeSocket): Record<string, unknown> => ws.sent.filter((m) => m.type === 'save_layout').at(-1)!.layout as Record<string, unknown>;

  it("save_layout holds the other projects' splits and presets by project; a relaunch parks them, and the project comes back split", async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const ws = await relaunch();
    await alphaStacked(ws);
    preset('focus');
    project('Beta');
    await vi.advanceTimersByTimeAsync(400);
    const saved = lastLayout(ws);
    expect(saved).toMatchObject({
      v: 1, preset: 'focus', split: null, shown: key(4),
      projects: { 'c:\\work\\alpha': { preset: 'focus', split: { arrangement: 'stacked', panes: [key(1), key(2)], typing: 1, locked: [true, false] } } },
    });
    vi.useRealTimers();

    const again = await relaunch(saved);
    expect(arrangement(), 'Beta shown alone, as it was').toBeUndefined();
    expect(tabs().filter((t) => t.classList.contains('active')).map((t) => tabs().indexOf(t) + 1)).toEqual([4]);
    const from = again.sent.length;
    project('Alpha');
    expect(sent(again, from)).toEqual(['pause 4', 'resume 1', 'resume 2', 'focus 2']);
    expect([arrangement(), onScreen(), heads(), layout()]).toEqual(['stacked', [1, 2], [[false, true], [true, false]], 'focus']);
  });

  it('a record an older build saved (one split, no projects) loads as before; one project of a newer record that does not read is left out alone', async () => {
    await relaunch({ v: 1, preset: 'agents', split: { arrangement: 'side', panes: [key(4), key(5)], typing: 0, locked: [false, false] }, shown: key(4) });
    expect([arrangement(), onScreen()]).toEqual(['side', [4, 5]]);
    project('Alpha');
    expect(arrangement(), 'Alpha has no split of its own').toBeUndefined();
    const record = parseLayout({
      v: 1, preset: 'agents', split: null, shown: null,
      projects: { a: { split: { arrangement: 'cols4', panes: ['x', 'y', 'z', 'w'], typing: 0, locked: [false, false, false, false] } }, b: { preset: 'focus' }, c: 'junk' },
    });
    expect(record?.projects).toEqual({ b: { preset: 'focus' } });
  });
});
