// @vitest-environment jsdom
// The two-pane split (plan Task 15, DESIGN §7b) in the real main.ts and index.html: both panes
// stream (neither is paused), the typing pane is the `focus` session, Alt+Arrow and a click move the
// keyboard, Watch only refuses what the user types, pastes, drops or clicks (and still answers the
// program's queries), and leaving the split pauses the session that left the screen.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, session, startApp, stubApp } from './testing/fake-socket';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));
/** A WebGL renderer that loads in jsdom: each records whether it was let go. */
const gl = vi.hoisted(() => ({ addons: [] as Array<{ disposed: boolean; term: unknown }> }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    rec = { disposed: false, term: null as unknown };
    constructor() {
      gl.addons.push(this.rec);
    }
    activate(term: unknown): void {
      this.rec.term = term;
    }
    onContextLoss(): void {}
    dispose(): void {
      this.rec.disposed = true;
    }
  },
}));

const A = 'C:\\Work\\Alpha';
const B = 'C:\\Work\\Beta';

const panes = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('#panes .pane:not(.measure)')];
const textarea = (pane: HTMLElement): HTMLTextAreaElement => pane.querySelector('textarea')!;
/** A key press on a pane's textarea, as the browser delivers it. */
const press = (pane: HTMLElement, key: string, code: string, keyCode: number, mods: { ctrlKey?: boolean; shiftKey?: boolean; altKey?: boolean } = {}): KeyboardEvent => {
  const ev = new KeyboardEvent('keydown', { key, code, keyCode, bubbles: true, cancelable: true, ...mods });
  textarea(pane).dispatchEvent(ev);
  return ev;
};
const inputs = (ws: FakeSocket, from: number): string[] => ws.sent.slice(from).filter((m) => m.type === 'input').map((m) => `${m.session_id} ${JSON.stringify(m.data)}`);
const menuRow = (label: string): HTMLButtonElement => {
  const row = [...document.querySelectorAll<HTMLButtonElement>('#overlays [role^="menuitem"]')].find((b) => b.querySelector('.lbl')?.firstChild?.textContent === label);
  if (!row) throw new Error(`no menu row ${label}`);
  return row;
};
const openSplitMenu = (): void => document.querySelector<HTMLButtonElement>('#tab-actions .split-btn')!.click();
const cells = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('#paneheads .cell')];

