// @vitest-environment jsdom
// The multi-pane layouts in the real main.ts and index.html: up to four panes (One + two, Three
// columns, Grid), swapping (Alt+1…4, Show in pane N, a tab dragged onto a pane, the pane's
// picker), the keyboard and Watch only across four panes, the terminal chips, the layout kept in
// `save_layout` and brought back, and refits only of the panes whose size changed.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, session, startApp, stubApp } from './testing/fake-socket';
import type { SessionInfo, TabRecord } from './protocol';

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

const panes = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('#panes .pane:not(.measure)')];
const textarea = (pane: HTMLElement): HTMLTextAreaElement => pane.querySelector('textarea')!;
const tabs = (): HTMLButtonElement[] => [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')];
const cells = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('#paneheads .cell')];
const arrangement = (): string | undefined => document.querySelector<HTMLElement>('#panes')!.dataset.split;
/** The sessions on screen, pane by pane (sessions are created in id order, so a pane's index + 1 is its id). */
const onScreen = (): number[] => ['a', 'b', 'c', 'd'].flatMap((l) => {
  const p = document.querySelector<HTMLElement>(`#panes .pane.active.split-${l}`);
  return p ? [panes().indexOf(p) + 1] : [];
});
const press = (pane: HTMLElement, key: string, code: string, keyCode: number, mods: { ctrlKey?: boolean; shiftKey?: boolean; altKey?: boolean } = {}): KeyboardEvent => {
  const ev = new KeyboardEvent('keydown', { key, code, keyCode, bubbles: true, cancelable: true, ...mods });
  textarea(pane).dispatchEvent(ev);
  return ev;
};
/** The pane that has the keyboard (its textarea is focused). */
const typingPane = (): HTMLElement | undefined => panes().find((p) => p.contains(document.activeElement));
const altDigit = (n: number): KeyboardEvent => press(typingPane() ?? panes()[0], String(n), `Digit${n}`, 0x30 + n, { altKey: true });
const plus = (): KeyboardEvent => press(typingPane() ?? panes()[0], '+', 'Equal', 0xbb, { altKey: true, shiftKey: true });
const minus = (): KeyboardEvent => press(typingPane() ?? panes()[0], '_', 'Minus', 0xbd, { altKey: true, shiftKey: true });
const inputs = (ws: FakeSocket, from: number): string[] => ws.sent.slice(from).filter((m) => m.type === 'input').map((m) => `${m.session_id} ${JSON.stringify(m.data)}`);
/** The messages since `from`, without the resizes. */
const sent = (ws: FakeSocket, from: number): string[] => ws.since(from).filter((m) => !m.startsWith('resize'));
const menuRow = (label: string): HTMLButtonElement => {
  const row = [...document.querySelectorAll<HTMLButtonElement>('#overlays [role^="menuitem"]')].find((b) => (b.querySelector('.lbl')?.firstChild?.textContent ?? '').trim() === label || b.querySelector('.lbl')?.textContent === label);
  if (!row) throw new Error(`no menu row ${label}: ${[...document.querySelectorAll('#overlays [role^="menuitem"] .lbl')].map((l) => l.textContent).join(' | ')}`);
  return row;
};
const split = (label: string): void => {
  document.querySelector<HTMLButtonElement>('#tab-actions .split-btn')!.click();
  menuRow(label).click();
};
const attachAll = (ws: FakeSocket, ids: number[], cwd = A): void => {
  for (const id of ids) ws.receive({ type: 'attached', session: session(id, cwd), kitty_flags: 0, catch_up: true });
};

