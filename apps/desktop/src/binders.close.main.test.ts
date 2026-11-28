// @vitest-environment jsdom
// Closing and reopening a project binder (the binders plan, Task 7; §2.6, PB7, PB8): the real
// main.ts in the real index.html with the fake supervisor listing FEATURE_BINDERS.
// - Close with no live tab: closed at once, the flush first. With live tabs: asked, naming them;
//   Keep sends nothing; End them and close ends each, then closes; one that does not end keeps it open.
// - Reopen: its tabs and its layout back, a shell continued, a Claude tab ended: no `claude` until
//   a click. Resume all lists each and resumes them one at a time; a refusal is said and the rest go on.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, startApp, stubApp } from './testing/fake-socket';
import type { SessionInfo } from './protocol';
import { answer } from './testing/ask';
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
const NOTES = 'C:\\Notes';
const key = (id: number): string => `00000000-0000-4000-8000-${String(id).padStart(12, '0')}`;
const session = (id: number, cwd: string, program: 'shell' | 'claude' = 'shell', alive = true): SessionInfo => ({
  session_id: id, title: `S${String(id).padStart(2, '0')} · ${program === 'claude' ? 'Claude' : 'Shell'}`, program, alive, exit_code: alive ? null : 0, cwd, key: key(id),
});
const restored = (id: number, cwd: string, program: 'shell' | 'claude'): SessionInfo => ({ ...session(id, cwd, program, false), exit_code: null, restored: { screen: 'saved', saved_at: 1795700000000, lost: true } });
const SHOP: BinderRecord = { id: 'shop', name: 'Shop', explicit: true, open: true, position: 0, roots: [{ path: API }, { path: WEB }] };
const NOTES_B: BinderRecord = { id: 'notes', explicit: false, open: true, position: 1, roots: [{ path: NOTES }] };
const entry = (session_id: number, binder_id: string): MembershipEntry => ({ session_id, binder_id, via: 'root' });

const rows = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('#sidebar [data-project]')];
const row = (project: string): HTMLElement => rows().find((r) => r.dataset.project === project)!;
const types = (ws: FakeSocket, from = 0): string[] => ws.sent.slice(from).map((m) => String(m.type));
const sentSince = (ws: FakeSocket, from: number): string[] => ws.since(from).filter((m) => !m.startsWith('resize') && !m.startsWith('save_layout'));
const item = (label: string): HTMLButtonElement | undefined => [...document.querySelectorAll<HTMLButtonElement>('#overlays [role="menuitem"]')].find((b) => b.querySelector('.lbl')?.textContent === label);
const button = (label: string): HTMLButtonElement | undefined => [...document.querySelectorAll<HTMLButtonElement>('#overlays button')].find((b) => b.textContent === label);
const waitFor = <T,>(fn: () => T | null | undefined, what: string): Promise<T> => vi.waitFor(() => fn() ?? Promise.reject(new Error(`no ${what} yet`)), { timeout: 1000 });
const tabLabels = (): string[] => [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')].filter((b) => !b.hidden).map((b) => b.querySelector('.label')!.textContent!);
const arrangement = (): string | undefined => document.querySelector<HTMLElement>('#panes')!.dataset.split;

async function boot(sessions: SessionInfo[], entries: MembershipEntry[], binders: BinderRecord[] = [SHOP, NOTES_B]): Promise<FakeSocket> {
  const ws = await startApp(FEATURES);
  await vi.waitFor(() => expect(types(ws)).toContain('watch_binders'), { timeout: 1000 });
  ws.receive({ type: 'binders', binders });
  ws.receive({ type: 'membership', entries });
  await vi.waitFor(() => expect(types(ws)).toContain('load_state'), { timeout: 1000 });
  ws.receive({ type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, tabs: sessions.map((s, i) => ({ position: i, session_key: s.key!, project: s.cwd })), settings: {} });
  ws.receive({ type: 'sessions', sessions });
  return ws;
}

/** Shop's row menu, Close project. */
async function closeShop(): Promise<void> {
  row('binder:shop').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 40, clientY: 80 }));
  (await waitFor(() => item('Close project'), 'Close project')).click();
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