beforeEach(() => {
  stubApp();
  gl.addons = [];
  Object.defineProperty(navigator, 'clipboard', { value: { readText: async () => 'from the clipboard', writeText: async () => {} }, configurable: true });
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

/** Alpha (sessions 1, 2, 3) and Beta (4); tab 1 shown and attached, the others paused. */
async function alpha(): Promise<FakeSocket> {
  const ws = await startApp();
  ws.receive({ type: 'sessions', sessions: [session(1, A), session(2, A), session(3, A), session(4, B)] });
  ws.receive({ type: 'attached', session: session(1, A), kitty_flags: 0, cols: 80, rows: 24 });
  return ws;
}

/** Side by side from the Split menu: sessions 1 (typing) and 2. */
async function sideBySide(): Promise<FakeSocket> {
  const ws = await alpha();
  openSplitMenu();
  menuRow('Side by side').click();
  ws.receive({ type: 'attached', session: session(2, A), kitty_flags: 0, catch_up: true });
  return ws;
}

describe('entering and leaving a split', () => {
  it('the second session is resumed and neither is paused; the typing pane is the focus; both are on screen', async () => {
    const ws = await alpha();
    const from = ws.sent.length;
    openSplitMenu();
    menuRow('Side by side').click();
    expect(ws.since(from).filter((m) => !m.startsWith('resize'))).toEqual(['resume 2', 'focus 1']);
    const [p1, p2] = panes();
    expect([p1.classList.contains('active'), p2.classList.contains('active'), panes()[2].classList.contains('active')]).toEqual([true, true, false]);
    expect([p1.classList.contains('split-a'), p2.classList.contains('split-b')]).toEqual([true, true]);
    expect(document.querySelector<HTMLElement>('#panes')!.dataset.split).toBe('side');
    expect(document.activeElement).toBe(textarea(p1));
    // The headers: the typing pane's says so, and the pane beside it is dimmed.
    expect(cells().map((c) => c.getAttribute('aria-label'))).toEqual(['S01 · Shell, Alpha, typing here', 'S02 · Shell, Alpha']);
    expect([p1.classList.contains('dim'), p2.classList.contains('dim')]).toEqual([false, true]);
    // Stacked: the same two, nothing paused or resumed.
    const again = ws.sent.length;
    openSplitMenu();
    menuRow('Stacked').click();
    expect(ws.since(again).filter((m) => !m.startsWith('resize'))).toEqual([]);
    expect(document.querySelector<HTMLElement>('#panes')!.dataset.split).toBe('stacked');
  });

  it('Alt+Shift+Plus splits side by side, Alt+Shift+Minus stacked, as in Windows Terminal, and send nothing to the PTY', async () => {
    const ws = await alpha();
    const from = ws.sent.length;
    const ev = press(panes()[0], '+', 'Equal', 0xbb, { altKey: true, shiftKey: true });
    expect(ev.defaultPrevented).toBe(true);
    expect(document.querySelector<HTMLElement>('#panes')!.dataset.split).toBe('side');
    press(panes()[0], '_', 'Minus', 0xbd, { altKey: true, shiftKey: true });
    expect(document.querySelector<HTMLElement>('#panes')!.dataset.split).toBe('stacked');
    expect(inputs(ws, from)).toEqual([]);
  });

  it('leaving the split (One session) pauses the session that left the screen; Remove from split does too', async () => {
    let ws = await sideBySide();
    let from = ws.sent.length;
    openSplitMenu();
    menuRow('One session (no split)').click();
    expect(ws.since(from).filter((m) => !m.startsWith('resize'))).toEqual(['pause 2', 'focus 1']);
    expect(panes()[1].classList.contains('active')).toBe(false);
    expect(document.querySelector<HTMLElement>('#panes')!.dataset.split).toBeUndefined();
    expect(cells()).toEqual([]);
    ws = await sideBySide();
    from = ws.sent.length;
    cells()[0].querySelector<HTMLButtonElement>('[aria-label="Pane options"]')!.click();
    menuRow('Remove from split').click();
    expect(ws.since(from).filter((m) => !m.startsWith('resize'))).toEqual(['pause 1', 'focus 2']);
    expect(ws.sent.slice(from).some((m) => m.type === 'kill'), 'the session keeps running').toBe(false);
  });

  it('a split needs two sessions in the project: with one, Side by side and Stacked are disabled', async () => {
    const ws = await startApp();
    ws.receive({ type: 'sessions', sessions: [session(1, A), session(4, B)] });
    openSplitMenu();
    expect([menuRow('Side by side').disabled, menuRow('Stacked').disabled, menuRow('One session (no split)').disabled]).toEqual([true, true, false]);
    press(panes()[0], '+', 'Equal', 0xbb, { altKey: true, shiftKey: true });
    expect(document.querySelector<HTMLElement>('#panes')!.dataset.split).toBeUndefined();
  });

  it('opening a split fits the new pane and resumes it before the pane already shown is fitted; a pane whose size did not change is not fitted again', async () => {
    // jsdom has no layout: each pane's size is stood in for (0 x 0 unless set).
    const sizes = new Map<Element, { w: number; h: number }>();
    const proto = HTMLElement.prototype as unknown as Record<string, unknown>;
    Object.defineProperty(proto, 'clientWidth', { configurable: true, get(this: Element) { return sizes.get(this)?.w ?? 0; } });
    Object.defineProperty(proto, 'clientHeight', { configurable: true, get(this: Element) { return sizes.get(this)?.h ?? 0; } });
    try {
      const ws = await alpha();
      const { FitAddon } = await import('@xterm/addon-fit');
      // Each fit, with the messages sent before it: `fit <pane>`, and `resume <id>` where it went.
      const log: string[] = [];
      let seen = ws.sent.length;
      const catchUp = (): void => {
        log.push(...ws.since(seen).filter((m) => m.startsWith('resume')));
        seen = ws.sent.length;
      };
      vi.spyOn(FitAddon.prototype, 'fit').mockImplementation(function (this: { _terminal?: { element?: HTMLElement } }) {
        catchUp();
        log.push(`fit ${panes().indexOf(this._terminal!.element!.parentElement!) + 1}`);
      });
      // The split halves pane 1 (it was fitted at 0 x 0, the size it had).
      sizes.set(panes()[0], { w: 490, h: 600 });
      openSplitMenu();
      menuRow('Side by side').click();
      catchUp();
      expect(log).toEqual(['fit 2', 'resume 2', 'fit 1']);
      ws.receive({ type: 'attached', session: session(2, A), kitty_flags: 0, catch_up: true });
      // Tab 3 into the typing pane: pane 2 (session 2) keeps its size and is not fitted again.
      const at = log.length;
      document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')[2].click();
      expect(log.slice(at).filter((l) => l.startsWith('fit'))).toEqual(['fit 3']);
      // Its pane resized after all (a window resize, a layout switch fit it anyway; here, a tab put
      // into the typing pane again): then it is.
      sizes.set(panes()[1], { w: 480, h: 600 });
      const again = log.length;
      document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')[0].click();
      expect(log.slice(again).filter((l) => l.startsWith('fit'))).toEqual(['fit 1', 'fit 2']);
    } finally {
      delete proto.clientWidth;
      delete proto.clientHeight;
    }
  });

  it('both panes keep their WebGL renderer; the tabs off screen let theirs go', async () => {
    await sideBySide();
    // Each tab shown so far loaded one: 1, then 2. A third tab clicked goes into the typing pane.
    document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')[2].click();
    const live = gl.addons.filter((a) => !a.disposed).length;
    expect(live, 'the two panes on screen (3 and 2)').toBe(2);
    expect(gl.addons.filter((a) => a.disposed).length, 'tab 1 left the screen').toBe(1);
  });
});

describe('the keyboard in a split', () => {
  it('Alt+Right moves it to the right pane (focus names it), Alt+Left back; a click on a pane moves it too; no pause or resume', async () => {
    const ws = await sideBySide();
    const [p1, p2] = panes();
    const from = ws.sent.length;
    press(p1, 'ArrowRight', 'ArrowRight', 0x27, { altKey: true });
    expect(ws.since(from)).toEqual(['focus 2']);
    expect(document.activeElement).toBe(textarea(p2));
    expect([p1.classList.contains('dim'), p2.classList.contains('dim')]).toEqual([true, false]);
    press(p2, 'ArrowLeft', 'ArrowLeft', 0x25, { altKey: true });
    expect(ws.since(from)).toEqual(['focus 2', 'focus 1']);
    p2.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true }));
    expect(ws.since(from)).toEqual(['focus 2', 'focus 1', 'focus 2']);
    expect(inputs(ws, from)).toEqual([]);
    // A tab already in a pane, clicked: the keyboard goes there; nothing is paused.
    document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')[0].click();
    expect(ws.since(from).at(-1)).toBe('focus 1');
    expect(ws.since(from).some((m) => m.startsWith('pause') || m.startsWith('resume'))).toBe(false);
  });

  it('a tab of the project not on screen goes into the typing pane (the one it replaces is paused); one of another project ends the split', async () => {
    const ws = await sideBySide();
    let from = ws.sent.length;
    document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')[2].click();
    expect(ws.since(from).filter((m) => !m.startsWith('resize'))).toEqual(['pause 1', 'resume 3', 'focus 3']);
    expect(panes()[2].classList.contains('split-a')).toBe(true);
    ws.receive({ type: 'attached', session: session(3, A), kitty_flags: 0, catch_up: true });
    from = ws.sent.length;
    const row = [...document.querySelectorAll<HTMLElement>('#sidebar [data-project]')].find((el) => el.textContent?.includes('Beta'))!;
    row.click();
    expect(ws.since(from).filter((m) => !m.startsWith('resize'))).toEqual(['pause 3', 'pause 2', 'resume 4', 'focus 4']);
    expect(document.querySelector<HTMLElement>('#panes')!.dataset.split).toBeUndefined();
  });
});

