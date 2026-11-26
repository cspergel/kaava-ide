// @vitest-environment jsdom
// The tour's callout (plan Task O2) over the real chrome: the real index.html, mountChrome, a real
// store and status model (testing/status-world.ts), and a laid-out window (jsdom lays nothing out:
// each anchor is given its box at 1440 x 900, as DESIGN §3 places it). Every anchor exists; the
// keyboard path end to end; focus back to the terminal; Esc and Skip for good; stop 1 waiting for a
// first project; never over the stage while a session on screen needs you (else paused); placed
// again on a resize; a missing target skipped; and nothing left behind once it ends.
import TOUR_CSS from './tour.css?raw';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { INDEX_BODY } from '../testing/fake-socket';
import { mount } from '../testing/render';
import { waiting, working, world, type World } from '../testing/status-world';
import { mountChrome } from '../ui/mount';
import { CustomizeMenu } from '../ui/Customize';
import { STOPS, overlaps, type Box } from './model';
import { runTour } from './Tour';
import type { TourHost } from './gate';

const W = 1440;
const H = 900;
const CALLOUT = { w: 288, h: 150 };
const STAGE: Box = { left: 248, top: 140, right: 1124, bottom: 868 };
const LAYOUT: Record<string, Box> = {
  '[data-tour="projects"]': { left: 0, top: 48, right: 248, bottom: 868 },
  '[data-tour="add"]': { left: 206, top: 56, right: 240, bottom: 90 },
  '[data-tour="tabs"]': { left: 248, top: 100, right: 1124, bottom: 140 },
  '[data-tour="status"]': { left: 860, top: 56, right: 1116, bottom: 92 },
  '[data-tour="agents"]': { left: 1132, top: 48, right: 1440, bottom: 868 },
  '[data-tour="customize"]': { left: 1000, top: 56, right: 1116, bottom: 92 },
  '.stage': STAGE,
};
let boxes: Record<string, Box> = { ...LAYOUT };
const domRect = (b: Box): DOMRect =>
  ({ left: b.left, top: b.top, right: b.right, bottom: b.bottom, x: b.left, y: b.top, width: b.right - b.left, height: b.bottom - b.top, toJSON: () => b }) as DOMRect;

/** The one observer the tour may make, and what it watches. */
class FakeObserver {
  static all: FakeObserver[] = [];
  watched = new Set<Element>();
  disconnected = false;
  constructor(private readonly cb: () => void) {
    FakeObserver.all.push(this);
  }
  observe(el: Element): void {
    this.watched.add(el);
  }
  unobserve(el: Element): void {
    this.watched.delete(el);
  }
  disconnect(): void {
    this.disconnected = true;
    this.watched.clear();
  }
  fire(): void {
    this.cb();
  }
}

const sizes = ['offsetWidth', 'offsetHeight'] as const;
const kept = sizes.map((p) => [p, Object.getOwnPropertyDescriptor(HTMLElement.prototype, p)] as const);
let w: World;
let term: HTMLTextAreaElement;
let unmount: (() => void) | null = null;

beforeEach(() => {
  boxes = { ...LAYOUT };
  FakeObserver.all = [];
  vi.stubGlobal('ResizeObserver', FakeObserver);
  vi.stubGlobal('innerWidth', W);
  vi.stubGlobal('innerHeight', H);
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    const hit = Object.entries(boxes).find(([sel]) => this.matches(sel));
    return domRect(hit ? hit[1] : { left: 0, top: 0, right: 0, bottom: 0 });
  });
  for (const p of sizes)
    Object.defineProperty(HTMLElement.prototype, p, {
      configurable: true,
      get(this: HTMLElement) {
        return this.classList.contains('tour') ? (p === 'offsetWidth' ? CALLOUT.w : CALLOUT.h) : 0;
      },
    });
  document.body.innerHTML = INDEX_BODY;
  w = world({ Alpha: [1, 2] });
  w.store.recent.value = ['C:\\Work\\Alpha'];
  mountChrome(w.store, w.actions);
  // The shown terminal's keyboard (xterm.js's textarea, as main.ts focuses it).
  term = document.createElement('textarea');
  document.querySelector('#panes')!.append(term);
});

