// The Build Map's timeline, pure (the controller plan, M2.6; MC18): the history checked whole, the
// events of each source (a commit with no time is none), the version at a time at its boundary,
// the evidence of before then, and the strip folded to SLOTS_MAX on real time.
import { describe, expect, it } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/plan_m2_msgs.json';
import { slots } from './timeline';
import { allVersions, checkHistory, checkSince, nearestAt, P_RANK, pastCommits, planEvents, SLOTS_MAX, versionAt, type PEvent } from './planTimeline';

const HIST = fixtures.server.find((e) => e.name === 'plan_history')!.json as unknown as { versions: unknown[]; skipped?: number; more?: boolean };
const clock = (at: number): string => `t${at}`;

describe('checkHistory', () => {
  it('takes the fixture whole, and refuses a history with any version of the wrong kind', () => {
    const h = checkHistory(HIST)!;
    expect(h.versions.map((v) => [v.source, v.done])).toEqual([['git_history', []], ['git_history', ['1.1']], ['seen', ['1.2']]]);
    expect([h.skipped, h.more]).toEqual([1, true]);
    expect(checkHistory({ versions: [{ at: 1, source: 'guessed' }] })).toBeNull();
    expect(checkHistory({ versions: [{ at: -1, source: 'seen' }] })).toBeNull();
    expect(checkHistory({ versions: [{ at: 1, source: 'git_history', done: [1] }] })).toBeNull();
    expect(checkHistory({ versions: [], skipped: -1 })).toBeNull();
    expect(checkHistory({ versions: [] })).toEqual({ versions: [], skipped: 0, more: false });
  });

  it('reads since-when per task, leaving out entries of the wrong kind', () => {
    expect([...checkSince([{ task: '1.1', at: 5 }, { task: 2, at: 5 }, { task: '1.2', at: -1 }, null])]).toEqual([['1.1', 5]]);
    expect(checkSince(undefined).size).toBe(0);
  });
});

describe('planEvents', () => {
  const commits = [
    { task: '1.1', commits: [{ hash: 'a'.repeat(40), subject: 'feat: 1.1', at: 1_795_550_000_000 }, { hash: 'b'.repeat(40), subject: 'old: 1.1' }], more: 0 },
    { task: '1.2', commits: [{ hash: 'a'.repeat(40), subject: 'feat: 1.1', at: 1_795_550_000_000 }], more: 0 },
  ];
  const events = (seen: number[] = [1_795_700_000_000]): PEvent[] =>
    planEvents({ history: checkHistory(HIST), seen, commits, checks: [{ at: 1_795_650_000_000, label: 'Tests 877 passed' }], reviews: [{ at: 1_795_710_000_000, label: 'S02 approved' }], clock });

  it('puts each source on real time: versions, completions, commits (once each, with a time only), checks, reviews', () => {
    expect(events().map((e) => [e.kind, e.at])).toEqual([
      ['version', 1_795_500_000_000],
      ['commit', 1_795_550_000_000],
      ['done', 1_795_600_000_000],
      ['version', 1_795_600_000_000],
      ['check', 1_795_650_000_000],
      ['done', 1_795_700_000_000],
      ['version', 1_795_700_000_000],
      ['review', 1_795_710_000_000],
    ]);
    expect(events()[0].label).toBe('Plan in git t1795500000000');
    expect(events()[1].label).toBe(`Commit aaaaaaa feat: 1.1`);
  });

  it('adds a seen version newer than the history, and not one it holds', () => {
    const e = events([1_795_700_000_000, 1_795_800_000_000]).filter((x) => x.kind === 'version');
    expect(e.map((x) => x.at)).toEqual([1_795_500_000_000, 1_795_600_000_000, 1_795_700_000_000, 1_795_800_000_000]);
  });
});

describe('scrubbing', () => {
  const vs = allVersions(checkHistory(HIST), [1_795_700_000_000, 1_795_800_000_000]);

  it('lists the history and the newer seen versions, the git ones by their commit', () => {
    expect(vs).toEqual([{ at: 1_795_500_000_000, rev: '9e6ccc40afb8c4db6689d563e9679e47f21c10cf' }, { at: 1_795_600_000_000, rev: '1d669fd497f639b9a0711eb105ca26fcd7279046' }, { at: 1_795_700_000_000 }, { at: 1_795_800_000_000 }]);
  });

  it('shows the version at or before the time: exactly at it, and the one before 1 ms earlier; none before the first', () => {
    expect(versionAt(vs, 1_795_600_000_000)?.at).toBe(1_795_600_000_000);
    expect(versionAt(vs, 1_795_600_000_000 - 1)?.at).toBe(1_795_500_000_000);
    expect(versionAt(vs, 1_795_500_000_000 - 1)).toBeNull();
    expect(versionAt(vs, Number.MAX_SAFE_INTEGER)?.at).toBe(1_795_800_000_000);
  });

  it('keeps the commits made by then: one at the time is kept, one 1 ms later is not, one with no time never', () => {
    const c = [{ task: '1', commits: [{ hash: 'a', subject: 's', at: 10 }, { hash: 'b', subject: 's', at: 11 }, { hash: 'c', subject: 's' }], more: 3 }];
    expect(pastCommits(c, 10)).toEqual([{ task: '1', commits: [{ hash: 'a', subject: 's', at: 10 }], more: 0 }]);
    expect(pastCommits(c, 9)).toEqual([]);
  });

  it('picks the event nearest a time', () => {
    const e: PEvent[] = [{ at: 0, kind: 'version', label: '' }, { at: 10, kind: 'done', label: '' }, { at: 30, kind: 'commit', label: '' }];
    expect([nearestAt(e, 4), nearestAt(e, 6), nearestAt(e, 100), nearestAt([], 5)]).toEqual([0, 1, 2, -1]);
  });
});

describe('the strip', () => {
  it('folds any number of events into SLOTS_MAX slots at most, the most telling glyph kept', () => {
    const many: PEvent[] = Array.from({ length: 2000 }, (_, i) => ({ at: i * 1000, kind: i % 2 ? 'commit' : 'done', label: '' }));
    const s = slots(many, SLOTS_MAX, P_RANK);
    expect(s.length).toBe(SLOTS_MAX);
    expect(s.every((x) => x.kind === 'done')).toBe(true);
    expect(s.reduce((n, x) => n + x.n, 0)).toBe(2000);
  });
});