describe('Watch only', () => {
  /** Side by side with pane 2 (session 2) Watch only, from its header's lock. */
  async function watching(): Promise<FakeSocket> {
    const ws = await sideBySide();
    cells()[1].querySelector<HTMLButtonElement>('[aria-label="Watch only: refuse typing in this pane"]')!.click();
    return ws;
  }

  it('a Watch-only pane sends no input for typed text, a paste, a dropped file or a right-click paste; the typing pane sends each', async () => {
    const ws = await watching();
    const [p1, p2] = panes();
    expect(p2.classList.contains('watch-only')).toBe(true);
    expect(cells()[1].querySelector('.watchb')?.textContent).toBe('Watch only');
    const paste = (pane: HTMLElement): void => {
      const ev = new Event('paste', { bubbles: true, cancelable: true });
      Object.defineProperty(ev, 'clipboardData', { value: { getData: () => 'pasted' } });
      textarea(pane).dispatchEvent(ev);
    };
    const drop = (pane: HTMLElement): boolean => textarea(pane).dispatchEvent(new Event('drop', { bubbles: true, cancelable: true }));
    const rightClick = (pane: HTMLElement): void => void pane.querySelector('.xterm-screen')!.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 }));
    const typed = (pane: HTMLElement): void => {
      press(pane, 'Enter', 'Enter', 0x0d);
      press(pane, 'k', 'KeyK', 0x4b, { ctrlKey: true });
      textarea(pane).dispatchEvent(new InputEvent('input', { data: 'é', inputType: 'insertText', bubbles: true }));
    };
    // The Watch-only pane: nothing.
    let from = ws.sent.length;
    typed(p2);
    paste(p2);
    expect(drop(p2), 'the drop is refused').toBe(false);
    rightClick(p2);
    await new Promise((r) => setTimeout(r, 0));
    expect(inputs(ws, from)).toEqual([]);
    // The typing pane: each one goes (the same events, so they are real input).
    from = ws.sent.length;
    typed(p1);
    paste(p1);
    expect(drop(p1), 'a drop on a pane that types is left to the browser').toBe(true);
    rightClick(p1);
    await vi.waitFor(() => expect(inputs(ws, from).length).toBe(5));
    // Enter and Ctrl+K, in win32-input-mode (ConPTY's), then the text, the paste and the right-click's.
    const got = inputs(ws, from);
    expect(got[0]).toMatch(/^1 "\\u001b\[13;28;13;1;/);
    expect(got[1]).toMatch(/^1 "\\u001b\[75;37;11;1;8;/);
    expect(got.slice(2)).toEqual(['1 "é"', '1 "pasted"', '1 "from the clipboard"']);
  });

  it("a Watch-only pane still answers its program's queries: replies are not input", async () => {
    const ws = await watching();
    ws.receiveOutput(2, 'caught up\r\n'); // its catch-up (a replay: its queries are not answered)
    const from = ws.sent.length;
    ws.receiveOutput(2, '\x1b[c'); // DA1, live
    await vi.waitFor(() => expect(inputs(ws, from)).toEqual(['2 "\\u001b[?1;2c"']));
  });

  it('a press on a Watch-only pane says so for 2.5 s, and the keyboard stays where it was', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const ws = await watching();
    const [p1, p2] = panes();
    const from = ws.sent.length;
    const down = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
    p2.querySelector('.xterm-screen')!.dispatchEvent(down);
    expect(down.defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(textarea(p1));
    expect(ws.since(from)).toEqual([]);
    const note = (): string | null => document.querySelector('#paneheads .watch-note')?.textContent ?? null;
    expect(note()).toBe('Watch only: typing is off here. Unlock to type.');
    vi.advanceTimersByTime(2499);
    expect(note()).not.toBeNull();
    vi.advanceTimersByTime(1);
    expect(note()).toBeNull();
    // Alt+Right skips it: the keyboard stays.
    press(p1, 'ArrowRight', 'ArrowRight', 0x27, { altKey: true });
    expect(ws.since(from)).toEqual([]);
  });

  it('locking the typing pane moves the keyboard to the other; with both locked no pane takes input', async () => {
    const ws = await sideBySide();
    const [p1, p2] = panes();
    const from = ws.sent.length;
    cells()[0].querySelector<HTMLButtonElement>('[aria-label="Watch only: refuse typing in this pane"]')!.click();
    expect(ws.since(from)).toEqual(['focus 2']);
    expect(document.activeElement).toBe(textarea(p2));
    cells()[1].querySelector<HTMLButtonElement>('[aria-label="Pane options"]')!.click();
    menuRow('Watch only').click();
    expect(cells().map((c) => c.classList.contains('typing'))).toEqual([false, false]);
    expect(panes().slice(0, 2).every((p) => !p.contains(document.activeElement))).toBe(true);
    const before = ws.sent.length;
    press(p1, 'Enter', 'Enter', 0x0d);
    press(p2, 'Enter', 'Enter', 0x0d);
    expect(inputs(ws, before)).toEqual([]);
  });
});

