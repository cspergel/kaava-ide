// @vitest-environment jsdom
// The shell (plan Task 5): the real main.ts in the real index.html, with the chrome mounted.
// Projects come from each session's folder; the tab row shows the current project's tabs; a
// project row shows that project's last shown tab (pause / resume, timed as kaava:project); the
// chrome's updates never fit a terminal and never touch #panes.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, session, startApp, stubApp } from './testing/fake-socket';

/** What the folder picker (`pick_folder`) answers, and what it was asked. */
const picker = vi.hoisted(() => ({ reply: null as string | null, asked: [] as unknown[] }));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd: string, args?: unknown) => {
    if (cmd === 'pick_folder') {
      picker.asked.push(args);
      return picker.reply;
    }
    return cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' };
  }),
}));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const A = 'C:\\Work\\Alpha';
const B = 'C:\\Work\\Beta';

const tabButtons = (): HTMLButtonElement[] => [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')];
const shownTabs = (): string[] => tabButtons().filter((b) => !b.hidden).map((b) => b.querySelector('.label')!.textContent!);
const projectRows = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('#sidebar [data-project]')];
const row = (name: string): HTMLElement => {
  // Expanded, by the name on screen; collapsed, by the accessible name ("Alpha: idle").
  const r = projectRows().find((el) => el.querySelector('.name')?.textContent === name || el.getAttribute('aria-label')?.startsWith(`${name}:`));
  if (!r) throw new Error(`no project row ${name}: ${projectRows().map((el) => el.textContent).join(' | ')}`);
  return r;
};

/** The tab row's +, then a row of its menu. */
function newSession(label: string): void {
  document.querySelector<HTMLButtonElement>('#new-session')!.click();
  const item = [...document.querySelectorAll<HTMLButtonElement>('#overlays [role="menuitem"]')].find((b) => b.querySelector('.lbl')?.textContent === label);
  if (!item) throw new Error(`no menu row ${label}`);
  item.click();
}

let testStart = 0;
const measures = (name: string): PerformanceMeasure[] => (performance.getEntriesByName(name) as PerformanceMeasure[]).filter((m) => m.startTime >= testStart);

