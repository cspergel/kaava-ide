// @vitest-environment jsdom
// The collision radar's UI (the radar plan, Task 8): the strip above the terminal (it refits the
// terminal once when it shows and once when it hides, never while it's up, and does nothing at all
// while nothing collides), the banner's words and actions per level (X9; no action not built yet
// is shown), the rail's line, the queue's group, the pill's count, the tab's word; and the strip's
// CSS (a fixed height, every line one line, no motion).
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { bannerWords } from '../state/collisionWords';
import { NO_COLLISIONS, applyCollision, type Banner, type Collision, type CollisionActions, type Collisions, type CollisionServerMsg } from '../state/collisions';
import { bannerFor, offered } from './RadarLines';
import { createStore } from '../state/store';
import { byRole, mount } from '../testing/render';
import { world, type World } from '../testing/status-world';
import { AttentionQueue, StatusPill } from './Alerts';
import { CollisionBanner, bannerCounters, renderBanner, type BannerProps } from './Collision';
import { CollisionStrips, HAS_STRIP, type StripPane } from './collisionStrip';
import { Rail } from './Rail';
import { bindTabState, tabParts } from './tabState';

type Book = Extract<CollisionServerMsg, { type: 'collision' | 'collision_cleared' }>;
const src = path.dirname(fileURLToPath(import.meta.url));

function coll(id: string, level: Collision['level'], sessions: number[], paths: string[], at = 1_000): Book {
  return {
    type: 'collision', id, level, sessions, worktree: 'C:\\Work\\App', more: 0, since: at, dirty: true,
    files: paths.map((p) => ({ path: p, by: sessions.map((s, i) => ({ session_id: s, at: at + i })) })),
  };
}
const book = (...ms: Book[]): Collisions => ms.reduce(applyCollision, NO_COLLISIONS);

let cleanup: Array<() => void> = [];
afterEach(() => {
  for (const c of cleanup) c();
  cleanup = [];
});

