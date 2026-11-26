// The first-run tour's model (plan Task O1): the stops in order, stop 1 with and without a
// project, a missing target skipped, Back never wrapping, close from anywhere, and `place` never
// covering the stage while a session on screen needs you.
import { describe, expect, it } from 'vitest';
import { STOPS, back, begin, close, next, overlaps, pause, place, position, resume, shown, type Box, type Has, type TourState } from './model';

const all: Has = () => true;
const without = (...ids: string[]): Has => (i) => !ids.includes(STOPS[i].id);
const at = (i: number): TourState => ({ at: i, paused: false, done: false });

/** Walks Next from the start until the tour is over: the stop ids seen. */
function walk(has: Has): string[] {
  const seen: string[] = [];
  for (let s = begin(has); !s.done; s = next(s, has)) seen.push(STOPS[s.at].id);
  return seen;
}

describe('the stops', () => {
  it('are the five, in order, each with its data-tour target', () => {
    expect(STOPS.map((s) => s.id)).toEqual(['projects', 'tabs', 'status', 'agents', 'customize']);
    expect(STOPS.map((s) => s.target)).toEqual(['[data-tour="projects"]', '[data-tour="tabs"]', '[data-tour="status"]', '[data-tour="agents"]', '[data-tour="customize"]']);
    expect(walk(all)).toEqual(['projects', 'tabs', 'status', 'agents', 'customize']);
  });

  it('say what the plan says, word for word', () => {
    const text = Object.fromEntries(STOPS.map((s) => [s.id, s.text]));
    expect(text.projects).toBe('Each folder is a project. Its colour and word say whether it needs you.');
    expect(text.tabs).toBe('Each terminal is a tab. Drag a tab onto the stage to show it in a pane; Alt+1…4 picks a pane.');
    expect(text.agents).toBe('The numbered chips tie each terminal to its card and its agents.');
    expect(text.customize).toBe('Theme, layout and terminal colours are here, and so is this tour.');
  });
});

describe('stop 1', () => {
  it('with a project: the sidebar, and it does not wait', () => {
    expect(shown(STOPS[0], true)).toMatchObject({ target: '[data-tour="projects"]', title: 'Projects', waiting: false });
  });

  it('with no project yet: + and Browse…, "Add your first project", and it waits', () => {
    const s = shown(STOPS[0], false);
    expect(s).toMatchObject({ target: '[data-tour="add"]', title: 'Add your first project', waiting: true });
    expect(s.text).toContain('Browse…');
  });

  it('only stop 1 ever waits', () => {
    for (const stop of STOPS.slice(1)) expect(shown(stop, false).waiting, stop.id).toBe(false);
  });
});

describe('a stop whose target is missing', () => {
  it('is skipped (the rail hidden in Focus)', () => {
    expect(walk(without('agents'))).toEqual(['projects', 'tabs', 'status', 'customize']);
  });

  it('is skipped at the start too, and with none at all the tour is over at once', () => {
    expect(begin(without('projects')).at).toBe(1);
    expect(begin(() => false).done).toBe(true);
  });

  it('is skipped going back', () => {
    expect(back(at(4), without('agents', 'status')).at).toBe(1);
  });

  it('never throws, whatever is missing', () => {
    for (let mask = 0; mask < 32; mask++) {
      const has: Has = (i) => (mask & (1 << i)) !== 0;
      expect(() => walk(has)).not.toThrow();
      expect(walk(has)).toEqual(STOPS.filter((_, i) => has(i)).map((s) => s.id));
    }
  });

  it('is not counted in "n of N"', () => {
    const has = without('agents');
    expect(position(at(4), has)).toEqual({ n: 4, of: 4 });
    expect(position(at(1), all)).toEqual({ n: 2, of: 5 });
  });
});

describe('next, back, close, pause and resume', () => {
  it('Next past the last stop ends the tour (Done)', () => {
    expect(next(at(4), all)).toMatchObject({ done: true });
  });

  it('Back from stop 1 stays on stop 1 (it never wraps to stop 5)', () => {
    expect(back(at(0), all)).toEqual(at(0));
    expect(back(at(2), all).at).toBe(1);
  });

  it('close ends the tour from any stop, paused or not', () => {
    for (let i = 0; i < STOPS.length; i++) {
      expect(close(at(i)).done, `stop ${i + 1}`).toBe(true);
      expect(close(pause(at(i))).done, `stop ${i + 1}, paused`).toBe(true);
    }
  });

  it('an ended tour stays ended', () => {
    const over = close(at(1));
    expect(next(over, all)).toBe(over);
    expect(back(over, all)).toBe(over);
    expect(pause(over).paused).toBe(false);
  });

  it('pause and resume keep the stop', () => {
    expect(pause(at(2))).toEqual({ at: 2, paused: true, done: false });
    expect(resume(pause(at(2)))).toEqual(at(2));
  });
});

