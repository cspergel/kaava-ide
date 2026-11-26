// The Windows notification's rules (the review cards plan, Task 9; Part B §B3), on a real store and
// status model with the notification call mocked (no toast is ever shown by a test): only while the
// window isn't focused, only for Done and Needs you, Minimal words, one per project per 2 minutes
// and 30 an hour, states already there at the start raise nothing, and nothing after the stop.
import { effect } from '@preact/signals';
import { afterEach, describe, expect, it } from 'vitest';
import { minimal, PER_HOUR, PROJECT_GAP_MS, startNotify, type OsNote } from './osNotify';
import { waiting, working, world, type World } from './testing/status-world';

let stops: (() => void)[] = [];
afterEach(() => {
  for (const s of stops) s();
  stops = [];
});

function setup(projects: Record<string, number[]> = { App: [1, 2], Other: [3] }): { w: World; shown: OsNote[]; clock: { now: number; focused: boolean } } {
  const w = world(projects);
  const shown: OsNote[] = [];
  const clock = { now: 1_000_000, focused: false };
  stops.push(startNotify({ status: w.store.status, sessions: w.store.sessions, projects: w.store.projects, focused: () => clock.focused, now: () => clock.now, show: (n) => shown.push(n), effect }));
  return { w, shown, clock };
}

const done = (session: number) => ({ type: 'exited' as const, session, code: 0 });

describe('the Windows notification', () => {
  it('says Done and Needs you in Minimal words, for the tab a click opens, only while the window is not focused', () => {
    const { w, shown, clock } = setup();
    w.feed(working(2));
    expect(shown).toEqual([]); // Working raises nothing
    w.feed(waiting(2));
    expect(shown).toEqual([{ title: 'Kaava', body: 'App · S02 needs you', session_id: 2 }]);
    clock.focused = true;
    w.feed(waiting(3));
    expect(shown).toHaveLength(1); // focused: the toast in the window says it
    clock.focused = false;
    w.feed(working(3));
    w.feed(done(3));
    expect(shown.at(-1)).toEqual({ title: 'Kaava', body: 'Other · S01 Done', session_id: 3 });
    expect(JSON.stringify(shown)).not.toMatch(/Fixing the build|Claude|C:\\/); // no title, no path
  });

  it('raises nothing for the states already there when it starts, and nothing once stopped', () => {
    const w = world({ App: [1] });
    w.feed(waiting(1));
    const shown: OsNote[] = [];
    let t = 0;
    const stop = startNotify({ status: w.store.status, sessions: w.store.sessions, projects: w.store.projects, focused: () => false, now: () => t, show: (n) => shown.push(n), effect });
    expect(shown).toEqual([]);
    w.feed(working(1));
    w.feed(waiting(1));
    expect(shown).toHaveLength(1);
    stop();
    t += PROJECT_GAP_MS; // past the gap: only the stop holds it back
    w.feed(working(1));
    w.feed(waiting(1));
    expect(shown).toHaveLength(1);
  });

  it('shows one per project per 2 minutes (the boundary included), each project its own', () => {
    const { w, shown, clock } = setup();
    w.feed(waiting(1));
    clock.now += PROJECT_GAP_MS - 1;
    w.feed(waiting(2));
    expect(shown.map((n) => n.session_id)).toEqual([1]); // 1 ms short: dropped
    w.feed(waiting(3));
    expect(shown.map((n) => n.session_id)).toEqual([1, 3]); // another project
    clock.now += 1;
    w.feed(working(1));
    w.feed(waiting(1));
    expect(shown.map((n) => n.session_id)).toEqual([1, 3, 1]); // 2 minutes on
  });

  it('shows at most 30 an hour, and more once the hour has passed', () => {
    const ids = Array.from({ length: PER_HOUR + 2 }, (_, i) => i + 1);
    const { w, shown, clock } = setup(Object.fromEntries(ids.map((id) => [`P${id}`, [id]])));
    for (const id of ids) {
      w.feed(waiting(id));
      clock.now += 1000;
    }
    expect(shown).toHaveLength(PER_HOUR);
    clock.now = 1_000_000 + 60 * 60_000; // the first one an hour old
    w.feed(working(PER_HOUR + 2));
    w.feed(waiting(PER_HOUR + 2));
    expect(shown).toHaveLength(PER_HOUR + 1);
  });

  it('words', () => {
    expect(minimal('DippMe', 2, 'done')).toEqual({ title: 'Kaava', body: 'DippMe · S02 Done' });
    expect(minimal('DippMe', 12, 'needsYou')).toEqual({ title: 'Kaava', body: 'DippMe · S12 needs you' });
  });
});
