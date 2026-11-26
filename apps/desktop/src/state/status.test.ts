// The status model (status.ts): session states and project alerts, by DESIGN.md §7 and §7a.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { DELAY_ARRIVAL_GAP, DELAY_TOAST_COLLAPSE } from '../design/tokens';
import { CLAUDE, type AgentAdapter } from './agents';
import { StatusModel, countsLine, publishThrottled, spinnerOnly, type Phase, type ProjectRowView, type StatusEvent } from './status';

/**
 * A stand-in agent for the tests: Claude sessions, whose signals carry the phase as their marker.
 * (The real Claude adapter's rules come from the research of Task 3; until then it classifies
 * nothing, which the last tests check.)
 */
const TEST_AGENT: AgentAdapter = {
  id: 'test',
  detect: (s) => s.program === 'claude',
  classify: (sig) => (sig.marker === 'working' || sig.marker === 'waiting' || sig.marker === 'idle' ? sig.marker : 'unknown'),
};

const NAMES: Record<string, string> = { a: 'Alpha', b: 'Beta', c: 'Gamma' };
const name = (p: string): string => NAMES[p] ?? p;

/** An event as a test writes it: its time is optional (each event of `Run.do` defaults to the next tick). */
type Input<E = StatusEvent> = E extends unknown ? Omit<E, 'at'> & { at?: number } : never;

/** A model fed `events` (each stamped with a clock that ticks 1 s per event), window focused. */
class Run {
  constructor(readonly m = new StatusModel([TEST_AGENT])) {}
  now = 1_000;
  /** Each event gets the next clock tick unless it says otherwise. */
  do(...events: Input[]): this {
    for (const e of events) {
      this.now = e.at ?? this.now + 1_000;
      this.m.apply({ ...e, at: this.now } as StatusEvent);
    }
    return this;
  }
  spawn(session: number, project: string, program = 'claude'): this {
    return this.do({ type: 'spawned', session, project, program });
  }
  phase(session: number, phase: Phase): this {
    return this.do({ type: 'signals', session, signals: { marker: phase } });
  }
  view() {
    return this.m.publish(name);
  }
  row(project: string): ProjectRowView {
    const r = this.view().rows.find((x) => x.project === project);
    if (!r) throw new Error(`no row ${project}`);
    return r;
  }
}

/**
 * Two projects: `a` (current, its session 1 shown) and `b` (in the background, sessions 2 and 3).
 * Every session is a Claude session that has reported signals (idle).
 */
function twoProjects(): Run {
  return new Run()
    .spawn(1, 'a')
    .spawn(2, 'b')
    .spawn(3, 'b')
    .phase(1, 'idle')
    .phase(2, 'idle')
    .phase(3, 'idle')
    .do({ type: 'shown', session: 1 });
}

afterEach(() => {
  vi.useRealTimers();
});

describe('session states', () => {
  it('follow the signals: starting, working, needs you, idle', () => {
    const r = new Run().spawn(1, 'a').do({ type: 'shown', session: 1 });
    expect(r.view().sessions.get(1)?.state).toBe('starting');
    r.phase(1, 'working');
    expect(r.view().sessions.get(1)?.state).toBe('working');
    r.phase(1, 'waiting');
    expect(r.view().sessions.get(1)?.state).toBe('needsYou');
    r.phase(1, 'working').phase(1, 'idle');
    // On screen when the turn ended: idle, not an unseen Done.
    expect(r.view().sessions.get(1)?.state).toBe('idle');
  });

  it('a turn that ends while the session is not on screen is Done; an exit is Done (0) or Failed (else)', () => {
    const r = twoProjects().phase(2, 'working').phase(2, 'idle');
    expect(r.view().sessions.get(2)?.state).toBe('done');
    r.do({ type: 'exited', session: 3, code: 0 });
    expect(r.view().sessions.get(3)?.state).toBe('done');
    const f = twoProjects().do({ type: 'exited', session: 3, code: 1 });
    expect(f.view().sessions.get(3)).toMatchObject({ state: 'failed', exitCode: 1 });
    const n = twoProjects().do({ type: 'exited', session: 3, code: null });
    expect(n.view().sessions.get(3)?.state).toBe('failed');
  });

  it('each state has its word, a glyph of its own shape, and an accessible name with the word', () => {
    const r = twoProjects()
      .spawn(4, 'b')
      .spawn(5, 'b')
      .phase(2, 'working')
      .phase(3, 'waiting')
      .do({ type: 'exited', session: 5, code: 2 })
      .spawn(6, 'b')
      .do({ type: 'exited', session: 6, code: 0 })
      .spawn(7, 'b')
      .do({ type: 'killedByUser', session: 7 });
    const s = r.view().sessions;
    const want: Array<[number, string, string]> = [
      [1, 'idle', 'Idle'],
      [2, 'working', 'Working'],
      [3, 'needsYou', 'Needs you'],
      [4, 'starting', 'Starting'],
      [5, 'failed', 'Failed'],
      [6, 'done', 'Done'],
      [7, 'ended', 'Ended'],
    ];
    for (const [id, state, word] of want) {
      expect(s.get(id), `session ${id}`).toMatchObject({ state, word });
      expect(s.get(id)?.label).toContain(word);
    }
    // The glyph differs in shape between the alert states (colour is never the only cue).
    const glyphs = ['working', 'needsYou', 'failed', 'done', 'idle'].map((st) => [...s.values()].find((v) => v.state === st)?.glyph);
    expect(new Set(glyphs).size).toBe(5);
  });
});

