// The Build Map's build and test evidence (the Spy plan, Task 11; the controller plan, MC10): an
// owner tab's own runs, as the repo watcher sends them, beside its task's state. Never "verified",
// never "passed" without a run, stale said.
import { describe, expect, it } from 'vitest';
import type { RepoCheck, RepoState } from '../repo';
import { checkEvidence } from './buildmap-checks';
import { boardView, checkPlan, type Ctx } from './buildmap';
import type { SessionFacts } from './store';
import type { SessionView } from './status';

const check = (over: Partial<RepoCheck>): RepoCheck => ({ state: 'passed', runner: 'cargo test', command: 'cargo test', session_id: 11, at: 1, stale: false, ...over });
const repo = (checks: RepoState['checks']): RepoState => ({ root: 'C:\\Work\\App', dirty: { changed: 0, staged: 0, modified: 0, untracked: 0, conflicted: 0 }, checked_at: 1, ...(checks ? { checks } : {}) });

describe('checkEvidence', () => {
  it("says the owner tab's own build and test runs, with their counts and stale", () => {
    const repos = new Map<string, RepoState | null>([
      ['C:\\Work\\App', repo({ build: check({ runner: 'cargo build', state: 'failed' }), tests: check({ passed: 877, stale: true }) })],
      ['C:\\Work\\App\\src', repo({ build: check({ runner: 'cargo build', state: 'failed' }), tests: check({ passed: 877, stale: true }) })],
      ['C:\\Elsewhere', null],
    ]);
    expect(checkEvidence(repos, 11)).toEqual(['Build failed', 'Tests 877 passed (before the latest changes)']);
  });

  it("leaves out another tab's runs and says nothing when none was seen", () => {
    const repos = new Map<string, RepoState | null>([['C:\\Work\\App', repo({ tests: check({ session_id: 12, state: 'failed', failed: 2 }) })]]);
    expect(checkEvidence(repos, 11)).toEqual([]);
    expect(checkEvidence(repos, 12)).toEqual(['Tests 2 failed']);
    expect(checkEvidence(new Map([['C:\\Work\\App', repo(undefined)]]), 11)).toEqual([]);
  });

  it('says a run that ended with no verdict as finished, never passed', () => {
    const repos = new Map<string, RepoState | null>([
      ['C:\\W', repo({ tests: check({ state: 'finished' }) })],
      ['C:\\V', repo({ build: check({ runner: 'tsc', state: 'running', session_id: 11 }) })],
    ]);
    expect(checkEvidence(repos, 11)).toEqual(['Tests finished', 'Build running']);
  });
});

describe("the board's evidence", () => {
  it("adds the owner's runs beside its own state, never as verified", () => {
    const plan = checkPlan({ phases: [{ id: '1', name: 'One' }], tasks: [{ id: 'a', phase: '1', name: 'A', state: 'done', owner: 'S02', after: [] }] })!;
    const tab = { id: 11, title: 'S02', program: 'claude', folder: 'C:\\Work\\App', project: 'c:\\work\\app', alive: true, exitCode: null, orphan: false, saveScreen: true, chip: 2 } as SessionFacts;
    const view: SessionView = { session: 11, project: '', state: 'idle', word: 'Idle', glyph: 'ring', label: '', activity: false, pulse: false };
    const ctx: Ctx = { sessions: [tab], states: new Map([[11, view]]), quiet: new Map(), commits: [], now: 1, clock: String, checks: (s) => (s === 11 ? ['Tests 3 passed'] : []) };
    const card = boardView(plan, ctx).columns[0].cards[0];
    expect(card.evidence).toEqual(['S02 Idle', 'Tests 3 passed']);
    expect(JSON.stringify(card)).not.toMatch(/verified/i);
    const without = boardView(plan, { ...ctx, checks: undefined }).columns[0].cards[0];
    expect(without.evidence).toEqual(['S02 Idle']);
  });
});