beforeEach(() => {
  testStart = performance.now();
  stubApp();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

/** Two projects: Alpha (sessions 1, 2) and Beta (3, 4); tab 1 shown and attached. */
async function twoProjects(): Promise<FakeSocket> {
  const ws = await startApp();
  ws.receive({ type: 'sessions', sessions: [session(1, A), session(2, A), session(3, B), session(4, B)] });
  ws.receive({ type: 'attached', session: session(1, A), kitty_flags: 0, cols: 80, rows: 24 });
  return ws;
}

describe('projects are the folders sessions run in', () => {
  it('sessions in two folders make two project rows, in the order first seen', async () => {
    await twoProjects();
    expect(projectRows().map((r) => r.querySelector('.name')!.textContent)).toEqual(['Alpha', 'Beta']);
    expect(row('Alpha').getAttribute('aria-current')).toBe('true');
    expect(row('Beta').getAttribute('aria-current')).toBeNull();
  });

  it('one folder written two ways is one project', async () => {
    const ws = await startApp();
    ws.receive({ type: 'sessions', sessions: [session(1, 'C:\\Work\\Alpha\\'), session(2, 'c:/work/alpha')] });
    expect(projectRows()).toHaveLength(1);
    expect(shownTabs()).toEqual(['S01 · Shell', 'S02 · Shell']);
  });

  it('the tab row shows only the current project’s tabs; the others are hidden, not removed', async () => {
    await twoProjects();
    expect(tabButtons()).toHaveLength(4);
    expect(shownTabs()).toEqual(['S01 · Shell', 'S02 · Shell']);
  });

  it('an older supervisor (no folders) puts every session in one project, "Sessions"', async () => {
    const ws = await startApp();
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    expect(projectRows().map((r) => r.querySelector('.name')!.textContent)).toEqual(['Sessions']);
    expect(shownTabs()).toHaveLength(2);
  });
});

describe('a project row shows that project', () => {
  it('its last shown tab: the tab left is paused, the tab shown resumed, timed as kaava:project once its catch-up is drawn', async () => {
    const ws = await twoProjects();
    tabButtons()[3].click(); // Beta's session 4 is its last shown
    ws.receive({ type: 'attached', session: session(4, B), kitty_flags: 0, catch_up: true });
    tabButtons()[0].click(); // back to Alpha
    ws.receive({ type: 'attached', session: session(1, A), kitty_flags: 0, catch_up: true });
    performance.clearMeasures('kaava:project');
    performance.clearMeasures('kaava:switch');
    const from = ws.sent.length;
    row('Beta').click();
    expect(ws.since(from)).toEqual(['pause 1', 'resume 4', 'focus 4']);
    expect(shownTabs()).toEqual(['S03 · Shell', 'S04 · Shell']);
    expect(row('Beta').getAttribute('aria-current')).toBe('true');
    expect(measures('kaava:project')).toHaveLength(0);
    ws.receive({ type: 'attached', session: session(4, B), kitty_flags: 0, catch_up: true });
    ws.receiveOutput(4, 'what it missed');
    await vi.waitFor(() => expect(measures('kaava:project')).toHaveLength(1));
    expect(measures('kaava:project')[0].detail).toEqual({ session: 4, bytes: 14 });
    expect(measures('kaava:switch'), 'a row is timed as a project switch only').toHaveLength(0);
  });

  it('a project never shown before shows its first tab', async () => {
    const ws = await twoProjects();
    const from = ws.sent.length;
    row('Beta').click();
    expect(ws.since(from)).toEqual(['pause 1', 'resize 3', 'resume 3', 'focus 3']);
  });

  it('the current project’s row sends nothing', async () => {
    const ws = await twoProjects();
    const from = ws.sent.length;
    row('Alpha').click();
    expect(ws.since(from)).toEqual([]);
  });

  it('a new session starts in the current project’s folder', async () => {
    const ws = await twoProjects();
    row('Beta').click();
    newSession('New Claude session');
    expect(ws.sent.at(-1)).toMatchObject({ type: 'spawn', program: 'claude', cwd: B });
    row('Alpha').click();
    newSession('New shell');
    expect(ws.sent.at(-1)).toMatchObject({ type: 'spawn', program: 'shell', cwd: A });
  });

  it('a folder opened from the path box is a project with no session yet; a new session starts there', async () => {
    const ws = await twoProjects();
    document.querySelector<HTMLButtonElement>('#sidebar [aria-label="Open a folder as a project"]')!.click();
    const input = document.querySelector<HTMLInputElement>('#overlays input[aria-label="Folder to open as a project"]')!;
    expect(document.activeElement).toBe(input);
    input.value = 'D:\\New\\Gamma';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    const from = ws.sent.length;
    input.form!.requestSubmit();
    expect(ws.since(from)).toEqual(['pause 1']);
    expect(row('Gamma').getAttribute('aria-current')).toBe('true');
    expect(shownTabs()).toEqual([]);
    expect(document.querySelector('#term-empty')!.textContent).toContain('No session in Gamma yet');
    newSession('New Claude session');
    expect(ws.sent.at(-1)).toMatchObject({ type: 'spawn', program: 'claude', cwd: 'D:\\New\\Gamma' });
    expect(JSON.parse(localStorage.getItem('kaava.projects.recent')!)).toEqual(['D:\\New\\Gamma']);
  });

  /** The sidebar's +, then the path box's Browse…, with the picker answering `reply`. */
  async function browse(reply: string | null): Promise<void> {
    picker.reply = reply;
    picker.asked = [];
    document.querySelector<HTMLButtonElement>('#sidebar [aria-label="Open a folder as a project"]')!.click();
    const button = [...document.querySelectorAll<HTMLButtonElement>('#overlays .pathbox button')].find((b) => b.textContent === 'Browse…')!;
    button.click();
    await vi.waitFor(() => expect(picker.asked).toHaveLength(1));
    for (let i = 0; i < 5; i++) await Promise.resolve();
  }

  it('Browse… asks Windows’ folder picker, starting from the folder opened last; the folder picked opens as a project', async () => {
    localStorage.setItem('kaava.projects.recent', JSON.stringify(['D:\\Code\\Old']));
    const ws = await twoProjects();
    const from = ws.sent.length;
    await browse('D:\\Code\\Gamma');
    expect(picker.asked).toEqual([{ start: 'D:\\Code\\Old' }]);
    await vi.waitFor(() => expect(row('Gamma').getAttribute('aria-current')).toBe('true'));
    expect(ws.since(from)).toEqual(['pause 1']);
    expect(document.querySelector('#overlays .pathbox'), 'the path box closed').toBeNull();
    expect(JSON.parse(localStorage.getItem('kaava.projects.recent')!)).toEqual(['D:\\Code\\Gamma', 'D:\\Code\\Old']);
  });

  it('a cancelled pick changes nothing: the path box stays open, the project stays', async () => {
    localStorage.clear();
    const ws = await twoProjects();
    const from = ws.sent.length;
    const current = projectRows().find((r) => r.getAttribute('aria-current') === 'true');
    await browse(null);
    expect(picker.asked).toEqual([{ start: null }]);
    expect(ws.since(from)).toEqual([]);
    expect(projectRows()).toHaveLength(2);
    expect(projectRows().find((r) => r.getAttribute('aria-current') === 'true')).toBe(current);
    expect(document.querySelector('#overlays .pathbox'), 'still open').not.toBeNull();
  });
});

describe("the chrome's updates never fit a terminal, nor touch #panes", () => {
  /** Ten sessions in Beta, hidden, besides Alpha's shown one. */
  async function busy(): Promise<FakeSocket> {
    // Fake timers from the start: the status publish's one timer is armed by the restore.
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const ws = await startApp();
    ws.receive({ type: 'sessions', sessions: [session(1, A), ...Array.from({ length: 10 }, (_, i) => session(10 + i, B))] });
    ws.receive({ type: 'attached', session: session(1, A), kitty_flags: 0, cols: 80, rows: 24 });
    return ws;
  }

  /** 100 status changes: activity and exits in Beta, and the window losing and getting focus. */
  async function statusStorm(ws: FakeSocket): Promise<number> {
    const { counters } = await import('./state/store'); // the instance main.ts uses
    vi.advanceTimersByTime(1000);
    const before = counters.render;
    for (let i = 0; i < 10; i++) ws.receive({ type: 'activity', session_id: 10 + i });
    vi.advanceTimersByTime(300);
    for (let i = 0; i < 10; i++) {
      ws.receive({ type: 'exited', session_id: 10 + i, exit_code: i % 2 });
      vi.advanceTimersByTime(300);
    }
    for (let i = 0; i < 40; i++) {
      window.dispatchEvent(new Event('blur'));
      window.dispatchEvent(new Event('focus'));
      vi.advanceTimersByTime(130);
    }
    vi.advanceTimersByTime(1000);
    return counters.render - before;
  }

  it('100 status changes publish (at most 4 a second) and fit no terminal', async () => {
    const ws = await busy();
    const { FitAddon } = await import('@xterm/addon-fit'); // the instance main.ts uses
    const fit = vi.spyOn(FitAddon.prototype, 'fit');
    const published = await statusStorm(ws);
    expect(published).toBeGreaterThan(10);
    // The storm spans about 9.3 s of fake time: 4 a second at most, and one leading publish.
    expect(published).toBeLessThanOrEqual(Math.ceil(9.3 * 4) + 1);
    expect(row('Beta').textContent).toContain('5 failed · 5 done');
    expect(fit).not.toHaveBeenCalled();
  });

  it('Preact never renders inside #panes: only main.ts adds its panes there', async () => {
    const ws = await busy();
    const panes = document.querySelector('#panes')!;
    const records: MutationRecord[] = [];
    const observer = new MutationObserver((r) => records.push(...r));
    observer.observe(panes, { childList: true });
    await statusStorm(ws);
    row('Beta').click(); // re-renders the sidebar, header and tab row; shows a tab (classes only)
    row('Alpha').click();
    records.push(...observer.takeRecords());
    observer.disconnect();
    expect(records).toEqual([]);
    expect([...panes.children].every((el) => el.classList.contains('pane'))).toBe(true);
    expect(document.querySelector('#sidebar [data-project]'), 'the chrome rendered').not.toBeNull();
  });
});

describe('the alerts never take focus; the queue gives it back (the focus contract, DESIGN §7)', () => {
  const textarea = (): HTMLTextAreaElement => document.querySelector<HTMLTextAreaElement>('.pane.active textarea')!;
  const toast = (): HTMLElement | null => document.querySelector('#overlays .toast');
  const queue = (): HTMLElement | null => document.querySelector('#overlays [role="dialog"][aria-label="Attention"]');

  it('a toast arriving leaves focus in the terminal; the queue takes it; Esc gives it back to the same textarea', async () => {
    const ws = await twoProjects();
    textarea().focus();
    const typing = document.activeElement;
    expect(typing).toBe(textarea());
    ws.receive({ type: 'exited', session_id: 3, exit_code: 1 });
    await vi.waitFor(() => expect(toast()).not.toBeNull());
    expect(toast()!.textContent).toContain('Beta · S03 · Shell failed');
    expect(document.activeElement, 'the toast took focus').toBe(typing);
    document.querySelector<HTMLButtonElement>('#topbar .bell')!.click();
    expect(queue()!.contains(document.activeElement)).toBe(true);
    document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(queue()).toBeNull();
    expect(document.activeElement).toBe(typing);
  });

  it("Open session in the queue shows that session in its project: the tab left paused, its tab resumed", async () => {
    const ws = await twoProjects();
    ws.receive({ type: 'exited', session_id: 4, exit_code: 0 });
    await vi.waitFor(() => expect(toast()).not.toBeNull());
    document.querySelector<HTMLButtonElement>('#topbar .bell')!.click();
    const item = queue()!.querySelector('[data-session="4"]')!;
    const from = ws.sent.length;
    [...item.querySelectorAll('button')].find((b) => b.textContent === 'Open session')!.click();
    expect(ws.since(from), 'an ended session has no console to resize').toEqual(['pause 1', 'resume 4', 'focus 4']);
    expect(row('Beta').getAttribute('aria-current')).toBe('true');
    expect(queue()).toBeNull();
    expect(document.activeElement).toBe(textarea());
  });
});

describe('a shown shell is Idle once it has drawn output', () => {
  it('its rail card leaves Starting at its first output frame', async () => {
    const ws = await twoProjects();
    const card = () => document.querySelector<HTMLElement>('#rail [data-session-card="1"]')!;
    expect(card().textContent).toContain('Starting');
    ws.receiveOutput(1, 'PS C:\> ');
    await vi.waitFor(() => expect(card().textContent).toContain('Idle'));
  });
});

describe('the chrome stays small (K6)', () => {
  it('20 sessions in 10 projects, queue closed: at most 1 500 nodes outside #panes, rail cards and activity included', async () => {
    const ws = await startApp(['focus', 'kitty', 'pause', 'snapshot', 'signals']);
    const sessions = Array.from({ length: 20 }, (_, i) => session(i + 1, `C:\\Work\\P${Math.floor(i / 2)}`, 'claude'));
    ws.receive({ type: 'sessions', sessions });
    ws.receive({ type: 'attached', session: sessions[0], kitty_flags: 0, cols: 80, rows: 24 });
    for (const s of sessions) ws.receive({ type: 'signals', session_id: s.session_id, title: s.session_id % 3 ? '◐ Busy' : '✳ Waiting', cursor_hidden: s.session_id % 3 === 0 });
    await vi.waitFor(() => expect(document.querySelectorAll('#rail [data-session-card]')).toHaveLength(2));
    let nodes = 0;
    const walk = (n: Node): void => {
      if (n instanceof Element && n.id === 'panes') return;
      nodes++;
      n.childNodes.forEach(walk);
    };
    walk(document);
    expect(document.querySelectorAll('#sidebar [data-project]')).toHaveLength(10);
    expect(nodes).toBeLessThanOrEqual(1500);
    expect(nodes, 'a real count, not an empty page').toBeGreaterThan(150);
  });
});

describe("Kaava's keys in the terminal (plan Task 12)", () => {
  /** A key press on the shown terminal's textarea, as the browser delivers it. */
  const press = (key: string, code: string, keyCode: number, mods: { ctrlKey?: boolean; shiftKey?: boolean; altKey?: boolean } = {}): KeyboardEvent => {
    const ev = new KeyboardEvent('keydown', { key, code, keyCode, bubbles: true, cancelable: true, ...mods });
    document.querySelector<HTMLTextAreaElement>('.pane.active textarea')!.dispatchEvent(ev);
    return ev;
  };
  const inputs = (ws: FakeSocket, from: number): unknown[] => ws.sent.slice(from).filter((m) => m.type === 'input');

  it("Ctrl+Tab shows the project's next tab (the tab left paused, the next resumed) and sends no input; Ctrl+Shift+Tab goes back", async () => {
    const ws = await twoProjects();
    const from = ws.sent.length;
    const ev = press('Tab', 'Tab', 9, { ctrlKey: true });
    expect(ev.defaultPrevented).toBe(true);
    expect(ws.since(from)).toEqual(['pause 1', 'resize 2', 'resume 2', 'focus 2']);
    expect(tabButtons()[1].classList.contains('active')).toBe(true);
    ws.receive({ type: 'attached', session: session(2, A), kitty_flags: 0, catch_up: true });
    // Within the project only: from its last tab, around to its first (Beta's tabs are not in the turn).
    const again = ws.sent.length;
    press('Tab', 'Tab', 9, { ctrlKey: true });
    expect(ws.since(again).filter((m) => !m.startsWith('resize')), 'a resize first if its size changed, as for any show').toEqual(['pause 2', 'resume 1', 'focus 1']);
    ws.receive({ type: 'attached', session: session(1, A), kitty_flags: 0, catch_up: true });
    // A third tab in Alpha: backwards from the first is the last, not the next.
    ws.receive({ type: 'spawned', session: session(5, A) });
    tabButtons()[0].click();
    ws.receive({ type: 'attached', session: session(1, A), kitty_flags: 0, catch_up: true });
    const back = ws.sent.length;
    press('Tab', 'Tab', 9, { ctrlKey: true, shiftKey: true });
    expect(ws.since(back).filter((m) => !m.startsWith('resize'))).toEqual(['pause 1', 'resume 5', 'focus 5']);
    expect(inputs(ws, from)).toEqual([]);
  });

  it('Ctrl+Shift+J opens the attention queue at its newest Needs you; in the queue it moves to the next item', async () => {
    const ws = await startApp(['focus', 'kitty', 'pause', 'snapshot', 'signals']);
    ws.receive({ type: 'sessions', sessions: [session(1, A), session(2, B, 'claude'), session(3, B, 'claude')] });
    ws.receive({ type: 'attached', session: session(1, A), kitty_flags: 0, cols: 80, rows: 24 });
    ws.receive({ type: 'signals', session_id: 2, title: '✳ One', cursor_hidden: true });
    ws.receive({ type: 'signals', session_id: 3, title: '✳ Two', cursor_hidden: true });
    await vi.waitFor(() => expect(document.querySelector('#topbar .bell')!.textContent).toContain('2'));
    const from = ws.sent.length;
    press('J', 'KeyJ', 0x4a, { ctrlKey: true, shiftKey: true });
    const queue = document.querySelector('#overlays .queue');
    expect(queue).not.toBeNull();
    // The newest Needs you is the queue's first item (both came in the same millisecond here).
    const items = [...queue!.querySelectorAll<HTMLButtonElement>('.q-item .acts button:first-child')];
    expect(items.map((b) => b.closest('[data-session]')!.getAttribute('data-session')).sort()).toEqual(['2', '3']);
    await vi.waitFor(() => expect(document.activeElement).toBe(items[0]));
    const next = () => document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'J', code: 'KeyJ', keyCode: 0x4a, ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }));
    next();
    expect(document.activeElement).toBe(items[1]);
    next();
    expect(document.activeElement, 'around').toBe(items[0]);
    expect(inputs(ws, from)).toEqual([]);
  });

  it('Ctrl+K, Ctrl+letter and Alt+Left still reach the PTY', async () => {
    const ws = await twoProjects();
    const from = ws.sent.length;
    press('k', 'KeyK', 0x4b, { ctrlKey: true });
    press('r', 'KeyR', 0x52, { ctrlKey: true });
    press('ArrowLeft', 'ArrowLeft', 0x25, { altKey: true });
    expect(inputs(ws, from)).toHaveLength(3);
    expect(ws.since(from).filter((m) => m !== 'input 1')).toEqual([]);
  });
});

