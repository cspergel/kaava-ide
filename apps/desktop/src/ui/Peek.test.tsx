// @vitest-environment jsdom
// Peek and the preview grid in the chrome (the Spy plan, Task 6), from a real store and status
// model: the popover's contents and what it asks the supervisor for; never over a terminal that
// needs you; the grid's tiles, their order and their stop while the window is minimized; the rail
// card's Peek button and Space; and nothing at all while no preview is open.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { TERMINAL_THEME } from '../design/tokens';
import { PeekHub, PeekUi, peekMsg, type PeekClientMsg, type PeekScreen } from '../peek';
import { fakeCanvas, layoutReads } from '../testing/canvas2d';
import { byRole, mount } from '../testing/render';
import { waiting, world, type World } from '../testing/status-world';
import { BEAT_MS, beatArmed, PeekPopover, PreviewGrid, gridSessions } from './Peek';
import { GridLayer, PeekLayer } from './PeekLayer';
import { drawnTextOf } from './PeekScreen';
import { Rail } from './Rail';

let unmounts: Array<() => void> = [];
beforeEach(() => {
  fakeCanvas();
});
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const R = { top: 40, bottom: 70, left: 300, right: 400 };

function setup(projects: Record<string, number[]> = { App: [1, 2, 3, 4, 5] }) {
  const w: World = world(projects);
  const sent: PeekClientMsg[] = [];
  const hub = new PeekHub((m) => sent.push(m));
  hub.reset(true);
  const ui = new PeekUi(hub, document);
  w.actions.peek = ui;
  const avoid = vi.fn(() => null as null | typeof R);
  const props = { store: w.store, actions: w.actions, ui, theme: () => TERMINAL_THEME, avoid };
  return { w, sent, hub, ui, props, avoid };
}

function show(node: preact.ComponentChild): HTMLElement {
  const m = mount(node);
  unmounts.push(m.unmount);
  return m.root;
}

const screen = (text: string): PeekScreen => ({ cols: 40, rows: 2, styles: [[null, null, 0]], lines: [[[0, text.length, 0, text]], []] });

describe('Peek', () => {
  it('shows the terminal’s chip, name and state, its screen live, and Open; asks for 4 fps while open and stops when closed', () => {
    const { w, sent, hub, ui, props } = setup();
    const root = show(<PeekPopover {...props} />);
    expect(root.textContent).toBe('');
    ui.show(2, R, 'tab', true);
    const pop = byRole(root, 'dialog', 'Peek: S02 · Claude')[0];
    expect(pop.querySelector('.chip')?.textContent).toBe('2');
    expect(pop.querySelector('.pk-head .word')?.textContent).toBeTruthy();
    expect(pop.textContent).toContain('Live, 4 fps max');
    expect(sent).toEqual([peekMsg.start(2, 4)]);
    hub.take({ type: 'peek', session_id: 2, screen: screen('npm run build') });
    expect(drawnTextOf(pop.querySelector<HTMLCanvasElement>('canvas.pk-screen')!)).toBe('npm run build');
    byRole(pop, 'button', /^Open/)[0].click();
    expect(w.actions.activate).toHaveBeenCalledWith(2);
    expect(ui.open.value).toBeNull();
    expect(root.textContent).toBe('');
    expect(sent.at(-1)).toEqual(peekMsg.stop(2));
  });

  it('takes no keyboard focus', () => {
    const { ui, props } = setup();
    const input = document.createElement('textarea');
    document.body.append(input);
    input.focus();
    show(<PeekPopover {...props} />);
    ui.show(2, R, 'tab', true);
    expect(document.activeElement).toBe(input);
    input.remove();
  });

  it('never covers a terminal that needs you: not opened, nothing asked for, when there is no room beside it', () => {
    const { w, sent, ui, props, avoid } = setup();
    w.feed(waiting(1));
    avoid.mockReturnValue({ top: 0, bottom: 2000, left: 0, right: 4000 });
    const root = show(<PeekPopover {...props} />);
    ui.show(2, R, 'tab', true);
    expect(root.querySelector('.peek')).toBeNull();
    expect(sent).toEqual([]);
  });

  it('loads nothing, asks for nothing, arms no timer and listens to nothing while no preview is open', () => {
    // The world first: its status model's own publishing is not Peek's.
    const { sent, hub, props } = setup();
    vi.useFakeTimers();
    const added = vi.spyOn(document, 'addEventListener');
    const root = show(
      <>
        <PeekLayer {...props} />
        <GridLayer {...props} />
      </>,
    );
    expect(root.textContent).toBe('');
    expect(sent).toEqual([]);
    expect(hub.active().size).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
    expect(added).not.toHaveBeenCalled();
  });

  it('the layers load the chunk on first use and draw it', async () => {
    const { ui, props } = setup();
    const root = show(<PeekLayer {...props} />);
    ui.show(3, R, 'tab', true);
    await vi.waitFor(() => expect(root.querySelector('.peek')).not.toBeNull(), { timeout: 5000 });
    ui.close();
    expect(root.querySelector('.peek')).toBeNull();
  });
});