describe('the strip (question 7: above the terminal, in its own track)', () => {
  function rig(shown: Record<number, boolean>) {
    const panes = new Map<number, StripPane>();
    for (const [s, on] of Object.entries(shown)) {
      const pane = document.createElement('div');
      pane.className = 'pane';
      pane.append(document.createElement('div')); // the terminal's element
      panes.set(Number(s), { pane, session: Number(s), shown: on });
    }
    const refits: number[] = [];
    const renders: Array<[HTMLElement, Banner | null]> = [];
    let asked = 0;
    const strips = new CollisionStrips<number>({ refit: (k) => refits.push(k), render: (el, b) => renders.push([el, b]) });
    const list = (): Iterable<readonly [number, StripPane]> => {
      asked++;
      return [...panes];
    };
    return { strips, panes, refits, renders, list, asked: () => asked };
  }

  it('does no work at all while nothing collides: no tab looked at, nothing drawn, nothing refitted', () => {
    const r = rig({ 2: true, 3: true });
    for (let i = 0; i < 5; i++) r.strips.sync(NO_COLLISIONS, r.list);
    expect([r.asked(), r.refits.length, r.renders.length]).toEqual([0, 0, 0]);
    // L3 and within-lead are no banner: no strip, no refit.
    r.strips.sync(book(coll('l3', 'merge_overlap', [2, 3], ['C:\\a.rs']), coll('w', 'within_lead', [2], ['C:\\a.rs'])), r.list);
    expect([r.refits.length, r.renders.length, r.strips.size]).toEqual([0, 0, 0]);
  });

  it('refits once when it shows and once when it hides; updates while shown redraw the strip only', () => {
    const r = rig({ 2: true, 3: false, 4: true });
    r.strips.sync(book(coll('a', 'both_edited', [2, 3], ['C:\\x.rs'])), r.list);
    // Both sides get a strip; only the pane on screen is refitted (a hidden one is fitted when shown).
    expect(r.refits).toEqual([2]);
    expect(r.strips.size).toBe(2);
    const el = r.panes.get(2)!.pane.firstElementChild as HTMLElement;
    expect(el.className).toBe('collision-strip');
    expect(r.panes.get(2)!.pane.classList.contains(HAS_STRIP)).toBe(true);
    expect(r.panes.get(4)!.pane.classList.contains(HAS_STRIP)).toBe(false);
    const drawn = r.renders.length;
    // Ten updates: new times, a new file, an L2 merged in. No refit, the same element, redrawn each time.
    for (let i = 1; i <= 10; i++) r.strips.sync(book(coll('a', 'both_edited', [2, 3], ['C:\\x.rs', ...(i > 5 ? ['C:\\y.rs'] : [])], 1_000 + i), ...(i === 10 ? [coll('b', 'changed_under', [2, 3], ['C:\\z.rs'])] : [])), r.list);
    expect(r.refits).toEqual([2]);
    expect(r.panes.get(2)!.pane.firstElementChild).toBe(el);
    expect(r.renders.length - drawn).toBe(10); // the side on screen, each update (the hidden one: when shown)
    // The same banner again: not drawn again.
    const again = r.renders.length;
    r.strips.sync(book(coll('a', 'both_edited', [2, 3], ['C:\\x.rs', 'C:\\y.rs'], 1_010), coll('b', 'changed_under', [2, 3], ['C:\\z.rs'])), r.list);
    expect(r.renders.length).toBe(again);
    // Gone: refitted once more, the strip and its class with it.
    r.strips.sync(NO_COLLISIONS, r.list);
    expect(r.refits).toEqual([2, 2]);
    expect(r.panes.get(2)!.pane.querySelector('.collision-strip')).toBeNull();
    expect(r.panes.get(2)!.pane.classList.contains(HAS_STRIP)).toBe(false);
    expect(r.renders.slice(-2).map(([, b]) => b)).toEqual([null, null]);
    // And then nothing more to do.
    const asked = r.asked();
    r.strips.sync(NO_COLLISIONS, r.list);
    expect(r.asked()).toBe(asked);
  });

  it("draws a hidden pane's banner once it is shown, not with every write (gate X1)", () => {
    const r = rig({ 2: true, 3: false, 4: false, 5: false });
    const write = (i: number): Collisions => book(coll('a', 'both_edited', [2, 3], ['C:\\x.rs'], 1_000 + i), coll('b', 'both_edited', [4, 5], ['C:\\y.rs'], 1_000 + i));
    r.strips.sync(write(0), r.list);
    // Four strips, one drawn: the pane on screen.
    expect([r.strips.size, r.renders.length, r.refits]).toEqual([4, 1, [2]]);
    for (const s of [3, 4, 5]) expect(r.panes.get(s)!.pane.classList.contains(HAS_STRIP), `S${s}`).toBe(true);
    for (let i = 1; i <= 20; i++) r.strips.sync(write(i), r.list);
    expect(r.renders.length).toBe(21);
    // Pane 3 shown: drawn once, with the banner as it is now; hidden again, it waits once more.
    r.panes.get(3)!.shown = true;
    r.strips.sync(write(20), r.list);
    expect(r.renders.length).toBe(22);
    expect(r.renders[21][0]).toBe(r.panes.get(3)!.pane.firstElementChild);
    expect(r.renders[21][1]!.files[0].by[0].at).toBe(1_020);
    r.strips.sync(write(20), r.list);
    expect(r.renders.length).toBe(22);
    r.panes.get(3)!.shown = false;
    r.strips.sync(write(21), r.list);
    expect(r.renders.length).toBe(23); // pane 2's
  });

  it('makes each banner once per book: the syncs of status publishes with the book unchanged compare and draw nothing (gate A1)', () => {
    const r = rig({ 2: true, 3: false, 4: false });
    const b = book(coll('a', 'both_edited', [2, 3], Array.from({ length: 40 }, (_, i) => `C:\\src\\f${i}.ts`)), coll('c', 'both_edited', [2, 4], ['C:\\src\\f1.ts']));
    r.strips.sync(b, r.list);
    const drawn = r.renders.length;
    expect(bannerFor(b, 2)).toBe(bannerFor(b, 2));
    // Twenty status publishes: the same book each time. No banner made again, none compared as JSON.
    const json = vi.spyOn(JSON, 'stringify');
    for (let i = 0; i < 20; i++) r.strips.sync(b, r.list);
    expect(json).not.toHaveBeenCalled();
    json.mockRestore();
    expect(r.renders.length).toBe(drawn);
  });

  it('shows in each pane of a split, each refitted once, and a closed tab takes its strip without a refit', () => {
    const r = rig({ 2: true, 3: true });
    r.strips.sync(book(coll('a', 'both_edited', [2, 3], ['C:\\x.rs'])), r.list);
    expect(r.refits.sort()).toEqual([2, 3]);
    r.strips.forget(3);
    expect(r.panes.get(3)!.pane.classList.contains(HAS_STRIP)).toBe(false);
    expect(r.refits.length).toBe(2);
  });
});