describe('project rows: precedence and counts', () => {
  // [events on project b, the row's state, badge, counts line]
  const cases: Array<[string, (r: Run) => Run, string, string | null, string]> = [
    ['nothing', (r) => r, 'idle', null, 'Idle'],
    ['working', (r) => r.phase(2, 'working'), 'working', null, '1 working'],
    ['done', (r) => r.phase(2, 'working').phase(2, 'idle'), 'done', '✓ Done', '1 done'],
    ['failed', (r) => r.do({ type: 'exited', session: 2, code: 1 }), 'failed', 'Failed', '1 failed'],
    ['needs you', (r) => r.phase(2, 'waiting'), 'needsYou', 'Needs you', '1 needs you'],
    ['needs you over failed', (r) => r.do({ type: 'exited', session: 3, code: 1 }).phase(2, 'waiting'), 'needsYou', 'Needs you', '1 needs you · 1 failed'],
    ['failed over done', (r) => r.do({ type: 'exited', session: 3, code: 0 }).do({ type: 'exited', session: 2, code: 1 }), 'failed', 'Failed', '1 failed · 1 done'],
    ['done over working', (r) => r.phase(2, 'working').do({ type: 'exited', session: 3, code: 0 }), 'done', '✓ Done', '1 done · 1 working'],
    ['two need you', (r) => r.phase(2, 'waiting').phase(3, 'waiting'), 'needsYou', 'Needs you', '2 need you'],
  ];
  for (const [what, act, state, badge, counts] of cases) {
    it(`${what}: ${state}, "${counts}"`, () => {
      const row = act(twoProjects()).row('b');
      expect({ state: row.state, badge: row.badge, counts: row.counts }).toEqual({ state, badge, counts });
    });
  }

  it('the counts line lists every non-zero count in precedence order', () => {
    expect(countsLine({ needsYou: 2, failed: 0, done: 1, working: 0 })).toBe('2 need you · 1 done');
    expect(countsLine({ needsYou: 0, failed: 1, done: 0, working: 1 })).toBe('1 failed · 1 working');
    expect(countsLine({ needsYou: 1, failed: 3, done: 2, working: 11 })).toBe('1 needs you · 3 failed · 2 done · 11 working');
    expect(countsLine({ needsYou: 0, failed: 0, done: 0, working: 0 })).toBe('');
  });

  it('the accessible name has the name, every count and "new" while something is unseen', () => {
    const r = twoProjects().phase(2, 'waiting').do({ type: 'exited', session: 3, code: 0 });
    expect(r.row('b').label).toBe('Beta: 1 needs you, 1 done, new');
    r.do({ type: 'visited', project: 'b' });
    expect(r.row('b').label).toBe('Beta: 1 needs you');
    expect(twoProjects().row('b').label).toBe('Beta: idle');
  });
});

describe('acknowledgement (DESIGN §7a)', () => {
  it('visiting a project acknowledges its Done and Failed and unlights its Needs you, whose badge stays', () => {
    const r = twoProjects().phase(2, 'waiting').do({ type: 'exited', session: 3, code: 1 });
    expect(r.row('b')).toMatchObject({ state: 'needsYou', lit: true, badge: 'Needs you' });
    r.do({ type: 'visited', project: 'b' });
    const row = r.row('b');
    expect(row).toMatchObject({ state: 'needsYou', lit: false, badge: 'Needs you', counts: '1 needs you' });
    // The sessions keep their state: only the alert went.
    expect(r.view().sessions.get(3)?.state).toBe('failed');
    expect(r.view().queue.failed).toEqual([]);
    expect(r.view().queue.needsYou.map((i) => i.session)).toEqual([2]);
  });

  it('the Needs you badge stays until the agent is answered: its signals leave waiting', () => {
    const r = twoProjects().phase(2, 'waiting').do({ type: 'visited', project: 'b' }, { type: 'visited', project: 'a' });
    expect(r.row('b').badge).toBe('Needs you');
    r.phase(2, 'working');
    expect(r.row('b')).toMatchObject({ state: 'working', badge: null });
  });

  it('… or the user sends it input', () => {
    const r = twoProjects().phase(2, 'waiting').do({ type: 'shown', session: 2 }, { type: 'inputSent', session: 2 });
    expect(r.row('b').badge).toBe(null);
    expect(r.view().bell).toBe(0);
  });

  it('opening the session from the queue unlights it and makes its project current', () => {
    const r = twoProjects().phase(2, 'waiting');
    r.do({ type: 'shown', session: 2 });
    expect(r.row('b')).toMatchObject({ lit: false, badge: 'Needs you' });
    expect(r.view().current).toBe('b');
  });

  it('a new request after a seen one lights the row and pulses again', () => {
    const r = twoProjects().phase(2, 'waiting').do({ type: 'visited', project: 'b' }, { type: 'visited', project: 'a' }).phase(2, 'working');
    r.view();
    r.phase(2, 'waiting');
    expect(r.row('b')).toMatchObject({ lit: true, arrival: 'pulse' });
  });

  it('Mark all seen acknowledges every Done and Failed and unlights every row, never clearing Needs you', () => {
    const r = twoProjects().phase(2, 'waiting').do({ type: 'exited', session: 3, code: 1 }).spawn(4, 'c').phase(4, 'working').phase(4, 'idle');
    r.do({ type: 'markAllSeen' });
    const v = r.view();
    expect(v.queue.failed).toEqual([]);
    expect(v.queue.finished).toEqual([]);
    expect(v.queue.needsYou.map((i) => i.session)).toEqual([2]);
    expect(v.rows.map((x) => [x.project, x.state, x.lit, x.badge])).toEqual([
      ['a', 'idle', false, null],
      ['b', 'needsYou', false, 'Needs you'],
      ['c', 'idle', false, null],
    ]);
    expect(v.bell).toBe(1);
  });
});

