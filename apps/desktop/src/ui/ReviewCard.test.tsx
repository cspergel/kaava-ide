// @vitest-environment jsdom
// The expanded review card in the rail (the review cards plan, Task 7, §2.1), from a real store and
// status model, with the supervisor's own review fixtures:
// - RV1: a Done or ended agent card's click expands its review in place, without switching the
//   terminal; Working, Needs-you and Idle cards (and shell tabs) keep opening their terminal;
// - Esc collapses it and the keyboard goes back to its card; Enter opens; A approves; ↑/↓ move;
// - the sections as the review says them, capped at 8 rows a group, "No tests seen", "None found";
// - Approve sent once, then the card calm ("✓ Reviewed") and its Done alert seen (RV6);
// - Ask for changes only behind the composer's offer, "Resume and send" on an ended tab;
// - render counts: an open card renders again only for its own review, and a mark renders only its
//   own card (the A1 lesson); the K6 count of an expanded card.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/review_msgs.json';
import { takeReview, type ReviewServerMsg } from '../review';
import { mount } from '../testing/render';
import { waiting, working, world, type World } from '../testing/status-world';
import { Rail, railCounters } from './Rail';
import { reviewCounters } from './ReviewCard';

let unmount: (() => void) | null = null;
afterEach(() => {
  unmount?.();
  unmount = null;
});

const SHARED = fixtures.server.find((f) => f.name === 'review_shared')!.json.review as Record<string, unknown>;

function rail(w: World): HTMLElement {
  const m = mount(<Rail store={w.store} actions={w.actions} />);
  unmount = m.unmount;
  return m.root;
}

/** A world whose supervisor offers the review (FEATURE_REVIEW), terminal 1 shown. */
function reviewWorld(ids = [1, 2, 3]): World {
  const w = world({ Alpha: ids });
  w.store.review.on.value = true;
  return w;
}

const idle = (session: number) => ({ type: 'signals' as const, session, signals: { title: '✳ Claude Code', cursorHidden: false } });
/** A turn that ended while its terminal was not on screen: Done, unseen. */
const finish = (w: World, id: number): void => w.feed(working(id), idle(id));
const end = (w: World, id: number, code = 0): void => {
  w.store.sessions.value = w.store.sessions.value.map((s) => (s.id === id ? { ...s, alive: false, exitCode: code } : s));
  w.feed({ type: 'exited', session: id, code });
};
/** What main.ts does with a review message (the status view published at once, as the world does). */
const take = (w: World, m: object): void => takeReview(w.store, m as ReviewServerMsg, (e) => w.actions.feed(e));
const giveReview = (w: World, id: number, review: Record<string, unknown> = SHARED): void => take(w, { type: 'review', session_id: id, review });

const cardOf = (root: HTMLElement, id: number): HTMLElement => root.querySelector<HTMLElement>(`[data-session-card="${id}"]`)!;
const openBtn = (root: HTMLElement, id: number): HTMLButtonElement => cardOf(root, id).querySelector<HTMLButtonElement>('.card-open')!;
const panel = (root: HTMLElement): HTMLElement | null => root.querySelector<HTMLElement>('section.review');
const button = (el: HTMLElement, text: string): HTMLButtonElement | undefined => [...el.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent === text);
/** The card's chunk loaded and drawn (a bounded wait: the dynamic import). */
const loaded = async (root: HTMLElement): Promise<HTMLElement> => vi.waitFor(() => panel(root) ?? Promise.reject(new Error('no review yet')), { timeout: 5000, interval: 5 });
const key = (el: HTMLElement, k: string): void => void el.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));

/** Expands terminal `id`'s card (Done first) and gives it the shared review. */
async function expanded(w: World, root: HTMLElement, id = 2): Promise<HTMLElement> {
  finish(w, id);
  openBtn(root, id).click();
  const p = await loaded(root);
  giveReview(w, id);
  return p;
}

