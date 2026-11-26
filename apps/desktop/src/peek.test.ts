// @vitest-environment jsdom
// Peek's messages, the hub that asks the supervisor for screens, the open state and the tab's
// hover (the Spy plan, Task 6). The fixture is shared with crates/kaava-ipc/tests/peek_contract.rs,
// which checks that the Rust side parses and produces exactly the same JSON.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/peek_msgs.json';
import { parseServerMsg } from './protocol';
import { HOVER_MS, MAX_PEEKS, PEEK_H, PEEK_W, PeekHub, PeekUi, bindTabPeek, isScreen, peekMsg, peekPlace, type PeekClientMsg, type PeekMsg, type PeekScreen } from './peek';

afterEach(() => {
  vi.useRealTimers();
  document.body.replaceChildren();
});

const built: Record<string, PeekClientMsg> = {
  peek_start: peekMsg.start(3, 4),
  peek_start_tile: peekMsg.start(4294967295, 2),
  peek_stop: peekMsg.stop(3),
};

describe('peek messages', () => {
  it('build exactly the client fixture shared with the Rust supervisor', () => {
    expect(Object.keys(built).sort()).toEqual(fixtures.client.map((f) => f.name).sort());
    for (const f of fixtures.client) expect(JSON.parse(JSON.stringify(built[f.name])), f.name).toEqual(f.json);
  });

  it('parse every server fixture, as is', () => {
    for (const f of fixtures.server) expect(parseServerMsg(JSON.stringify(f.json)), f.name).toEqual(f.json);
  });

  it('refuse a screen that is not exactly one', () => {
    const good = fixtures.server.find((f) => f.name === 'peek')!.json;
    const bad = (edit: (m: any) => void): unknown => {
      const m = JSON.parse(JSON.stringify(good));
      edit(m);
      return parseServerMsg(JSON.stringify(m));
    };
    expect(bad(() => {})).not.toBeNull();
    // The boundaries that parse: a run ending at the last column, the cursor in the last cell.
    expect(bad((m) => (m.screen.lines[0] = [[0, 20, 0, 'x']]))).not.toBeNull();
    expect(bad((m) => (m.screen.cursor = [19, 2]))).not.toBeNull();
    expect(bad((m) => (m.screen.styles[0] = ['#ffffff', 255, 127]))).not.toBeNull();
    for (const [why, edit] of [
      ['a run past its row', (m: any) => (m.screen.lines[0] = [[19, 2, 0, 'x']])],
      ['runs that overlap', (m: any) => (m.screen.lines[0] = [[0, 3, 0, 'abc'], [2, 1, 0, 'd']])],
      ['a run of no cells', (m: any) => (m.screen.lines[0] = [[0, 0, 0, '']])],
      ['a style not in the table', (m: any) => (m.screen.lines[0] = [[0, 1, 4, 'x']])],
      ['a run of 3 items', (m: any) => (m.screen.lines[0] = [[0, 1, 0]])],
      ['a text that is not one', (m: any) => (m.screen.lines[0] = [[0, 1, 0, 5]])],
      ['a line too few', (m: any) => m.screen.lines.pop()],
      ['the cursor off the screen', (m: any) => (m.screen.cursor = [20, 0])],
      ['an uppercase colour', (m: any) => (m.screen.styles[0] = ['#FFFFFF', null, 0])],
      ['a colour past 255', (m: any) => (m.screen.styles[0] = [256, null, 0])],
      ['a style of 2', (m: any) => (m.screen.styles[0] = [null, null])],
      ['no columns', (m: any) => (m.screen.cols = 0)],
      ['too many rows', (m: any) => (m.screen.rows = 501)],
      ['alt not a boolean', (m: any) => (m.screen.alt = 1)],
      ['no session', (m: any) => delete m.session_id],
    ] as const) {
      expect(bad(edit), why).toBeNull();
    }
  });

  it('isScreen is the parser the timeline shares', () => {
    expect(isScreen(fixtures.server[0].json.screen)).toBe(true);
    expect(isScreen({ cols: 1, rows: 1, styles: [], lines: [] })).toBe(false);
  });
});

const screen = (text: string): PeekScreen => ({ cols: 20, rows: 1, styles: [[null, null, 0]], lines: [[[0, text.length, 0, text]]] });
const frame = (id: number, text = 'x'): PeekMsg => ({ type: 'peek', session_id: id, screen: screen(text) });

function hub(enabled = true) {
  const sent: PeekClientMsg[] = [];
  const h = new PeekHub((m) => sent.push(m));
  h.reset(enabled);
  return { h, sent };
}

