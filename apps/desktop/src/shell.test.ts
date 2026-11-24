// @vitest-environment jsdom
// The shell (plan Task 5): the real main.ts in the real index.html, with the chrome mounted.
// Projects come from each session's folder; the tab row shows the current project's tabs; a
// project row shows that project's last shown tab (pause / resume, timed as kaava:project); the
// chrome's updates never fit a terminal and never touch #panes.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, session, startApp, stubApp } from './testing/fake-socket';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const A = 'C:\\Work\\Alpha';
const B = 'C:\\Work\\Beta';

const tabButtons = (): HTMLButtonElement[] => [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')];
const shownTabs = (): string[] => tabButtons().filter((b) => !b.hidden).map((b) => b.querySelector('.label')!.textContent!);
const projectRows = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('#sidebar [data-project]')];
const row = (name: string): HTMLElement => {
  const r = projectRows().find((el) => el.querySelector('.name')?.textContent === name);
  if (!r) throw new Error(`no project row ${name}: ${projectRows().map((el) => el.textContent).join(' | ')}`);
  return r;
};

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
    document.querySelector<HTMLButtonElement>('#new-claude')!.click();
    expect(ws.sent.at(-1)).toMatchObject({ type: 'spawn', program: 'claude', cwd: B });
    row('Alpha').click();
    document.querySelector<HTMLButtonElement>('#new-shell')!.click();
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
    document.querySelector<HTMLButtonElement>('#new-claude')!.click();
    expect(ws.sent.at(-1)).toMatchObject({ type: 'spawn', program: 'claude', cwd: 'D:\\New\\Gamma' });
    expect(JSON.parse(localStorage.getItem('kaava.projects.recent')!)).toEqual(['D:\\New\\Gamma']);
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
