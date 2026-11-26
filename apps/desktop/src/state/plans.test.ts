// The Build Map's state in the main bundle (the controller plan, M1.6): the projects watched while
// the supervisor offers FEATURE_PLAN, a plan of a project let go dropped, and the event clock: it
// moves on a plan message, a session's state turning and the map opening, and nothing else (no
// timer, open or closed).
import { signal } from '@preact/signals';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createPlans } from './plans';
import type { ProjectInfo } from './projects';
import type { SessionView } from './status';

afterEach(() => vi.useRealTimers());

const proj = (name: string, folder: string | null = `C:\\Work\\${name}`): ProjectInfo => ({ key: folder ? folder.toLowerCase() : '', folder, name });
const v = (state: SessionView['state']): SessionView => ({ session: 1, project: '', state, word: state, glyph: 'ring', label: '', activity: false, pulse: false });

function setup() {
  let t = 1000;
  const states = signal<ReadonlyMap<number, SessionView>>(new Map());
  const p = createPlans({ states, clock: () => t });
  const send = vi.fn();
  return { p, send, states, at: (n: number) => (t = n) };
}

describe('the plans watched', () => {
  it('watches each shown project with a folder once the supervisor offers plans, and lets go of one no longer shown', () => {
    const { p, send } = setup();
    p.sync([proj('App'), proj('Other'), proj('None', null)]);
    expect(send).not.toHaveBeenCalled();
    p.connect(send, ['compose']);
    expect(send).not.toHaveBeenCalled(); // no FEATURE_PLAN: nothing asked
    p.connect(send, ['plan']);
    expect(send.mock.calls).toEqual([[{ type: 'watch_plan', path: 'C:\\Work\\App' }], [{ type: 'watch_plan', path: 'C:\\Work\\Other' }]]);
    send.mockClear();
    p.sync([proj('App')]);
    expect(send.mock.calls).toEqual([[{ type: 'unwatch_plan', path: 'C:\\Work\\Other' }]]);
    p.take({ type: 'plan', path: 'C:\\Work\\Other', versions: [] });
    expect(p.byProject.value.size).toBe(0);
    p.take({ type: 'plan', path: 'c:\\work\\app', versions: [] });
    expect([...p.byProject.value.keys()]).toEqual(['c:\\work\\app']);
    p.askVersion('c:\\work\\app', 5);
    p.askVersion('c:\\work\\app', 5);
    expect(send.mock.calls.slice(1)).toEqual([[{ type: 'plan_version', path: 'C:\\Work\\App', at: 5 }]]);
  });

  it('a closed link forgets the watches; the next welcome watches again', () => {
    const { p, send } = setup();
    p.sync([proj('App')]);
    p.connect(send, ['plan']);
    p.connect(null, []);
    expect(p.on.value).toBe(false);
    send.mockClear();
    p.connect(send, ['plan']);
    expect(send.mock.calls).toEqual([[{ type: 'watch_plan', path: 'C:\\Work\\App' }]]);
  });
});

describe('the event clock', () => {
  it('moves on a plan, a state turning and an open; not on a state that stays; and arms no timer', () => {
    vi.useFakeTimers();
    const { p, send, states, at } = setup();
    p.sync([proj('App')]);
    p.connect(send, ['plan']);
    at(2000);
    states.value = new Map([[1, v('working')]]);
    expect(p.now.value).toBe(2000);
    expect(p.quiet.value.has(1)).toBe(false);
    at(3000);
    states.value = new Map([[1, v('idle')]]);
    expect([p.now.value, p.quiet.value.get(1)]).toEqual([3000, 3000]);
    at(4000);
    states.value = new Map([[1, v('idle')]]); // a new map, the same state
    expect(p.now.value).toBe(3000);
    at(5000);
    p.take({ type: 'plan', path: 'C:\\Work\\App', versions: [] });
    expect(p.now.value).toBe(5000);
    at(6000);
    p.openMap('c:\\work\\app');
    expect(p.now.value).toBe(6000);
    expect(vi.getTimerCount()).toBe(0);
  });
});