describe('RV1: which card expands', () => {
  it("expands a Done card's review in place, without switching the terminal, and says so on the card", async () => {
    const w = reviewWorld();
    const root = rail(w);
    finish(w, 2);
    expect(w.store.status.value.sessions.get(2)?.state).toBe('done');
    const btn = openBtn(root, 2);
    expect(btn.getAttribute('aria-label')).toBe('Review S02 · Claude');
    expect(btn.getAttribute('aria-expanded')).toBe('false');
    expect(cardOf(root, 2).querySelector('.rv')!.textContent).toBe('Review ›');
    btn.click();
    expect(w.actions.reviewOpen).toHaveBeenCalledWith(2);
    expect(w.actions.activate).not.toHaveBeenCalled();
    expect(w.store.shown.value).toBe(1);
    // The shell at once, the card when its chunk is in.
    expect(root.querySelector('.review-slot .note')?.textContent).toBe('Reading the review…');
    await loaded(root);
    expect(btn.getAttribute('aria-expanded')).toBe('true');
    // A second click collapses it, still without switching.
    btn.click();
    expect(w.actions.reviewClose).toHaveBeenCalledWith(2);
    expect(panel(root)).toBeNull();
    expect(w.actions.activate).not.toHaveBeenCalled();
  });

  it('expands an ended card too', async () => {
    const w = reviewWorld();
    const root = rail(w);
    end(w, 3, 1);
    openBtn(root, 3).click();
    expect(w.actions.reviewOpen).toHaveBeenCalledWith(3);
    expect(w.actions.activate).not.toHaveBeenCalled();
  });

  it('keeps opening the terminal of a Working, Needs-you or Idle card', () => {
    const w = reviewWorld();
    const root = rail(w);
    w.feed(working(2), waiting(3));
    for (const id of [2, 3]) {
      expect(cardOf(root, id).querySelector('.rv')).toBeNull();
      expect(openBtn(root, id).getAttribute('aria-label')).toBe(`Open S0${id} · Claude`);
      expect(openBtn(root, id).hasAttribute('aria-expanded')).toBe(false);
      openBtn(root, id).click();
    }
    w.actions.activate(1);
    openBtn(root, 1).click(); // Idle, and shown
    expect(w.actions.activate.mock.calls.map((c) => c[0])).toEqual([2, 3, 1, 1]);
    expect(w.actions.reviewOpen).not.toHaveBeenCalled();
  });

  it('keeps opening the terminal of a Done shell tab: no review for a shell', () => {
    const w = reviewWorld();
    w.store.sessions.value = w.store.sessions.value.map((s) => (s.id === 2 ? { ...s, program: 'shell' } : s));
    const root = rail(w);
    end(w, 2, 0);
    expect(cardOf(root, 2).querySelector('.rv')).toBeNull();
    openBtn(root, 2).click();
    expect(w.actions.activate).toHaveBeenCalledWith(2);
    expect(w.actions.reviewOpen).not.toHaveBeenCalled();
  });

  it('keeps opening the terminal while the supervisor offers no review', () => {
    const w = world({ Alpha: [1, 2] });
    const root = rail(w);
    finish(w, 2);
    openBtn(root, 2).click();
    expect(w.actions.activate).toHaveBeenCalledWith(2);
    expect(w.actions.reviewOpen).not.toHaveBeenCalled();
  });

  it('a reviewed card is a normal card again, calm: "✓ Reviewed" and its time', () => {
    const w = reviewWorld();
    const root = rail(w);
    finish(w, 2);
    take(w, { type: 'review_mark', session_id: 2, reviewed_at: new Date(2026, 10, 26, 14, 10).getTime() });
    expect(cardOf(root, 2).querySelector('.rv')).toBeNull();
    expect(cardOf(root, 2).querySelector('.rvd')!.textContent).toMatch(/^✓ Reviewed \d\d:\d\d/);
    openBtn(root, 2).click();
    expect(w.actions.activate).toHaveBeenCalledWith(2);
    // Work after the Approve: Done for review again.
    take(w, { type: 'review_mark', session_id: 2, reviewed_at: 1, unreviewed_since: 2 });
    expect(cardOf(root, 2).querySelector('.rv')).not.toBeNull();
  });
});