describe('the status of the pane beside', () => {
  it('a session beside the typing pane is on screen: its end raises no toast (alone, off screen, it does)', async () => {
    const ws = await sideBySide();
    ws.receive({ type: 'exited', session_id: 2, exit_code: 0 });
    await new Promise((r) => setTimeout(r, 400)); // past the publish throttle (250 ms)
    expect(document.querySelector('#overlays .toast'), 'seen as it happened').toBeNull();
    ws.receive({ type: 'exited', session_id: 3, exit_code: 0 });
    await vi.waitFor(() => expect(document.querySelector('#overlays .toast')).not.toBeNull());
  });

  it('a paste or a right-click paste on a Watch-only pane answers nothing: its Needs you stays', async () => {
    const ws = await startApp(['focus', 'kitty', 'pause', 'snapshot', 'signals']);
    ws.receive({ type: 'sessions', sessions: [session(1, A), session(2, A, 'claude')] });
    ws.receive({ type: 'attached', session: session(1, A), kitty_flags: 0, cols: 80, rows: 24 });
    openSplitMenu();
    menuRow('Side by side').click();
    ws.receive({ type: 'attached', session: session(2, A, 'claude'), kitty_flags: 0, catch_up: true });
    cells()[1].querySelector<HTMLButtonElement>('[aria-label="Watch only: refuse typing in this pane"]')!.click();
    ws.receive({ type: 'signals', session_id: 2, title: '✳ Topic', cursor_hidden: true });
    const needs = (): boolean => document.querySelector<HTMLElement>('#tabs button.tab:nth-child(2)')!.dataset.state === 'attention';
    await vi.waitFor(() => expect(needs()).toBe(true));
    const p2 = panes()[1];
    const ev = new Event('paste', { bubbles: true, cancelable: true });
    Object.defineProperty(ev, 'clipboardData', { value: { getData: () => 'pasted' } });
    textarea(p2).dispatchEvent(ev);
    p2.querySelector('.xterm-screen')!.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 }));
    expect(document.querySelector('#paneheads .watch-note'), 'the right-click says why').not.toBeNull();
    await new Promise((r) => setTimeout(r, 300));
    expect(needs(), 'still needs you').toBe(true);
  });
});