describe('events where you are', () => {
  it('an event for the session on screen lights nothing and raises no toast: it pulses that tab', () => {
    const r = twoProjects();
    r.view();
    r.phase(1, 'working').phase(1, 'waiting');
    const v = r.view();
    expect(v.toast).toBeNull();
    expect(v.rows.find((x) => x.project === 'a')).toMatchObject({ lit: false, arrival: null, badge: 'Needs you' });
    expect(v.sessions.get(1)).toMatchObject({ state: 'needsYou', pulse: true });
    const done = twoProjects().phase(1, 'working').phase(1, 'idle');
    expect(done.view().toast).toBeNull();
    expect(done.row('a')).toMatchObject({ state: 'idle', lit: false });
    // Its exit, too: the tab shows it, nothing else does.
    for (const code of [0, 1]) {
      const ex = twoProjects();
      ex.view();
      ex.do({ type: 'exited', session: 1, code });
      const w = ex.view();
      expect(w.toast, `exit ${code}`).toBeNull();
      expect(w.rows.find((x) => x.project === 'a'), `exit ${code}`).toMatchObject({ state: 'idle', lit: false, arrival: null });
      expect(w.sessions.get(1), `exit ${code}`).toMatchObject({ state: code === 0 ? 'done' : 'failed', pulse: true });
    }
  });

  it('an event in the current project for a session not on screen lights nothing but raises a toast', () => {
    const r = twoProjects().spawn(4, 'a').phase(4, 'working').phase(4, 'idle');
    const v = r.view();
    expect(v.rows.find((x) => x.project === 'a')).toMatchObject({ lit: false, state: 'idle' });
    expect(v.toast?.item).toMatchObject({ session: 4, kind: 'done' });
    expect(v.sessions.get(4)?.pulse).toBe(true);
  });

  it('with the window unfocused nothing is on screen: the shown session alerts as any other', () => {
    const r = twoProjects().do({ type: 'windowFocus', focused: false }).phase(1, 'working').phase(1, 'idle');
    const v = r.view();
    expect(v.toast?.item).toMatchObject({ session: 1, kind: 'done' });
    expect(v.rows.find((x) => x.project === 'a')).toMatchObject({ state: 'done', lit: true });
  });
});

describe('merging, closing, supervisor gone', () => {
  it('a repeated waiting signal while already Needs you is one item, one toast, one arrival', () => {
    const r = twoProjects().phase(2, 'waiting');
    expect(r.row('b').arrival).toBe('pulse');
    r.phase(2, 'waiting');
    const v = r.view();
    expect(v.queue.needsYou).toHaveLength(1);
    expect(v.toast?.more).toBe(0);
    expect(v.rows.find((x) => x.project === 'b')?.arrival).toBeNull();
    expect(v.bell).toBe(1);
  });

  it('a session the user closed raises nothing, not even when its exit follows', () => {
    const r = twoProjects().phase(2, 'waiting').do({ type: 'killedByUser', session: 2 }, { type: 'exited', session: 2, code: 1 });
    const v = r.view();
    expect(v.sessions.get(2)?.state).toBe('ended');
    expect(v.toast).toBeNull();
    expect(v.queue).toEqual({ needsYou: [], failed: [], finished: [], working: [] });
    expect(v.rows.find((x) => x.project === 'b')).toMatchObject({ state: 'idle', lit: false, badge: null });
  });

  it('a removed session is forgotten, its alerts with it', () => {
    const r = twoProjects().do({ type: 'exited', session: 2, code: 1 }, { type: 'removed', session: 2 });
    expect(r.view().sessions.has(2)).toBe(false);
    expect(r.row('b').state).toBe('idle');
  });

  it('a supervisor that went away fails its live sessions with the reason, not the ended or exited ones', () => {
    const r = twoProjects().do({ type: 'exited', session: 3, code: 0 }).spawn(4, 'c').do({ type: 'killedByUser', session: 4 }, { type: 'supervisorGone' });
    const s = r.view().sessions;
    expect(s.get(1)).toMatchObject({ state: 'failed', reason: 'the supervisor stopped' });
    expect(s.get(2)).toMatchObject({ state: 'failed', reason: 'the supervisor stopped' });
    expect(s.get(3)?.state).toBe('done');
    expect(s.get(4)?.state).toBe('ended');
    expect(r.row('b')).toMatchObject({ state: 'failed', counts: '1 failed · 1 done' });
  });
});

describe('toasts', () => {
  it('one at a time with a count of the rest; Needs you first', () => {
    const r = twoProjects().do({ type: 'exited', session: 3, code: 0 }).phase(2, 'waiting');
    const t = r.view().toast;
    expect(t?.item).toMatchObject({ session: 2, kind: 'needsYou', project: 'b' });
    expect(t?.more).toBe(1);
  });

  it('Done and Failed fold after DELAY_TOAST_COLLAPSE; Needs you stays until handled', () => {
    const r = twoProjects().do({ type: 'exited', session: 3, code: 1 });
    const t = r.view().toast;
    expect(t).toMatchObject({ item: { kind: 'failed' }, until: r.now + DELAY_TOAST_COLLAPSE });
    r.do({ type: 'toastTimeout', at: r.now + DELAY_TOAST_COLLAPSE - 1 });
    expect(r.view().toast?.item.kind).toBe('failed');
    r.do({ type: 'toastTimeout', at: r.now + 1 });
    expect(r.view().toast).toBeNull();
    // Folded, not lost: still in the queue, still on the row.
    expect(r.view().queue.failed.map((i) => i.session)).toEqual([3]);

    const n = twoProjects().phase(2, 'waiting');
    expect(n.view().toast).toMatchObject({ item: { kind: 'needsYou' }, until: null });
    n.do({ type: 'toastTimeout', at: n.now + 60_000 });
    expect(n.view().toast?.item.kind).toBe('needsYou');
    n.do({ type: 'shown', session: 2 }, { type: 'inputSent', session: 2 });
    expect(n.view().toast).toBeNull();
  });

  it('Later takes the toast away and keeps the item in the queue', () => {
    const r = twoProjects().phase(2, 'waiting').do({ type: 'toastLater', session: 2 });
    expect(r.view().toast).toBeNull();
    expect(r.view().queue.needsYou.map((i) => i.session)).toEqual([2]);
  });
});