describe('the expanded card', () => {
  it('shows Asked, Changes (whose they are), Checks and Risks as the review says them', async () => {
    const w = reviewWorld();
    const root = rail(w);
    const p = await expanded(w, root);
    const text = p.textContent ?? '';
    expect(p.querySelector('[data-sec="asked"]')!.textContent).toBe('Asked“Fix the lint errors in src/reader”… “and keep behaviour”2 more prompts');
    const labels = [...p.querySelectorAll('.rv-glabel')].map((l) => l.textContent);
    expect(labels).toEqual(['Edited by S02', "Also changed in this folder (not by S02's edit tools)"]);
    expect(p.querySelector('[data-sec="changes"] h4')!.textContent).toBe('Changes13 files · +123 −31in the shared copy');
    const also = p.querySelector('.rv-chip.also')!;
    expect(also.textContent).toBe('⚠ also3');
    expect(also.querySelector('.chip')!.className).toBe('chip c3');
    expect(text).toContain('line endings only');
    expect(text).toContain('src/a.ts → src/b.ts');
    expect(text).toContain('2 untracked files · 4.3 KB');
    expect(p.querySelector('[data-check="failed"]')!.textContent).toMatch(/^vitest: Failed · 875 passed 2 failed of 877pnpm test · \d\d:\d\d[^s]*stale: 1 edit after the run$/);
    const risks = [...p.querySelectorAll('[data-sec="risks"] li')];
    expect(risks.map((r) => [r.querySelector('.st')!.className, r.getAttribute('title')])).toEqual([
      ['st st-attention', "seen in both sessions' edit calls; Kaava can't tell whether the edits conflict"],
      ['st st-idle', 'edit calls later than the last test run'],
    ]);
    expect(text).not.toMatch(/%/);
    expect(p.querySelector('progress, [role="progressbar"]')).toBeNull();
  });

  // H5 in the card: no run seen is never a pass.
  it('says "No tests seen in this review" and "None found" when the review has none, and never "passed"', async () => {
    const w = reviewWorld();
    const root = rail(w);
    const p = await expanded(w, root);
    const { checks: _c, risks: _r, ...bare } = SHARED;
    giveReview(w, 2, bare);
    expect(p.querySelector('[data-sec="checks"]')!.textContent).toBe('ChecksNo tests seen in this review');
    expect(p.querySelector('[data-sec="risks"] .note')!.textContent).toBe('None found');
    expect(p.querySelector('[data-sec="risks"] .note')!.getAttribute('title')).toMatch(/^Looked for: /);
    expect(p.textContent).not.toMatch(/passed/i);
  });

  it('caps each group at 8 rows, then "+N more" shows the rest', async () => {
    const w = reviewWorld();
    const root = rail(w);
    const p = await expanded(w, root);
    const files = Array.from({ length: 12 }, (_, i) => ({ path: `src/f${i}.ts`, added: i, removed: 0 }));
    giveReview(w, 2, { ...SHARED, changes: { place: 'shared', edited: files } });
    const group = p.querySelector('.rv-group')!;
    expect(group.querySelectorAll('li')).toHaveLength(8);
    const more = button(group as HTMLElement, '+4 more')!;
    more.click();
    expect(group.querySelectorAll('li')).toHaveLength(12);
    expect(button(group as HTMLElement, '+4 more')).toBeUndefined();
    // The boundary: exactly 8 has no "more".
    giveReview(w, 2, { ...SHARED, changes: { place: 'shared', also: files.slice(0, 8) } });
    expect(p.querySelector('.rv-more')).toBeNull();
  });

  it('says what it cannot read, and offers no Approve of what was not shown', async () => {
    const w = reviewWorld();
    const root = rail(w);
    finish(w, 2);
    openBtn(root, 2).click();
    const p = await loaded(root);
    expect(button(p, 'Approve')!.disabled).toBe(true); // nothing shown yet
    giveReview(w, 2, { ...SHARED, state: 'merged' });
    expect(p.textContent).toMatch(/^This review could not be read/);
    expect(button(p, 'Approve')!.disabled).toBe(true);
  });

  it('Esc collapses it and gives the keyboard back to its card; Enter opens its terminal; ↑/↓ move between sections', async () => {
    const w = reviewWorld();
    const root = rail(w);
    const p = await expanded(w, root);
    expect(document.activeElement).toBe(p); // opened from its card: its keys work at once
    key(p, 'ArrowDown');
    expect((document.activeElement as HTMLElement).dataset.sec).toBe('asked');
    key(document.activeElement as HTMLElement, 'ArrowDown');
    expect((document.activeElement as HTMLElement).dataset.sec).toBe('changes');
    key(document.activeElement as HTMLElement, 'ArrowUp');
    expect((document.activeElement as HTMLElement).dataset.sec).toBe('asked');
    key(document.activeElement as HTMLElement, 'Enter');
    expect(w.actions.activate).toHaveBeenCalledWith(2);
    key(document.activeElement as HTMLElement, 'Escape');
    expect(panel(root)).toBeNull();
    expect(w.store.review.open.value).toBeNull();
    expect(document.activeElement).toBe(openBtn(root, 2));
  });

  it('closes its review when its card goes (another project shown)', async () => {
    const w = world({ Alpha: [1, 2], Beta: [5] });
    w.store.review.on.value = true;
    const root = rail(w);
    await expanded(w, root);
    w.actions.openProject(w.key('Beta'));
    expect(w.actions.reviewClose).toHaveBeenCalledWith(2);
    expect(w.store.review.open.value).toBeNull();
  });
});

