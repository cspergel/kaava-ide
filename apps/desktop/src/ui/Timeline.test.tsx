// @vitest-environment jsdom
// The timeline strip and its frame popover on the expanded review card (the review cards plan,
// Task 8, §2.2), from a real store and status model, with the supervisor's own timeline fixtures:
// - with no card open it costs nothing: no message, no timer, no sink;
// - an open card asks once (`timeline_open`), and draws the strip from the listing;
// - ←/→ step event by event, Home/End go to the ends; a move asks for one `timeline_at`, at most
//   one in flight however fast the moves come;
// - the popover shows the frame (Peek's renderer) and the git point, and is never drawn over the
//   shown terminal while it needs you;
// - a live event redraws the strip once; a repeated one not at all;
// - collapsed, it says `timeline_close` and leaves nothing behind;
// - nothing animates (reduced motion needs nothing), and the strip's size never grows with the
//   session's length.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/timeline_msgs.json';
import reviews from '../../../../crates/kaava-ipc/fixtures/review_msgs.json';
import { takeReview, type ReviewServerMsg } from '../review';
import { fakeCanvas } from '../testing/canvas2d';
import { mount } from '../testing/render';
import { working, world, type World } from '../testing/status-world';
import { timelineLink, type TimelineClientMsg, type TimelineServerMsg } from '../timeline';
import { drawnTextOf } from './PeekScreen';
import { Rail } from './Rail';
import { SLOTS, timelineCounters } from './Timeline';

const SHARED = reviews.server.find((f) => f.name === 'review_shared')!.json.review as Record<string, unknown>;
const server = (name: string): TimelineServerMsg => fixtures.server.find((f) => f.name === name)!.json as unknown as TimelineServerMsg;

let unmount: (() => void) | null = null;
let sent: TimelineClientMsg[] = [];
let needsYouBox: { left: number; top: number; right: number; bottom: number } | null = null;
beforeEach(() => {
  sent = [];
  needsYouBox = null;
  timelineLink.on = true;
  timelineLink.send = (m) => void sent.push(m);
  timelineLink.avoid = () => needsYouBox;
  fakeCanvas();
});
afterEach(() => {
  unmount?.();
  unmount = null;
  timelineLink.on = false;
  timelineLink.sink = null;
  vi.restoreAllMocks();
});

function rail(w: World): HTMLElement {
  const m = mount(<Rail store={w.store} actions={w.actions} />);
  unmount = m.unmount;
  return m.root;
}

const idle = (session: number) => ({ type: 'signals' as const, session, signals: { title: '✳ Claude Code', cursorHidden: false } });
const openBtn = (root: HTMLElement, id: number): HTMLButtonElement => root.querySelector<HTMLElement>(`[data-session-card="${id}"]`)!.querySelector<HTMLButtonElement>('.card-open')!;
const key = (el: HTMLElement, k: string): void => void el.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));
const of = (type: string): TimelineClientMsg[] => sent.filter((m) => m.type === type);
const pop = (): HTMLElement | null => document.querySelector<HTMLElement>('.tl-pop');

/** Terminal 2's card, Done, expanded, its review given; resolves once the strip's chunk asked. */
async function opened(): Promise<{ w: World; root: HTMLElement }> {
  const w = world({ Alpha: [1, 2, 3] });
  w.store.review.on.value = true;
  const root = rail(w);
  w.feed(working(2), idle(2));
  openBtn(root, 2).click();
  await vi.waitFor(() => (of('timeline_open').length > 0 ? true : Promise.reject(new Error('no timeline_open yet'))), { timeout: 5000, interval: 5 });
  takeReview(w.store, { type: 'review', session_id: 2, review: SHARED } as ReviewServerMsg, (e) => w.actions.feed(e));
  return { w, root };
}

/** The supervisor's answer, as main.ts hands it on. */
const give = (m: TimelineServerMsg): void => timelineLink.sink?.(m);
const listing = (): void => give({ ...server('timeline'), session_id: 2 } as TimelineServerMsg);
const strip = (root: HTMLElement): HTMLElement => root.querySelector<HTMLElement>('.tl-strip')!;