describe('without signals (an older supervisor, or a shell)', () => {
  it('activity keeps the dot and nothing is called Working or Needs you; exits are Done or Failed', () => {
    const r = new Run().spawn(1, 'a', 'shell').spawn(2, 'b', 'shell').spawn(3, 'b', 'shell').do({ type: 'shown', session: 1 });
    r.do({ type: 'activity', session: 2 }, { type: 'activity', session: 3 }, { type: 'activity', session: 2 });
    let v = r.view();
    expect(v.sessions.get(2)).toMatchObject({ state: 'idle', activity: true });
    expect(v.rows.find((x) => x.project === 'b')).toMatchObject({ state: 'idle', counts: 'Idle' });
    expect(v.pill).toBe('');
    r.do({ type: 'exited', session: 2, code: 0 }, { type: 'exited', session: 3, code: 5 });
    v = r.view();
    expect(v.rows.find((x) => x.project === 'b')).toMatchObject({ state: 'failed', counts: '1 failed · 1 done' });
  });

  it('showing a session clears its dot', () => {
    const r = new Run().spawn(1, 'a', 'shell').spawn(2, 'a', 'shell').do({ type: 'shown', session: 1 }, { type: 'activity', session: 2 }, { type: 'shown', session: 2 });
    expect(r.view().sessions.get(2)?.activity).toBe(false);
  });

  it('activity on the session on screen sets no dot', () => {
    const r = new Run().spawn(1, 'a', 'shell').do({ type: 'shown', session: 1 }, { type: 'activity', session: 1 });
    expect(r.view().sessions.get(1)?.activity).toBe(false);
  });
});

describe('agents: only an adapter that knows the program classifies its signals', () => {
  const everySignal = [
    { marker: 'waiting' }, { bell: true }, { title: 'Needs you' }, { progress: { state: 4, value: 0 } }, { marker: 'working' }, { marker: 'idle' },
    { title: '◐ Fixing the build' }, { title: '✳ Fixing the build', cursorHidden: true },
  ];

  it('a program no adapter knows (another CLI, a shell) is never Needs you nor Working, whatever it signals', () => {
    for (const program of ['codex', 'gemini', 'shell', '']) {
      const r = new Run().spawn(1, 'a', 'shell').do({ type: 'shown', session: 1 }).spawn(2, 'b', program);
      for (const signals of everySignal) r.do({ type: 'signals', session: 2, signals }, { type: 'activity', session: 2 });
      const v = r.view();
      expect(v.sessions.get(2)?.state, program).toBe('idle');
      expect(v.bell, program).toBe(0);
      expect(v.queue.needsYou, program).toEqual([]);
      expect(v.rows.find((x) => x.project === 'b')?.state, program).toBe('idle');
      // Its title is still shown, and its exit still counts.
      r.do({ type: 'exited', session: 2, code: 0 });
      expect(r.view().sessions.get(2)?.state, program).toBe('done');
    }
  });

  it("the Claude adapter: a spinner title is working, else a hidden cursor needs you, else idle (docs/research/2026-11-24-claude-terminal-signals.md)", () => {
    expect(CLAUDE.detect({ program: 'claude' })).toBe(true);
    expect(CLAUDE.detect({ program: 'shell' })).toBe(false);
    const cases: Array<[object, string]> = [
      [{ title: '◐ Basic arithmetic question' }, 'working'],
      [{ title: '◑ Basic arithmetic question', cursorHidden: true }, 'working'],
      [{ title: '✳ Basic arithmetic question' }, 'idle'],
      [{ title: '✳ Basic arithmetic question', cursorHidden: false }, 'idle'],
      [{ title: '✳ Basic arithmetic question', cursorHidden: true }, 'waiting'],
      [{ title: 'claude', cursorHidden: true }, 'waiting'], // the folder-trust dialog at launch
      [{ title: 'claude' }, 'idle'],
      [{ title: 'Claude Code' }, 'idle'],
      [{ title: '' }, 'idle'], // the title Claude Code clears on exit
      [{ cursorHidden: true }, 'waiting'],
      [{}, 'unknown'],
      // No standard sequence says anything about Claude Code: a bell, progress or a marker alone is no state.
      [{ bell: true }, 'unknown'],
      [{ progress: { state: 3, value: 0 } }, 'unknown'],
      [{ marker: 'waiting' }, 'unknown'],
    ];
    for (const [signals, want] of cases) expect(CLAUDE.classify(signals), JSON.stringify(signals)).toBe(want);
  });

  it('a Claude session through the research recording: working, needs you on a permission, answered, done', () => {
    const r = new Run(new StatusModel()).spawn(1, 'a', 'shell').do({ type: 'shown', session: 1 }).spawn(2, 'b');
    const sig = (signals: object): Run => r.do({ type: 'signals', session: 2, signals });
    sig({ title: 'claude', cursorHidden: false });
    expect(r.view().sessions.get(2)?.state).toBe('idle');
    sig({ title: '◐ Write hello.txt' });
    expect(r.view().sessions.get(2)?.state).toBe('working');
    // The title flips to ✳ and the cursor stays hidden: a permission prompt (signals carry what changed).
    sig({ title: '✳ Write hello.txt' });
    sig({ cursorHidden: true });
    let v = r.view();
    expect(v.sessions.get(2)?.state).toBe('needsYou');
    expect(v.bell).toBe(1);
    sig({ cursorHidden: false });
    sig({ title: '◑ Write hello.txt' });
    expect(r.view().bell).toBe(0);
    sig({ title: '✳ Write hello.txt' });
    v = r.view();
    expect(v.sessions.get(2)?.state).toBe('done');
    expect(v.rows.find((x) => x.project === 'b')).toMatchObject({ state: 'done', lit: true });
    // The other order: the cursor settles hidden first, then the title flips. The title alone would
    // read as idle; with the cursor it is held, it is a wait.
    sig({ title: '◐ Run the tests' });
    sig({ cursorHidden: true });
    expect(r.view().sessions.get(2)?.state).toBe('working');
    sig({ title: '✳ Run the tests' });
    expect(r.view().sessions.get(2)?.state).toBe('needsYou');
  });

  it('the model asks the adapter that detects the session, not the others', () => {
    const asked: string[] = [];
    const agent = (id: string, program: string): AgentAdapter => ({
      id,
      detect: (s) => s.program === program,
      classify: () => {
        asked.push(id);
        return 'working';
      },
    });
    const r = new Run(new StatusModel([agent('x', 'x-cli'), agent('y', 'y-cli')])).spawn(1, 'a', 'y-cli');
    r.do({ type: 'signals', session: 1, signals: { title: 't' } });
    expect(asked).toEqual(['y']);
    expect(r.view().sessions.get(1)?.state).toBe('working');
  });
});

