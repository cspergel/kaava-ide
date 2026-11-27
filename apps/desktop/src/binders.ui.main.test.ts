// @vitest-environment jsdom
// Project binders in the chrome (the binders plan, Task 6): the real main.ts in the real index.html
// with the fake supervisor listing FEATURE_BINDERS.
// - A row's words and counts are summed over its roots and worktrees (§7a's precedence); a binder
//   of several folders says so; the chevron only when something is under the row; collapsed by
//   default, its lines drawn from the UI chunk, which loads only then; the state kept.
// - The row's menu: its rows, its saves, its refusals said (Move it here), New Claude tab in ▸ a
//   root spawns exactly `claude` there (E14); the + menu likewise; Move to project ▸ and a drop.
// - K6 with 6 binders expanded; a project switch renders no nested line again.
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
const WT = 'C:\\Work\\Shop\\api\\.claude\\worktrees\\kaava-s03';
const NOTES = 'C:\\Notes';
const key = (id: number): string => `00000000-0000-4000-8000-${String(id).padStart(12, '0')}`;
const session = (id: number, cwd: string, program: 'shell' | 'claude' = 'shell'): SessionInfo => ({
  session_id: id, title: `S${String(id).padStart(2, '0')} · ${program === 'claude' ? 'Claude' : 'Shell'}`, program, alive: true, exit_code: null, cwd, key: key(id),
});
const SHOP: BinderRecord = { id: 'shop', name: 'Shop', explicit: true, open: true, position: 0, roots: [{ path: API, repo: { common_dir: `${API}\\.git`, main: true } }, { path: WEB }] };
const NOTES_B: BinderRecord = { id: 'notes', explicit: false, open: true, position: 1, roots: [{ path: NOTES }] };
const OLD: BinderRecord = { id: 'old', name: 'Old', explicit: true, open: false, roots: [{ path: 'D:\\Old' }], last_opened_at: 1795600000000 };
const entry = (session_id: number, binder_id: string, via: MembershipEntry['via'] = 'root', worktree?: MembershipEntry['worktree']): MembershipEntry => ({ session_id, binder_id, via, ...(worktree ? { worktree } : {}) });
const WORLD = {
  binders: [SHOP, NOTES_B, OLD],
  entries: [entry(1, 'shop'), entry(2, 'shop'), entry(3, 'shop', 'worktree', { path: WT, branch: 'worktree-kaava-s03' }), entry(4, 'notes')],
  sessions: [session(1, API), session(2, WEB), session(3, WT, 'claude'), session(4, NOTES)],
};