// A 1440 x 900 window laid out as DESIGN §3: sidebar 248, top bar 48, header 52, tab row 40, rail 300.
const VIEW = { w: 1440, h: 900 };
const CALLOUT = { w: 288, h: 150 };
const STAGE: Box = { left: 248, top: 140, right: 1124, bottom: 868 };
const TARGETS: Record<string, Box> = {
  projects: { left: 0, top: 48, right: 248, bottom: 868 },
  tabs: { left: 248, top: 100, right: 1124, bottom: 140 },
  status: { left: 900, top: 56, right: 1116, bottom: 92 },
  agents: { left: 1140, top: 48, right: 1440, bottom: 868 },
  customize: { left: 1000, top: 56, right: 1116, bottom: 92 },
};
const boxOf = (p: { x: number; y: number }): Box => ({ left: p.x, top: p.y, right: p.x + CALLOUT.w, bottom: p.y + CALLOUT.h });

describe('place', () => {
  it('puts each callout beside its target, inside the window and off the target', () => {
    for (const stop of STOPS) {
      const p = place(stop, TARGETS[stop.id], CALLOUT, STAGE, VIEW, false);
      if (p === 'pause') throw new Error(`${stop.id} paused with no one needing you`);
      const b = boxOf(p);
      expect(overlaps(b, TARGETS[stop.id]), stop.id).toBe(false);
      expect(b.left >= 8 && b.top >= 8 && b.right <= VIEW.w - 8 && b.bottom <= VIEW.h - 8, stop.id).toBe(true);
    }
  });

  it('never returns a callout over the stage while a session on screen needs you', () => {
    // Every stop, and targets all over the window, at several callout sizes.
    const targets: Box[] = [...Object.values(TARGETS)];
    for (let x = 0; x < 1440; x += 160) for (let y = 0; y < 900; y += 150) targets.push({ left: x, top: y, right: x + 60, bottom: y + 30 });
    let placed = 0;
    for (const stop of STOPS)
      for (const t of targets)
        for (const size of [CALLOUT, { w: 200, h: 80 }, { w: 400, h: 300 }]) {
          const p = place(stop, t, size, STAGE, VIEW, true);
          if (p === 'pause') continue;
          placed++;
          expect(overlaps({ left: p.x, top: p.y, right: p.x + size.w, bottom: p.y + size.h }, STAGE), `${stop.id} at ${JSON.stringify(t)}`).toBe(false);
        }
    expect(placed, 'some callouts still find room outside the stage').toBeGreaterThan(0);
  });

  it('moves a callout off the stage under Needs you when there is room (the tab row: over the rail), else pauses', () => {
    const calm = place(STOPS[1], TARGETS.tabs, CALLOUT, STAGE, VIEW, false);
    expect(calm !== 'pause' && overlaps(boxOf(calm), STAGE), 'with no one waiting it sits over the stage, under the tabs').toBe(true);
    const busy = place(STOPS[1], TARGETS.tabs, CALLOUT, STAGE, VIEW, true);
    expect(busy).not.toBe('pause');
    expect(busy !== 'pause' && busy.side).toBe('right');
    expect(place(STOPS[3], TARGETS.agents, CALLOUT, STAGE, VIEW, true), 'the rail: only the stage is beside it').toBe('pause');
    expect(place(STOPS[0], TARGETS.projects, CALLOUT, STAGE, VIEW, true)).toBe('pause');
  });

  it('points the pointer at the target, inside the callout', () => {
    const p = place(STOPS[4], TARGETS.customize, CALLOUT, STAGE, VIEW, false);
    if (p === 'pause') throw new Error('paused');
    expect(p.side).toBe('below');
    expect(p.x + p.arrow!).toBeCloseTo((TARGETS.customize.left + TARGETS.customize.right) / 2);
    expect(p.arrow).toBeGreaterThanOrEqual(16);
    expect(p.arrow).toBeLessThanOrEqual(CALLOUT.w - 16);
  });

  it('moved aside past its target (Customize under Needs you: over the rail), it has no pointer', () => {
    const p = place(STOPS[4], TARGETS.customize, CALLOUT, STAGE, VIEW, true);
    if (p === 'pause') throw new Error('paused');
    expect(p).toMatchObject({ side: 'below', x: STAGE.right + 10, arrow: null });
  });

  it('keeps a callout inside a small window when no side fits', () => {
    const p = place(STOPS[0], { left: 0, top: 48, right: 56, bottom: 392 }, CALLOUT, null, { w: 300, h: 400 }, false);
    if (p === 'pause') throw new Error('paused');
    expect(p.x).toBeGreaterThanOrEqual(8);
    expect(p.y).toBeGreaterThanOrEqual(8);
  });
});
