// @vitest-environment jsdom
// The banner's Interrupt and Hold (the radar plan, Task 6): one Working side named on its button,
// two as "Interrupt one ▾" (a menu in #overlays), a side that waits for the user never offered
// ("answer it first"), an idle side never offered; Hold toggling to Release; Interrupt's question
// (Q9) with "Don't ask again"; and the strip redrawn, never refitted, when the pair's states change.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { bannerWords } from '../state/collisionWords';
import { NO_COLLISIONS, applyCollision, type Collision, type Collisions, type CollisionServerMsg } from '../state/collisions';
import { bannerFor, offered } from '../state/collisionViews';
import { byRole, mount } from '../testing/render';
import { CollisionBanner, HOLD_WORDS, askInterrupt, propsFor, type BannerProps } from './Collision';
import { CollisionStrips } from './collisionStrip';

type Book = Extract<CollisionServerMsg, { type: 'collision' | 'collision_cleared' }>;
function coll(id: string, level: Collision['level'], sessions: number[], paths: string[], at = 1_000): Book {
  return {
    type: 'collision', id, level, sessions, worktree: 'C:\\Work\\App', more: 0, since: at, dirty: true,
    files: paths.map((p) => ({ path: p, by: sessions.map((s, i) => ({ session_id: s, at: at + i })) })),
  };
}
const book = (...ms: Book[]): Collisions => ms.reduce(applyCollision, NO_COLLISIONS);
const name = (id: number): string => `S0${id} · Claude`;
const L1 = (): ReturnType<typeof bannerFor> => bannerFor(book(coll('l1', 'both_edited', [2, 3], ['C:\\a.rs'])), 2);

let cleanup: Array<() => void> = [];
afterEach(() => {
  for (const c of cleanup) c();
  cleanup = [];
  document.body.innerHTML = '';
});

function all() {
  return { dismiss: vi.fn(), open: vi.fn(), showBoth: vi.fn(), isolate: vi.fn(), interrupt: vi.fn<(s: number) => void>(), hold: vi.fn<(s: number, on: boolean) => void>() };
}
function draw(over: Partial<BannerProps>, features = ['interrupt']) {
  const b = L1()!;
  const actions = all();
  const props: BannerProps = { banner: b, words: bannerWords(b, { name, time: String }), name, working: [], caps: offered(features, actions), actions, ...over };
  const m = mount(<CollisionBanner {...props} />);
  cleanup.push(m.unmount);
  return { root: m.root, actions };
}
const labels = (root: Element): string[] => byRole(root, 'button').map((x) => x.textContent ?? '');

describe('Interrupt one (X8: Working sides only)', () => {
  it('names one Working side on its button and offers nothing for an idle pair', () => {
    expect(labels(draw({ working: [] }).root)).not.toContainEqual(expect.stringMatching(/Interrupt/));
    const { root, actions } = draw({ working: [3] });
    expect(labels(root).filter((l) => l.startsWith('Interrupt'))).toEqual(['Interrupt S03 · Claude']);
    byRole(root, 'button', 'Interrupt S03 · Claude')[0].click();
    expect(actions.interrupt).toHaveBeenCalledWith(3);
    expect(actions.interrupt).toHaveBeenCalledTimes(1);
  });

  it('puts two Working sides in a menu, "Interrupt one ▾", and interrupts only the one chosen', () => {
    const overlays = document.createElement('div');
    overlays.id = 'overlays';
    document.body.append(overlays);
    const { root, actions } = draw({ working: [2, 3] });
    expect(labels(root).filter((l) => l.startsWith('Interrupt'))).toEqual(['Interrupt one ▾']);
    byRole(root, 'button', 'Interrupt one ▾')[0].click();
    expect(actions.interrupt).not.toHaveBeenCalled();
    const menu = overlays.querySelector('[role="menu"]')!;
    expect([...menu.querySelectorAll('[role="menuitem"]')].map((x) => x.textContent)).toEqual(['Interrupt S02 · Claude', 'Interrupt S03 · Claude']);
    (menu.querySelectorAll('[role="menuitem"]')[1] as HTMLElement).click();
    expect(actions.interrupt.mock.calls).toEqual([[3]]);
    expect(overlays.querySelector('[role="menu"]')).toBeNull();
  });

  it('never offers a side that waits for the user: "answer it first"', () => {
    const { root } = draw({ working: [], waiting: [3] });
    expect(labels(root)).not.toContainEqual(expect.stringMatching(/Interrupt/));
    expect(root.textContent).toContain('S03 · Claude is waiting for you: answer it first.');
    // Without the feature, not a word of it.
    expect(draw({ waiting: [3] }, []).root.textContent).not.toContain('waiting for you');
  });

  it('reads the pair from the app: Working and waiting sides, and Hold', () => {
    const b = L1()!;
    const p = propsFor(b, { name, time: String, features: ['interrupt'], actions: all(), isWorking: (s) => s === 3, isWaiting: (s) => s === 2, isHeld: (s) => s === 2 });
    expect([p.working, p.waiting, p.held]).toEqual([[3], [2], true]);
    // An older env (no waiting, no Hold): none of either.
    const q = propsFor(b, { name, time: String, features: ['interrupt'], actions: all(), isWorking: () => false });
    expect([q.working, q.waiting, q.held]).toEqual([[], [], false]);
  });
});