const rows = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('#sidebar [data-project]')];
const row = (project: string): HTMLElement => rows().find((r) => r.dataset.project === project)!;
const chevron = (project: string): HTMLButtonElement | null => row(project).parentElement!.querySelector<HTMLButtonElement>('.proj-chev');
const lines = (project: string): string[] => [...row(project).parentElement!.querySelectorAll('.bnd-line')].map((l) => l.textContent!.replace(/\s+/g, ' ').trim());
const types = (ws: FakeSocket): string[] => ws.sent.map((m) => String(m.type));
const menu = (): HTMLElement | null => document.querySelector<HTMLElement>('#overlays .bnd-menu');
const item = (label: string): HTMLButtonElement | undefined => [...document.querySelectorAll<HTMLButtonElement>('#overlays [role="menuitem"]')].find((b) => b.querySelector('.lbl')?.textContent === label);
const waitFor = <T,>(fn: () => T | null | undefined, what: string): Promise<T> => vi.waitFor(() => fn() ?? Promise.reject(new Error(`no ${what} yet`)), { timeout: 1000 });
const rightClick = (el: HTMLElement): void => {
  el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 40, clientY: 80 }));
};
const tabButton = (id: number): HTMLButtonElement => [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')].find((b) => b.querySelector('.label')!.textContent!.startsWith(`S${String(id).padStart(2, '0')}`))!;

async function boot(o: { binders: BinderRecord[]; entries: MembershipEntry[]; sessions: SessionInfo[]; tabs?: TabRecord[] } = WORLD): Promise<FakeSocket> {
  const ws = await startApp(FEATURES);
  await vi.waitFor(() => expect(types(ws)).toContain('watch_binders'), { timeout: 1000 });
  ws.receive({ type: 'binders', binders: o.binders });
  ws.receive({ type: 'membership', entries: o.entries });
  await vi.waitFor(() => expect(types(ws)).toContain('load_state'), { timeout: 1000 });
  ws.receive({ type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, tabs: o.tabs ?? o.sessions.map((s, i) => ({ position: i, session_key: s.key!, project: s.cwd })), settings: {} });
  ws.receive({ type: 'sessions', sessions: o.sessions });
  return ws;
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

describe('the row', () => {
  it("sums its states over every root and worktree, with §7a's precedence; says how many folders it has", async () => {
    const ws = await boot();
    row('c:\\notes').click(); // Shop not current: its alerts stay unseen
    for (const id of [1, 2, 3]) ws.receive({ type: 'attached', session: WORLD.sessions[id - 1], kitty_flags: 0, catch_up: true });
    ws.receive({ type: 'exited', session_id: 1, exit_code: 0 }); // api: done
    ws.receive({ type: 'exited', session_id: 3, exit_code: 2 }); // the worktree's: failed
    await vi.waitFor(() => expect(row('binder:shop').dataset.state).toBe('error'), { timeout: 1000 });
    expect(row('binder:shop').querySelector('.line')!.textContent).toBe('2 folders · 1 failed · 1 done');
    expect(row('c:\\notes').querySelector('.line')!.textContent, 'one folder: as before').not.toContain('folders');
  });

  it('has the chevron only when something is under it: several folders, or a worktree with a tab', async () => {
    const ws = await boot({ ...WORLD, entries: WORLD.entries.slice(0, 2).concat(entry(3, 'notes', 'root'), entry(4, 'notes')) });
    expect([chevron('binder:shop') !== null, chevron('c:\\notes') !== null]).toEqual([true, false]);
    ws.receive({ type: 'membership', entries: [entry(3, 'notes', 'worktree', { path: 'C:\\Notes\\.claude\\worktrees\\x' })] });
    expect(chevron('c:\\notes')).not.toBeNull();
  });

  it('is collapsed by default, its lines from the UI chunk loaded only on the chevron; expanded, each root with its tabs and the worktree under it', async () => {
    await boot();
    const { binderUi } = await import('./binders/lazy');
    expect(binderUi.value, 'nothing of the UI chunk at start').toBeNull();
    expect(chevron('binder:shop')!.getAttribute('aria-expanded')).toBe('false');
    expect(lines('binder:shop')).toEqual([]);
    chevron('binder:shop')!.click();
    await waitFor(() => (lines('binder:shop').length ? true : null), 'lines');
    expect(binderUi.value).not.toBeNull();
    expect(chevron('binder:shop')!.getAttribute('aria-expanded')).toBe('true');
    // Each line: its folder, then its tabs' chips (Shop's terminals 1 to 3; the worktree's tab is 3).
    expect(lines('binder:shop')).toEqual(['api1', '└ own copy · worktree-kaava-s033', 'web2']);
    chevron('binder:shop')!.click();
    expect(lines('binder:shop')).toEqual([]);
  });

  it('All projects… lists the open ones, then the closed ones; Forget is asked of a closed one', async () => {
    const ws = await boot();
    const all = [...document.querySelectorAll<HTMLButtonElement>('#sidebar button')].find((b) => b.textContent?.startsWith('All projects…'))!;
    expect(all.textContent).toBe('All projects… (1 closed)');
    all.click();
    await waitFor(() => document.querySelector('#overlays .bnd-all'), 'All projects');
    expect([...document.querySelectorAll('#overlays .bnd-all-row b')].map((b) => b.textContent)).toEqual(['Shop', 'Notes', 'Old']);
    const old = document.querySelector<HTMLElement>('#overlays [data-binder="old"]')!;
    [...old.querySelectorAll('button')].find((b) => b.textContent === 'Forget')!.click();
    expect(ws.sent.at(-1)).toEqual({ type: 'forget_binder', id: 'old' });
  });

  it("the breadcrumb names the shown tab's folder when it is not the primary one", async () => {
    await boot();
    row('binder:shop').click();
    tabButton(2).click();
    expect(document.querySelector('#header .crumbs')!.textContent).toBe('Shop/ web/S02 · Shell');
    tabButton(1).click();
    expect(document.querySelector('#header .crumbs')!.textContent).toBe('Shop/S01 · Shell');
  });
});

describe("the row's menu", () => {
  it('opens on a right-click with its rows; Add folder to project… saves; a folder another project holds is said, and Move it here takes it', async () => {
    const ws = await boot();
    rightClick(row('binder:shop'));
    await waitFor(menu, 'menu');
    expect([...menu()!.querySelectorAll('[role="menuitem"] .lbl')].map((l) => l.textContent)).toEqual(['Add folder to project…', 'Rename…', 'Remove folder', 'Make primary', 'New Claude tab in', 'New terminal in', 'Close project']);
    item('Add folder to project…')!.click();
    const input = menu()!.querySelector<HTMLInputElement>('input[aria-label="Folder to open as a project"]')!;
    input.value = NOTES;
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.form!.requestSubmit();
    expect(ws.sent.at(-1)).toEqual({ type: 'save_binder', id: 'shop', roots: [API, WEB, NOTES] });
    ws.receive({ type: 'binder_refused', id: 'shop', reason: 'taken', path: NOTES, by: 'notes' });
    expect(menu()!.querySelector('[role="alert"]')!.textContent).toBe(`${NOTES} is in Notes.Move it hereCancel`);
    [...menu()!.querySelectorAll<HTMLButtonElement>('[role="alert"] button')].find((b) => b.textContent === 'Move it here')!.click();
    expect(ws.sent.at(-1)).toEqual({ type: 'save_binder', id: 'shop', roots: [API, WEB, NOTES], move: true });
    ws.receive({ type: 'binder_saved', id: 'shop' });
    expect(menu(), 'saved: closed').toBeNull();
  });

  it('Remove folder ▸ refuses the folder of a live tab, there and then; another is removed', async () => {
    const ws = await boot({ ...WORLD, binders: [{ ...SHOP, roots: [...SHOP.roots, { path: 'C:\\Work\\Shop\\infra' }] }, NOTES_B] });
    rightClick(row('binder:shop'));
    await waitFor(menu, 'menu');
    item('Remove folder')!.click();
    const web = item('web')!;
    expect([web.getAttribute('aria-disabled'), web.querySelector('.hint')?.textContent]).toEqual(['true', 'a tab runs here']);
    const from = ws.sent.length;
    web.click();
    expect(ws.sent.length, 'nothing sent').toBe(from);
    expect(menu()!.querySelector('[role="alert"]')!.textContent).toBe('A tab is running in web: move it to another project or end it first.');
    item('infra')!.click();
    expect(ws.sent.at(-1)).toEqual({ type: 'save_binder', id: 'shop', roots: [API, WEB] });
  });

  it('a refusal from the supervisor is said in the menu that asked', async () => {
    const ws = await boot();
    rightClick(row('binder:shop'));
    await waitFor(menu, 'menu');
    item('Rename…')!.click();
    const name = menu()!.querySelector<HTMLInputElement>('input[aria-label="Project name"]')!;
    expect(name.value).toBe('Shop');
    name.value = 'Store';
    name.dispatchEvent(new Event('input', { bubbles: true }));
    name.form!.requestSubmit();
    expect(ws.sent.at(-1)).toEqual({ type: 'save_binder', id: 'shop', name: 'Store', roots: [API, WEB] });
    ws.receive({ type: 'binder_refused', id: 'shop', reason: 'too_many' });
    expect(menu()!.querySelector('[role="alert"]')!.textContent).toBe('A project holds 16 folders at most.');
  });

  it('New Claude tab in ▸ a root spawns exactly `claude` in that folder (E14); the + menu offers the other folders too', async () => {
    const ws = await boot();
    rightClick(row('binder:shop'));
    await waitFor(menu, 'menu');
    item('New Claude tab in')!.click();
    item('web')!.click();
    expect(ws.sent.at(-1)).toEqual({ type: 'spawn', program: 'claude', cwd: WEB, cols: expect.any(Number), rows: expect.any(Number) });
    expect(menu()).toBeNull();
    row('binder:shop').click();
    document.querySelector<HTMLButtonElement>('#new-session')!.click();
    const terminalInWeb = await waitFor(() => [...document.querySelectorAll<HTMLButtonElement>('#overlays [role="menuitem"]')].find((b) => b.textContent === 'New terminalin web'), 'the + rows');
    terminalInWeb.click();
    expect(ws.sent.at(-1)).toMatchObject({ type: 'spawn', program: 'shell', cwd: WEB });
  });

  it("Move to project ▸ in a tab's ⋯ menu, and a tab dropped on a row, ask the supervisor to move it", async () => {
    const ws = await boot();
    row('binder:shop').click();
    tabButton(2).click();
    document.querySelector<HTMLButtonElement>('#strip [data-opens="session"]')!.click();
    (await waitFor(() => item('Move to project'), 'Move to project')).click();
    item('Notes')!.click();
    expect(ws.sent.at(-1)).toEqual({ type: 'move_tab', session_id: 2, binder_id: 'notes' });
    // A drop of tab 1 on Notes' row (the tab's own drag data).
    const data = new Map([['application/x-kaava-tab', '1']]);
    const dt = { types: [...data.keys()], getData: (t: string) => data.get(t) ?? '' };
    const over = new Event('dragover', { bubbles: true, cancelable: true });
    Object.assign(over, { dataTransfer: dt });
    row('c:\\notes').dispatchEvent(over);
    expect(over.defaultPrevented, 'a drop is allowed on a row').toBe(true);
    const drop = new Event('drop', { bubbles: true, cancelable: true });
    Object.assign(drop, { dataTransfer: dt });
    row('c:\\notes').dispatchEvent(drop);
    expect(ws.sent.at(-1)).toEqual({ type: 'move_tab', session_id: 1, binder_id: 'notes' });
    // Dropped on its own project: nothing.
    const from = ws.sent.length;
    const again = new Event('drop', { bubbles: true, cancelable: true });
    Object.assign(again, { dataTransfer: { types: dt.types, getData: () => '4' } });
    row('c:\\notes').dispatchEvent(again);
    expect(ws.sent.length).toBe(from);
  });
});

describe('what the chrome costs', () => {
  it('K6: 6 binders of 3 folders, all expanded, stay at most 1 500 nodes outside #panes', async () => {
    const binders: BinderRecord[] = Array.from({ length: 6 }, (_, i) => ({ id: `b${i}`, name: `P${i}`, explicit: true, open: true, position: i, roots: [0, 1, 2].map((r) => ({ path: `C:\\Work\\P${i}\\r${r}` })) }));
    const sessions = Array.from({ length: 18 }, (_, i) => session(i + 1, `C:\\Work\\P${Math.floor(i / 3)}\\r${i % 3}`));
    await boot({ binders, entries: sessions.map((s, i) => entry(s.session_id, `b${Math.floor(i / 3)}`)), sessions });
    for (let i = 0; i < 6; i++) chevron(`binder:b${i}`)!.click();
    await vi.waitFor(() => expect(document.querySelectorAll('#sidebar .bnd-lines')).toHaveLength(6), { timeout: 1000 });
    let nodes = 0;
    const walk = (n: Node): void => {
      if (n instanceof Element && n.id === 'panes') return;
      nodes++;
      n.childNodes.forEach(walk);
    };
    walk(document);
    expect(nodes).toBeLessThanOrEqual(1500);
    expect(document.querySelectorAll('#sidebar .bnd-line')).toHaveLength(18);
  });

  it("a project switch renders no nested line again; a change to a binder's own tab renders its lines", async () => {
    const ws = await boot();
    chevron('binder:shop')!.click();
    await waitFor(() => (lines('binder:shop').length ? true : null), 'lines');
    const { renders } = await import('./binders/BinderUi');
    const before = renders.lines;
    row('c:\\notes').click();
    row('binder:shop').click();
    row('c:\\notes').click();
    expect(renders.lines - before, 'three switches').toBe(0);
    ws.receive({ type: 'exited', session_id: 4, exit_code: 0 }); // Notes' tab
    await new Promise((r) => setTimeout(r, 300)); // the status view's pace (250 ms)
    expect(renders.lines - before, "another binder's tab").toBe(0);
    ws.receive({ type: 'membership', entries: [entry(4, 'shop', 'tab')] });
    expect(renders.lines - before, "a tab into Shop: Shop's lines again").toBeGreaterThan(0);
  });
});