describe('the preview grid', () => {
  it('is off by default; on, it shows the project’s other live terminals, Needs you first, 3 at most, each at 2 fps', () => {
    const { w, sent, ui, props } = setup();
    const root = show(<PreviewGrid {...props} />);
    expect(root.textContent).toBe('');
    w.feed(waiting(4));
    ui.toggleGrid(w.key('App'));
    const tiles = [...root.querySelectorAll<HTMLElement>('.pk-tile')].map((t) => Number(t.dataset.tile));
    expect(tiles).toEqual([4, 2, 3]); // 1 is shown; 4 needs you; then by chip; 5 does not fit
    expect(sent).toEqual([peekMsg.start(4, 2), peekMsg.start(2, 2), peekMsg.start(3, 2)]);
    expect(gridSessions(w.store).map((s) => s.id)).toEqual([4, 2, 3]);
    ui.toggleGrid(w.key('App'));
    expect(root.textContent).toBe('');
    expect(sent.slice(-3)).toEqual([peekMsg.stop(4), peekMsg.stop(2), peekMsg.stop(3)]);
  });

  it('asks for nothing while the window is minimized, and draws nothing that comes meanwhile', () => {
    const { w, sent, hub, ui, props } = setup({ App: [1, 2] });
    const root = show(<PreviewGrid {...props} />);
    ui.toggleGrid(w.key('App'));
    hub.take({ type: 'peek', session_id: 2, screen: screen('before') });
    expect(drawnTextOf(root.querySelector<HTMLCanvasElement>('canvas.pk-screen')!)).toBe('before');
    hub.setHidden(true);
    expect(sent.at(-1)).toEqual(peekMsg.stop(2));
    expect(hub.active().size).toBe(0);
    hub.take({ type: 'peek', session_id: 2, screen: screen('while minimized') });
    expect(drawnTextOf(root.querySelector<HTMLCanvasElement>('canvas.pk-screen')!)).not.toContain('while minimized');
    hub.setHidden(false);
    expect(sent.at(-1)).toEqual(peekMsg.start(2, 2));
  });

  it('a tile’s frame with nothing new draws nothing and changes no element; a new line, only its row; no layout read (A8)', () => {
    vi.useFakeTimers();
    const ctxOf = fakeCanvas();
    const { w, hub, ui, props } = setup({ App: [1, 2] });
    const root = show(<PreviewGrid {...props} />);
    ui.toggleGrid(w.key('App'));
    hub.take({ type: 'peek', session_id: 2, screen: screen('npm test') });
    const el = root.querySelector<HTMLCanvasElement>('canvas.pk-screen')!;
    const ctx = ctxOf(el);
    expect(ctx.take().filter((c) => c.op === 'fillText').map((c) => c.args[0])).toEqual(['npm test']);
    const tile = root.querySelector<HTMLElement>('.pk-tile')!;
    const mo = new MutationObserver(() => undefined);
    mo.observe(tile, { subtree: true, childList: true, attributes: true, characterData: true });
    const reads = layoutReads();
    hub.take({ type: 'peek', session_id: 2, screen: screen('npm test') });
    vi.advanceTimersByTime(BEAT_MS);
    expect(mo.takeRecords()).toEqual([]);
    expect(ctx.take()).toEqual([]);
    hub.take({ type: 'peek', session_id: 2, screen: { ...screen('npm test'), lines: [[[0, 8, 0, 'npm test']], [[0, 2, 0, 'ok']]] } });
    vi.advanceTimersByTime(BEAT_MS);
    // The canvas draws the new row only; the one element changed is the box's accessible name.
    expect(ctx.take().filter((c) => c.op === 'fillText').map((c) => c.args[0])).toEqual(['ok']);
    const touched = mo.takeRecords();
    mo.disconnect();
    expect(touched.map((m) => [m.type, m.attributeName, (m.target as Element).className])).toEqual([['attributes', 'aria-label', 'pk-box']]);
    expect(tile.querySelector('.pk-box')!.getAttribute('aria-label')).toBe('S02 · Claude: npm test / ok');
    expect(reads()).toBe(0);
    expect(drawnTextOf(el)).toBe('npm testok');
  });

  it('draws its tiles’ frames together on one beat, the first at once; no timer while none waits, or once closed (A8)', () => {
    vi.useFakeTimers();
    vi.setSystemTime(10 * BEAT_MS); // on a beat
    const { w, hub, ui, props } = setup({ App: [1, 2, 3, 4] });
    const root = show(<PreviewGrid {...props} />);
    ui.toggleGrid(w.key('App'));
    const text = (id: number): string => drawnTextOf(root.querySelector<HTMLCanvasElement>(`[data-tile="${id}"] canvas.pk-screen`)!);
    // The first frame of each, at once.
    for (const id of [2, 3, 4]) hub.take({ type: 'peek', session_id: id, screen: screen(`first ${id}`) });
    expect([2, 3, 4].map(text)).toEqual(['first 2', 'first 3', 'first 4']);
    expect(beatArmed()).toBe(false);
    // Then each at its own phase: none drawn until the beat, then all three in the same task.
    for (const [i, id] of [2, 3, 4].entries()) {
      vi.advanceTimersByTime(BEAT_MS / 4);
      hub.take({ type: 'peek', session_id: id, screen: screen(`next ${id}`) });
      expect(text(id), `${id} at ${i}`).toBe(`first ${id}`);
    }
    // Two in one beat: the latest is drawn.
    hub.take({ type: 'peek', session_id: 2, screen: screen('last 2') });
    expect(beatArmed()).toBe(true);
    vi.advanceTimersByTime(BEAT_MS / 4 - 1);
    expect([2, 3, 4].map(text)).toEqual(['first 2', 'first 3', 'first 4']);
    vi.advanceTimersByTime(1);
    expect([2, 3, 4].map(text)).toEqual(['last 2', 'next 3', 'next 4']);
    expect(beatArmed()).toBe(false);
    // A frame waiting when the grid closes: its timer goes with it.
    hub.take({ type: 'peek', session_id: 3, screen: screen('late 3') });
    expect(beatArmed()).toBe(true);
    ui.toggleGrid(w.key('App'));
    expect(root.textContent).toBe('');
    expect(beatArmed()).toBe(false);
  });

  it('a tile’s click opens its Peek above it', () => {
    const { w, ui, props } = setup({ App: [1, 2] });
    const root = show(<PreviewGrid {...props} />);
    ui.toggleGrid(w.key('App'));
    root.querySelector<HTMLElement>('.pk-tile')!.click();
    expect(ui.open.value).toMatchObject({ session: 2, from: 'tile', hover: false });
  });
});