describe('signals from the supervisor (plan Task 13)', () => {
  const SIGNALS = ['focus', 'kitty', 'pause', 'snapshot', 'signals'];
  const watches = (ws: FakeSocket): number => ws.sent.filter((m) => m.type === 'watch_signals').length;

  it('watch_signals goes once per connection, after the sessions list, only to a supervisor that lists signals', async () => {
    const ws = await startApp(SIGNALS);
    expect(watches(ws), 'not before the list is restored').toBe(0);
    ws.receive({ type: 'sessions', sessions: [session(1, A, 'claude')] });
    expect(watches(ws)).toBe(1);
    expect(ws.sent.findIndex((m) => m.type === 'watch_signals')).toBeGreaterThan(ws.sent.findIndex((m) => m.type === 'pause' || m.type === 'attach'));
    ws.receive({ type: 'sessions', sessions: [session(1, A, 'claude')] }); // another list on the same connection
    expect(watches(ws), 'once per connection').toBe(1);
    // A new connection watches again.
    ws.drop();
    await vi.waitFor(() => expect(FakeSocket.all.length).toBe(2), { timeout: 5000 });
    const again = FakeSocket.all[1];
    again.open();
    again.receive({ type: 'welcome', supervisor_version: '0.0.1', features: SIGNALS });
    again.receive({ type: 'sessions', sessions: [session(1, A, 'claude')] });
    expect(watches(again)).toBe(1);
  });

  it('a supervisor without the feature is never sent watch_signals', async () => {
    const ws = await startApp(); // focus, kitty, pause, snapshot
    ws.receive({ type: 'sessions', sessions: [session(1, A, 'claude')] });
    expect(watches(ws)).toBe(0);
  });

  it("a Claude session's signals make it Working, then Needs you, on its tab and its project row", async () => {
    const ws = await startApp(SIGNALS);
    ws.receive({ type: 'sessions', sessions: [session(1, A, 'claude'), session(2, B, 'claude')] });
    ws.receive({ type: 'attached', session: session(1, A, 'claude'), kitty_flags: 0, cols: 80, rows: 24 });
    const two = tabButtons()[1];
    ws.receive({ type: 'signals', session_id: 2, title: '◐ Fix the build', cursor_hidden: false });
    await vi.waitFor(() => expect(two.dataset.state).toBe('working'));
    expect(row('Beta').textContent).toContain('1 working');
    // Its permission prompt: the title stops spinning and the cursor is hidden.
    ws.receive({ type: 'signals', session_id: 2, title: '✳ Fix the build', cursor_hidden: true });
    await vi.waitFor(() => expect(two.querySelector('.tword')!.textContent).toBe('Needs you'));
    expect(row('Beta').querySelector('.sbadge')!.textContent).toBe('Needs you');
    expect(document.querySelector('#topbar .bell')!.textContent).toContain('1');
    // A shell's signals say nothing about it: it is never Working.
    ws.receive({ type: 'spawned', session: session(3, A) });
    ws.receive({ type: 'signals', session_id: 3, title: '◐ looks like a spinner', cursor_hidden: true });
    await vi.waitFor(() => expect(tabButtons()[2].dataset.state).toBe('idle'));
  });

  it('signals for a session the client has no tab for are dropped', async () => {
    const ws = await startApp(SIGNALS);
    ws.receive({ type: 'sessions', sessions: [session(1, A, 'claude')] });
    ws.receive({ type: 'signals', session_id: 9, title: '◐ x', cursor_hidden: true });
    expect(document.querySelector('#topbar .bell')!.textContent).not.toContain('1');
    expect(tabButtons()).toHaveLength(1);
  });
});

