// @vitest-environment jsdom
// Project binders in the app (the binders plan, Task 5): the real main.ts in the real index.html
// with the fake supervisor listing FEATURE_BINDERS.
// - At a welcome the first `binders` and `membership` come before the state and the list (bounded),
//   so each tab is made in its binder's project.
// - A tab's project is its binder's; a membership change moves it, and a tab on screen is followed.
// - A binder made explicit moves its layout once: its parked split goes with it, and is saved
//   under `binders`; a relaunch brings every binder's preset, split, tab shown and row back as saved.
// - A project switch does no binder work; a closed binder costs nothing.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, startApp, stubApp } from './testing/fake-socket';
import type { SessionInfo, TabRecord } from './protocol';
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

const FEATURES = ['focus', 'kitty', 'pause', 'snapshot', 'persist', 'binders'];
const API = 'C:\\Work\\Shop\\api';
const WEB = 'C:\\Work\\Shop\\web';
const NOTES = 'C:\\Work\\Notes';
const key = (id: number): string => `00000000-0000-4000-8000-${String(id).padStart(12, '0')}`;
const session = (id: number, cwd: string, program: 'shell' | 'claude' = 'shell'): SessionInfo => ({
  session_id: id, title: `S${String(id).padStart(2, '0')} · ${program === 'claude' ? 'Claude' : 'Shell'}`, program, alive: true, exit_code: null, cwd, key: key(id),
});
const SHOP: BinderRecord = { id: 'shop', name: 'Shop', explicit: true, open: true, position: 0, roots: [{ path: API }, { path: WEB }] };
const NOTES_B: BinderRecord = { id: 'notes', explicit: false, open: true, position: 1, roots: [{ path: NOTES }] };
const OLD: BinderRecord = { id: 'old', name: 'Old', explicit: true, open: false, roots: [{ path: 'D:\\Old' }], last_opened_at: 1 };
const entry = (session_id: number, binder_id: string, via: MembershipEntry['via'] = 'root'): MembershipEntry => ({ session_id, binder_id, via });

