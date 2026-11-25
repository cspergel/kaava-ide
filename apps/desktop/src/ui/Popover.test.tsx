// @vitest-environment jsdom
// Popovers stay inside the window at any size (Popover.tsx `place`): under the trigger or, when it
// does not fit there and there is more room above, above it; moved sideways off the window's
// edges; capped to their room (shell.css scrolls them). Keyboard moves scroll the row into view.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { mount } from '../testing/render';
import type { Rect } from '../state/store';
import { Popover, place } from './Popover';

const rect = (left: number, top: number, w: number, h: number): Rect => ({ left, top, right: left + w, bottom: top + h });

/** The Customize button's box at 1280x820 (the header's right end) and in smaller windows. */
const customizeAt = (vw: number): Rect => rect(vw - 147, 63, 126, 36);
/** Customize's natural size: 300 wide, about 640 tall with every section. */
const MENU = { w: 300, h: 640 };

describe('place: under the trigger, inside the window', () => {
  it('at 1280x820 the Customize menu hangs under its button, its right edge on the button’s, capped to the room below', () => {
    const a = customizeAt(1280);
    expect(place(a, 'end', MENU.w, MENU.h, 1280, 820)).toEqual({ left: `${a.right - 300}px`, top: '105px', '--pop-max': 'calc(100vh - 113px)' });
  });

  for (const [vw, vh] of [
    [800, 500],
    [640, 400],
  ]) {
    it(`at ${vw}x${vh} it still opens under its button (more room below than above) and is capped to the room left: it scrolls`, () => {
      const a = customizeAt(vw);
      const s = place(a, 'end', MENU.w, MENU.h, vw, vh);
      expect(s.top).toBe('105px');
      expect(s.bottom).toBeUndefined();
      // The room below is the window's height less the top and the edge: the menu ends 8 px above the window's bottom.
      expect(s['--pop-max']).toBe('calc(100vh - 113px)');
      expect(vh - 113, 'some rows are always on screen').toBeGreaterThan(200);
    });
  }

  it('a menu that fits below stays below even near the bottom', () => {
    expect(place(rect(500, 300, 30, 24), 'end', 300, 120, 800, 500)).toMatchObject({ top: '330px' });
  });

  it('a menu that does not fit below opens above when there is more room there, capped to that room', () => {
    // A pane's menu in the lower pane of a stacked split, in a 640x400 window.
    const a = rect(400, 300, 30, 24);
    const s = place(a, 'end', 300, 260, 640, 400);
    expect(s).toEqual({ left: '130px', bottom: `calc(100vh - ${300 - 6}px)`, '--pop-max': `${300 - 6 - 8}px` });
    expect(s.top).toBeUndefined();
  });

  it('with less room above than below it stays below, however tall', () => {
    expect(place(rect(500, 150, 30, 24), 'end', 300, 900, 800, 500)).toMatchObject({ top: '180px', '--pop-max': 'calc(100vh - 188px)' });
  });

  it('moved sideways to keep 8 px from either edge, whatever its alignment', () => {
    // End-aligned under a trigger near the left edge: it would start off the window.
    expect(place(rect(40, 100, 30, 24), 'end', 300, 100, 640, 400).left).toBe('8px');
    // Start-aligned under a trigger near the right edge: it would end off the window.
    expect(place(rect(500, 100, 30, 24), 'start', 340, 100, 640, 400).left).toBe(`${640 - 8 - 340}px`);
    // Start-aligned with room: its left edge on the trigger's.
    expect(place(rect(120, 100, 30, 24), 'start', 340, 100, 1280, 820).left).toBe('120px');
    // Wider than the window (shell.css caps it at 100vw - 16 px): at the left edge.
    expect(place(rect(120, 100, 30, 24), 'start', 700, 100, 640, 400).left).toBe('8px');
  });

  it('no anchor: the bottom-right corner, above the status bar', () => {
    expect(place(null, 'end', 300, 300, 640, 400)).toEqual({ right: '17px', bottom: 'calc(var(--k-size-statusbar) + 17px)' });
  });
});

describe('the popover places itself and scrolls its rows into view', () => {
  let unmount: (() => void) | null = null;
  afterEach(() => {
    unmount?.();
    unmount = null;
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  /** A menu of `n` rows of 38 px, open in a `vw` × `vh` window under `anchor`. */
  function menu(n: number, anchor: Rect, vw: number, vh: number): HTMLElement {
    vi.stubGlobal('innerWidth', vw);
    vi.stubGlobal('innerHeight', vh);
    vi.spyOn(HTMLElement.prototype, 'offsetWidth', 'get').mockReturnValue(300);
    vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockReturnValue(n * 38);
    const m = mount(
      <Popover anchor={anchor} align="end" role="menu" label="Test" class="menu" trigger="test" onClose={() => {}}>
        {Array.from({ length: n }, (_, i) => (
          <button type="button" role="menuitem" class="menu-row" key={i}>
            Row {i}
          </button>
        ))}
      </Popover>,
    );
    unmount = m.unmount;
    return m.root.querySelector<HTMLElement>('.pop')!;
  }

  it('in a 640x400 window, a tall menu under the header is capped to the room below', () => {
    const pop = menu(16, customizeAt(640), 640, 400);
    expect(pop.style.top).toBe('105px');
    expect(pop.style.getPropertyValue('--pop-max')).toBe('calc(100vh - 113px)');
    expect(pop.style.left).toBe(`${customizeAt(640).right - 300}px`);
  });

  it('a menu low in the window opens above its trigger', () => {
    const pop = menu(8, rect(400, 300, 30, 24), 640, 400);
    expect(pop.style.top).toBe('');
    expect(pop.style.bottom).toBe('calc(100vh - 294px)');
    expect(pop.style.getPropertyValue('--pop-max')).toBe('286px');
  });

  it('the arrow keys scroll the row they focus into view; Home goes back to the top', () => {
    const into = vi.fn();
    (HTMLElement.prototype as { scrollIntoView?: unknown }).scrollIntoView = into;
    try {
      const pop = menu(16, customizeAt(640), 640, 400);
      const rows = [...pop.querySelectorAll<HTMLElement>('[role="menuitem"]')];
      expect(document.activeElement).toBe(rows[0]);
      pop.dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true }));
      expect(document.activeElement).toBe(rows[15]);
      expect(into).toHaveBeenLastCalledWith({ block: 'nearest' });
      expect(into.mock.contexts.at(-1)).toBe(rows[15]);
      pop.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true }));
      expect(into.mock.contexts.at(-1)).toBe(rows[14]);
      pop.scrollTop = 200;
      pop.dispatchEvent(new KeyboardEvent('keydown', { key: 'Home', bubbles: true }));
      expect(document.activeElement).toBe(rows[0]);
      expect(pop.scrollTop, 'the top, with the first title').toBe(0);
    } finally {
      delete (HTMLElement.prototype as { scrollIntoView?: unknown }).scrollIntoView;
    }
  });
});