describe('the UI cost under live signals: a spinner-only retitle', () => {
  it('N spinner-only retitles publish nothing and render nothing but the strip title text; a state change publishes once', async () => {
    const ws = await startApp(['focus', 'kitty', 'pause', 'snapshot', 'signals']);
    ws.receive({ type: 'sessions', sessions: [session(1, A, 'claude'), session(2, A, 'claude'), session(3, B, 'claude')] });
    ws.receive({ type: 'attached', session: session(1, A, 'claude'), kitty_flags: 0, cols: 80, rows: 24 });
    for (const id of [1, 2, 3]) ws.receive({ type: 'signals', session_id: id, title: '◐ Fix the build', cursor_hidden: false });
    const tt = document.querySelector('#strip .tt')!;
    await vi.waitFor(() => expect(tabButtons()[0].dataset.state).toBe('working'));
    expect(tt.textContent).toBe('Alpha — ◐ Fix the build');
    const quiet = (): Promise<void> => new Promise((r) => setTimeout(r, 300)); // the throttle's window, and then some
    await quiet();

    const counters = (globalThis as { kaavaCounters?: { render: number } }).kaavaCounters!;
    const { options } = await import('preact');
    // What each message's own handling renders and changes: Preact renders at once here
    // (`startApp`), so a render a retitle causes happens inside `receive`, and a signal's text
    // binding is written two microtasks later (@preact/signals defers DOM text to them). Counted
    // only until then: between the messages, a timer the app armed before (a loaded machine
    // stretches the loop past some) may render something else. A publish, the one deferred effect
    // a retitle could have, is counted over the whole loop.
    let renders = 0;
    let handling = false;
    const diffed = options.diffed;
    options.diffed = (vnode) => {
      if (handling && typeof vnode.type === 'function') renders++;
      diffed?.(vnode);
    };
    const records: MutationRecord[] = [];
    // Delivered while a message is handled: its own (what came before is taken and dropped first).
    const changes = new MutationObserver((r) => handling && records.push(...r));
    changes.observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
    const published = counters.render;
    try {
      const N = 20;
      for (let i = 1; i <= N; i++) {
        const glyph = i % 2 ? '◑' : '◐';
        changes.takeRecords(); // whatever came between the messages
        handling = true;
        // The shown session, one hidden in the same project, and one in the other project.
        for (const id of [1, 2, 3]) ws.receive({ type: 'signals', session_id: id, title: `${glyph} Fix the build`, cursor_hidden: false });
        await new Promise<void>((r) => queueMicrotask(() => queueMicrotask(r))); // after the text bindings' own two
        handling = false;
        records.push(...changes.takeRecords());
        await new Promise((r) => setTimeout(r, 0)); // each in a task of its own, as the socket's messages come
      }
      await quiet();
      expect(counters.render - published, 'no publish').toBe(0);
      expect(renders, 'no component rendered').toBe(0);
      expect(tt.textContent, 'the strip shows the latest title').toBe('Alpha — ◐ Fix the build');
      expect(records.length, 'the strip title changed').toBeGreaterThan(0);
      const outside = records.filter((r) => !(r.type === 'characterData' && tt.contains(r.target)));
      expect(outside.map((r) => `${r.type} ${(r.target as Element).id ?? ''} ${r.target.nodeName}`), 'nothing but the strip title text').toEqual([]);

      // A state change (Working to Idle: the turn ended, on screen) still publishes, once.
      handling = true; // its publish may come at the throttle's end: counted through the quiet too
      ws.receive({ type: 'signals', session_id: 1, title: '✳ Fix the build', cursor_hidden: false });
      await quiet();
      handling = false;
      expect(counters.render - published).toBe(1);
      expect(tabButtons()[0].dataset.state).toBe('idle');
      expect(tt.textContent).toBe('Alpha — ✳ Fix the build');
      expect(renders).toBeGreaterThan(0);
    } finally {
      changes.disconnect();
      options.diffed = diffed;
    }
  });
});

