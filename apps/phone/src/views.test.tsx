// @vitest-environment jsdom
// The phone's screens over the desktop's fixtures (the phone companion plan, Task 8): the
// workspace's groups and words, a session's screen, the review and Peek (read-only, lazy chunks),
// the channel's state with "as of", Peek stopped in the background, and the offline summary.
import { options, render } from 'preact';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { REVIEW } from './devBridge';
import { createPhone } from './phone';
import { loadSummary, SUMMARY_KEY } from './summary';
import { MemoryStorage, rig, T0, utc } from './testing';
import { App } from './ui/App';
import { drawnTextOf } from '../../desktop/src/ui/PeekScreen';

options.debounceRendering = (cb) => cb();
const WAIT = { timeout: 5000, interval: 5 };

let root: HTMLElement;
beforeEach(() => {
  // jsdom draws no canvas (Peek's frame): no context, so the renderer keeps the frame and draws nothing.
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null);
  root = document.createElement('div');
  document.body.append(root);
});
afterEach(() => {
  render(null, root);
  root.remove();
  vi.restoreAllMocks();
});

const $ = (sel: string): HTMLElement | null => root.querySelector<HTMLElement>(sel);
const $$ = (sel: string): HTMLElement[] => [...root.querySelectorAll<HTMLElement>(sel)];
const headings = (): string[] => $$('h2').map((h) => h.textContent!);
const button = (text: string): HTMLButtonElement => {
  const b = $$('button').find((x) => x.textContent === text);
  if (!b) throw new Error(`no button "${text}" in: ${$$('button').map((x) => x.textContent).join(' | ')}`);
  return b as HTMLButtonElement;
};
const status = (): string => $('[role="status"]')!.textContent!;

describe('the workspace', () => {
  it("groups the PC's tabs Needs you, Done, Working, then the rest, each row in the PC's words", () => {
    const r = rig();
    render(<App phone={r.phone} />, root);
    expect(headings().slice(0, 4)).toEqual(['Needs you (1)', 'Done (1)', 'Working (2)', 'Other tabs (1)']);
    const rows = $$('button.row');
    expect(rows.map((b) => b.getAttribute('aria-label'))).toEqual([
      'App · S03 Running the tests: Needs you · 14:00',
      'App · S02 Fixing the lint errors: Done · 14:00',
      'App · S01 Leading the build: Working',
      'Site · S01 Site copy: Working',
      'Site · S02 pwsh: Idle',
    ]);
    // Each state is a word on the row, never its colour or glyph alone.
    for (const b of rows) {
      const word = b.querySelector('.word')!;
      expect(word.textContent).toMatch(/^(Needs you|Done|Working|Idle)/);
      expect(word.closest('[hidden], [aria-hidden="true"]')).toBeNull();
    }
    for (const g of $$('.g')) expect(g.getAttribute('aria-hidden')).toBe('true');
    expect(headings()).toContain('Collisions (1)');
    expect($('#g-collisions')!.parentElement!.textContent).toContain('App: S02 and S03');
    expect($$('.projects li').map((l) => l.getAttribute('aria-label'))).toEqual(['App: 1 needs you, 1 done, 1 working, new', 'Site: 1 working']);
    expect($('.quota')!.textContent).toContain('from Claude Code');
    expect(status()).toBe('');
  });

  it('is live: a change on the PC shows at once', () => {
    const r = rig();
    render(<App phone={r.phone} />, root);
    r.t.deliver({ type: 'signals', session_id: 3, title: '◐ Running the tests', cursor_hidden: false });
    expect(headings()[0]).toBe('Done (1)');
    expect($$('button.row')[0].getAttribute('aria-label')).toBe('App · S02 Fixing the lint errors: Done · 14:00');
  });

  it('PC asleep: the workspace stays, greyed, "PC asleep since 14:02 · as of 14:00", and Peek and the review are off', () => {
    const r = rig();
    render(<App phone={r.phone} />, root);
    r.t.deliver({ type: 'pc', state: 'asleep', at: Date.UTC(2026, 10, 27, 14, 2) });
    r.t.drop();
    expect(status()).toBe('PC asleep since 14:02 · as of 14:00');
    expect($('.app')!.classList.contains('stale')).toBe(true);
    expect($$('button.row')).toHaveLength(5);
    $$('button.row')[1].click();
    expect(button('Show the review').disabled).toBe(true);
    expect(button('Peek at its screen').disabled).toBe(true);
  });

  it('PC unreachable: no last word, "PC unreachable since" the drop', () => {
    const r = rig();
    render(<App phone={r.phone} />, root);
    r.clock.now = Date.UTC(2026, 10, 27, 14, 9);
    r.t.drop();
    expect(status()).toBe('PC unreachable since 14:09 · as of 14:00');
  });
});

