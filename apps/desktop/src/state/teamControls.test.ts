// Team controls, pure (the controller plan, M3.2): a running team is its run's live Claude tabs;
// Interrupt reaches only the Working ones chosen, Stop every one chosen; who is named in words.
import { describe, expect, it } from 'vitest';
import type { RunView, StepState } from '../runs';
import type { SessionView } from './status';
import type { SessionFacts } from './store';
import { members, reach, whoWords, type Member } from './teamControls';

const step = (id: string, sessions: number[]): StepState => ({ id, state: 'ready', sessions, to: 'lead', mode: 'ask', effort: 'medium', when: 'now', text: '', compose_id: id });
const run: RunView = { run_id: 'r', project: 'C:\\Work\\App', name: 'Team', goal: '', started_at: 0, steps: [step('lead', [3]), step('team1', [2, 3]), step('team2', [5]), step('team3', [6])] };
const tab = (id: number, chip: number, more: Partial<SessionFacts> = {}): SessionFacts => ({ id, title: `S0${id} · Claude`, program: 'claude', folder: 'C:\\Work\\App', project: 'c:\\work\\app', alive: true, exitCode: null, orphan: false, saveScreen: true, chip, ...more });
const view = (session: number, state: SessionView['state']): [number, SessionView] => [session, { session, project: 'c:\\work\\app', state, word: '', glyph: 'idle', label: '' } as unknown as SessionView];

describe('team controls', () => {
  it("is the run's live Claude tabs, each once, in chip order, with their Working state", () => {
    const sessions = [tab(3, 2), tab(2, 1), tab(4, 3), tab(5, 4, { alive: false }), tab(6, 5, { program: 'shell' })];
    const states = new Map([view(2, 'working'), view(3, 'needsYou')]);
    // 4: not the run's; 5: ended; 6: not a Claude tab; 3: in two steps, once.
    expect(members(run, sessions, states)).toEqual([
      { id: 2, name: 'S02', working: true },
      { id: 3, name: 'S03', working: false },
    ]);
  });

  it('Interrupt reaches the Working ones chosen only; Stop every one chosen', () => {
    const team: Member[] = [
      { id: 2, name: 'S02', working: true },
      { id: 3, name: 'S03', working: false },
      { id: 7, name: 'S07', working: true },
    ];
    const all = new Set([2, 3, 7]);
    expect(reach('interrupt', team, all).map((m) => m.id)).toEqual([2, 7]);
    expect(reach('stop', team, all).map((m) => m.id)).toEqual([2, 3, 7]);
    expect(reach('interrupt', team, new Set([3, 7])).map((m) => m.id)).toEqual([7]);
    expect(reach('stop', team, new Set([3])).map((m) => m.id)).toEqual([3]);
    expect(reach('interrupt', team, new Set([3]))).toEqual([]);
  });

  it('names one, two, or more', () => {
    const m = (n: number): Member => ({ id: n, name: `S0${n}`, working: true });
    expect([whoWords([]), whoWords([m(1)]), whoWords([m(1), m(2)]), whoWords([m(1), m(2), m(3)])]).toEqual(['', 'S01', 'S01 and S02', 'S01, S02 and S03']);
  });
});