describe('the banner', () => {
  const name = (id: number): string => `S0${id} · Claude`;
  function draw(b: Banner, over: Partial<BannerProps> = {}) {
    const actions: CollisionActions & { [k: string]: ReturnType<typeof vi.fn> } = { dismiss: vi.fn(), open: vi.fn(), showBoth: vi.fn() };
    const props: BannerProps = { banner: b, words: bannerWords(b, { name, time: (t) => `t${t}` }), name, working: [], caps: offered([], actions), actions, ...over };
    const m = mount(<CollisionBanner {...props} />);
    cleanup.push(m.unmount);
    return { root: m.root, actions };
  }

  it('words an L1, offers Open, Show both and Not now, and Not now dismisses every merged collision', () => {
    const b = bannerFor(book(coll('l1', 'both_edited', [2, 3], ['C:\\Work\\App\\src\\progress.ts']), coll('l2', 'changed_under', [2, 3], ['C:\\Work\\App\\b.rs'])), 3)!;
    const { root, actions } = draw(b);
    const text = root.textContent!;
    expect(text).toContain('Possible collision. S02 · Claude is also editing progress.ts (and 1 more file) in C:\\Work\\App.');
    expect(text).toContain("Kaava can't tell whether the edits conflict.");
    expect(byRole(root, 'button').map((x) => x.textContent)).toEqual(['Open S02 · Claude', 'Show both', 'Not now']);
    byRole(root, 'button', 'Not now')[0].click();
    expect(actions.dismiss).toHaveBeenCalledWith(['l1', 'l2']);
    byRole(root, 'button', 'Show both')[0].click();
    expect(actions.showBoth).toHaveBeenCalledWith(3, 2);
    byRole(root, 'button', 'Open S02 · Claude')[0].click();
    expect(actions.open).toHaveBeenCalledWith(2);
    expect(root.querySelector('.coll')!.getAttribute('title')).toContain('C:\\Work\\App\\src\\progress.ts');
  });

  it('never names who changed the file for an L2 (X9)', () => {
    const { root } = draw(bannerFor(book(coll('l2', 'changed_under', [2, 3], ['C:\\a\\progress.ts'])), 2)!);
    const text = root.textContent!;
    expect(text).toContain("Something else changed it: maybe S03 · Claude's command, a formatter, or you.");
    expect(text).not.toMatch(/S0\d · Claude changed it/);
    expect(root.querySelector('.coll')!.getAttribute('data-level')).toBe('changed_under');
  });

  it('shows no Isolate, Interrupt or Hold until their feature and action exist; Interrupt only for Working sessions', () => {
    const b = bannerFor(book(coll('l1', 'both_edited', [2, 3], ['C:\\a.rs'])), 2)!;
    const all = { dismiss: vi.fn(), open: vi.fn(), showBoth: vi.fn(), isolate: vi.fn(), interrupt: vi.fn(), hold: vi.fn() };
    const none = draw(b, { actions: all, caps: offered([], all) });
    expect(byRole(none.root, 'button').map((x) => x.textContent)).toEqual(['Open S03 · Claude', 'Show both', 'Not now']);
    const some = draw(b, { actions: all, caps: offered(['isolate', 'interrupt'], all), working: [3] });
    expect(byRole(some.root, 'button').map((x) => x.textContent)).toEqual(['Isolate this session', 'Interrupt S03 · Claude', 'Hold', 'Open S03 · Claude', 'Show both', 'Not now']);
    byRole(some.root, 'button', 'Interrupt S03 · Claude')[0].click();
    expect(all.interrupt).toHaveBeenCalledWith(3);
    byRole(some.root, 'button', 'Isolate this session')[0].click();
    expect(all.isolate).toHaveBeenCalledWith(2);
  });

  it('renders into and out of a strip', () => {
    const el = document.createElement('div');
    const b = bannerFor(book(coll('l1', 'both_edited', [2, 3], ['C:\\a.rs'])), 2)!;
    const before = bannerCounters.render;
    renderBanner(el, { banner: b, words: bannerWords(b, { name, time: String }), name, working: [], caps: { isolate: false, interrupt: false, hold: false }, actions: { dismiss: vi.fn(), open: vi.fn(), showBoth: vi.fn() } });
    expect(el.querySelector('.coll')).not.toBeNull();
    expect(bannerCounters.render).toBe(before + 1);
    renderBanner(el, null);
    expect(el.childElementCount).toBe(0);
  });
});