describe('the rail card’s Peek', () => {
  it('a Peek button opens it from the card; the card’s click still opens its terminal', () => {
    const { w, ui, props } = setup({ App: [1, 2] });
    const root = show(<Rail store={w.store} actions={props.actions} />);
    const button = byRole(root, 'button', 'Peek S02 · Claude')[0];
    button.click();
    expect(ui.open.value).toMatchObject({ session: 2, from: 'card' });
    expect(w.actions.activate).not.toHaveBeenCalled();
    button.click();
    expect(ui.open.value).toBeNull();
    byRole(root, 'button', 'Open S02 · Claude')[0].click();
    expect(w.actions.activate).toHaveBeenCalledWith(2);
  });

  it('Space on a focused card opens its Peek, not its terminal', () => {
    const { w, ui, props } = setup({ App: [1, 2] });
    const root = show(<Rail store={w.store} actions={props.actions} />);
    const card = byRole(root, 'button', 'Open S02 · Claude')[0];
    const space = new KeyboardEvent('keydown', { key: ' ', bubbles: true, cancelable: true });
    card.dispatchEvent(space);
    expect(space.defaultPrevented).toBe(true);
    expect(ui.open.value).toMatchObject({ session: 2, from: 'card' });
    expect(w.actions.activate).not.toHaveBeenCalled();
  });

  it('without Peek (an older supervisor’s app, or a test), the card has no Peek button', () => {
    const w = world({ App: [1] });
    const root = show(<Rail store={w.store} actions={w.actions} />);
    expect(root.querySelector('.peek-btn')).toBeNull();
  });
});