describe('PeekHub', () => {
  it('asks for nothing while nothing is shown', () => {
    const { h, sent } = hub();
    h.reset(true);
    h.setHidden(false);
    expect(sent).toEqual([]);
    expect(h.active().size).toBe(0);
  });

  it('starts a session at the fastest any surface asks, and stops it when the last lets go', () => {
    const { h, sent } = hub();
    const tile = h.want(3, 2);
    const peek = h.want(3, 4);
    expect(sent).toEqual([peekMsg.start(3, 2), peekMsg.start(3, 4)]);
    peek();
    expect(sent.at(-1)).toEqual(peekMsg.start(3, 2));
    peek(); // twice: nothing more
    tile();
    expect(sent.at(-1)).toEqual(peekMsg.stop(3));
    expect(sent).toHaveLength(4);
    expect(h.active().size).toBe(0);
  });

  it('peeks at most 4 sessions: the 5th waits for a slot', () => {
    const { h, sent } = hub();
    const release = [1, 2, 3, 4].map((id) => h.want(id, 2));
    h.want(5, 4);
    expect([...h.active().keys()]).toEqual([1, 2, 3, 4]);
    expect(MAX_PEEKS).toBe(4);
    release[0]();
    expect([...h.active().keys()].sort()).toEqual([2, 3, 4, 5]);
    expect(sent.slice(-2)).toEqual([peekMsg.stop(1), peekMsg.start(5, 4)]);
  });

  it('stops everything while the page is hidden, starts it again when shown, and draws nothing meanwhile', () => {
    const { h, sent } = hub();
    h.want(3, 2);
    h.take(frame(3, 'before'));
    expect(h.frameOf(3).value?.lines[0][0][3]).toBe('before');
    h.setHidden(true);
    expect(sent.at(-1)).toEqual(peekMsg.stop(3));
    expect(h.frameOf(3).value).toBeUndefined();
    h.take(frame(3, 'late')); // on its way before the stop
    expect(h.frameOf(3).value).toBeUndefined();
    h.setHidden(false);
    expect(sent.at(-1)).toEqual(peekMsg.start(3, 2));
  });

  it('asks again after a reconnect, sends nothing to a connection that is gone or has no Peek', () => {
    const { h, sent } = hub();
    h.want(3, 4);
    h.reset(false); // lost
    expect(sent).toEqual([peekMsg.start(3, 4)]);
    h.reset(false); // an older supervisor's welcome
    expect(sent).toHaveLength(1);
    h.reset(true);
    expect(sent).toEqual([peekMsg.start(3, 4), peekMsg.start(3, 4)]);
  });

  it('keeps each session to its own signal', () => {
    const { h } = hub();
    h.want(1, 2);
    h.want(2, 2);
    const one = h.frameOf(1);
    let seen = 0;
    const off = one.subscribe(() => seen++);
    h.take(frame(2));
    expect(seen).toBe(1); // the subscription's own first call only
    h.take(frame(1));
    expect(seen).toBe(2);
    off();
  });
});

describe('peekPlace', () => {
  const view = { width: 1600, height: 900 };
  const tab = { top: 50, bottom: 80, left: 300, right: 420 };
  it('opens below a tab, left of a card, above a tile, inside the window', () => {
    expect(peekPlace(tab, 'tab', view, null)).toEqual({ left: 300, top: 86 });
    expect(peekPlace({ top: 200, bottom: 260, left: 1300, right: 1580 }, 'card', view, null)).toEqual({ left: 1300 - PEEK_W - 6, top: 200 });
    expect(peekPlace({ top: 640, bottom: 870, left: 40, right: 340 }, 'tile', view, null)).toEqual({ left: 40, top: 640 - PEEK_H - 6 });
    expect(peekPlace({ top: 50, bottom: 80, left: 1500, right: 1590 }, 'tab', view, null)).toEqual({ left: 1600 - PEEK_W - 8, top: 86 });
  });

  it('never over a terminal that needs you: beside it, or not at all', () => {
    const terminal = { top: 90, bottom: 860, left: 280, right: 1100 };
    expect(peekPlace(tab, 'tab', view, terminal)).toEqual({ left: 1106, top: 86 });
    // Too little room either side: it does not open.
    expect(peekPlace(tab, 'tab', view, { top: 90, bottom: 860, left: 100, right: 1500 })).toBeNull();
    // Beside it already: as it is (the boundary: touching is not covering).
    expect(peekPlace({ top: 200, bottom: 260, left: 1100 + PEEK_W + 6, right: 1590 }, 'card', view, terminal)).toEqual({ left: 1100, top: 200 });
  });
});

function ui() {
  const { h, sent } = hub();
  const added: string[] = [];
  const removed: string[] = [];
  const doc = document;
  const add = doc.addEventListener.bind(doc);
  const rem = doc.removeEventListener.bind(doc);
  vi.spyOn(doc, 'addEventListener').mockImplementation((t: string, l: any, o?: any) => {
    added.push(t);
    add(t, l, o);
  });
  vi.spyOn(doc, 'removeEventListener').mockImplementation((t: string, l: any, o?: any) => {
    removed.push(t);
    rem(t, l, o);
  });
  return { u: new PeekUi(h, doc), h, sent, added, removed };
}