describe('the rail, the queue, the pill and the tab', () => {
  function app(): World {
    const w = world({ App: [1, 2, 3] });
    w.store.collisions.value = book(coll('l1', 'both_edited', [2, 3], ['C:\\Work\\App\\progress.ts', 'C:\\Work\\App\\b.ts']), coll('w', 'within_lead', [1], ['C:\\Work\\App\\x.rs']));
    return w;
  }

  it("gives each side's card one line naming the other's chip, which shows it; the lead its CR3 note", () => {
    const w = app();
    const m = mount(<Rail store={w.store} actions={w.actions} />);
    cleanup.push(m.unmount);
    const line = (id: number) => m.root.querySelector(`[data-session-card="${id}"]`)!.parentElement!.querySelector('.rail-coll');
    expect(line(2)!.textContent).toBe('Collision with3 · 2 files');
    expect(line(3)!.textContent).toBe('Collision with2 · 2 files');
    expect(line(1)!.textContent).toBe('Within this session: 2 subagents edited x.rs');
    (line(2) as HTMLButtonElement).click();
    expect(w.actions.activate).toHaveBeenCalledWith(3);
    w.store.collisions.value = NO_COLLISIONS;
    expect(line(2)).toBeNull();
  });

  it('lists the pair first in the queue, with Show both and Not now, and counts it on the pill', () => {
    const w = app();
    const pill = mount(<StatusPill store={w.store} actions={w.actions} />);
    cleanup.push(pill.unmount);
    expect(pill.root.textContent).toContain('1 collision');
    const q = mount(<AttentionQueue store={w.store} actions={w.actions} overlay={{ kind: 'queue', anchor: null, tab: 'needsYou' }} onClose={() => {}} />);
    cleanup.push(q.unmount);
    const groups = [...q.root.querySelectorAll('h5.q-group')].map((h) => h.textContent);
    expect(groups[0]).toBe('Collisions');
    const item = q.root.querySelector('[data-collision="l1"]')!;
    expect(item.textContent).toContain("Both edited progress.ts (and 1 more); Kaava can't tell whether the edits conflict");
    byRole(item, 'button', 'Show both')[0].click();
    expect(w.actions.showBoth).toHaveBeenCalledWith(2, 3);
    byRole(item, 'button', 'Not now')[0].click();
    expect(w.actions.dismissCollision).toHaveBeenCalledWith(['l1']);
    expect(q.root.querySelector('.q-tab')!.textContent).toContain('1');
  });

  it('an L2 alone is a banner but not a Needs-you item', () => {
    const w = world({ App: [2, 3] });
    w.store.collisions.value = book(coll('l2', 'changed_under', [2, 3], ['C:\\Work\\App\\a.ts']));
    const pill = mount(<StatusPill store={w.store} actions={w.actions} />);
    cleanup.push(pill.unmount);
    expect(pill.root.textContent).not.toContain('collision');
  });

  it('says "Collision" on both tabs, but Needs you keeps its word', () => {
    const store = createStore();
    const parts = [2, 3].map(() => tabParts(document.createElement('button'), 'claude'));
    const un = [2, 3].map((id, i) => bindTabState(parts[i], store, id));
    cleanup.push(() => un.forEach((u) => u()));
    expect(parts.map((p) => p.word.textContent)).toEqual(['', '']);
    store.collisions.value = book(coll('l1', 'both_edited', [2, 3], ['C:\\a.rs']));
    expect(parts.map((p) => p.word.textContent)).toEqual(['Collision', 'Collision']);
    expect(parts[0].button.hasAttribute('data-collision')).toBe(true);
    store.collisions.value = book(coll('l3', 'merge_overlap', [2, 3], ['C:\\a.rs']));
    expect(parts.map((p) => p.word.textContent)).toEqual(['', '']);
    expect(parts[0].button.hasAttribute('data-collision')).toBe(false);
  });
});

describe("the strip's CSS (no layout churn, no motion)", () => {
  // The strip's track is the chunk's CSS too: main.ts puts up no strip before the chunk is in.
  const banner = readFileSync(path.join(src, 'collision.css'), 'utf8');
  const styles = banner;
  const rule = (css: string, sel: string): string => {
    const at = css.indexOf(`${sel} {`);
    expect(at, sel).toBeGreaterThanOrEqual(0);
    return css.slice(at, css.indexOf('}', at));
  };

  it('gives the strip a fixed height, the same the pane makes room for, and clips what it says', () => {
    const strip = rule(styles, '.collision-strip');
    expect(strip).toMatch(/height: var\(--collision-h\)/);
    expect(strip).toMatch(/overflow: hidden/);
    expect(strip).toMatch(/position: absolute/);
    expect(rule(styles, '.pane.has-collision')).toMatch(/padding-top: calc\([^;]*var\(--collision-h\)/);
    expect(styles).toMatch(/--collision-h: \d+px/);
  });

  it('keeps every banner line one line, and the banner inside its strip', () => {
    expect(rule(banner, '.coll-line')).toMatch(/white-space: nowrap/);
    expect(rule(banner, '.coll-line')).toMatch(/text-overflow: ellipsis/);
    expect(rule(banner, '.coll-acts')).toMatch(/white-space: nowrap/);
    expect(rule(banner, '.coll')).toMatch(/height: 100%/);
    expect(rule(banner, '.coll')).toMatch(/overflow: hidden/);
  });

  it('has no motion (K11)', () => {
    expect(banner).not.toMatch(/animation|transition|@keyframes/);
  });

  it('comes with the chunk, as text (a lazy chunk never imports CSS the plain way), and not in the main CSS', () => {
    expect(readFileSync(path.join(src, 'Collision.tsx'), 'utf8')).toContain("import css from './collision.css?inline';");
    expect(readFileSync(path.join(src, '..', 'styles.css'), 'utf8')).not.toContain('collision-strip');
  });
});