describe('the terminal panel, the tab states and the layout switcher (plan Task 8)', () => {
  it("a tab's glyph and word follow its session's state, on the same button", async () => {
    const ws = await twoProjects();
    const button = tabButtons()[1];
    const glyph = button.querySelector('.st');
    expect(glyph!.className).toBe('st st-idle');
    ws.receive({ type: 'exited', session_id: 2, exit_code: 7 });
    await vi.waitFor(() => expect(button.querySelector('.tword')!.textContent).toBe('Failed'));
    expect(tabButtons()[1]).toBe(button);
    expect(button.querySelector('.st')).toBe(glyph);
    expect(glyph!.className).toBe('st st-error');
    expect(button.classList.contains('exited'), "main.ts's own class kept").toBe(true);
    // Closed: the button goes, and stops following (its session is forgotten by the model).
    button.querySelector<HTMLElement>('.close')!.click();
    expect(button.isConnected).toBe(false);
    ws.receive({ type: 'exited', session_id: 4, exit_code: 0 }); // more publishing
    await vi.waitFor(() => expect(document.querySelector('#overlays .toast')?.textContent).toContain('S04'));
    expect(button.dataset.state, 'a removed tab still followed its session').toBe('error');
  });

  it('Kill in the strip’s ⋯ sends kill, and the exit that follows raises no alert', async () => {
    const ws = await twoProjects();
    document.querySelector<HTMLButtonElement>('#strip .more')!.click();
    const kill = [...document.querySelectorAll<HTMLButtonElement>('#overlays [role="menuitem"]')].find((b) => b.textContent === 'Kill session')!;
    const from = ws.sent.length;
    kill.click();
    expect(ws.since(from)).toEqual(['kill 1']);
    tabButtons()[1].click(); // the user moves on before the exit arrives: it is off screen then
    ws.receive({ type: 'exited', session_id: 1, exit_code: 1 });
    ws.receive({ type: 'exited', session_id: 3, exit_code: 0 }); // a real alert after it, to see that publishing went on
    await vi.waitFor(() => expect(document.querySelector('#overlays .toast')).not.toBeNull());
    expect(document.querySelector('#overlays .toast')!.textContent).toContain('Beta · S03 · Shell finished');
    expect(document.querySelector('#overlays .toast .more'), 'the killed session is not waiting behind it').toBeNull();
    expect(row('Alpha').querySelector('.sbadge'), 'no Failed for a kill').toBeNull();
  });

  it('Focus collapses the sidebar and hides the rail, fitting the shown terminal exactly once; the preset survives a reload', async () => {
    await twoProjects();
    const { FitAddon } = await import('@xterm/addon-fit'); // the instance main.ts uses
    const fit = vi.spyOn(FitAddon.prototype, 'fit');
    const app = document.querySelector<HTMLElement>('#app')!;
    expect([app.dataset.layout, app.dataset.sidebar]).toEqual(['agents', 'full']);
    document.querySelector<HTMLButtonElement>('[data-layout-option="focus"]')!.click();
    expect([app.dataset.layout, app.dataset.sidebar]).toEqual(['focus', 'collapsed']);
    expect(fit).toHaveBeenCalledTimes(1);
    expect(row('Alpha').querySelector('.txt'), 'collapsed rows show no words').toBeNull();
    expect(document.querySelector('[data-layout-option="focus"]')!.getAttribute('aria-pressed')).toBe('true');
    document.querySelector<HTMLButtonElement>('[data-layout-option="focus"]')!.click();
    expect(fit, 'the same preset again: no refit').toHaveBeenCalledTimes(1);
    expect(localStorage.getItem('kaava.layout')).toBe('focus');
    // A reload: the preset comes back from storage.
    await twoProjects();
    const again = document.querySelector<HTMLElement>('#app')!;
    expect([again.dataset.layout, again.dataset.sidebar]).toEqual(['focus', 'collapsed']);
    expect(document.querySelector('[data-layout-option="focus"]')!.getAttribute('aria-pressed')).toBe('true');
    document.querySelector<HTMLButtonElement>('[data-layout-option="agents"]')!.click();
    expect([again.dataset.layout, again.dataset.sidebar]).toEqual(['agents', 'full']);
    expect(localStorage.getItem('kaava.layout')).toBe('agents');
  });

  it('after a switch, the hidden tabs are fitted in idle time, one per idle callback, so a later show reflows nothing', async () => {
    const { runIdle } = stubApp(); // main.ts asks requestIdleCallback when it needs idle time
    const ws = await twoProjects();
    const { FitAddon } = await import('@xterm/addon-fit'); // the instances main.ts uses
    const { Terminal } = await import('@xterm/xterm');
    // jsdom has no layout: the pane's size in each preset, as the FitAddon would measure it.
    const app = document.querySelector<HTMLElement>('#app')!;
    vi.spyOn(FitAddon.prototype, 'proposeDimensions').mockImplementation(() => (app.dataset.layout === 'focus' ? { cols: 150, rows: 40 } : { cols: 90, rows: 40 }));
    const resize = vi.spyOn(Terminal.prototype, 'resize');
    runIdle(); // whatever was queued before the switch (the prefetch)
    resize.mockClear();
    document.querySelector<HTMLButtonElement>('[data-layout-option="focus"]')!.click();
    expect(resize.mock.calls, 'the shown tab, at once').toEqual([[150, 40]]);
    // Tabs 2, 3 and 4 are hidden (3 and 4 in the other project): one each, in idle time only.
    for (let i = 0; i < 3; i++) {
      resize.mockClear();
      runIdle();
      expect(resize.mock.calls, `idle callback ${i + 1}`).toEqual([[150, 40]]);
    }
    resize.mockClear();
    runIdle();
    expect(resize, 'every tab fits: nothing more is queued').not.toHaveBeenCalled();
    // Showing a hidden tab now: fitted (the FitAddon proposes its size), but it is that size already.
    tabButtons()[1].click();
    expect(resize, 'no reflow on the show').not.toHaveBeenCalled();
    // And back to Agents: the same again, at the Agents size.
    ws.receive({ type: 'attached', session: session(2, A), kitty_flags: 0, catch_up: true });
    document.querySelector<HTMLButtonElement>('[data-layout-option="agents"]')!.click();
    expect(resize.mock.calls).toEqual([[90, 40]]);
    for (let i = 0; i < 3; i++) runIdle();
    expect(resize.mock.calls).toHaveLength(4);
    resize.mockClear();
    row('Beta').click();
    expect(resize, 'a project row after the switch: no reflow either').not.toHaveBeenCalled();
  });

  it("the + menu starts a Claude session or a shell in the current project, from the agent adapters' words", async () => {
    const ws = await twoProjects();
    document.querySelector<HTMLButtonElement>('#new-session')!.click();
    const rows = [...document.querySelectorAll('#overlays [role="menuitem"]')].map((b) => b.textContent);
    expect(rows).toEqual(['New Claude sessionin Alpha', 'New shellin Alpha']);
    document.querySelector<HTMLElement>('#overlays [role="menu"]')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(document.querySelector('#overlays [role="menu"]')).toBeNull();
    newSession('New shell');
    expect(ws.sent.at(-1)).toMatchObject({ type: 'spawn', program: 'shell', cwd: A });
  });
});