describe('close', () => {
  it('with no live tab: closed at once, the flush first; its tabs leave the desktop (their sessions kept: no kill), its row goes', async () => {
    const ws = await boot([session(1, API, 'shell', false), session(2, WEB, 'shell', false), session(3, NOTES)], [entry(1, 'shop'), entry(2, 'shop'), entry(3, 'notes')]);
    row('binder:shop').click();
    const from = ws.sent.length;
    await closeShop();
    expect(document.querySelector('#overlays .bnd-close'), 'not asked').toBeNull();
    expect(sentSince(ws, from)).toEqual(['flush']);
    ws.receive({ type: 'flushed' });
    expect(ws.sent.at(-1)).toEqual({ type: 'set_binder_open', id: 'shop', open: false });
    ws.receive({ type: 'binder_closed', id: 'shop' });
    expect(sentSince(ws, from).filter((m) => m.startsWith('kill')), 'nothing ended').toEqual([]);
    expect(sentSince(ws, from)).toEqual(expect.arrayContaining(['detach 1', 'detach 2']));
    expect(rows().map((r) => r.dataset.project)).toEqual(['c:\\notes']);
    expect(tabLabels()).toEqual(['S03 · Shell']);
  });

  it('with live tabs: asked, naming them; Keep them running sends nothing and the project stays open', async () => {
    const ws = await boot([session(1, API), session(2, WEB), session(3, NOTES)], [entry(1, 'shop'), entry(2, 'shop'), entry(3, 'notes')]);
    const from = ws.sent.length;
    await closeShop();
    const pop = await waitFor(() => document.querySelector<HTMLElement>('#overlays .bnd-close'), 'the close popover');
    expect(pop.querySelector('h2')!.textContent).toBe('Close Shop?');
    // Each by its chip, title and state (a shell's first state, Starting or Idle, depends on its first output's timing).
    const named = [...pop.querySelectorAll('.bnd-running li')].map((li) => li.textContent!.trim());
    expect(named).toHaveLength(2);
    expect(named[0]).toMatch(/^1 S01 · Shell \((Starting|Idle)\)$/);
    expect(named[1]).toMatch(/^2 S02 · Shell \((Starting|Idle)\)$/);
    expect(document.activeElement?.textContent, 'Keep is the default').toBe('Keep them running');
    button('Keep them running')!.click();
    expect(document.querySelector('#overlays .bnd-close')).toBeNull();
    ws.receive({ type: 'flushed' }); // another flush's answer (Windows ending the session): no close
    expect(sentSince(ws, from)).toEqual([]);
    expect(rows().map((r) => r.dataset.project)).toEqual(['binder:shop', 'c:\\notes']);
  });

  it('End them and close ends each live tab as a tab close would, then flushes and closes', async () => {
    const ws = await boot([session(1, API), session(2, WEB), session(3, NOTES)], [entry(1, 'shop'), entry(2, 'shop'), entry(3, 'notes')]);
    await closeShop();
    await waitFor(() => button('End them and close'), 'End them and close');
    ws.receive({ type: 'attached', session: session(1, API), kitty_flags: 0, catch_up: true }); // the tab shown
    const from = ws.sent.length;
    button('End them and close')!.click();
    expect(sentSince(ws, from)).toEqual(['kill 1', 'kill 2']);
    ws.receive({ type: 'exited', session_id: 1, exit_code: 0 });
    expect(sentSince(ws, from), 'one still running: not yet').toEqual(['kill 1', 'kill 2']);
    ws.receive({ type: 'exited', session_id: 2, exit_code: 0 });
    expect(sentSince(ws, from)).toEqual(['kill 1', 'kill 2', 'flush']);
    ws.receive({ type: 'flushed' });
    expect(ws.sent.at(-1)).toEqual({ type: 'set_binder_open', id: 'shop', open: false });
  });

  it('a tab that does not end within END_MS keeps the project open, and says so', async () => {
    const ws = await boot([session(1, API), session(3, NOTES)], [entry(1, 'shop'), entry(3, 'notes')]);
    ws.receive({ type: 'attached', session: session(1, API), kitty_flags: 0, catch_up: true }); // its exit is shown
    const { END_MS } = await import('./binders/Binders');
    expect(END_MS).toBe(5000);
    await closeShop();
    await waitFor(() => button('End them and close'), 'End them and close');
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    button('End them and close')!.click();
    await vi.advanceTimersByTimeAsync(END_MS - 1);
    expect(types(ws)).not.toContain('flush');
    await vi.advanceTimersByTimeAsync(1);
    ws.receive({ type: 'exited', session_id: 1, exit_code: 0 }); // too late: it does not close by itself now
    expect(types(ws)).not.toContain('flush');
    expect(types(ws)).not.toContain('set_binder_open');
  });
});

