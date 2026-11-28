// @vitest-environment jsdom
// Popovers stay inside the window at any size: Popover.tsx `place` gives each its top under the
// trigger and its distance from the window's edge, and shell.css caps its height to the room below
// (it scrolls inside) and its width to the room beside it. Keyboard moves scroll the row into view.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { mount } from '../testing/render';
import type { Rect } from '../state/store';
import { MIN_ROOM, Popover, place } from './Popover';

const rect = (left: number, top: number, w: number, h: number): Rect => ({ left, top, right: left + w, bottom: top + h });

/** The Customize button's box in a window `vw` wide (the header's right end). */
const customizeAt = (vw: number): Rect => rect(vw - 147, 63, 126, 36);

describe('place: under the trigger, its edge on the trigger’s, 8 px from the window’s edge at least', () => {
  for (const vw of [1280, 800, 640]) {
    it(`at ${vw} px wide the Customize menu hangs 6 px under its button, its right edge on the button’s`, () => {
      expect(place(customizeAt(vw), 'end', vw)).toEqual({ '--pop-y': '105px', '--pop-x': '21px', right: '21px' });
    });
  }

  it('start-aligned: its left edge on the trigger’s', () => {
    expect(place(rect(177, 60, 34, 34), 'start', 1280)).toEqual({ '--pop-y': '100px', '--pop-x': '177px', left: '177px' });
  });

  it('never closer than 8 px to the window’s edge on its own side', () => {
    expect(place(rect(2, 60, 30, 30), 'start', 640).left).toBe('8px');
    expect(place(rect(610, 60, 30, 30), 'end', 640).right).toBe('8px');
  });

  it('no anchor: the bottom-right corner, above the status bar, with no top', () => {
    expect(place(null, 'end', 640)).toEqual({ right: '17px', bottom: 'calc(var(--k-size-statusbar) + 17px)' });
  });
});

describe('place: the side with room, so no menu opens into a sliver (hands-on, 2026-11-27)', () => {
  const at = (top: number, bottom: number) => ({ left: 900, right: 1000, top, bottom });
  it('an upward sheet opened from a trigger near the top (Customize → Usage…) hangs under it instead', () => {
    const s = place(at(8, 40), 'end', 1280, true, 800);
    expect(s['--pop-y']).toBe('46px');
    expect(s.bottom).toBeUndefined();
  });
  it('an upward menu from the status bar stays above it', () => {
    const s = place(at(770, 790), 'end', 1280, true, 800);
    expect(s.bottom).toBe('36px');
    expect(s['--pop-y']).toBeUndefined();
  });
  it('a downward menu from a trigger near the bottom opens above it instead', () => {
    const s = place(at(700, 720), 'end', 1280, false, 800);
    expect(s.bottom).toBe('106px');
    expect(s.maxHeight).toBe('686px');
  });
  it(`keeps the side it asked for while that side has ${MIN_ROOM} px, and flips only to a roomier side`, () => {
    // Above: top − 14 is the room. At exactly MIN_ROOM it stays up; one pixel less and it flips down.
    expect(place(at(14 + MIN_ROOM, 40 + MIN_ROOM), 'end', 1280, true, 800).bottom).toBeDefined();
    expect(place(at(13 + MIN_ROOM, 39 + MIN_ROOM), 'end', 1280, true, 800)['--pop-y']).toBeDefined();
    // Below: vh − bottom − 14 is the room.
    expect(place(at(500, 800 - 14 - MIN_ROOM), 'end', 1280, false, 800)['--pop-y']).toBeDefined();
    expect(place(at(500, 801 - 14 - MIN_ROOM), 'end', 1280, false, 800).bottom).toBeDefined();
    // Cramped both ways: the roomier side wins (above 86, below 106; then above 116, below 76).
    expect(place(at(100, 120), 'end', 1280, true, 240)['--pop-y']).toBeDefined();
    expect(place(at(100, 120), 'end', 1280, false, 240)['--pop-y']).toBeDefined();
    expect(place(at(130, 150), 'end', 1280, true, 240).bottom).toBeDefined();
    expect(place(at(130, 150), 'end', 1280, false, 240).bottom).toBeDefined();
  });
});