describe("a session's screen", () => {
  it("shows its state, its collision in the radar's words, and its review read-only (a lazy chunk)", async () => {
    const r = rig();
    render(<App phone={r.phone} />, root);
    $$('button.row')[1].click(); // App · S02, Done
    expect($('.session h2')!.textContent).toBe('App · S02 Fixing the lint errors');
    expect(document.activeElement).toBe($('.session h2')); // a screen reader starts at its heading
    expect($('.session .state')!.textContent).toContain('Done · 14:00');
    expect($('.banner h3')!.textContent).toBe('Possible collision.');
    expect($$('.session button').map((b) => b.textContent)).not.toContain('Approve'); // actions are Task 9's
    const before = r.t.sent.length;
    button('Show the review').click();
    expect(r.t.since(before)).toEqual(['review_open 2']);
    r.pump();
    await vi.waitFor(() => ($('.rv') ? true : Promise.reject(new Error('no review yet'))), WAIT);
    const text = $('.rv')!.textContent!;
    const asked = (REVIEW.review as { asked: { first: string } }).asked.first;
    expect(text).toContain(`“${asked}”`);
    expect(text).toContain('vitest: Failed · 875 passed 2 failed of 877');
    expect(text).toContain('Edited by S02');
    const n = r.t.sent.length;
    button('Hide the review').click();
    expect(r.t.since(n)).toEqual(['review_close 2']);
  });

  it('a review it cannot read says so, never half-shown', async () => {
    const r = rig();
    render(<App phone={r.phone} />, root);
    $$('button.row')[1].click();
    button('Show the review').click();
    r.t.deliver({ type: 'review', session_id: 2, review: { window: { to_at: 1 }, state: 'weird' } });
    await vi.waitFor(() => (root.textContent!.includes('This review could not be read.') ? true : Promise.reject(new Error('not yet'))), WAIT);
  });

  it("draws Peek's frames with the desktop's renderer, 2 a second, one at a time", async () => {
    const r = rig();
    render(<App phone={r.phone} />, root);
    $$('button.row')[1].click();
    const before = r.t.sent.length;
    button('Peek at its screen').click();
    expect(r.t.sent.slice(before)).toEqual([{ type: 'peek_start', session_id: 2, fps: 2 }]);
    r.pump();
    await vi.waitFor(() => ($('canvas.pk-screen') && drawnTextOf($('canvas.pk-screen') as HTMLCanvasElement) ? true : Promise.reject(new Error('no frame yet'))), WAIT);
    expect(drawnTextOf($('canvas.pk-screen') as HTMLCanvasElement)).toContain('ab');
    expect($('figcaption')!.textContent).toContain('ab');
    expect($('.pk-box')!.getAttribute('aria-label')).toBe("App · S02's screen, read-only");
    // Another session's Peek stops this one first.
    const n = r.t.sent.length;
    r.phone.startPeek(3);
    expect(r.t.since(n)).toEqual(['peek_stop 2', 'peek_start 3']);
  });

  it('stops Peek when the app goes to the background, and starts it again when it comes back', () => {
    const r = rig();
    render(<App phone={r.phone} />, root);
    $$('button.row')[1].click();
    button('Peek at its screen').click();
    r.pump();
    let n = r.t.sent.length;
    r.vis.set(true);
    expect(r.t.since(n)).toEqual(['peek_stop 2']);
    n = r.t.sent.length;
    r.vis.set(false);
    expect(r.t.since(n)).toEqual(['peek_start 2']);
  });

  it('stops Peek and closes the review when the screen closes', () => {
    const r = rig();
    render(<App phone={r.phone} />, root);
    $$('button.row')[1].click();
    button('Show the review').click();
    button('Peek at its screen').click();
    const n = r.t.sent.length;
    button('‹ Workspace').click();
    expect(r.t.since(n).sort()).toEqual(['peek_stop 2', 'review_close 2']);
    expect(headings()[0]).toBe('Needs you (1)');
  });

  it('a shell tab offers Peek only, never a review, even when it is Done', () => {
    const r = rig();
    render(<App phone={r.phone} />, root);
    $$('button.row')[4].click(); // Site · S02, the shell
    expect($('.session h2')!.textContent).toBe('Site · S02 pwsh');
    expect(root.textContent).not.toContain('Show the review');
    expect(button('Peek at its screen').disabled).toBe(false);
    r.t.deliver({ type: 'exited', session_id: 5, exit_code: 0 });
    expect($('.session .state')!.textContent).toContain('Done');
    expect(root.textContent).not.toContain('Show the review');
    // A Claude tab Done does offer it (the same check, the other way).
    button('‹ Workspace').click();
    $$('button.row')[1].click();
    expect(button('Show the review').disabled).toBe(false);
  });
});

