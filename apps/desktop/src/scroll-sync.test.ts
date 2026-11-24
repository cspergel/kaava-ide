// @vitest-environment jsdom
// Each line a write scrolls moved xterm.js 6.0.0's scrollbar there and then (Viewport's sync on
// every buffer scroll), and each move set and cleared the scrollbar's hide timer: a snapshot of
// 10 000 lines cost 20 000 scrollbar updates and timers, about a third of drawing it (WebView2,
// the G7 flood tab). patches/@xterm__xterm@6.0.0.patch syncs once the task that scrolled is over.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { openTerminal, parsed, stubBrowser, type DomTerminal } from './testing/dom-terminal';

let t: DomTerminal | null = null;

beforeEach(() => {
  stubBrowser();
  // Cells of 8 x 16 (jsdom lays nothing out; xterm.js measures a span of 32 W), so that the
  // scrollbar has a size to follow.
  const measured = (el: HTMLElement, px: number): number => (el.classList.contains('xterm-char-measure-element') ? px : 0);
  vi.spyOn(HTMLElement.prototype, 'offsetWidth', 'get').mockImplementation(function (this: HTMLElement) {
    return measured(this, 8 * 32);
  });
  vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockImplementation(function (this: HTMLElement) {
    return measured(this, 16);
  });
});

afterEach(() => {
  t?.dispose();
  t = null;
  vi.restoreAllMocks();
});

/** The scrollbar's slider: where it is drawn (its `top`, in px). */
const slider = (t: DomTerminal): HTMLElement => t.term.element!.querySelector<HTMLElement>('.xterm-scrollable-element .scrollbar.vertical .slider')!;

describe('the scrollbar follows a long write (patched xterm.js)', () => {
  it('once per write, not once per line, and ends where the output does', async () => {
    t = openTerminal({ rows: 10, cols: 40, scrollback: 5000 });
    await parsed(t.term);
    const timers = vi.spyOn(window, 'setTimeout');
    const lines = Array.from({ length: 2000 }, (_, i) => `line ${i}\r\n`).join('');
    await new Promise<void>((done) => t!.term.write(lines, done));
    const during = timers.mock.calls.length;
    await Promise.resolve(); // the sync's microtask
    expect(during, 'a timer per line').toBeLessThan(20);
    expect(t.term.buffer.active.viewportY).toBe(t.term.buffer.active.baseY);
    // At the bottom: the slider's top is the track's height less its own.
    const s = slider(t);
    expect(parseFloat(s.style.top)).toBeGreaterThan(0);
    expect(parseFloat(s.style.top) + parseFloat(s.style.height)).toBeCloseTo(10 * 16, 0);
  });
});