beforeEach(() => {
  stubApp();
  Object.defineProperty(navigator, 'clipboard', { value: { readText: async () => 'from the clipboard', writeText: async () => {} }, configurable: true });
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

/** Alpha (sessions 1 to `n`) and Beta (one more); tab 1 shown and attached, the others paused. */
async function alpha(n = 5): Promise<FakeSocket> {
  const ws = await startApp();
  const ids = Array.from({ length: n }, (_, i) => i + 1);
  ws.receive({ type: 'sessions', sessions: [...ids.map((id) => session(id, A)), session(n + 1, B)] });
  ws.receive({ type: 'attached', session: session(1, A), kitty_flags: 0, cols: 80, rows: 24 });
  return ws;
}

/** Alpha in a grid: sessions 1 to 4 on screen, 1 typing. */
async function grid(): Promise<FakeSocket> {
  const ws = await alpha();
  split('Grid');
  attachAll(ws, [2, 3, 4]);
  return ws;
}

describe('the arrangements: two to four panes', () => {
  it('Grid from Split ▾: the next three tabs resumed (none paused), the first types, each pane in its box; Side by side then lets the last two go', async () => {
    const ws = await alpha();
    let from = ws.sent.length;
    split('Grid');
    expect(sent(ws, from)).toEqual(['resume 2', 'resume 3', 'resume 4', 'focus 1']);
    expect(arrangement()).toBe('grid');
    expect(onScreen()).toEqual([1, 2, 3, 4]);
    expect(cells()).toHaveLength(4);
    expect(document.activeElement).toBe(textarea(panes()[0]));
    expect(cells().map((c) => c.classList.contains('typing'))).toEqual([true, false, false, false]);
    // Each pane, and its header's cell, in its box of the 6 x 2 grid (split.ts boxInset), the pane under its header.
    const G = '(100% + var(--k-size-gutter))';
    const top = (y: number) => `calc(${y} * ${G} / 2 + var(--k-size-pane-head))`;
    expect(panes().slice(0, 4).map((p) => p.style.inset)).toEqual([
      `${top(0)} calc(3 * ${G} / 6) calc(1 * ${G} / 2) 0`,
      `${top(0)} 0 calc(1 * ${G} / 2) calc(3 * ${G} / 6)`,
      `${top(1)} calc(3 * ${G} / 6) 0 0`,
      `${top(1)} 0 0 calc(3 * ${G} / 6)`,
    ]);
    expect(cells().map((c) => c.style.inset)).toEqual([
      `0 calc(3 * ${G} / 6) calc(1 * ${G} / 2) 0`,
      `0 0 calc(1 * ${G} / 2) calc(3 * ${G} / 6)`,
      `calc(1 * ${G} / 2) calc(3 * ${G} / 6) 0 0`,
      `calc(1 * ${G} / 2) 0 0 calc(3 * ${G} / 6)`,
    ]);
    expect(panes().slice(0, 4).map((p) => p.classList.contains('dim'))).toEqual([false, true, true, true]);
    attachAll(ws, [2, 3, 4]);
    from = ws.sent.length;
    split('Side by side');
    expect(sent(ws, from)).toEqual(['pause 3', 'pause 4', 'focus 1']);
    expect([arrangement(), onScreen()]).toEqual(['side', [1, 2]]);
  });

  it('One + two, then Three columns: the same three sessions re-arranged, nothing paused, resumed or sent', async () => {
    const ws = await alpha();
    let from = ws.sent.length;
    split('One + two');
    expect(sent(ws, from)).toEqual(['resume 2', 'resume 3', 'focus 1']);
    expect([arrangement(), onScreen()]).toEqual(['main3', [1, 2, 3]]);
    attachAll(ws, [2, 3]);
    from = ws.sent.length;
    split('Three columns');
    expect([arrangement(), onScreen()]).toEqual(['cols3', [1, 2, 3]]);
    expect(sent(ws, from)).toEqual([]);
  });

  it('Alt+Shift+Plus adds a pane each press (side by side, three columns, the grid), Alt+Shift+Minus too (stacked, One + two, the grid), and the other key switches the arrangement; nothing reaches the PTY', async () => {
    const ws = await alpha();
    const from = ws.sent.length;
    const seen: Array<string | undefined> = [];
    for (const key of [plus, plus, plus, plus]) {
      expect(key().defaultPrevented).toBe(true);
      seen.push(arrangement());
    }
    expect(seen).toEqual(['side', 'cols3', 'grid', 'grid']);
    split('One session (no split)');
    seen.length = 0;
    for (const key of [minus, plus, minus, minus, plus]) {
      key();
      seen.push(arrangement());
    }
    expect(seen).toEqual(['stacked', 'side', 'stacked', 'main3', 'cols3']);
    expect(inputs(ws, from)).toEqual([]);
  });

  it('an arrangement needs as many sessions: with three, Grid is disabled and Alt+Shift+Plus stops at three columns', async () => {
    await alpha(3);
    document.querySelector<HTMLButtonElement>('#tab-actions .split-btn')!.click();
    expect(['Side by side', 'Stacked', 'One + two', 'Three columns', 'Grid'].map((l) => menuRow(l).disabled)).toEqual([false, false, false, false, true]);
    expect(menuRow('Grid').querySelector('small')!.textContent).toBe('Needs four sessions in this project');
    document.querySelector<HTMLButtonElement>('#tab-actions .split-btn')!.click();
    plus();
    plus();
    plus();
    expect(arrangement()).toBe('cols3');
  });

  it('Remove from split takes one pane out: the others stay, the split one smaller; its tab closed does too', async () => {
    const ws = await grid();
    let from = ws.sent.length;
    cells()[1].querySelector<HTMLButtonElement>('[aria-label="Pane options"]')!.click();
    menuRow('Remove from split').click();
    expect(sent(ws, from)).toEqual(['pause 2', 'focus 1']);
    expect([arrangement(), onScreen()]).toEqual(['main3', [1, 3, 4]]);
    // Session 3 ends and its tab is closed: two panes are left.
    ws.receive({ type: 'exited', session_id: 3, exit_code: 0 });
    tabs()[2].querySelector<HTMLElement>('.close')!.click();
    from = ws.sent.length;
    expect([arrangement(), onScreen().length]).toEqual(['side', 2]);
    expect(sent(ws, from).some((m) => m.startsWith('pause'))).toBe(false);
  });
});

describe('swapping: any number of terminals, the panes choose which are on screen', () => {
  it('Alt+3 puts the current tab in pane 3, swapping with the one there: nothing paused or resumed, and the keyboard goes with it', async () => {
    const ws = await grid();
    const from = ws.sent.length;
    const ev = altDigit(3);
    expect(ev.defaultPrevented).toBe(true);
    expect(onScreen()).toEqual([3, 2, 1, 4]);
    expect(sent(ws, from).filter((m) => m.startsWith('pause') || m.startsWith('resume'))).toEqual([]);
    expect(inputs(ws, from)).toEqual([]);
    expect(cells()[2].classList.contains('typing')).toBe(true);
    expect(document.activeElement).toBe(textarea(panes()[0]));
    // Alt+1 brings it back.
    altDigit(1);
    expect(onScreen()).toEqual([1, 2, 3, 4]);
  });

  it('Alt+1…4 are the shell\'s while there is no split', async () => {
    const ws = await alpha();
    const from = ws.sent.length;
    altDigit(2);
    expect(arrangement()).toBeUndefined();
    expect(inputs(ws, from)).toHaveLength(1);
  });

  it('Show in pane N (a tab\'s right-click): a tab off screen takes the pane (the one there is paused), one on screen swaps, a pane past the last makes the split bigger', async () => {
    const ws = await alpha();
    split('Side by side');
    attachAll(ws, [2]);
    const showIn = (tab: number, label: string): void => {
      tabs()[tab - 1].dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 40, clientY: 20 }));
      menuRow(label).click();
    };
    // The menu names the tab and checks the pane it is in.
    tabs()[1].dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    expect(document.querySelector('#overlays .menu-title')!.textContent).toBe('2 S02 · Shell');
    expect(menuRow('Show in pane 2').getAttribute('aria-checked')).toBe('true');
    document.body.dispatchEvent(new Event('pointerdown', { bubbles: true }));
    let from = ws.sent.length;
    showIn(5, 'Show in pane 2');
    expect(sent(ws, from)).toEqual(['pause 2', 'resume 5', 'focus 5']);
    expect(onScreen()).toEqual([1, 5]);
    ws.receive({ type: 'attached', session: session(5, A), kitty_flags: 0, catch_up: true });
    from = ws.sent.length;
    showIn(1, 'Show in pane 2');
    expect(onScreen()).toEqual([5, 1]);
    expect(sent(ws, from).filter((m) => !m.startsWith('focus'))).toEqual([]);
    from = ws.sent.length;
    showIn(3, 'Show in pane 4');
    expect(arrangement()).toBe('grid');
    const now = onScreen();
    expect([now.slice(0, 2), now[3], new Set(now).size]).toEqual([[5, 1], 3, 4]);
    expect(sent(ws, from).filter((m) => m.startsWith('resume')).sort()).toEqual([`resume ${now[2]}`, 'resume 3'].sort());
  });

  it("the pane's picker: each of the project's terminals by chip, where it is; one picked is shown in that pane", async () => {
    const ws = await alpha();
    split('Side by side');
    attachAll(ws, [2]);
    cells()[1].querySelector<HTMLButtonElement>('.pick')!.click();
    const rows = [...document.querySelectorAll<HTMLElement>('#overlays .picker [role="menuitemradio"]')];
    expect(rows.map((r) => [r.querySelector('.chip')!.textContent, r.querySelector('.lbl')!.textContent, r.querySelector('.hint')!.textContent, r.getAttribute('aria-checked')])).toEqual([
      ['1', 'S01 · Shell', 'Pane 1', 'false'],
      ['2', 'S02 · Shell', 'Pane 2', 'true'],
      ['3', 'S03 · Shell', 'Not shown', 'false'],
      ['4', 'S04 · Shell', 'Not shown', 'false'],
      ['5', 'S05 · Shell', 'Not shown', 'false'],
    ]);
    const from = ws.sent.length;
    rows[3].click();
    expect(onScreen()).toEqual([1, 4]);
    expect(sent(ws, from)).toEqual(['pause 2', 'resume 4', 'focus 4']);
  });

  it('a tab dragged onto a pane, its screen or its header, is shown there; the pane is outlined while the tab is over it; a file dropped on a Watch-only pane is still refused', async () => {
    const ws = await grid();
    const data: Record<string, string> = {};
    const transfer = { types: [] as string[], setData(t: string, v: string) { data[t] = v; this.types.push(t); }, getData: (t: string) => data[t] ?? '', dropEffect: 'none', effectAllowed: 'all' };
    const drag = (type: string, target: Element, dt: object = transfer): Event => {
      const ev = new Event(type, { bubbles: true, cancelable: true });
      Object.defineProperty(ev, 'dataTransfer', { value: dt });
      target.dispatchEvent(ev);
      return ev;
    };
    expect(tabs()[4].draggable).toBe(true);
    drag('dragstart', tabs()[4]);
    const screen3 = panes()[2].querySelector('.xterm-screen')!;
    expect(drag('dragover', screen3).defaultPrevented, 'the drop is allowed').toBe(true);
    expect(panes()[2].classList.contains('drop')).toBe(true);
    let from = ws.sent.length;
    drag('drop', screen3);
    expect(panes()[2].classList.contains('drop')).toBe(false);
    expect(onScreen()).toEqual([1, 2, 5, 4]);
    expect(sent(ws, from)).toEqual(['pause 3', 'resume 5', 'focus 5']);
    // Onto pane 1's header: tab 2, on screen in pane 2, swaps with it.
    ws.receive({ type: 'attached', session: session(5, A), kitty_flags: 0, catch_up: true });
    const t2: Record<string, string> = {};
    const transfer2 = { types: [] as string[], setData(t: string, v: string) { t2[t] = v; this.types.push(t); }, getData: (t: string) => t2[t] ?? '' };
    drag('dragstart', tabs()[1], transfer2);
    from = ws.sent.length;
    drag('drop', cells()[0].querySelector('.pane-head')!, transfer2);
    expect(onScreen()).toEqual([2, 1, 5, 4]);
    expect(sent(ws, from).filter((m) => m.startsWith('pause') || m.startsWith('resume'))).toEqual([]);
    // A file (not a tab) dropped on a Watch-only pane is refused; a drag that is not a tab's moves nothing.
    cells()[3].querySelector<HTMLButtonElement>('[aria-label="Watch only: refuse typing in this pane"]')!.click();
    const file = { types: ['Files'], getData: () => '' };
    expect(drag('drop', textarea(panes()[3]), file).defaultPrevented, 'refused').toBe(true);
    expect(drag('dragover', panes()[0].querySelector('.xterm-screen')!, file).defaultPrevented, 'not a tab: the browser decides').toBe(false);
    expect(onScreen()).toEqual([2, 1, 5, 4]);
  });
});