describe('the pill, the bell and the queue', () => {
  it('the pill counts across projects in precedence order, and is empty at all zero', () => {
    const r = twoProjects().spawn(4, 'c').phase(2, 'waiting').do({ type: 'exited', session: 3, code: 1 }).phase(4, 'working');
    expect(r.view().pill).toBe('1 needs you · 1 failed · 1 working');
    expect(twoProjects().view().pill).toBe('');
  });

  it('the bell counts Needs you only', () => {
    const r = twoProjects().phase(2, 'waiting').do({ type: 'exited', session: 3, code: 0 });
    expect(r.view().bell).toBe(1);
  });

  it('the queue: Needs you newest first, Failed, Finished while away, and Working', () => {
    const r = twoProjects().spawn(4, 'c').spawn(5, 'c').phase(2, 'waiting').phase(4, 'waiting').do({ type: 'exited', session: 3, code: 0 }).phase(5, 'working');
    const q = r.view().queue;
    expect(q.needsYou.map((i) => i.session)).toEqual([4, 2]);
    expect(q.finished.map((i) => i.session)).toEqual([3]);
    expect(q.working.map((i) => i.session)).toEqual([5]);
    expect(q.needsYou[0]).toMatchObject({ project: 'c', kind: 'needsYou' });
  });
});

describe('arrival', () => {
  it('is set only by the event that caused it, and cleared by the next publish', () => {
    const r = twoProjects();
    r.view();
    r.phase(2, 'waiting');
    expect(r.view().rows.find((x) => x.project === 'b')?.arrival).toBe('pulse');
    expect(r.view().rows.find((x) => x.project === 'b')?.arrival).toBeNull();
    // (Past the arrival gap: one motion per project per DELAY_ARRIVAL_GAP, tested below.)
    r.do({ type: 'exited', session: 3, code: 0, at: r.now + DELAY_ARRIVAL_GAP });
    expect(r.row('b').arrival).toBe('highlight');
    // An event that raises nothing new (a title) sets no arrival.
    r.do({ type: 'signals', session: 3, signals: { title: 'x' } });
    expect(r.row('b').arrival).toBeNull();
  });

  it('comes at most once per project per DELAY_ARRIVAL_GAP: a storm of state changes moves a row once, then it stays steady', () => {
    const r = twoProjects();
    r.view();
    r.do({ type: 'signals', session: 2, signals: { marker: 'waiting' }, at: 10_000 });
    expect(r.row('b').arrival).toBe('pulse');
    // Session 3 finishes and session 2 asks again within the gap: no motion, though both are new.
    r.do({ type: 'signals', session: 3, signals: { marker: 'working' }, at: 10_100 });
    r.do({ type: 'signals', session: 3, signals: { marker: 'idle' }, at: 10_200 });
    expect(r.view().rows.find((x) => x.project === 'b')).toMatchObject({ state: 'needsYou', arrival: null });
    r.do({ type: 'signals', session: 2, signals: { marker: 'working' }, at: 10_300 });
    r.do({ type: 'signals', session: 2, signals: { marker: 'waiting' }, at: 10_000 + DELAY_ARRIVAL_GAP - 1 });
    expect(r.row('b').arrival, 'one millisecond short of the gap').toBeNull();
    r.do({ type: 'signals', session: 2, signals: { marker: 'working' }, at: 13_100 });
    r.do({ type: 'signals', session: 2, signals: { marker: 'waiting' }, at: 10_000 + DELAY_ARRIVAL_GAP });
    expect(r.row('b').arrival, 'at exactly the gap').toBe('pulse');
    // Another project is not held back by this one's.
    const two = twoProjects().spawn(4, 'c');
    two.do({ type: 'signals', session: 2, signals: { marker: 'waiting' }, at: 20_000 });
    two.do({ type: 'signals', session: 4, signals: { marker: 'waiting' }, at: 20_001 });
    const rows = two.view().rows;
    expect([rows.find((x) => x.project === 'b')?.arrival, rows.find((x) => x.project === 'c')?.arrival]).toEqual(['pulse', 'pulse']);
  });

  it("the current project's tab pulse comes at most once per DELAY_ARRIVAL_GAP too", () => {
    const r = twoProjects().spawn(5, 'a');
    r.view();
    r.do({ type: 'signals', session: 5, signals: { marker: 'waiting' }, at: 50_000 });
    expect(r.view().sessions.get(5)?.pulse).toBe(true);
    r.do({ type: 'signals', session: 5, signals: { marker: 'working' }, at: 50_100 });
    r.do({ type: 'signals', session: 5, signals: { marker: 'idle' }, at: 50_200 });
    r.do({ type: 'signals', session: 1, signals: { marker: 'waiting' }, at: 50_300 });
    const v = r.view();
    expect([v.sessions.get(5)?.pulse, v.sessions.get(1)?.pulse]).toEqual([false, false]);
    r.do({ type: 'signals', session: 1, signals: { marker: 'working' }, at: 51_000 });
    r.do({ type: 'signals', session: 1, signals: { marker: 'waiting' }, at: 50_000 + DELAY_ARRIVAL_GAP });
    expect(r.view().sessions.get(1)?.pulse).toBe(true);
  });

  it('the tab pulse is cleared by the next publish too', () => {
    const r = twoProjects().phase(1, 'working').phase(1, 'waiting');
    expect(r.view().sessions.get(1)?.pulse).toBe(true);
    expect(r.view().sessions.get(1)?.pulse).toBe(false);
  });
});