afterEach(() => {
  unmount?.();
  unmount = null;
  for (const [p, d] of kept) if (d) Object.defineProperty(HTMLElement.prototype, p, d);
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  delete document.documentElement.dataset.scheme;
});

function open(): TourHost & { focusTerminal: ReturnType<typeof vi.fn>; onEnd: ReturnType<typeof vi.fn> } {
  const host = { store: w.store, focusTerminal: vi.fn(() => term.focus()), onEnd: vi.fn() };
  runTour(host);
  return host;
}
const callout = (): HTMLElement | null => document.querySelector<HTMLElement>('.tour');
const the = (): HTMLElement => {
  const c = callout();
  if (!c) throw new Error('no callout');
  return c;
};
const label = (): string | null => the().getAttribute('aria-label');
const title = (): string => the().querySelector('h3')!.textContent ?? '';
const press = (key: string): void => {
  (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
};
const button = (name: string): HTMLButtonElement | undefined => [...document.querySelectorAll<HTMLButtonElement>('.tour button, .tour-paused button')].find((b) => b.textContent === name);
const boxOfCallout = (): Box => {
  const left = parseFloat(the().style.left);
  const top = parseFloat(the().style.top);
  return { left, top, right: left + CALLOUT.w, bottom: top + CALLOUT.h };
};
const hidden = (): boolean => the().classList.contains('off');
const paused = (): string | null => document.querySelector('.tour-paused')?.firstChild?.textContent ?? null;
/** Next until the stop with id `id` is shown. */
function goTo(id: string): void {
  for (let i = 0; i < 6 && the().dataset.stop !== id; i++) button('Next')!.click();
  expect(the().dataset.stop).toBe(id);
}

describe('the anchors', () => {
  it("every stop's target, and stop 1's + for no project, is in the rendered app (the real index.html), once", () => {
    for (const sel of [...STOPS.map((s) => s.target), STOPS[0].wait!.target]) expect(document.querySelectorAll(sel), sel).toHaveLength(1);
  });

  it('are where the plan says: the sidebar, its +, the tab row, the header with the pill, the rail and Customize', () => {
    expect(document.querySelector('[data-tour="projects"]')!.id).toBe('sidebar');
    expect(document.querySelector('[data-tour="add"]')!.getAttribute('aria-label')).toBe('Open a folder as a project');
    expect(document.querySelector('[data-tour="tabs"]')!.querySelector('#tabs')).not.toBeNull();
    expect(document.querySelector('[data-tour="status"]')!.closest('#header')).not.toBeNull();
    expect(document.querySelector('[data-tour="agents"]')!.id).toBe('rail');
    expect(document.querySelector('[data-tour="customize"]')!.textContent).toContain('Customize');
  });
});

describe('the keyboard path', () => {
  it('opens focused at stop 1 of 5, Enter and → go on, ← goes back, and Done on stop 5 ends it once, back to the terminal', () => {
    const host = open();
    expect(document.activeElement).toBe(the());
    expect(the().getAttribute('role')).toBe('dialog');
    expect(the().getAttribute('aria-modal')).toBe('false');
    expect([label(), title()]).toEqual(['Kaava tour, 1 of 5', 'Projects']);
    press('ArrowRight');
    expect([label(), title()]).toEqual(['Kaava tour, 2 of 5', 'Tabs and panes']);
    press('Enter');
    expect([label(), title()]).toEqual(['Kaava tour, 3 of 5', 'The status pill']);
    expect([...the().querySelectorAll('.sbadge')].map((b) => b.textContent)).toEqual(['Needs you', 'Done', 'Working']);
    press('ArrowLeft');
    expect(label()).toBe('Kaava tour, 2 of 5');
    press('Enter');
    press('Enter');
    expect([label(), title()]).toEqual(['Kaava tour, 4 of 5', 'The Agents rail']);
    press('ArrowRight');
    expect([label(), title()]).toEqual(['Kaava tour, 5 of 5', 'Customize']);
    expect(button('Done')).toBeDefined();
    expect(button('Next')).toBeUndefined();
    expect(host.onEnd, 'nothing is written before the end').not.toHaveBeenCalled();
    press('Enter');
    expect(callout()).toBeNull();
    expect(host.onEnd).toHaveBeenCalledTimes(1);
    expect(host.focusTerminal).toHaveBeenCalledTimes(1);
    expect(document.activeElement).toBe(term);
  });

  it('← on stop 1 stays on stop 1', () => {
    open();
    press('ArrowLeft');
    expect(label()).toBe('Kaava tour, 1 of 5');
    expect(button('Back')).toBeUndefined();
  });

  it('Enter on a button is that button (Back goes back once, not back and next)', () => {
    open();
    press('Enter');
    press('Enter');
    button('Back')!.focus();
    press('Enter'); // the key on the button: the tour leaves it to the button's own click
    expect(label()).toBe('Kaava tour, 3 of 5');
    button('Back')!.click(); // which Enter on a focused button then does
    expect(label()).toBe('Kaava tour, 2 of 5');
    expect(document.activeElement, 'the new stop has the keyboard').toBe(the());
  });

  it('Esc closes it for good from any stop, and gives the keyboard back to the terminal', () => {
    const host = open();
    press('Enter');
    press('Enter');
    press('Escape');
    expect(callout()).toBeNull();
    expect(host.onEnd).toHaveBeenCalledTimes(1);
    expect(document.activeElement).toBe(term);
  });

  it('Skip tour (on every stop) does the same', () => {
    const host = open();
    for (let i = 0; i < 4; i++) {
      expect(button('Skip tour'), `stop ${i + 1}`).toBeDefined();
      press('Enter');
    }
    button('Skip tour')!.focus();
    button('Skip tour')!.click();
    expect(callout()).toBeNull();
    expect(host.onEnd).toHaveBeenCalledTimes(1);
    expect(host.focusTerminal).toHaveBeenCalledTimes(1);
    expect(document.activeElement).toBe(term);
  });
});

describe('stop 1 and the first project', () => {
  it('with no project yet points at + and Browse…, waits (Skip only), and goes on by itself once one opens', () => {
    w.store.recent.value = [];
    open();
    expect(title()).toBe('Add your first project');
    expect(the().textContent).toContain('Browse…');
    expect(button('Next')).toBeUndefined();
    expect(button('Skip tour')).toBeDefined();
    press('Enter');
    press('ArrowRight');
    expect(label(), 'it waits').toBe('Kaava tour, 1 of 5');
    // Beside +, off it.
    expect(overlaps(boxOfCallout(), LAYOUT['[data-tour="add"]'])).toBe(false);
    // The path box open (Browse… is in it): the callout steps aside until it closes.
    w.store.overlay.value = { kind: 'pathbox', anchor: { top: 90, bottom: 90, left: 206, right: 240 } };
    expect(hidden()).toBe(true);
    w.store.overlay.value = null;
    w.store.recent.value = ['C:\\Work\\Mine'];
    expect([label(), title(), hidden()]).toEqual(['Kaava tour, 2 of 5', 'Tabs and panes', false]);
    expect(w.actions.pickFolder, 'the tour never opens a folder picker by itself').not.toHaveBeenCalled();
  });

  it('with a project, stop 1 is the sidebar and does not wait', () => {
    open();
    expect(title()).toBe('Projects');
    expect(button('Next')).toBeDefined();
  });
});

describe('while a session on screen needs you', () => {
  it('each callout is off the stage, or the tour pauses; it resumes once no one needs you', () => {
    const seen: string[] = [];
    open();
    for (const stop of STOPS) {
      goTo(stop.id);
      w.feed(waiting(1));
      if (paused() !== null) {
        expect(hidden(), `${stop.id}: paused, the callout is not shown`).toBe(true);
        expect(paused()).toBe('Paused while S01 needs you');
        seen.push(`${stop.id}: paused`);
      } else {
        expect(hidden()).toBe(false);
        expect(overlaps(boxOfCallout(), STAGE), `${stop.id} over the stage`).toBe(false);
        seen.push(`${stop.id}: aside`);
      }
      w.feed(working(1));
      expect(paused(), `${stop.id}: resumed`).toBeNull();
      expect(hidden()).toBe(false);
    }
    // The tab row's callout goes over the rail; the sidebar's and the rail's have only the stage beside them.
    expect(seen).toEqual(['projects: paused', 'tabs: aside', 'status: aside', 'agents: paused', 'customize: aside']);
  });

  it('with no one waiting, the tab row\'s callout sits over the stage (what moves aside is real)', () => {
    open();
    goTo('tabs');
    expect(overlaps(boxOfCallout(), STAGE)).toBe(true);
  });

  it('a pause gives the keyboard back to the terminal that asks for it', () => {
    const host = open();
    goTo('agents');
    expect(document.activeElement).toBe(the());
    w.feed(waiting(1));
    expect(host.focusTerminal).toHaveBeenCalled();
    expect(document.activeElement).toBe(term);
    expect(host.onEnd, 'a pause is not an end').not.toHaveBeenCalled();
  });

  it('opened then (from Customize), it never takes the keyboard from that terminal', () => {
    term.focus();
    w.feed(waiting(1));
    open();
    expect(paused()).toBe('Paused while S01 needs you');
    expect(document.activeElement).toBe(term);
  });

  it('a session that needs you but is not on screen changes nothing', () => {
    open();
    goTo('agents');
    w.feed(waiting(2));
    expect(paused()).toBeNull();
    expect(hidden()).toBe(false);
  });
});

describe('placement', () => {
  it('follows a resize of the window or the target, through the one observer, watching the stop shown', () => {
    open();
    goTo('customize');
    const live = FakeObserver.all.filter((x) => !x.disconnected);
    expect(live, 'one observer at a time').toHaveLength(1);
    const o = live[0];
    expect(o.watched.has(document.documentElement)).toBe(true);
    expect(o.watched.has(document.querySelector('[data-tour="customize"]')!)).toBe(true);
    expect(o.watched.has(document.querySelector('[data-tour="tabs"]')!), 'the stop before is no longer watched').toBe(false);
    const before = the().style.left;
    boxes['[data-tour="customize"]'] = { left: 700, top: 56, right: 816, bottom: 92 };
    o.fire();
    expect(the().style.left).not.toBe(before);
    expect(overlaps(boxOfCallout(), boxes['[data-tour="customize"]'])).toBe(false);
    expect(the().dataset.side).toBe('below');
  });

  it('skips a stop whose target is missing (the rail in Focus), and counts only the others', () => {
    boxes['[data-tour="agents"]'] = { left: 1440, top: 48, right: 1440, bottom: 868 };
    open();
    const stops: string[] = [];
    for (let i = 0; i < 5 && callout(); i++) {
      stops.push(`${the().dataset.stop} ${label()}`);
      press('Enter');
    }
    expect(stops).toEqual(['projects Kaava tour, 1 of 4', 'tabs Kaava tour, 2 of 4', 'status Kaava tour, 3 of 4', 'customize Kaava tour, 4 of 4']);
  });

  it('moves on when the target of the stop shown goes', () => {
    open();
    goTo('agents');
    boxes['[data-tour="agents"]'] = { left: 1440, top: 48, right: 1440, bottom: 868 };
    w.store.layout.value = 'focus';
    expect(the().dataset.stop).toBe('customize');
  });

  it('steps aside while a popover is open, and comes back', () => {
    open();
    w.store.overlay.value = { kind: 'customize', anchor: { top: 92, bottom: 92, left: 1000, right: 1116 } };
    expect(hidden()).toBe(true);
    w.store.overlay.value = null;
    expect(hidden()).toBe(false);
  });
});

describe('a tab shown into a split pane (K3)', () => {
  // The UI perf harness's runs are first launches (a fresh state database): the tour is open, at
  // stop 1 waiting for a project, all through K3's splitc and splitf. Every layout read it makes
  // in a show is a synchronous style and layout of the page inside the show's own task.
  it('reads no layout and places nothing: the Split menu, the split, the tab shown and the status published move nothing it shows', () => {
    w.store.recent.value = [];
    open();
    expect(title()).toBe('Add your first project');
    const reads = vi.mocked(Element.prototype.getBoundingClientRect);
    const sizes = vi.fn();
    Object.defineProperty(HTMLElement.prototype, 'offsetWidth', { configurable: true, get: () => (sizes(), CALLOUT.w) });
    const placed = new MutationObserver(() => {});
    placed.observe(the(), { attributes: true, attributeFilter: ['style', 'data-side'], subtree: true });
    const from = reads.mock.calls.length;
    // As ui-perf.mjs does it: Split ▾ opens its menu; its row closes it and opens the split, the
    // tab after the one shown resumed in pane 2 (main.ts show: store.split, store.shown, `shown`
    // with the pane beside it, then that pane's first output and its state).
    w.store.overlay.value = { kind: 'split', anchor: { top: 140, bottom: 140, left: 1000, right: 1100 } };
    expect(hidden(), 'aside while the menu is open').toBe(true);
    w.store.overlay.value = null;
    w.store.split.value = { arrangement: 'side', panes: [{ session: 1, locked: false }, { session: 2, locked: false }], typing: 0, notice: null };
    w.store.shown.value = 1;
    w.feed({ type: 'shown', session: 1, beside: [2] }, { type: 'output', session: 2 }, working(2));
    w.store.split.value = { ...w.store.split.peek()!, typing: 1 };
    w.feed(working(1));
    expect(hidden(), 'back once the menu closed').toBe(false);
    expect(reads.mock.calls.length - from, 'getBoundingClientRect calls').toBe(0);
    expect(sizes, 'offsetWidth reads').not.toHaveBeenCalled();
    expect(placed.takeRecords().map((r) => r.attributeName), 'place writes').toEqual([]);
    placed.disconnect();
    // What it does show still places it: a session on screen that needs you.
    w.feed(waiting(2));
    expect(reads.mock.calls.length).toBeGreaterThan(from);
  });
});

describe('after it ends', () => {
  it('leaves nothing: no element, no style, no observer', () => {
    const before = document.documentElement.innerHTML;
    open();
    goTo('status');
    expect(document.querySelectorAll('style')).not.toHaveLength(0);
    press('Escape');
    expect(document.documentElement.innerHTML).toBe(before);
    expect(FakeObserver.all.every((o) => o.disconnected)).toBe(true);
  });
});

describe('both themes', () => {
  it('the callout carries no colour of its own: its CSS is tokens only, its inline style only its place', () => {
    const css = TOUR_CSS.replace(/\/\*[\s\S]*?\*\//g, '');
    expect(css).not.toMatch(/#[0-9a-f]{3,8}\b|\b(rgba?|hsla?|oklch|color)\(/i);
    for (const m of css.matchAll(/(?:^|[;{\s])(color|background|border(?:-[a-z]+)?|box-shadow|outline)\s*:\s*([^;}]+)/g)) {
      if (/^(0|none|1px solid|2px solid)$/.test(m[2].trim())) continue;
      expect(m[2], m[0]).toMatch(/var\(--k-/);
    }
    for (const scheme of ['dark', 'light']) {
      document.documentElement.dataset.scheme = scheme;
      open();
      const inline = the().getAttribute('style') ?? '';
      expect(inline, scheme).toMatch(/left: \d+px/);
      expect(inline, scheme).not.toMatch(/color|background|border|shadow|#|rgb/);
      press('Escape');
    }
  });
});

describe('Customize → Show the tour', () => {
  it('closes the menu and runs the tour', () => {
    w.store.restoreMode.value = 'tabs'; // a supervisor that keeps state (the one that remembers it was seen)
    const onClose = vi.fn();
    const m = mount(<CustomizeMenu store={w.store} actions={w.actions} anchor={{ top: 0, bottom: 0, left: 0, right: 0 }} onClose={onClose} />);
    unmount = m.unmount;
    const row = [...m.root.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.textContent === 'Show the tour')!;
    row.click();
    expect(onClose).toHaveBeenCalledWith('done');
    expect(w.actions.showTour).toHaveBeenCalledTimes(1);
  });
});