describe('four panes: one types, the others stream, Watch only', () => {
  it('Alt+Arrow moves the keyboard across the grid (focus names it), skipping a Watch-only pane; nothing is paused', async () => {
    const ws = await grid();
    // Pane 2 (session 2) Watch only.
    cells()[1].querySelector<HTMLButtonElement>('[aria-label="Watch only: refuse typing in this pane"]')!.click();
    const from = ws.sent.length;
    const arrow = (key: string, keyCode: number): void => void press(typingPane()!, key, key, keyCode, { altKey: true });
    arrow('ArrowRight', 0x27); // pane 2 is Watch only and nothing is beyond it: stays
    expect(ws.since(from)).toEqual([]);
    arrow('ArrowDown', 0x28);
    expect(document.activeElement).toBe(textarea(panes()[2]));
    arrow('ArrowRight', 0x27);
    expect(document.activeElement).toBe(textarea(panes()[3]));
    arrow('ArrowUp', 0x26); // pane 2, Watch only: stays
    arrow('ArrowLeft', 0x25);
    expect(ws.since(from)).toEqual(['focus 3', 'focus 4', 'focus 3']);
    expect(cells().map((c) => c.classList.contains('typing'))).toEqual([false, false, true, false]);
    expect(panes().slice(0, 4).map((p) => p.classList.contains('dim'))).toEqual([true, true, false, true]);
  });

  it('only the typing pane sends what is typed; a Watch-only pane sends nothing typed or pasted, and still answers its program', async () => {
    const ws = await grid();
    cells()[3].querySelector<HTMLButtonElement>('[aria-label="Watch only: refuse typing in this pane"]')!.click();
    let from = ws.sent.length;
    press(panes()[3], 'Enter', 'Enter', 0x0d);
    const paste = new Event('paste', { bubbles: true, cancelable: true });
    Object.defineProperty(paste, 'clipboardData', { value: { getData: () => 'pasted' } });
    textarea(panes()[3]).dispatchEvent(paste);
    expect(inputs(ws, from)).toEqual([]);
    ws.receiveOutput(4, 'caught up\r\n'); // its catch-up (a replay: its queries are not answered)
    ws.receiveOutput(4, '\x1b[c'); // DA1, live
    await vi.waitFor(() => expect(inputs(ws, from)).toEqual(['4 "\\u001b[?1;2c"']));
    from = ws.sent.length;
    press(panes()[0], 'Enter', 'Enter', 0x0d);
    expect(inputs(ws, from)).toHaveLength(1);
    expect(inputs(ws, from)[0]).toMatch(/^1 /);
  });

  it('every pane on screen is seen: its end raises no toast; a tab off screen still does', async () => {
    const ws = await grid();
    ws.receive({ type: 'exited', session_id: 4, exit_code: 0 });
    await new Promise((r) => setTimeout(r, 400));
    expect(document.querySelector('#overlays .toast')).toBeNull();
    ws.receive({ type: 'exited', session_id: 5, exit_code: 0 });
    await vi.waitFor(() => expect(document.querySelector('#overlays .toast')).not.toBeNull());
  });
});