describe('publishThrottled', () => {
  it('publishes at once, then at most once per 250 ms, and leaves no timer once quiet', () => {
    vi.useFakeTimers();
    const fn = vi.fn();
    const publish = publishThrottled(fn, 250);
    publish();
    expect(fn).toHaveBeenCalledTimes(1);
    for (let i = 0; i < 10; i++) {
      vi.advanceTimersByTime(20);
      publish();
    }
    // 200 ms in: still the one publish.
    expect(fn).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(50);
    expect(fn).toHaveBeenCalledTimes(2); // the trailing one, at 250 ms
    publish();
    vi.advanceTimersByTime(249);
    expect(fn).toHaveBeenCalledTimes(2);
    vi.advanceTimersByTime(1);
    expect(fn).toHaveBeenCalledTimes(3);
    vi.advanceTimersByTime(250);
    expect(fn).toHaveBeenCalledTimes(3);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('a single change publishes once and arms nothing after its window', () => {
    vi.useFakeTimers();
    const fn = vi.fn();
    const publish = publishThrottled(fn, 250);
    publish();
    vi.advanceTimersByTime(250);
    expect(fn).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(0);
    publish(); // quiet for a window: at once again
    expect(fn).toHaveBeenCalledTimes(2);
  });
});

describe('a session restored already ended (a reload, a reconnect)', () => {
  it('shows Done or Failed by its exit code, and raises nothing: it ended while no one was looking', () => {
    const r = new Run().do(
      { type: 'spawned', session: 1, project: 'b', program: 'claude', ended: { code: 0 } },
      { type: 'spawned', session: 2, project: 'b', program: 'shell', ended: { code: 3 } },
      { type: 'spawned', session: 3, project: 'b', program: 'shell', ended: { code: null } },
    );
    const v = r.view();
    expect([1, 2, 3].map((s) => v.sessions.get(s)!.state)).toEqual(['done', 'failed', 'failed']);
    expect(v.sessions.get(2)!.exitCode).toBe(3);
    expect(r.row('b')).toMatchObject({ state: 'idle', badge: null, lit: false, arrival: null });
    expect(v.toast).toBeNull();
    expect(v.pill).toBe('');
    expect(v.queue.failed).toEqual([]);
    expect(v.queue.finished).toEqual([]);
  });

  it('one still running when an earlier supervisor run ended is Ended "when Kaava closed", never Failed, and raises nothing', () => {
    const r = new Run().do(
      { type: 'spawned', session: 1, project: 'b', program: 'claude', ended: { code: null, lost: true } },
      { type: 'spawned', session: 2, project: 'b', program: 'shell', ended: { code: null } },
    );
    const v = r.view();
    expect(v.sessions.get(1)).toMatchObject({ state: 'ended', word: 'Ended when Kaava closed', glyph: 'ring', label: 'S01: Ended when Kaava closed' });
    expect(v.sessions.get(2)!.state, 'not lost: no exit code is a failure').toBe('failed');
    expect(r.row('b')).toMatchObject({ badge: null, lit: false, arrival: null });
    expect(v.toast).toBeNull();
    expect(v.queue.failed).toEqual([]);
    expect(v.queue.finished).toEqual([]);
    // Nothing later makes it fail: not the supervisor going away, not an exit.
    r.do({ type: 'supervisorGone' }, { type: 'exited', session: 1, code: 1 });
    expect(r.view().sessions.get(1)).toMatchObject({ state: 'ended', word: 'Ended when Kaava closed' });
    expect(r.view().toast).toBeNull();
  });

  it('a later exit event for it raises nothing either', () => {
    const r = new Run().do({ type: 'spawned', session: 1, project: 'b', program: 'shell', ended: { code: 1 } }, { type: 'exited', session: 1, code: 1 });
    expect(r.view().toast).toBeNull();
    expect(r.row('b').badge).toBeNull();
  });
});

describe('recent activity (the rail, plan Task 9)', () => {
  it("lists a project's state changes, newest first, at most 8, each with its session's name and time", () => {
    const r = new Run().spawn(1, 'a').spawn(2, 'b');
    for (let i = 0; i < 6; i++) r.phase(1, 'working').phase(1, 'idle');
    r.phase(2, 'working');
    const recent = r.view().recent.get('a')!;
    expect(recent).toHaveLength(8);
    // Off screen, a turn that ends is Done.
    expect(recent.map((x) => x.state)).toEqual(['done', 'working', 'done', 'working', 'done', 'working', 'done', 'working']);
    expect(recent[0].at).toBeGreaterThan(recent[1].at);
    expect(recent.every((x) => x.session === 1 && x.name === 'S01')).toBe(true);
    // Another project's change is not in this list.
    expect(r.view().recent.get('b')!.map((x) => [x.session, x.state])).toEqual([[2, 'working']]);
  });

  it('records changes only, not events that leave the state as it was, and names a session by its title', () => {
    const r = new Run().spawn(1, 'a');
    r.do({ type: 'signals', session: 1, signals: { marker: 'idle', title: '✳ Fix the build' } });
    r.do({ type: 'signals', session: 1, signals: { marker: 'idle', title: '✳ Fix the build' } });
    r.phase(1, 'waiting').phase(1, 'waiting');
    expect(r.view().recent.get('a')!.map((x) => [x.state, x.name])).toEqual([
      ['needsYou', '✳ Fix the build'],
      ['idle', '✳ Fix the build'],
    ]);
  });

  it('keeps a closed session in the list, and changes from exits and a supervisor gone too', () => {
    const r = new Run().spawn(1, 'a').spawn(2, 'a', 'shell');
    r.do({ type: 'exited', session: 2, code: 3 });
    r.do({ type: 'removed', session: 2 });
    r.do({ type: 'supervisorGone' });
    expect(r.view().recent.get('a')!.map((x) => [x.session, x.state])).toEqual([
      [1, 'failed'],
      [2, 'failed'],
    ]);
  });

  it('a project with no change has an empty list', () => {
    expect(new Run().spawn(1, 'a').view().recent.get('a')).toEqual([]);
  });
});

describe('a session no adapter knows, shown (the rail of Task 9 showed it Starting for ever)', () => {
  it('leaves Starting at its first output drawn, with no activity dot (it was on screen)', () => {
    const r = new Run().spawn(1, 'a', 'shell').do({ type: 'shown', session: 1 });
    r.do({ type: 'output', session: 1 });
    const v = r.view().sessions.get(1)!;
    expect([v.state, v.activity]).toEqual(['idle', false]);
    // Only Starting is left: output says nothing about any other state.
    r.do({ type: 'exited', session: 1, code: 0 }).do({ type: 'output', session: 1 });
    expect(r.view().sessions.get(1)!.state).not.toBe('idle');
  });

  it('leaves Starting at its first signals (its console set a title), as at its first activity, and is never more than Idle', () => {
    const r = new Run().spawn(1, 'a', 'shell').do({ type: 'shown', session: 1 });
    expect(r.view().sessions.get(1)!.state).toBe('starting');
    r.do({ type: 'signals', session: 1, signals: { title: 'C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe', cursorHidden: false } });
    expect(r.view().sessions.get(1)!.state).toBe('idle');
    r.do({ type: 'signals', session: 1, signals: { title: '◐ spinner-like', cursorHidden: true } });
    expect(r.view().sessions.get(1)!.state).toBe('idle');
  });
});

describe('a title whose spinner glyph turns (the UI cost under live signals)', () => {
  /** A Claude session (the real adapter) in `b`, working, with `a` current: the model and what `apply` says. */
  function workingClaude(): { m: StatusModel; at: () => number; sig: (title: string, extra?: Record<string, unknown>) => boolean } {
    const m = new StatusModel([CLAUDE]);
    let now = 1_000;
    const at = (): number => (now += 1_000);
    m.apply({ type: 'spawned', at: at(), session: 1, project: 'a', program: 'claude' });
    m.apply({ type: 'spawned', at: at(), session: 2, project: 'b', program: 'claude' });
    m.apply({ type: 'shown', at: at(), session: 1 });
    const sig = (title: string, extra: Record<string, unknown> = {}): boolean => m.apply({ type: 'signals', at: at(), session: 2, signals: { title, cursorHidden: false, ...extra } });
    expect(sig('◐ Fix the build'), 'Working is a change').toBe(true);
    return { m, at, sig };
  }

  it('spinnerOnly: one glyph, a space and the same text, the glyphs different', () => {
    expect(spinnerOnly('◐ Fix the build', '◑ Fix the build')).toBe(true);
    expect(spinnerOnly('⠋ x', '⠙ x')).toBe(true);
    expect(spinnerOnly('◐ Fix the build', '◐ Fix the build'), 'the same title').toBe(false);
    expect(spinnerOnly('◐ Fix the build', '◑ Fix the tests'), 'the text changed').toBe(false);
    expect(spinnerOnly('Fix the build', 'Gix the build'), 'a letter is not a glyph').toBe(false);
    expect(spinnerOnly('1 x', '2 x'), 'a digit is not a glyph').toBe(false);
    expect(spinnerOnly('◐Fix', '◑Fix'), 'no space after the glyph').toBe(false);
    expect(spinnerOnly('◐ x', 'x'), 'no glyph').toBe(false);
  });

  it('is quiet (nothing to publish) while the state stays Working, and keeps the latest title for the next publish', () => {
    const { m, sig } = workingClaude();
    for (let i = 0; i < 9; i++) expect(sig(i % 2 ? '◐ Fix the build' : '◑ Fix the build')).toBe(false);
    const v = m.publish(name).sessions.get(2)!;
    expect(v.state).toBe('working');
    expect(v.title).toBe('◑ Fix the build');
  });

  it('is not quiet when the state changes, the text changes, a bell rings, or the cursor or progress changes', () => {
    expect(workingClaude().sig('✳ Fix the build'), 'Working to Done: the glyph means idle').toBe(true);
    expect(workingClaude().sig('◑ Fix the tests'), 'a new topic').toBe(true);
    expect(workingClaude().sig('◑ Fix the build', { bell: true }), 'a bell').toBe(true);
    expect(workingClaude().sig('◑ Fix the build', { cursorHidden: true }), 'the cursor hidden').toBe(true);
    expect(workingClaude().sig('◑ Fix the build', { progress: { state: 1, value: 40 } }), 'progress').toBe(true);
  });

  it('a session no adapter knows is quiet on a spinner too, once it has left Starting', () => {
    const m = new StatusModel([CLAUDE]);
    m.apply({ type: 'spawned', at: 1, session: 1, project: 'a', program: 'shell' });
    expect(m.apply({ type: 'signals', at: 2, session: 1, signals: { title: '◐ build' } }), 'Starting to Idle').toBe(true);
    expect(m.apply({ type: 'signals', at: 3, session: 1, signals: { title: '◑ build' } })).toBe(false);
  });

  it('is not quiet when the turn of a spinner starts a session (Starting to Working), or brings it an agent', () => {
    const m = new StatusModel([CLAUDE]);
    m.apply({ type: 'spawned', at: 1, session: 1, project: 'a', program: 'claude', title: '◑ Fix the build' });
    expect(m.apply({ type: 'signals', at: 2, session: 1, signals: { title: '◐ Fix the build' } }), 'Starting to Working').toBe(true);
    // An adapter that knows its sessions by their title: the turn that first matches is a change.
    const byTitle: AgentAdapter = { id: 'by-title', detect: (s) => s.title?.startsWith('◑') ?? false, classify: () => 'unknown' };
    const n = new StatusModel([byTitle]);
    n.apply({ type: 'spawned', at: 1, session: 1, project: 'a', program: 'other' });
    expect(n.apply({ type: 'signals', at: 2, session: 1, signals: { title: '◐ x' } })).toBe(true);
    expect(n.apply({ type: 'signals', at: 3, session: 1, signals: { title: '◑ x' } }), 'the agent is found').toBe(true);
    expect(n.apply({ type: 'signals', at: 4, session: 1, signals: { title: '◐ x' } }), 'then quiet').toBe(false);
  });

  it('every other event is a change', () => {
    const { m, at } = workingClaude();
    expect(m.apply({ type: 'inputSent', at: at(), session: 2 })).toBe(true);
    expect(m.apply({ type: 'windowFocus', at: at(), focused: false })).toBe(true);
  });
});

describe('a session\'s accessible name (the tab\'s)', () => {
  it('is its title without the spinner glyph, then the state word; the turn of the glyph leaves it as it was', () => {
    const m = new StatusModel([CLAUDE]);
    let now = 1_000;
    const at = (): number => (now += 1_000);
    m.apply({ type: 'spawned', at: at(), session: 1, project: 'a', program: 'claude', title: 'S01 · Claude Code' });
    expect(m.publish(name).sessions.get(1)?.label, 'the supervisor\'s title, kept as it is').toBe('S01 · Claude Code: Starting');
    m.apply({ type: 'signals', at: at(), session: 1, signals: { title: '◐ Fix the build', cursorHidden: false } });
    expect(m.publish(name).sessions.get(1)?.label).toBe('Fix the build: Working');
    m.apply({ type: 'signals', at: at(), session: 1, signals: { title: '◑ Fix the build', cursorHidden: false } });
    expect(m.publish(name).sessions.get(1)?.label, 'the next turn').toBe('Fix the build: Working');
    m.apply({ type: 'signals', at: at(), session: 1, signals: { title: '✳ Fix the build', cursorHidden: true } });
    expect(m.publish(name).sessions.get(1)?.label, 'the idle mark is no word either').toBe('Fix the build: Needs you');
    m.apply({ type: 'signals', at: at(), session: 1, signals: { title: '✳ ', cursorHidden: false } });
    expect(m.publish(name).sessions.get(1)?.label, 'nothing but a glyph: the session\'s number').toBe('S01: Idle');
    m.apply({ type: 'signals', at: at(), session: 1, signals: { title: 'a Fix', cursorHidden: false } });
    expect(m.publish(name).sessions.get(1)?.label, 'a letter is no glyph').toBe('a Fix: Idle');
  });
});

describe('a split (plan Task 15): the session beside the one shown is on screen too', () => {
  it('its output and its end raise nothing out of sight; once it leaves the screen they do again', () => {
    // b's sessions 2 and 3 side by side, 2 typing.
    const r = twoProjects().do({ type: 'shown', session: 2, beside: 3 });
    r.do({ type: 'activity', session: 3 }, { type: 'exited', session: 3, code: 0 });
    expect(r.view().toast, 'seen as it happened').toBeNull();
    expect(r.view().sessions.get(3)?.activity).toBe(false);
    // Without the split, the same end out of sight raises a toast.
    const alone = twoProjects().do({ type: 'shown', session: 2 });
    alone.do({ type: 'exited', session: 3, code: 0 });
    expect(alone.view().toast?.item).toMatchObject({ session: 3, kind: 'done' });
  });

  it('three or four panes: every session beside the shown one is on screen; one that leaves raises again', () => {
    const r = new Run().spawn(1, 'b').spawn(2, 'b').spawn(3, 'b').spawn(4, 'b').phase(1, 'idle').phase(2, 'idle').phase(3, 'idle').phase(4, 'idle');
    r.do({ type: 'shown', session: 1, beside: [2, 3] });
    r.do({ type: 'exited', session: 3, code: 0 }, { type: 'exited', session: 2, code: 0 });
    expect(r.view().toast, 'both seen as they happened').toBeNull();
    // Session 4 is not on screen: its end raises a toast.
    r.do({ type: 'exited', session: 4, code: 0 });
    expect(r.view().toast?.item).toMatchObject({ session: 4, kind: 'done' });
    // Coming beside clears it, as showing it does.
    r.do({ type: 'shown', session: 1, beside: [2, 4] });
    expect(r.view().toast).toBeNull();
  });

  it('coming beside the shown one clears its Done and its toast, as showing it does', () => {
    const r = twoProjects().do({ type: 'exited', session: 3, code: 0 });
    expect(r.view().toast?.item.session).toBe(3);
    r.do({ type: 'shown', session: 2, beside: 3 });
    expect(r.view().toast).toBeNull();
    expect(r.row('b').state).not.toBe('done');
  });
});