describe('the offline summary (CP12)', () => {
  it('keeps the last workspace at Minimal level only, and shows it, as of then, with no channel', () => {
    const storage = new MemoryStorage();
    const r = rig(storage);
    const kept = storage.getItem(SUMMARY_KEY)!;
    // Minimal: projects, chips, states and times. No title, path, PC name or review.
    for (const secret of ['Running the tests', 'Fixing the lint', 'C:', '\\\\Work', 'Desk', 'pwsh', 'Claude Code', 'tailscale']) expect(kept).not.toContain(secret);
    expect(loadSummary(storage)!.rows.map((x) => `${x.project} · ${x.tab}: ${x.word}`)).toEqual([
      'App · S03: Needs you', 'App · S02: Done', 'App · S01: Working', 'Site · S01: Working', 'Site · S02: Idle',
    ]);
    r.phone.dispose();
    const fresh = createPhone({ clock: utc, storage });
    render(<App phone={fresh} summary={loadSummary(storage)} />, root);
    expect(headings()[0]).toBe(`Last known, as of ${utc(T0)}`);
    expect($$('li').map((l) => l.textContent)).toEqual(['App · S03: Needs you · 14:00', 'App · S02: Done · 14:00', 'App · S01: Working', 'Site · S01: Working', 'Site · S02: Idle']);
    expect(status()).toBe('Not connected: pair this phone from Kaava on the PC (Customize, Phone). · last seen as of 14:00');
  });

  it('reads back nothing but exactly a summary', () => {
    const s = new MemoryStorage();
    s.setItem(SUMMARY_KEY, JSON.stringify({ v: 1, at: 1, rows: [{ project: 'App', tab: 'S01', state: 'done', word: 'Done', title: 'secret' }] }));
    expect(loadSummary(s)).toBeNull();
    s.setItem(SUMMARY_KEY, JSON.stringify({ v: 1, at: 1, rows: [{ project: 'App', tab: 'S1', state: 'done', word: 'Done' }] }));
    expect(loadSummary(s)).toBeNull();
    s.setItem(SUMMARY_KEY, '{');
    expect(loadSummary(s)).toBeNull();
    s.setItem(SUMMARY_KEY, JSON.stringify({ v: 1, at: 1, rows: [{ project: 'App', tab: 'S01', state: 'done', word: 'Done' }] }));
    expect(loadSummary(s)!.rows).toHaveLength(1);
  });
});