describe('terminal chips', () => {
  const chips = (): string[] => tabs().filter((t) => !t.hidden).map((t) => `${t.querySelector('.label')!.textContent} ${t.querySelector('.chip')!.textContent}`);

  it('each terminal keeps its number as tabs open and close; a new one takes the lowest number free in its project', async () => {
    const ws = await startApp();
    ws.receive({ type: 'sessions', sessions: [session(1, A), session(2, A), session(3, A), session(4, B)] });
    ws.receive({ type: 'attached', session: session(1, A), kitty_flags: 0, cols: 80, rows: 24 });
    expect(chips()).toEqual(['S01 · Shell 1', 'S02 · Shell 2', 'S03 · Shell 3']);
    // Beta numbers its own from 1.
    expect(tabs()[3].querySelector('.chip')!.textContent).toBe('1');
    ws.receive({ type: 'exited', session_id: 2, exit_code: 0 });
    tabs()[1].querySelector<HTMLElement>('.close')!.click();
    expect(chips()).toEqual(['S01 · Shell 1', 'S03 · Shell 3']);
    ws.receive({ type: 'spawned', session: session(7, A) });
    ws.receive({ type: 'spawned', session: session(8, A) });
    expect(chips()).toEqual(['S01 · Shell 1', 'S03 · Shell 3', 'S07 · Shell 2', 'S08 · Shell 4']);
    // The same number on the pane's header and the rail's card, in the same colour.
    split('Side by side');
    const head = cells().map((c) => c.querySelector('.pick .chip')!);
    expect(head.map((c) => [c.textContent, c.className])).toEqual([
      ['4', 'chip c4'],
      ['1', 'chip c1'],
    ]);
    const card = document.querySelector('#rail [data-session-card="7"]')!;
    expect(card.querySelector('.chip')!.textContent).toBe('2');
    expect(tabs().find((t) => t.textContent!.includes('S07'))!.querySelector('.chip')!.className).toBe('chip c2');
  });

  it("the rail groups the terminals by chip, says which pane each is in, and a card shows its terminal: in a pane if it is off screen", async () => {
    const ws = await grid();
    const card = (id: number): HTMLElement => document.querySelector<HTMLElement>(`#rail [data-session-card="${id}"]`)!;
    expect([...document.querySelectorAll<HTMLElement>('#rail [data-session-card]')].map((c) => c.dataset.sessionCard)).toEqual(['1', '2', '3', '4', '5']);
    expect([1, 2, 3, 4, 5].map((id) => card(id).querySelector('.where')?.textContent ?? null)).toEqual(['Pane 1', 'Pane 2', 'Pane 3', 'Pane 4', null]);
    // A card of a terminal on screen: the keyboard goes there.
    let from = ws.sent.length;
    card(3).querySelector<HTMLButtonElement>('.card-open')!.click();
    expect(ws.since(from)).toEqual(['focus 3']);
    // One off screen: shown in the typing pane (the one there leaves the screen).
    from = ws.sent.length;
    card(5).querySelector<HTMLButtonElement>('.card-open')!.click();
    expect(onScreen()).toEqual([1, 2, 5, 4]);
    expect(sent(ws, from)).toEqual(['pause 3', 'resume 5', 'focus 5']);
    expect(card(5).querySelector('.where')!.textContent).toBe('Pane 3');
  });
});