describe('shell.css caps every popover to the room it has', () => {
  // The file itself (Vitest hands a test an empty module for an imported stylesheet).
  const css = readFileSync(path.join((import.meta as unknown as { dirname: string }).dirname, 'shell.css'), 'utf8').replace(/\r\n/g, '\n');
  const rule = (selector: string): string => {
    const m = new RegExp(`(?:^|\\n)${selector.replace('.', '\\.')} \\{([^}]*)\\}`).exec(css);
    if (!m) throw new Error(`no rule ${selector}`);
    return m[1].replace(/\/\*[\s\S]*?\*\//g, '');
  };

  it('.pop: its top under the trigger, no taller than down to 8 px above the window’s bottom, scrolling inside', () => {
    const pop = rule('.pop');
    expect(pop).toMatch(/top: var\(--pop-y, auto\);/);
    expect(pop).toMatch(/max-height: calc\(100vh - var\(--pop-y, 8px\) - 8px\);/);
    expect(pop).toMatch(/overflow-y: auto;/);
  });

  it('.pop: no wider than the room to 8 px from the window’s other edge', () => {
    expect(rule('.pop')).toMatch(/max-width: calc\(100vw - var\(--pop-x, 8px\) - 8px\);/);
  });

  it('.pop: never scrolls sideways: its rows fit the width it has', () => {
    expect(rule('.pop')).toMatch(/overflow-x: hidden;/);
  });

  it('the queue keeps its own caps and takes the room under its trigger too', () => {
    expect(rule('.queue')).toMatch(/max-height: min\(640px, calc\(100vh - var\(--pop-y, 0px\) - 8px\), /);
  });
});

// Start (the composer's chips, ui/Start.tsx): its rows are two lines that wrap, so the menu fits
// the room `.pop` gives it at any window size, a small one too, its descriptions never clipped.
describe('Start stays inside the window', () => {
  const css = readFileSync(path.join((import.meta as unknown as { dirname: string }).dirname, 'start.css'), 'utf8').replace(/\r\n/g, '\n').replace(/\/\*[\s\S]*?\*\//g, '');
  const decls = (selector: string): Record<string, string> => {
    const out: Record<string, string> = {};
    for (const m of css.matchAll(/([^{}]+)\{([^}]*)\}/g)) {
      if (!m[1].split(',').map((x) => x.trim().replace(/\s+/g, ' ')).includes(selector)) continue;
      for (const d of m[2].split(';')) {
        const i = d.indexOf(':');
        if (i > 0) out[d.slice(0, i).trim()] = d.slice(i + 1).trim();
      }
    }
    return out;
  };
  /** Start's button: the composer's left, under the stage, near the window's bottom. */
  const startAt = (vh: number): Rect => rect(220, vh - 120, 64, 26);

  it('hangs above its button, 8 px in at least, no taller than the room above it, in a small window too', () => {
    for (const [vw, vh] of [[1280, 800], [480, 360]]) {
      const p = place(startAt(vh), 'start', vw, true, vh);
      expect(p, `${vw}×${vh}`).toEqual({ bottom: '126px', maxHeight: `${vh - 120 - 14}px`, '--pop-x': '220px', left: '220px' });
    }
    expect(place(rect(2, 200, 64, 26), 'start', 300, true, 320).left, 'at the window’s edge').toBe('8px');
  });

  it('has no width it would hold against a narrower window: a width `.pop` caps, never a min-width', () => {
    const menu = decls('.menu.start');
    expect(menu.width).toMatch(/^\d+px$/);
    expect(Number.parseInt(menu.width, 10)).toBeLessThanOrEqual(400);
    expect(Object.keys(menu).filter((k) => k === 'min-width' || k === 'flex-shrink')).toEqual([]);
  });

  it('each row is two lines, its name over its description, both wrapping, none ellipsized or held to one line', () => {
    const row = decls('.start .menu-row');
    expect([row.height, row['flex-direction'], row['align-items']]).toEqual(['auto', 'column', 'stretch']);
    for (const part of ['.start .menu-row .lbl', '.start .menu-row .hint']) {
      const d = decls(part);
      expect([d['white-space'], d['overflow-wrap'], d['min-width']], part).toEqual(['normal', 'anywhere', '0']);
    }
  });
});

describe('the popover', () => {
  let unmount: (() => void) | null = null;
  afterEach(() => {
    unmount?.();
    unmount = null;
  });

  function menu(n: number, anchor: Rect | null): HTMLElement {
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

  it('carries its place on its style', () => {
    const pop = menu(3, rect(500, 63, 120, 36));
    expect(pop.style.getPropertyValue('--pop-y')).toBe('105px');
    expect(pop.style.getPropertyValue('--pop-x')).toBe(`${innerWidth - 620}px`);
    expect(pop.style.right).toBe(`${innerWidth - 620}px`);
  });

  it('the arrow keys scroll the row they focus into view; Home goes back to the top, with its title', () => {
    const into = vi.fn();
    (HTMLElement.prototype as { scrollIntoView?: unknown }).scrollIntoView = into;
    try {
      const pop = menu(16, customizeAt(640));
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
      expect(pop.scrollTop).toBe(0);
    } finally {
      delete (HTMLElement.prototype as { scrollIntoView?: unknown }).scrollIntoView;
    }
  });
});