describe('Approve (RV6)', () => {
  it('is sent once, then the card collapses calm and its Done alert is seen', async () => {
    const w = reviewWorld();
    const root = rail(w);
    // Its Done unseen: the turn ended while the window was in the background.
    w.feed({ type: 'windowFocus', focused: false });
    finish(w, 2);
    w.feed({ type: 'windowFocus', focused: true });
    expect(w.store.status.value.queue.finished.map((q) => q.session)).toEqual([2]);
    openBtn(root, 2).click();
    const p = await loaded(root);
    giveReview(w, 2);
    const approve = button(p, 'Approve')!;
    expect(approve.getAttribute('title')).toBe("Kaava's own mark: it commits, merges and pushes nothing");
    approve.click();
    approve.click();
    key(p, 'a');
    expect(w.actions.reviewApprove).toHaveBeenCalledTimes(1);
    expect(button(p, 'Approving…')!.disabled).toBe(true);
    const at = new Date(2026, 10, 26, 14, 10).getTime();
    take(w, { type: 'reviewed', session_id: 2, at });
    expect(panel(root)).toBeNull();
    expect(cardOf(root, 2).querySelector('.rvd')!.textContent).toMatch(/^✓ Reviewed \d\d:\d\d/);
    expect(w.store.status.value.queue.finished).toEqual([]);
    expect(document.activeElement).toBe(openBtn(root, 2));
  });

  it('A approves from the keyboard', async () => {
    const w = reviewWorld();
    const root = rail(w);
    const p = await expanded(w, root);
    key(p, 'A');
    expect(w.actions.reviewApprove).toHaveBeenCalledWith(2);
  });
});

describe('Ask for changes (RV7), behind the composer', () => {
  it('is not offered until the composer is (review.ask), and C does nothing then', async () => {
    const w = reviewWorld();
    const root = rail(w);
    const p = await expanded(w, root);
    expect(button(p, 'Ask for changes')).toBeUndefined();
    key(p, 'c');
    expect(w.actions.askForChanges).not.toHaveBeenCalled();
    w.store.review.ask.value = true;
    button(p, 'Ask for changes')!.click();
    key(p, 'C');
    expect(w.actions.askForChanges.mock.calls).toEqual([[2, false], [2, false]]);
  });

  it('reads "Resume and send" on an ended tab', async () => {
    const w = reviewWorld();
    w.store.review.ask.value = true;
    const root = rail(w);
    end(w, 2, 0);
    openBtn(root, 2).click();
    const p = await loaded(root);
    giveReview(w, 2);
    expect(button(p, 'Ask for changes')).toBeUndefined();
    button(p, 'Resume and send')!.click();
    expect(w.actions.askForChanges).toHaveBeenCalledWith(2, true);
    expect(p.querySelector('.rv-window')!.textContent).toMatch(/ · Ended · exit 0$/);
  });
});

