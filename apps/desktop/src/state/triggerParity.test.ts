// The supervisor's trigger feed agrees with this status model (the phone companion plan, §2.8):
// the cases of crates/kaava-ipc/fixtures/trigger_parity.json, which notify/triggers.rs runs through
// the feed, run here through status.ts with the tab never on screen. Done and Failed are the
// model's own states; Needs you is its start plus 60 s with no change in between (the feed waits
// that minute; the model's toast covers it).
import { describe, expect, it } from 'vitest';
import parity from '../../../../crates/kaava-ipc/fixtures/trigger_parity.json';
import type { AgentAdapter } from './agents';
import { StatusModel, type SessionState } from './status';

/** Signals carry the phase as their marker (as status.test.ts's stand-in agent). */
const AGENT: AgentAdapter = {
  id: 'test',
  detect: (s) => s.program === 'claude',
  classify: (sig) => (sig.marker === 'working' || sig.marker === 'waiting' || sig.marker === 'idle' ? sig.marker : 'unknown'),
};
const MARK: Record<string, string> = { working: 'working', idle: 'idle', needsYou: 'waiting' };
const NEEDS_YOU_AFTER = 60_000;

interface Ev {
  at: number;
  phase?: string;
  exit?: number;
  kill?: boolean;
}

function run(events: readonly Ev[]): Array<{ at: number; kind: string }> {
  const m = new StatusModel([AGENT]);
  m.apply({ type: 'windowFocus', focused: false, at: 0 });
  m.apply({ type: 'spawned', session: 1, project: 'p', program: 'claude', at: 0 });
  const out: Array<{ at: number; kind: string }> = [];
  let was: SessionState | undefined;
  let needsSince: number | null = null;
  for (const e of events) {
    if (needsSince !== null && e.at >= needsSince + NEEDS_YOU_AFTER) out.push({ at: needsSince + NEEDS_YOU_AFTER, kind: 'needs_you' });
    if (e.phase) m.apply({ type: 'signals', session: 1, signals: { title: 'Claude', marker: MARK[e.phase] }, at: e.at });
    else if (e.kill) m.apply({ type: 'killedByUser', session: 1, at: e.at });
    else if (e.exit !== undefined) m.apply({ type: 'exited', session: 1, code: e.exit, at: e.at });
    const state = m.publish(() => 'p').sessions.get(1)!.state;
    if (state !== was) {
      if (state === 'done') out.push({ at: e.at, kind: 'done' });
      if (state === 'failed') out.push({ at: e.at, kind: 'failed' });
    }
    needsSince = state === 'needsYou' ? (was === 'needsYou' ? needsSince : e.at) : null;
    was = state;
  }
  if (needsSince !== null) out.push({ at: needsSince + NEEDS_YOU_AFTER, kind: 'needs_you' });
  return out;
}

describe('the trigger feed and the status model', () => {
  it('give the same triggers at the same moments, case by case', () => {
    expect(parity.cases.length).toBeGreaterThanOrEqual(9);
    for (const c of parity.cases) expect([c.name, run(c.events as Ev[])]).toEqual([c.name, c.triggers]);
  });
});