describe('Hold', () => {
  it('holds this session, then reads Release and releases it; it says the turn continues', () => {
    const held = draw({ held: false });
    const hold = byRole(held.root, 'button', 'Hold')[0];
    expect(hold.title).toBe(HOLD_WORDS);
    expect(HOLD_WORDS).toBe("Kaava won't send it more messages; its current turn continues.");
    hold.click();
    expect(held.actions.hold).toHaveBeenCalledWith(2, true);
    const release = draw({ held: true });
    expect(labels(release.root)).toContain('Release');
    expect(labels(release.root)).not.toContain('Hold');
    byRole(release.root, 'button', 'Release')[0].click();
    expect(release.actions.hold).toHaveBeenCalledWith(2, false);
  });
});

describe("Q9: Interrupt's question", () => {
  function ask(): { answers: Array<[boolean, boolean]>; pop: () => Element | null } {
    const overlays = document.createElement('div');
    overlays.id = 'overlays';
    document.body.append(overlays);
    const answers: Array<[boolean, boolean]> = [];
    askInterrupt('S03 · Claude', null, (yes, noAsk) => answers.push([yes, noAsk]));
    return { answers, pop: () => overlays.querySelector('[role="dialog"]') };
  }

  it('asks, and Interrupt answers yes once; the box unticked says ask again', () => {
    const { answers, pop } = ask();
    expect(pop()!.textContent).toContain('Interrupt S03 · Claude?');
    expect(pop()!.textContent).toContain('Kaava presses Esc');
    byRole(pop()!, 'button', 'Interrupt')[0].click();
    expect(answers).toEqual([[true, false]]);
    expect(pop()).toBeNull();
  });

  it('"Don\'t ask again" ticked goes with the yes; Cancel is a no, whatever the box says', () => {
    let a = ask();
    const box = a.pop()!.querySelector<HTMLInputElement>('input[type="checkbox"]')!;
    box.click();
    byRole(a.pop()!, 'button', 'Interrupt')[0].click();
    expect(a.answers).toEqual([[true, true]]);
    document.body.innerHTML = '';
    a = ask();
    a.pop()!.querySelector<HTMLInputElement>('input[type="checkbox"]')!.click();
    byRole(a.pop()!, 'button', 'Cancel')[0].click();
    expect(a.answers).toEqual([[false, false]]);
  });
});

describe('the strip redraws for a state change, never refits', () => {
  it('redraws when the extra key changes, and only then', () => {
    let extra = 'working,idle';
    const renders: string[] = [];
    const refits: number[] = [];
    const strips = new CollisionStrips<number>({ refit: (k) => refits.push(k), render: (_el, b) => renders.push(b ? 'b' : '-'), extra: () => extra });
    const pane = document.createElement('div');
    const list = (): Array<readonly [number, { pane: HTMLElement; session: number; shown: boolean }]> => [[2, { pane, session: 2, shown: true }]];
    const bk = book(coll('l1', 'both_edited', [2, 3], ['C:\\a.rs']));
    strips.sync(bk, list);
    strips.sync(bk, list);
    expect([renders, refits]).toEqual([['b'], [2]]);
    extra = 'working,needsYou';
    strips.sync(bk, list);
    expect([renders, refits]).toEqual([['b', 'b'], [2]]);
  });
});