describe('the layout is kept: save_layout, and a relaunch', () => {
  const FEATURES = ['focus', 'kitty', 'pause', 'snapshot', 'persist'];
  const key = (id: number): string => `00000000-0000-4000-8000-${String(id).padStart(12, '0')}`;
  const live = (id: number): SessionInfo => ({ ...session(id, A), key: key(id) });
  const tab = (id: number, position: number): TabRecord => ({ position, session_key: key(id), project: A });
  async function relaunch(state: Record<string, unknown>, ids: number[]): Promise<FakeSocket> {
    const ws = await startApp(FEATURES);
    ws.receive({ type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, tabs: ids.map((id, i) => tab(id, i)), settings: {}, ...state });
    ws.receive({ type: 'sessions', sessions: ids.map(live) });
    return ws;
  }
  const lastLayout = (ws: FakeSocket): Record<string, unknown> => ws.sent.filter((m) => m.type === 'save_layout').at(-1)!.layout as Record<string, unknown>;

  it('a four-pane split is saved (panes by key, the typing pane, the locks) with each tab\'s number, and comes back on a relaunch', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const ws = await relaunch({}, [1, 2, 3, 4, 5]);
    split('Grid');
    cells()[2].querySelector<HTMLButtonElement>('[aria-label="Watch only: refuse typing in this pane"]')!.click();
    altDigit(2); // session 1 into pane 2, with the keyboard
    await vi.advanceTimersByTimeAsync(400);
    const saved = lastLayout(ws);
    expect(saved).toEqual({
      v: 1, preset: 'agents', shown: key(1),
      split: { arrangement: 'grid', panes: [key(2), key(1), key(3), key(4)], typing: 1, locked: [false, false, true, false] },
      chips: { [key(1)]: 1, [key(2)]: 2, [key(3)]: 3, [key(4)]: 4, [key(5)]: 5 },
    });
    vi.useRealTimers();
    await relaunch({ layout: saved }, [1, 2, 3, 4, 5]);
    expect([arrangement(), onScreen()]).toEqual(['grid', [2, 1, 3, 4]]);
    expect(cells().map((c) => [c.classList.contains('typing'), c.classList.contains('watch')])).toEqual([[false, false], [true, false], [false, true], [false, false]]);
    expect(document.activeElement).toBe(textarea(panes()[0]));
  });

  it("a relaunch gives each kept tab its number back, whatever the tabs' order", async () => {
    const chips = { [key(1)]: 3, [key(2)]: 1, [key(3)]: 2 };
    await relaunch({ layout: { v: 1, preset: 'agents', split: null, shown: key(1), chips } }, [1, 2, 3]);
    expect(tabs().map((t) => t.querySelector('.chip')!.textContent)).toEqual(['3', '1', '2']);
  });

  it('a two-pane record an older build saved (no chips) loads as it did, the numbers given in tab order', async () => {
    const layout = { v: 1, preset: 'agents', split: { arrangement: 'stacked', panes: [key(3), key(1)], typing: 0, locked: [false, true] }, shown: key(3) };
    await relaunch({ layout }, [1, 2, 3]);
    expect([arrangement(), onScreen()]).toEqual(['stacked', [3, 1]]);
    expect(cells().map((c) => c.classList.contains('watch'))).toEqual([false, true]);
    expect(tabs().map((t) => t.querySelector('.chip')!.textContent)).toEqual(['1', '2', '3']);
  });

  it('a kept grid whose tab did not come back keeps the panes that did, in a smaller arrangement', async () => {
    const layout = { v: 1, preset: 'agents', split: { arrangement: 'grid', panes: [key(1), key(2), key(9), key(4)], typing: 2, locked: [false, true, false, false] }, shown: key(9) };
    await relaunch({ layout }, [1, 2, 3, 4]);
    expect([arrangement(), onScreen()]).toEqual(['main3', [1, 2, 4]]);
    expect(cells().map((c) => [c.classList.contains('typing'), c.classList.contains('watch')])).toEqual([[true, false], [false, true], [false, false]]);
  });
});