describe('the theme and Customize (plan Task 10)', () => {
  /** matchMedia whose `prefers-color-scheme: dark` answer the test sets, telling the app's listeners. */
  function osTheme(dark: boolean): { set: (dark: boolean) => void } {
    const query = '(prefers-color-scheme: dark)';
    const listeners: Array<(e: { matches: boolean }) => void> = [];
    let now = dark;
    vi.stubGlobal('matchMedia', (q: string) => ({
      matches: q === query ? now : false,
      media: q,
      addEventListener: (_: string, cb: (e: { matches: boolean }) => void) => {
        if (q === query) listeners.push(cb);
      },
      removeEventListener() {},
      addListener() {},
      removeListener() {},
    }));
    return {
      set: (d) => {
        now = d;
        for (const cb of listeners) cb({ matches: d });
      },
    };
  }
  const html = (): HTMLElement => document.documentElement;
  const themeButton = (): HTMLButtonElement => document.querySelector<HTMLButtonElement>('#topbar [data-theme-toggle]')!;
  const openCustomize = (): HTMLElement => {
    document.querySelector<HTMLButtonElement>('#header [data-opens="customize"]')!.click();
    return document.querySelector<HTMLElement>('#overlays [role="menu"][aria-label="Customize"]')!;
  };
  const item = (menu: HTMLElement, name: string): HTMLButtonElement => {
    const b = [...menu.querySelectorAll<HTMLButtonElement>('[role^="menuitem"]')].find((el) => el.querySelector('.lbl')?.textContent === name);
    if (!b) throw new Error(`no item ${name}`);
    return b;
  };
  const darkIslands = (): boolean => document.querySelector('#terminal')!.classList.contains('k-dark') && document.querySelector('#panes')!.classList.contains('k-dark');
  /** Terminal colours: Match theme (the default) makes the panel a light island in light. */
  const lightIslands = (): boolean => document.querySelector('#terminal')!.classList.contains('k-light') && document.querySelector('#panes')!.classList.contains('k-light');

  it('the theme button flips data-theme between dark and light, stores it, and a reload starts in it; the terminal follows (Match theme)', async () => {
    delete html().dataset.theme;
    const ws = await startApp();
    ws.receive({ type: 'sessions', sessions: [session(1, A)] });
    expect(html().dataset.theme).toBe('dark');
    expect(themeButton().getAttribute('aria-label')).toBe('Switch to light theme');
    themeButton().click();
    expect(html().dataset.theme).toBe('light');
    expect(localStorage.getItem('kaava.theme')).toBe('light');
    expect(themeButton().getAttribute('aria-label')).toBe('Switch to dark theme');
    expect(lightIslands(), 'Terminal colours: Match theme, the default: the terminal panel and the panes are light in light').toBe(true);
    expect(darkIslands()).toBe(false);
    delete html().dataset.theme;
    await startApp(); // a reload
    expect(html().dataset.theme).toBe('light');
    expect(themeButton().getAttribute('aria-label')).toBe('Switch to dark theme');
    themeButton().click();
    expect(html().dataset.theme).toBe('dark');
    expect(localStorage.getItem('kaava.theme')).toBe('dark');
  });

  it('<html data-scheme> is the theme shown, which tokens.css reads: Auto resolved by Windows, and following a change', async () => {
    const os = osTheme(true);
    delete html().dataset.scheme;
    await startApp();
    expect(html().dataset.scheme, 'dark, before anything else').toBe('dark');
    themeButton().click();
    expect(html().dataset.scheme).toBe('light');
    item(openCustomize(), 'Auto').click();
    expect([html().dataset.theme, html().dataset.scheme], 'Auto, Windows dark').toEqual(['auto', 'dark']);
    os.set(false);
    expect(html().dataset.scheme, 'Windows turned light').toBe('light');
    delete html().dataset.scheme;
    await startApp(); // a reload in Auto, Windows light
    expect([html().dataset.theme, html().dataset.scheme]).toEqual(['auto', 'light']);
  });

  it('Auto follows Windows: the button names the other of what Windows asks for, and follows a change', async () => {
    const os = osTheme(true);
    await startApp();
    item(openCustomize(), 'Auto').click();
    expect(html().dataset.theme).toBe('auto');
    expect(localStorage.getItem('kaava.theme')).toBe('auto');
    expect(themeButton().getAttribute('aria-label'), 'Windows is dark').toBe('Switch to light theme');
    os.set(false);
    expect(themeButton().getAttribute('aria-label'), 'Windows turned light').toBe('Switch to dark theme');
    expect(lightIslands(), 'Match theme follows Auto').toBe(true);
    themeButton().click();
    expect(html().dataset.theme, 'an explicit choice').toBe('dark');
  });

  it('Customize is a menu of radios and a checkbox; the arrows move; Esc closes it and gives the keyboard back to the terminal', async () => {
    const ws = await startApp();
    ws.receive({ type: 'sessions', sessions: [session(1, A)] });
    ws.receive({ type: 'attached', session: session(1, A), kitty_flags: 0, cols: 80, rows: 24 });
    const textarea = document.querySelector<HTMLTextAreaElement>('.pane.active textarea')!;
    textarea.focus();
    const menu = openCustomize();
    const items = [...menu.querySelectorAll<HTMLElement>('[role^="menuitem"]')].map((el) => `${el.getAttribute('role')} ${el.querySelector('.lbl')!.textContent} ${el.getAttribute('aria-checked')}`);
    expect(items).toEqual([
      'menuitemradio Dark true',
      'menuitemradio Light false',
      'menuitemradio Auto false',
      'menuitemcheckbox Ambient light true',
      'menuitemradio Match theme true',
      'menuitemradio Always dark false',
      "menuitemradio Windows Terminal's scheme false",
      'menuitemradio Focus false',
      'menuitemradio Agents true',
      // Last, whatever the supervisor offers (the Phase 1 plan, "Decided 2026-11-27 (the user): Quit Kaava").
      'menuitem Quit Kaava… null',
    ]);
    expect(document.activeElement, 'focus on the theme in use').toBe(item(menu, 'Dark'));
    const key = (k: string): void => void document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true }));
    key('ArrowDown');
    expect(document.activeElement).toBe(item(menu, 'Light'));
    key('End');
    expect(document.activeElement).toBe(item(menu, 'Quit Kaava…'));
    key('ArrowDown');
    expect(document.activeElement, 'around').toBe(item(menu, 'Dark'));
    key('Escape');
    expect(document.querySelector('#overlays [aria-label="Customize"]')).toBeNull();
    expect(document.activeElement).toBe(textarea);
  });

  it('a choice applies at once and the menu stays open: ambient light off and on (stored), Focus and Agents', async () => {
    const ws = await startApp();
    ws.receive({ type: 'sessions', sessions: [session(1, A)] });
    const menu = openCustomize();
    expect(html().dataset.ambient).toBe('on');
    item(menu, 'Ambient light').click();
    expect(html().dataset.ambient).toBe('off');
    expect(localStorage.getItem('kaava.ambient')).toBe('off');
    expect(item(menu, 'Ambient light').getAttribute('aria-checked')).toBe('false');
    item(menu, 'Focus').click();
    expect(document.querySelector<HTMLElement>('#app')!.dataset.layout).toBe('focus');
    expect(item(menu, 'Focus').getAttribute('aria-checked')).toBe('true');
    expect(localStorage.getItem('kaava.layout')).toBe('focus');
    item(menu, 'Light').click();
    expect(html().dataset.theme).toBe('light');
    expect(document.querySelector('#overlays [aria-label="Customize"]'), 'still open').not.toBeNull();
    document.querySelector<HTMLButtonElement>('#header [data-opens="customize"]')!.click(); // closes
    expect(document.querySelector('#overlays [aria-label="Customize"]')).toBeNull();
    const again = openCustomize();
    expect(document.activeElement, 'reopened: focus on the theme in use').toBe(item(again, 'Light'));
    delete html().dataset.ambient;
    await startApp();
    expect(html().dataset.ambient, 'a reload keeps it off').toBe('off');
    item(openCustomize(), 'Ambient light').click();
    expect(html().dataset.ambient).toBe('on');
  });
});