const R = { top: 0, bottom: 30, left: 0, right: 100 };

describe('PeekUi', () => {
  afterEach(() => vi.restoreAllMocks());

  it('listens for Esc and outside presses only while open', () => {
    const { u, added, removed } = ui();
    expect(added).toEqual([]);
    u.show(3, R, 'card', false);
    u.show(4, R, 'card', false); // another: no second set
    expect(added.sort()).toEqual(['keydown', 'pointerdown']);
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(u.open.value).toBeNull();
    expect(removed.sort()).toEqual(['keydown', 'pointerdown']);
  });

  it('closes on a press outside, not on one inside it', () => {
    const { u } = ui();
    const inside = document.createElement('div');
    inside.className = 'peek';
    const outside = document.createElement('div');
    document.body.append(inside, outside);
    u.show(3, R, 'card', false);
    inside.dispatchEvent(new Event('pointerdown', { bubbles: true }));
    expect(u.open.value?.session).toBe(3);
    outside.dispatchEvent(new Event('pointerdown', { bubbles: true }));
    expect(u.open.value).toBeNull();
  });

  it('a second click of the same card closes it; a hover never toggles', () => {
    const { u } = ui();
    u.show(3, R, 'card', false);
    u.show(3, R, 'card', false);
    expect(u.open.value).toBeNull();
    u.show(3, R, 'tab', true);
    u.show(3, R, 'tab', true);
    expect(u.open.value?.session).toBe(3);
  });

  it('remembers which projects have the grid on', () => {
    let stored: string | null = '["C:\\\\a"]';
    const u = new PeekUi(new PeekHub(() => {}), document, { read: () => stored, write: (v) => (stored = v) });
    expect(u.gridOn('C:\\a')).toBe(true);
    u.toggleGrid('C:\\b');
    u.toggleGrid('C:\\a');
    expect([u.gridOn('C:\\a'), u.gridOn('C:\\b'), u.gridOn(null)]).toEqual([false, true, false]);
    expect(JSON.parse(stored!)).toEqual(['C:\\b']);
    expect(new PeekUi(new PeekHub(() => {}), document, { read: () => '{bad', write: () => {} }).gridProjects.value.size).toBe(0);
  });
});

describe('a tab’s Peek', () => {
  afterEach(() => vi.restoreAllMocks());

  function tab(shown = false) {
    vi.useFakeTimers();
    const { u } = ui();
    const button = document.createElement('button');
    document.body.append(button);
    const unbind = bindTabPeek(button, 7, u, () => shown, () => R);
    return { u, button, unbind };
  }

  it(`opens after ${HOVER_MS} ms of rest, not before, and closes when the pointer leaves`, () => {
    const { u, button } = tab();
    button.dispatchEvent(new Event('pointerenter'));
    vi.advanceTimersByTime(HOVER_MS - 1);
    expect(u.open.value).toBeNull();
    vi.advanceTimersByTime(1);
    expect(u.open.value).toMatchObject({ session: 7, from: 'tab', hover: true });
    button.dispatchEvent(new Event('pointerleave'));
    expect(u.open.value).toBeNull();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('leaves no timer behind when the pointer passes over, and none for the tab shown', () => {
    const { u, button } = tab();
    button.dispatchEvent(new Event('pointerenter'));
    button.dispatchEvent(new Event('pointerleave'));
    expect(vi.getTimerCount()).toBe(0);
    vi.advanceTimersByTime(HOVER_MS * 2);
    expect(u.open.value).toBeNull();
    const shown = tab(true);
    shown.button.dispatchEvent(new Event('pointerenter'));
    expect(vi.getTimerCount()).toBe(0);
    // Nor does Space open one there (a restored tab has no screen to peek).
    const space = new KeyboardEvent('keydown', { key: ' ', cancelable: true });
    shown.button.dispatchEvent(space);
    expect([space.defaultPrevented, shown.u.open.value]).toEqual([false, null]);
  });

  it('Space on the focused tab opens it (and the key does not click the tab); a press on the tab closes it', () => {
    const { u, button } = tab();
    const space = new KeyboardEvent('keydown', { key: ' ', cancelable: true });
    button.dispatchEvent(space);
    expect(space.defaultPrevented).toBe(true);
    expect(u.open.value).toMatchObject({ session: 7, hover: false });
    button.dispatchEvent(new Event('pointerdown'));
    expect(u.open.value).toBeNull();
  });

  it('unbinding cancels a pending hover and closes its Peek', () => {
    const { u, button, unbind } = tab();
    button.dispatchEvent(new Event('pointerenter'));
    unbind();
    expect(vi.getTimerCount()).toBe(0);
    u.show(7, R, 'tab', false);
    const again = bindTabPeek(button, 7, u, () => false, () => R);
    again();
    expect(u.open.value).toBeNull();
  });
});