// The receipts row and the "changes asked" state (Task 7's two waits on the controller's M1.2).
describe('Changes asked: the receipts row', () => {
  const sendTo = (w: World, id: number, state: 'sent' | 'held' | 'delivered' | 'started' | 'not_seen', reason?: 'working'): void => {
    w.store.composer.sent.value = { id: 'm1', receipts: new Map([[id, reason ? { state, reason } : { state }]]) };
  };

  it("shows this card's note in flight, Sent then Delivered then Started, and nothing for another tab's", async () => {
    const w = reviewWorld();
    const root = rail(w);
    const p = await expanded(w, root);
    expect(p.querySelector('.rv-receipt')).toBeNull();
    sendTo(w, 3, 'sent');
    expect(p.querySelector('.rv-receipt')).toBeNull();
    sendTo(w, 2, 'sent');
    expect(p.querySelector('.rv-receipt')!.textContent).toBe('Changes asked · Sent');
    sendTo(w, 2, 'delivered');
    expect(p.querySelector('.rv-receipt')!.textContent).toBe('Changes asked · Delivered');
    sendTo(w, 2, 'not_seen');
    expect(p.querySelector('.rv-receipt')!.textContent).toBe('Changes asked · Sent · not seen in the transcript');
  });

  it('a held note can be cancelled or sent now from the card', async () => {
    const w = reviewWorld();
    const root = rail(w);
    const p = await expanded(w, root);
    const cancel = vi.spyOn(w.store.composer, 'cancelHeld').mockImplementation(() => {});
    const now = vi.spyOn(w.store.composer, 'sendNow').mockImplementation(() => {});
    sendTo(w, 2, 'held', 'working');
    expect(p.querySelector('.rv-receipt')!.textContent).toContain('Held: working · sends when idle');
    button(p, 'Cancel')!.click();
    button(p, 'Send now')!.click();
    expect([cancel.mock.calls, now.mock.calls]).toEqual([[[2]], [[2]]]);
  });

  it('says "Changes asked" when the review says so, and not otherwise', async () => {
    const w = reviewWorld();
    const root = rail(w);
    const p = await expanded(w, root);
    expect(p.querySelector('.rv-window')!.textContent).not.toContain('Changes asked');
    giveReview(w, 2, { ...SHARED, state: 'changes_asked' });
    expect(p.querySelector('.rv-window')!.textContent).toMatch(/ · Changes asked$/);
  });
});

describe('render counts (the A1 lesson: no work for other cards)', () => {
  it("renders an open card again only for its own review; another card's mark renders that card only", async () => {
    const w = reviewWorld();
    const root = rail(w);
    await expanded(w, root);
    const cards0 = railCounters.card, review0 = reviewCounters.card;
    giveReview(w, 2, { ...SHARED });
    giveReview(w, 2, { ...SHARED });
    expect(reviewCounters.card - review0).toBe(2);
    expect(railCounters.card - cards0).toBe(0);
    // A review for a card that is not open, and another card's mark: the open card is left alone.
    giveReview(w, 3);
    take(w, { type: 'review_mark', session_id: 3, unreviewed_since: 5 });
    expect(reviewCounters.card - review0).toBe(2);
    expect(railCounters.card - cards0).toBe(1);
    // The same mark again renders nothing.
    take(w, { type: 'review_mark', session_id: 3, unreviewed_since: 5 });
    expect(railCounters.card - cards0).toBe(1);
    // A status publish, and a sessions update with the same facts, render the rail's cards again
    // (the open one too); the open review passes both by.
    const r1 = reviewCounters.card, c1 = railCounters.card;
    w.feed(working(3));
    w.store.sessions.value = w.store.sessions.value.map((s) => ({ ...s }));
    expect(railCounters.card - c1).toBeGreaterThanOrEqual(3);
    expect(reviewCounters.card).toBe(r1);
  });

  it('K6: an expanded card of 300 changed files stays under 250 DOM nodes', async () => {
    const w = reviewWorld();
    const root = rail(w);
    const p = await expanded(w, root);
    const many = (n: number, at: string) => Array.from({ length: n }, (_, i) => ({ path: `${at}/f${i}.ts`, added: 1, removed: 1, also_by: [3] }));
    giveReview(w, 2, { ...SHARED, changes: { place: 'shared', edited: many(50, 'a'), also: many(50, 'b'), untracked: many(50, 'c').map((f) => ({ path: f.path, bytes: 10 })), more: 150 } });
    const nodes = p.querySelectorAll('*').length;
    expect(nodes).toBeLessThanOrEqual(250);
    expect(p.querySelectorAll('.rv-files li')).toHaveLength(16);
  });
});
