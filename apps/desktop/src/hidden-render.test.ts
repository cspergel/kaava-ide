// @vitest-environment jsdom
// A hidden tab's terminal (its pane `display: none`) keeps parsing output, so that it answers the
// app's queries, but must not render it: xterm.js pauses its renderer while an IntersectionObserver
// says the terminal is not visible. xterm.js 6.0.0 rendered every row anyway each time the terminal
// scrolled (a scroll refreshes the selection, and that path ignored the pause), and in a
// `display: none` pane its DOM renderer measures every glyph's width as 0, which its width cache
// never keeps: every line a hidden tab printed cost a forced layout per cell. Measured in WebView2
// with 7 hidden claude-like tabs streaming: ~5 000 measurements a second per tab, about 4 % of a
// core. patches/@xterm__xterm@6.0.0.patch makes that path respect the pause, as the others do.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { openTerminal, stubBrowser, type DomTerminal } from './testing/dom-terminal';

/** Every IntersectionObserver reports what `visible` says, now and whenever `show` is called. */
class FakeObserver {
  static all: FakeObserver[] = [];
  static visible = false;
  constructor(private readonly cb: (entries: Partial<IntersectionObserverEntry>[]) => void) {
    FakeObserver.all.push(this);
  }
  observe(): void {
    this.report();
  }
  disconnect(): void {}
  report(): void {
    this.cb([{ isIntersecting: FakeObserver.visible, intersectionRatio: FakeObserver.visible ? 1 : 0 }]);
  }
  static show(): void {
    FakeObserver.visible = true;
    for (const o of FakeObserver.all) o.report();
  }
}

const frames = () => new Promise((r) => setTimeout(r, 100)); // several animation frames
const write = (t: DomTerminal, s: string) => new Promise<void>((r) => t.term.write(s, r));

let t: DomTerminal | null = null;

beforeEach(() => {
  stubBrowser();
  FakeObserver.all = [];
  FakeObserver.visible = false;
  vi.stubGlobal('IntersectionObserver', FakeObserver);
});

afterEach(() => {
  t?.dispose();
  t = null;
  vi.unstubAllGlobals();
});

describe('a hidden terminal (patched xterm.js)', () => {
  it('renders nothing while hidden, even when its output scrolls, and everything once shown', async () => {
    t = openTerminal({ rows: 10, cols: 40 });
    const rows = t.term.element!.querySelector('.xterm-rows')!;
    await frames();
    let mutations = 0;
    const watch = new MutationObserver((ms) => (mutations += ms.length));
    watch.observe(rows, { subtree: true, childList: true, characterData: true });
    for (let i = 0; i < 30; i++) await write(t, `line ${i}\r\n`); // scrolls 20 times
    await frames();
    expect(mutations, 'a hidden terminal rendered').toBe(0);
    FakeObserver.show();
    await frames();
    watch.disconnect();
    expect(mutations).toBeGreaterThan(0);
    expect(rows.textContent).toContain('line 29');
  });
});