describe('reopen', () => {
  const OLD: BinderRecord = { id: 'old', name: 'Old', explicit: true, open: false, roots: [{ path: 'D:\\Old' }], last_opened_at: 1795600000000 };
  const reopened = {
    type: 'binder_state', id: 'old',
    tabs: [{ position: 0, session_key: key(11), project: 'D:\\Old' }, { position: 1, session_key: key(12), project: 'D:\\Old' }, { position: 2, session_key: key(13), project: 'D:\\Old' }],
    sessions: [restored(12, 'D:\\Old', 'claude'), restored(11, 'D:\\Old', 'shell'), restored(13, 'D:\\Old', 'claude')],
  };

  async function openOld(ws: FakeSocket): Promise<number> {
    [...document.querySelectorAll<HTMLButtonElement>('#sidebar button')].find((b) => b.textContent?.startsWith('All projects…'))!.click();
    const old = await waitFor(() => document.querySelector<HTMLElement>('#overlays [data-binder="old"]'), 'Old in All projects');
    const from = ws.sent.length;
    [...old.querySelectorAll('button')].find((b) => b.textContent === 'Open')!.click();
    expect(ws.sent.at(-1)).toEqual({ type: 'set_binder_open', id: 'old', open: true });
    return from;
  }

  it("brings its tabs back in order with Claude tabs ended: no `claude` started, a shell continued; Resume all is offered once, listing each", async () => {
    const ws = await boot([session(3, NOTES)], [entry(3, 'notes')], [SHOP, NOTES_B, OLD]);
    const from = await openOld(ws);
    ws.receive({ ...reopened });
    expect(rows().map((r) => r.dataset.project), 'Shop, explicit and open, keeps its row').toEqual(['binder:shop', 'c:\\notes', 'binder:old']);
    expect(row('binder:old').getAttribute('aria-current')).toBe('true');
    expect(tabLabels()).toEqual(['S11 · Shell', 'S12 · Claude', 'S13 · Claude']);
    const sent = ws.sent.slice(from);
    expect(sent.filter((m) => m.type === 'spawn' || m.type === 'resume_agent' || m.type === 'resume_check'), 'nothing starts by itself').toEqual([]);
    await vi.waitFor(() => expect(types(ws, from)).toContain('reopen'), { timeout: 1000 });
    expect(ws.sent.filter((m) => m.type === 'reopen')).toEqual([{ type: 'reopen', session_id: 11 }]);
    const offer = await waitFor(() => document.querySelector<HTMLElement>('#overlays .bnd-close'), 'Resume all');
    expect([...offer.querySelectorAll('.bnd-running li')].map((li) => li.textContent!.trim())).toEqual(['2 S12 · Claude', '3 S13 · Claude']);
    expect(button('Resume all (2)')).toBeDefined();
    expect(performance.getEntriesByName('kaava:reopen').length, 'W4: the reopen measured').toBeGreaterThan(0);
  });

  it('its layout comes back as it was when it closed: its split', async () => {
    const ws = await boot([session(1, API, 'shell', false), session(2, WEB, 'shell', false), session(3, NOTES)], [entry(1, 'shop'), entry(2, 'shop'), entry(3, 'notes')]);
    row('binder:shop').click();
    document.querySelector<HTMLButtonElement>('#tab-actions .split-btn')!.click();
    [...document.querySelectorAll<HTMLButtonElement>('#overlays [role^="menuitem"]')].find((b) => b.querySelector('.lbl')?.firstChild?.textContent === 'Side by side')!.click();
    expect(arrangement()).toBe('side');
    await closeShop();
    ws.receive({ type: 'flushed' });
    ws.receive({ type: 'binder_closed', id: 'shop' });
    ws.receive({ type: 'binders', binders: [{ ...SHOP, open: false }, NOTES_B] });
    expect(rows().map((r) => r.dataset.project)).toEqual(['c:\\notes']);
    expect(arrangement()).toBeUndefined();
    [...document.querySelectorAll<HTMLButtonElement>('#sidebar button')].find((b) => b.textContent?.startsWith('All projects…'))!.click();
    const shop = await waitFor(() => document.querySelector<HTMLElement>('#overlays [data-binder="shop"]'), 'Shop in All projects');
    [...shop.querySelectorAll('button')].find((b) => b.textContent === 'Open')!.click();
    ws.receive({
      type: 'binder_state', id: 'shop',
      tabs: [{ position: 0, session_key: key(1), project: API }, { position: 1, session_key: key(2), project: WEB }],
      sessions: [{ ...session(1, API, 'shell', false), session_id: 21 }, { ...session(2, WEB, 'shell', false), session_id: 22 }],
    });
    expect([row('binder:shop').getAttribute('aria-current'), arrangement()]).toEqual(['true', 'side']);
    expect(tabLabels()).toEqual(['S01 · Shell', 'S02 · Shell']);
  });

  it("at a relaunch a closed binder's kept sessions get no tab and are never removed: they wait for its reopen", async () => {
    const kept = [restored(11, 'D:\\Old', 'shell'), restored(12, 'D:\\Old', 'claude')];
    const ws = await boot([session(3, NOTES), ...kept], [entry(3, 'notes'), entry(11, 'old'), entry(12, 'old')], [SHOP, NOTES_B, OLD]);
    expect(tabLabels()).toEqual(['S03 · Shell']);
    expect(ws.sent.filter((m) => (m.type === 'kill' || m.type === 'attach' || m.type === 'reopen') && (m.session_id === 11 || m.session_id === 12))).toEqual([]);
    expect(rows().map((r) => r.dataset.project)).toEqual(['binder:shop', 'c:\\notes']);
  });

  it("a reopened binder's tabs are its own, never another binder's", async () => {
    const ws = await boot([session(3, NOTES)], [entry(3, 'notes')], [SHOP, NOTES_B, OLD]);
    await openOld(ws);
    ws.receive({ ...reopened });
    row('c:\\notes').click();
    expect(tabLabels()).toEqual(['S03 · Shell']);
  });

  it('Resume all: one at a time, each through the checks; one refused (live elsewhere, its fork declined) is said and the rest go on', async () => {
    const ws = await boot([session(3, NOTES)], [entry(3, 'notes')], [SHOP, NOTES_B, OLD]);
    await openOld(ws);
    ws.receive({ ...reopened });
    (await waitFor(() => button('Resume all (2)'), 'Resume all')).click();
    const checks = (): unknown[] => ws.sent.filter((m) => m.type === 'resume_check');
    expect(checks(), 'one at a time').toEqual([{ type: 'resume_check', session_id: 12 }]);
    ws.receive({ type: 'resume_refused', session_id: 12, reason: 'live_elsewhere', live_session: 40 });
    expect(await answer('cancel'), 'the refusal is said (a fork offered)').toMatch(/^This conversation is open in another terminal/);
    expect(ws.sent.some((m) => m.type === 'resume_agent'), 'its fork declined').toBe(false);
    expect(checks()).toEqual([{ type: 'resume_check', session_id: 12 }, { type: 'resume_check', session_id: 13 }]);
    ws.receive({ type: 'resume_ready', session_id: 13, folder: 'D:\\Old', start_folder: true });
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_agent', session_id: 13, mode: 'resume' });
    ws.receive({ type: 'resumed', from: 13, session: session(23, 'D:\\Old', 'claude') });
    expect(checks(), 'none more').toHaveLength(2);
  });
});