describe('the timeline strip on the review card', () => {
  it('costs nothing while no card is open: no message, no timer, no sink', () => {
    /** The rail with a Done card not expanded, a live event given: the timers set meanwhile. */
    const run = (on: boolean): number[] => {
      timelineLink.on = on;
      const timers = [vi.spyOn(window, 'setTimeout'), vi.spyOn(window, 'setInterval'), vi.spyOn(window, 'requestAnimationFrame')];
      const w = world({ Alpha: [1, 2, 3] });
      w.store.review.on.value = true;
      const root = rail(w);
      w.feed(working(2), idle(2)); // Done: its card shows "Review ›", not expanded
      expect(root.querySelector('[data-session-card="2"] .rv')).not.toBeNull();
      give(server('timeline_event'));
      expect(root.querySelector('.tl')).toBeNull();
      const n = timers.map((t) => t.mock.calls.length);
      timers.forEach((t) => t.mockRestore());
      unmount!();
      unmount = null;
      return n;
    };
    const without = run(false);
    expect(run(true), 'the timeline set a timer of its own (setTimeout, setInterval, requestAnimationFrame)').toEqual(without);
    expect(sent).toEqual([]);
    expect(timelineLink.sink).toBeNull();
  });

  it('asks once on open, and draws the listing; a supervisor without the feature gets no strip', async () => {
    const { root } = await opened();
    expect(of('timeline_open')).toEqual([{ type: 'timeline_open', session_id: 2 }]);
    expect(root.querySelector('.tl .note')?.textContent).toBe('Reading the timeline…');
    listing();
    const s = strip(root);
    expect(s.getAttribute('role')).toBe('slider');
    expect([...s.querySelectorAll('.tl-g')].map((g) => g.textContent)).toEqual(['●', '·', '|', '◇', '◎', '✓', '■']);
    expect(s.getAttribute('aria-valuemax')).toBe('6');
    expect(of('timeline_at'), 'asked for a frame before any move').toEqual([]);
    unmount!();
    unmount = null;
    timelineLink.on = false;
    sent = [];
    const w = world({ Alpha: [1, 2] });
    w.store.review.on.value = true;
    const r2 = rail(w);
    w.feed(working(2), idle(2));
    openBtn(r2, 2).click();
    await vi.waitFor(() => (r2.querySelector('section.review') ? true : Promise.reject(new Error('no card'))), { timeout: 5000, interval: 5 });
    await new Promise((r) => setTimeout(r, 20));
    expect(r2.querySelector('.tl')).toBeNull();
    expect(sent).toEqual([]);
  });

  it('steps event by event and to the ends, asking for one place at a time', async () => {
    const { root } = await opened();
    listing();
    const s = strip(root);
    s.focus();
    key(s, 'End');
    expect(s.getAttribute('aria-valuenow')).toBe('6');
    // The exit's frame (ref 5) and the latest git point before it (the commit, ref 2).
    expect(of('timeline_at')).toEqual([{ type: 'timeline_at', session_id: 2, frame: 5, git: 2 }]);
    for (let i = 0; i < 5; i++) key(s, 'ArrowLeft');
    expect(s.getAttribute('aria-valuenow')).toBe('1');
    key(s, 'ArrowLeft');
    key(s, 'ArrowLeft'); // stays at the first
    expect(s.getAttribute('aria-valuenow')).toBe('0');
    expect(of('timeline_at'), 'a request per move while one was in flight').toHaveLength(1);
    give({ type: 'timeline_at', session_id: 2 });
    // Then the latest place only: the first event (the prompt's frame, no point before it).
    expect(of('timeline_at')).toEqual([{ type: 'timeline_at', session_id: 2, frame: 5, git: 2 }, { type: 'timeline_at', session_id: 2, frame: 1 }]);
    key(s, 'Home');
    expect(of('timeline_at'), 'Home on the first event: no move').toHaveLength(2);
  });

  it('shows the frame through Peek\'s renderer and the git point, and never over a terminal that needs you', async () => {
    const { root } = await opened();
    listing();
    const s = strip(root);
    s.focus();
    key(s, 'End'); // the exit: its frame (ref 5) and the commit's point (ref 2)
    const at = server('timeline_at') as unknown as { frame: Record<string, unknown>; git: Record<string, unknown> };
    give({ type: 'timeline_at', session_id: 2, frame: { ...at.frame, ref: 5 }, git: at.git } as TimelineServerMsg);
    await vi.waitFor(() => (drawnTextOf(pop()?.querySelector<HTMLCanvasElement>('canvas.pk-screen') ?? document.createElement('canvas')) ? true : Promise.reject(new Error('no frame drawn'))), { timeout: 5000, interval: 5 });
    const p = pop()!;
    expect(drawnTextOf(p.querySelector<HTMLCanvasElement>('canvas.pk-screen')!)).toContain('done');
    expect(p.querySelector('.tl-line')!.textContent).toBe('HEAD a1b2c3d · main · 2 commits since start · 4 files changed');
    expect([...p.querySelectorAll('.tl-file')].map((f) => f.textContent)).toEqual(['src/reader/progress.ts  +88 −20', 'src/a.ts → src/b.ts  +0 −0', 'img/logo.png  binary', '+17 more']);
    expect(p.closest('.rail'), 'inside the rail, whose paint is contained').toBeNull();
    // Esc closes the popover first, the card stays.
    key(s, 'Escape');
    expect(pop()).toBeNull();
    expect(root.querySelector('section.review')).not.toBeNull();
    // The shown terminal needs you and fills the window: no room beside it, so no popover.
    needsYouBox = { left: 0, top: 0, right: innerWidth, bottom: innerHeight };
    key(s, 'ArrowLeft');
    expect(pop()).toBeNull();
    needsYouBox = null;
    key(s, 'ArrowLeft');
    expect(pop()).not.toBeNull();
  });

  it('open and still, it sets no timer: a move or a live event draws, nothing ticks', async () => {
    await opened(); // the chunks loaded once (a bounded wait); from then on a card opens at once
    unmount!();
    unmount = null;
    /** A card opened, its timeline listed, moved, answered and told a live event: the timers set. */
    const run = (on: boolean): number[] => {
      timelineLink.on = on;
      sent = [];
      const timers = [vi.spyOn(window, 'setTimeout'), vi.spyOn(window, 'setInterval'), vi.spyOn(window, 'requestAnimationFrame')];
      const w = world({ Alpha: [1, 2, 3] });
      w.store.review.on.value = true;
      const root = rail(w);
      w.feed(working(2), idle(2));
      openBtn(root, 2).click();
      expect(of('timeline_open')).toHaveLength(on ? 1 : 0);
      listing();
      if (on) key(strip(root), 'End');
      give({ type: 'timeline_at', session_id: 2 });
      give(server('timeline_event'));
      const n = timers.map((t) => t.mock.calls.length);
      timers.forEach((t) => t.mockRestore());
      unmount!();
      unmount = null;
      return n;
    };
    const without = run(false);
    expect(run(true), 'the strip set a timer of its own').toEqual(without);
  });

  it('redraws the strip once for a live event, and not for one it has', async () => {
    const { root } = await opened();
    listing();
    const before = timelineCounters.strip;
    give(server('timeline_event'));
    expect(timelineCounters.strip - before).toBe(1);
    expect(strip(root).querySelectorAll('.tl-g')).toHaveLength(8);
    give(server('timeline_event'));
    give({ ...server('timeline_event'), session_id: 3 } as TimelineServerMsg);
    expect(timelineCounters.strip - before, 'a repeated event, or another session\'s').toBe(1);
  });

  it('keeps its size whatever the session\'s length', async () => {
    const { root } = await opened();
    const events = Array.from({ length: 900 }, (_, i) => ({ at: 1_764_166_200_000 + i * 60_000, kind: i % 10 === 0 ? 'turn_end' : 'frame', ref: i + 1 }));
    give({ type: 'timeline', session_id: 2, events, earlier: 3 });
    const t = root.querySelector<HTMLElement>('.tl')!;
    expect(t.querySelectorAll('.tl-g').length).toBeLessThanOrEqual(SLOTS);
    expect(t.querySelectorAll('*').length).toBeLessThanOrEqual(SLOTS + 8);
    expect(t.textContent).toContain('3 earlier not shown');
  });

  it('collapsed, it closes its timeline and leaves nothing behind', async () => {
    const { w, root } = await opened();
    listing();
    const s = strip(root);
    s.focus();
    key(s, 'End');
    expect(pop()).not.toBeNull();
    w.actions.reviewClose!(2);
    expect(of('timeline_close')).toEqual([{ type: 'timeline_close', session_id: 2 }]);
    expect(timelineLink.sink).toBeNull();
    expect(document.querySelector('.tl-layer')).toBeNull();
    give(server('timeline_event'));
    expect(of('timeline_at')).toHaveLength(1);
  });

  it('animates nothing (reduced motion needs no rule of its own)', () => {
    const css = readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), 'timeline.css'), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
    expect(css).not.toMatch(/animation|transition|@keyframes/);
  });
});