describe('K3: a show restyles only the panes whose place changed', () => {
  // The K3 regression after the multi-pane layouts: every show set each pane's box again, as
  // inherited custom properties, so the browser restyled every element of every pane on screen
  // (the terminals' too) before the shown tab's catch-up could be drawn.
  it('the keyboard moving restyles no pane; a tab shown into a pane, or two panes swapping, restyles just those', async () => {
    await grid();
    // Every write to a pane's inline style, whatever its value (the browser restyles on a write of
    // the same value too; jsdom does not report one as a mutation): the setters and setProperty.
    const written = new Set<CSSStyleDeclaration>();
    const proto = Object.getPrototypeOf(panes()[0].style) as Record<string, unknown>;
    const owner = (name: string): object => {
      for (let o: object | null = proto; o; o = Object.getPrototypeOf(o)) if (Object.getOwnPropertyDescriptor(o, name)) return o;
      throw new Error(`no ${name}`);
    };
    const restore: Array<() => void> = [];
    for (const name of ['inset', 'left', 'top', 'right', 'bottom', 'cssText']) {
      const at = owner(name);
      const d = Object.getOwnPropertyDescriptor(at, name)!;
      Object.defineProperty(at, name, {
        ...d,
        set(this: CSSStyleDeclaration, v: string) {
          written.add(this);
          d.set!.call(this, v);
        },
      });
      restore.push(() => Object.defineProperty(at, name, d));
    }
    const setPropertyOwner = owner('setProperty') as Record<string, unknown>;
    const setProperty = setPropertyOwner.setProperty as (this: CSSStyleDeclaration, ...a: string[]) => void;
    setPropertyOwner.setProperty = function (this: CSSStyleDeclaration, ...a: string[]) {
      written.add(this);
      setProperty.apply(this, a);
    };
    restore.push(() => (setPropertyOwner.setProperty = setProperty));
    const which = (): number[] => {
      const got = panes().flatMap((p, i) => (written.has(p.style) ? [i + 1] : []));
      written.clear();
      return got;
    };
    try {
      press(typingPane()!, 'ArrowRight', 'ArrowRight', 0x27, { altKey: true });
      press(typingPane()!, 'ArrowDown', 'ArrowDown', 0x28, { altKey: true });
      expect(which(), 'the keyboard moved').toEqual([]);
      // Tab 5 into pane 4 (session 4 leaves the screen): pane 5 is placed, pane 4 let go.
      document.querySelector<HTMLButtonElement>('#rail [data-session-card="5"] .card-open')!.click();
      expect(onScreen()).toEqual([1, 2, 3, 5]);
      expect(which()).toEqual([4, 5]);
      // Session 1 into pane 2 (Alt+2 from pane 1): the two swap; panes 3 and 5 stay as they are.
      press(typingPane()!, 'ArrowUp', 'ArrowUp', 0x26, { altKey: true });
      press(typingPane()!, 'ArrowLeft', 'ArrowLeft', 0x25, { altKey: true });
      expect(document.activeElement).toBe(textarea(panes()[0]));
      expect(which(), 'the keyboard moved').toEqual([]);
      altDigit(2);
      expect(onScreen()).toEqual([2, 1, 3, 5]);
      expect(which()).toEqual([1, 2]);
    } finally {
      for (const r of restore) r();
    }
  });
});