const rows = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('#sidebar [data-project]')];
const rowNames = (): string[] => rows().map((r) => r.querySelector('.name')?.textContent ?? '');
const row = (project: string): HTMLElement => rows().find((r) => r.dataset.project === project)!;
const visibleTabs = (): number[] => [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')].filter((b) => !b.hidden).map((b) => Number(b.querySelector('.label')!.textContent!.slice(1, 3)));
const shownTab = (): number | null => {
  const b = document.querySelector<HTMLButtonElement>('#tabs button.tab[aria-selected="true"]');
  return b ? Number(b.querySelector('.label')!.textContent!.slice(1, 3)) : null;
};
const tabsByLabel = (id: number): HTMLButtonElement => [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')].find((b) => b.querySelector('.label')!.textContent!.startsWith(`S${String(id).padStart(2, '0')}`))!;
const types = (ws: FakeSocket): string[] => ws.sent.map((m) => String(m.type));
const lastLayout = (ws: FakeSocket): Record<string, unknown> => ws.sent.filter((m) => m.type === 'save_layout').at(-1)!.layout as Record<string, unknown>;
const menuRow = (label: string): HTMLButtonElement => [...document.querySelectorAll<HTMLButtonElement>('#overlays [role^="menuitem"]')].find((b) => b.querySelector('.lbl')?.firstChild?.textContent === label)!;
const split = (label: string): void => {
  document.querySelector<HTMLButtonElement>('#tab-actions .split-btn')!.click();
  menuRow(label).click();
};
const arrangement = (): string | undefined => document.querySelector<HTMLElement>('#panes')!.dataset.split;
/** The binders chunk main.ts loaded (the same module instance after startApp's reset). */
const chunk = () => import('./binders/Binders');

/** The app, welcomed with binders: the first answers, then the state and the sessions. */
async function boot(o: { binders: BinderRecord[]; entries: MembershipEntry[]; sessions: SessionInfo[]; tabs?: TabRecord[]; layout?: unknown }): Promise<FakeSocket> {
  const ws = await startApp(FEATURES);
  await vi.waitFor(() => expect(types(ws)).toContain('watch_binders'), { timeout: 1000 });
  ws.receive({ type: 'binders', binders: o.binders });
  ws.receive({ type: 'membership', entries: o.entries });
  await vi.waitFor(() => expect(types(ws)).toContain('load_state'), { timeout: 1000 });
  const tabs = o.tabs ?? o.sessions.map((s, i) => ({ position: i, session_key: s.key!, project: s.cwd }));
  ws.receive({ type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, tabs, settings: {}, ...(o.layout ? { layout: o.layout } : {}) });
  ws.receive({ type: 'sessions', sessions: o.sessions });
  return ws;
}

const SHOP_WORLD = {
  binders: [SHOP, NOTES_B],
  entries: [entry(1, 'shop'), entry(2, 'shop'), entry(3, 'notes')],
  sessions: [session(1, API), session(2, WEB), session(3, NOTES)],
};

beforeEach(() => {
  stubApp();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

describe('at a welcome', () => {
  it("watches binders first, and asks for the state only once both first answers came", async () => {
    const ws = await startApp(FEATURES);
    await vi.waitFor(() => expect(types(ws)).toContain('watch_binders'), { timeout: 1000 });
    expect(types(ws)).not.toContain('load_state');
    ws.receive({ type: 'binders', binders: [SHOP] });
    await new Promise((r) => setTimeout(r, 50)); // time enough for the chunk's promise chain
    expect(types(ws), 'the binders alone are not enough').not.toContain('load_state');
    ws.receive({ type: 'membership', entries: [] });
    await vi.waitFor(() => expect(types(ws)).toContain('load_state'), { timeout: 1000 });
    expect(types(ws).filter((t) => t === 'load_state')).toHaveLength(1);
  });

  it('goes on by folder when no answer comes, after READY_MS at most', async () => {
    const { READY_MS } = await import('./binders/Binders');
    expect(READY_MS).toBe(2000);
    const ws = await startApp(FEATURES);
    await vi.waitFor(() => expect(types(ws)).toContain('watch_binders'), { timeout: 1000 });
    const t0 = Date.now();
    await vi.waitFor(() => expect(types(ws)).toContain('load_state'), { timeout: 3000, interval: 50 });
    expect(Date.now() - t0).toBeGreaterThanOrEqual(1900);
  });

  it('without the feature nothing of binders is sent or loaded, and projects are folders as before', async () => {
    const ws = await startApp(['focus', 'kitty', 'pause', 'snapshot', 'persist']);
    expect(types(ws).at(-1)).toBe('load_state');
    ws.receive({ type: 'state', restore_mode: 'tabs', retention_days: 7, tabs: [], settings: {} });
    ws.receive({ type: 'sessions', sessions: [session(1, API), session(2, WEB)] });
    expect(types(ws)).not.toContain('watch_binders');
    expect(rows().map((r) => r.dataset.project)).toEqual(['c:\\work\\shop\\api', 'c:\\work\\shop\\web']);
  });
});

describe("a tab's project is its binder's", () => {
  it('the tabs of both roots are in one row, named as the user named it; the implicit one is its folder, as before', async () => {
    await boot(SHOP_WORLD);
    expect(rows().map((r) => r.dataset.project)).toEqual(['binder:shop', 'c:\\work\\notes']);
    expect(rowNames()).toEqual(['Shop', 'Notes']);
    row('binder:shop').click();
    expect(visibleTabs()).toEqual([1, 2]);
    row('c:\\work\\notes').click();
    expect(visibleTabs()).toEqual([3]);
  });

  it('a nested folder in an implicit binder of its own is a row of its own, as without binders: never grouped under its parent', async () => {
    const SUB: BinderRecord = { id: 'sub', explicit: false, open: true, position: 2, roots: [{ path: `${NOTES}\\sub` }] };
    await boot({ binders: [NOTES_B, SUB], entries: [{ ...entry(3, 'notes'), via: 'own' }, { ...entry(5, 'sub'), via: 'own' }], sessions: [session(3, NOTES), session(5, `${NOTES}\\sub`)] });
    expect(rows().map((r) => r.dataset.project)).toEqual(['c:\\work\\notes', 'c:\\work\\notes\\sub']);
    expect(rowNames()).toEqual(['Notes', 'sub']);
    expect(document.querySelector('#sidebar .proj-chev'), 'nothing under either row').toBeNull();
    row('c:\\work\\notes').click();
    expect(visibleTabs()).toEqual([3]);
  });

  it("a membership change moves the tab, its state with it; the tab on screen is followed into its project", async () => {
    const ws = await boot(SHOP_WORLD);
    row('c:\\work\\notes').click();
    expect([shownTab(), row('c:\\work\\notes').getAttribute('aria-current')]).toEqual([3, 'true']);
    ws.receive({ type: 'membership', entries: [entry(3, 'shop', 'tab')] });
    expect(shownTab(), 'still shown').toBe(3);
    expect(row('binder:shop').getAttribute('aria-current'), 'now in Shop').toBe('true');
    expect(visibleTabs()).toEqual([1, 2, 3]);
  });

  it("a hidden tab moved takes its state and alerts to its new project's row", async () => {
    const ws = await boot({ ...SHOP_WORLD, sessions: [...SHOP_WORLD.sessions, session(4, NOTES)], entries: [...SHOP_WORLD.entries, entry(4, 'notes')] });
    row('c:\\work\\notes').click();
    expect(shownTab()).toBe(3);
    tabsByLabel(4).click(); // Notes current, 3 hidden
    ws.receive({ type: 'membership', entries: [entry(3, 'shop', 'tab')] });
    expect([shownTab(), visibleTabs()]).toEqual([4, [4]]);
    ws.receive({ type: 'attached', session: session(3, NOTES), kitty_flags: 0, catch_up: true });
    ws.receive({ type: 'exited', session_id: 3, exit_code: 1 });
    await vi.waitFor(() => expect(row('binder:shop').dataset.state).toBe('error'), { timeout: 1000 });
  });

  it('a tab moved while hidden leaves the split it was parked in', async () => {
    const ws = await boot({ ...SHOP_WORLD, sessions: [...SHOP_WORLD.sessions, session(4, NOTES)], entries: [...SHOP_WORLD.entries, entry(4, 'notes')] });
    row('c:\\work\\notes').click();
    split('Side by side');
    expect(arrangement()).toBe('side');
    row('binder:shop').click();
    expect(arrangement(), "Notes' split parked").toBeUndefined();
    ws.receive({ type: 'membership', entries: [entry(4, 'shop', 'tab')] });
    row('c:\\work\\notes').click();
    expect(arrangement(), 'one pane left: no split').toBeUndefined();
    expect(visibleTabs()).toEqual([3]);
  });

  it('a binders message that changes nothing for a tab moves nothing (no layout save, no status event)', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const ws = await boot(SHOP_WORLD);
    await vi.advanceTimersByTimeAsync(400);
    const saves = ws.sent.filter((m) => m.type === 'save_layout').length;
    ws.receive({ type: 'binders', binders: [SHOP, NOTES_B, OLD] });
    await vi.advanceTimersByTimeAsync(400);
    expect(ws.sent.filter((m) => m.type === 'save_layout').length).toBe(saves);
  });
});

describe("a binder's layout (PB10)", () => {
  it("made explicit, a binder's parked split goes with it, is saved under `binders` and no longer under `projects`, and comes back", async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const ws = await boot({ ...SHOP_WORLD, sessions: [...SHOP_WORLD.sessions, session(4, NOTES)], entries: [...SHOP_WORLD.entries, entry(4, 'notes')] });
    row('c:\\work\\notes').click();
    split('Stacked');
    row('binder:shop').click();
    await vi.advanceTimersByTimeAsync(400);
    const splitOf = { arrangement: 'stacked', panes: [key(3), key(4)], typing: 0, locked: [false, false] };
    expect(lastLayout(ws)).toMatchObject({ projects: { 'c:\\work\\notes': { split: splitOf } } });
    expect(lastLayout(ws).binders).toBeUndefined();
    // Notes is named: explicit now.
    ws.receive({ type: 'binders', binders: [SHOP, { ...NOTES_B, explicit: true, name: 'My notes' }] });
    expect(rows().map((r) => r.dataset.project)).toEqual(['binder:shop', 'binder:notes']);
    expect(rowNames()).toEqual(['Shop', 'My notes']);
    await vi.advanceTimersByTimeAsync(400);
    expect(lastLayout(ws).projects, 'moved, once').toBeUndefined();
    expect(lastLayout(ws).binders).toMatchObject({ notes: { split: splitOf } });
    row('binder:notes').click();
    expect(arrangement()).toBe('stacked');
  });

  it("a relaunch brings every binder's preset, split, tab shown and expanded row back as they were saved (W5)", async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const world = { binders: [SHOP, { ...NOTES_B, explicit: true }], entries: [...SHOP_WORLD.entries, entry(4, 'notes')], sessions: [...SHOP_WORLD.sessions, session(4, NOTES)] };
    const ws = await boot(world);
    row('binder:shop').click();
    split('Side by side');
    document.querySelector<HTMLButtonElement>('[data-layout-option="focus"]')!.click();
    row('binder:notes').click();
    document.querySelector<HTMLButtonElement>('#tabs button.tab:not([hidden]):last-of-type')?.click();
    (await chunk()).toggle('binder:shop');
    await vi.advanceTimersByTimeAsync(400);
    const saved = lastLayout(ws);
    expect(saved.binders).toMatchObject({ shop: { preset: 'focus', split: { arrangement: 'side' }, expanded: true } });
    const tabs = ws.sent.filter((m) => m.type === 'save_layout').at(-1)!.tabs as TabRecord[];

    const again = await boot({ ...world, tabs, layout: saved });
    await vi.advanceTimersByTimeAsync(400);
    // Nothing changed since the relaunch: what it saves is what was saved.
    expect(again.sent.filter((m) => m.type === 'save_layout').at(-1)?.layout ?? saved).toEqual(saved);
    row('binder:shop').click();
    expect([arrangement(), document.querySelector<HTMLElement>('#app')!.dataset.layout]).toEqual(['side', 'focus']);
    expect((await chunk()).expanded.has('binder:shop')).toBe(true);
  });
});

describe('the project menu', () => {
  it("the breadcrumb's ▾ is drawn from the UI chunk on its first open, and switches project", async () => {
    await boot(SHOP_WORLD);
    row('binder:shop').click();
    document.querySelector<HTMLButtonElement>('#header [data-opens="projects"]')!.click();
    const notes = await vi.waitFor(() => menuRow('Notes') ?? Promise.reject(new Error('no menu yet')), { timeout: 1000 });
    expect([...document.querySelectorAll('#overlays [role="menuitemradio"] .lbl')].map((l) => l.textContent)).toEqual(['Shop', 'Notes']);
    notes.click();
    expect(row('c:\\work\\notes').getAttribute('aria-current')).toBe('true');
  });
});

describe('what binders cost', () => {
  it('a project switch does no binder work: nothing published, nothing sent but the switch', async () => {
    const ws = await boot(SHOP_WORLD);
    const c = await chunk();
    const published = c.counts.publish ?? 0;
    const from = ws.sent.length;
    row('c:\\work\\notes').click();
    row('binder:shop').click();
    expect(c.counts.publish ?? 0).toBe(published);
    expect(ws.sent.slice(from).map((m) => String(m.type)).filter((t) => !['pause', 'resume', 'focus', 'attach', 'resize'].includes(t))).toEqual([]);
  });

  it("a switch to a binder of two roots, split across them, resumes and fits only its panes; the other binder's tabs stay paused", async () => {
    const ws = await boot({ ...SHOP_WORLD, sessions: [...SHOP_WORLD.sessions, session(4, NOTES)], entries: [...SHOP_WORLD.entries, entry(4, 'notes')] });
    row('binder:shop').click();
    split('Side by side'); // api's tab and web's tab
    row('c:\\work\\notes').click();
    const { FitAddon } = await import('@xterm/addon-fit');
    const panes = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('#panes .pane:not(.measure)')];
    const fits: number[] = [];
    vi.spyOn(FitAddon.prototype, 'fit').mockImplementation(function (this: { _terminal?: { element?: HTMLElement } }) {
      fits.push(panes().indexOf(this._terminal!.element!.parentElement!) + 1);
    });
    const from = ws.sent.length;
    row('binder:shop').click();
    expect(ws.sent.slice(from).map((m) => `${m.type} ${m.session_id ?? ''}`.trim()).filter((m) => !m.startsWith('resize'))).toEqual(['pause 3', 'resume 1', 'resume 2', 'focus 1']);
    expect(fits.sort()).toEqual([1, 2]);
  });

  it('a closed binder costs nothing: no row, no tab, nothing asked of its folder', async () => {
    const ws = await boot({ ...SHOP_WORLD, binders: [SHOP, NOTES_B, OLD] });
    expect(rows().map((r) => r.dataset.project)).toEqual(['binder:shop', 'c:\\work\\notes']);
    expect(JSON.stringify(ws.sent)).not.toContain('Old');
    const c = await chunk();
    expect(c.model.closed().map((b) => b.id)).toEqual(['old']);
  });
});