describe('refits: only a pane whose size changed', () => {
  it('a new arrangement of the same sessions, and a window resize, fit only the panes whose size changed', async () => {
    // The ResizeObserver main.ts makes on #panes, kept to be called as the browser would.
    let observed: (() => void) | null = null;
    vi.stubGlobal(
      'ResizeObserver',
      class {
        constructor(cb: () => void) {
          observed = cb;
        }
        observe(): void {}
        disconnect(): void {}
      },
    );
    // jsdom has no layout: each pane's size is stood in for (0 x 0 unless set).
    const sizes = new Map<Element, { w: number; h: number }>();
    const proto = HTMLElement.prototype as unknown as Record<string, unknown>;
    Object.defineProperty(proto, 'clientWidth', { configurable: true, get(this: Element) { return sizes.get(this)?.w ?? 0; } });
    Object.defineProperty(proto, 'clientHeight', { configurable: true, get(this: Element) { return sizes.get(this)?.h ?? 0; } });
    try {
      await alpha();
      const { FitAddon } = await import('@xterm/addon-fit');
      const log: string[] = [];
      vi.spyOn(FitAddon.prototype, 'fit').mockImplementation(function (this: { _terminal?: { element?: HTMLElement } }) {
        log.push(`fit ${panes().indexOf(this._terminal!.element!.parentElement!) + 1}`);
      });
      const size = (pane: number, w: number, h: number): void => void sizes.set(panes()[pane - 1], { w, h });
      // One + two: the large pane and two small ones.
      size(1, 600, 700);
      size(2, 600, 340);
      size(3, 600, 340);
      split('One + two');
      expect(log.sort()).toEqual(['fit 1', 'fit 2', 'fit 3']);
      // Three columns: here panes 1 and 2 change size, pane 3 does not.
      log.length = 0;
      size(1, 400, 700);
      size(2, 400, 700);
      split('Three columns');
      expect(log).toEqual(['fit 1', 'fit 2']);
      // The window resized: only the pane whose size changed.
      log.length = 0;
      size(3, 380, 700);
      observed!();
      expect(log).toEqual(['fit 3']);
      log.length = 0;
      observed!();
      expect(log, 'no size changed').toEqual([]);
    } finally {
      delete proto.clientWidth;
      delete proto.clientHeight;
    }
  });
});
