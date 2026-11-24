// The recordings of plan Task 3 (crates/kaava-supervisor/tests/fixtures/claude-signals), as the
// supervisor's signals path turns them into `signals` messages (the `.signals.json` streams, which
// session.rs's tests check the real scanner, engine and settler still produce), through the real
// status model and its Claude adapter: the session's states over time against the hand labels.
// The session is in another project, so it is off screen: every Done and Needs you is an alert.
import { describe, expect, it } from 'vitest';
import turnsStream from '../../../../crates/kaava-supervisor/tests/fixtures/claude-signals/kaava-env-turns.signals.json';
import wtStream from '../../../../crates/kaava-supervisor/tests/fixtures/claude-signals/wt-env-long-turn.signals.json';
import focusStream from '../../../../crates/kaava-supervisor/tests/fixtures/claude-signals/kaava-env-focus.signals.json';
import turnsLabels from '../../../../crates/kaava-supervisor/tests/fixtures/claude-signals/kaava-env-turns.labels.tsv?raw';
import wtLabels from '../../../../crates/kaava-supervisor/tests/fixtures/claude-signals/wt-env-long-turn.labels.tsv?raw';
import { parseServerMsg, type SignalsMsg } from '../protocol';
import type { SessionSignals } from './agents';
import { StatusModel, type SessionState } from './status';

interface Recorded {
  ms: number;
}

/** Each message as main.ts feeds it (parsed by protocol.ts, mapped as `sessionSignals`). */
function messages(stream: readonly Recorded[]): Array<{ ms: number; signals: SessionSignals }> {
  return stream.map((r) => {
    const { ms, ...wire } = r as Recorded & Record<string, unknown>;
    const m = parseServerMsg(JSON.stringify(wire));
    if (m?.type !== 'signals') throw new Error(`not a signals message: ${JSON.stringify(wire)}`);
    const s = m as SignalsMsg;
    const signals: SessionSignals = { cursorHidden: s.cursor_hidden ?? false, bell: s.bell ?? false };
    if (s.title !== undefined) signals.title = s.title;
    return { ms, signals };
  });
}

/** The session's state after each message, as the chrome is shown it: each change, with its time. */
function states(stream: readonly Recorded[]): Array<{ ms: number; state: SessionState }> {
  const model = new StatusModel();
  model.apply({ type: 'windowFocus', at: 0, focused: true });
  model.apply({ type: 'visited', at: 0, project: 'elsewhere' });
  model.apply({ type: 'spawned', at: 0, session: 1, project: 'claude-signals', program: 'claude', title: 'S01 · Claude Code' });
  const out: Array<{ ms: number; state: SessionState }> = [];
  let last: SessionState = model.publish(String).sessions.get(1)!.state;
  for (const { ms, signals } of messages(stream)) {
    model.apply({ type: 'signals', at: ms, session: 1, signals });
    const state = model.publish(String).sessions.get(1)!.state;
    if (state !== last) out.push({ ms, state });
    last = state;
  }
  return out;
}

type Label = { from: number; to: number; state: 'working' | 'idle' | 'waiting'; note: string };
const labels = (tsv: string): Label[] =>
  tsv
    .split(/\r?\n/)
    .filter((l) => l.trim())
    .map((l) => {
      const [from, to, state, ...note] = l.split(/\s+/);
      return { from: Number(from) * 1000, to: Number(to) * 1000, state: state as Label['state'], note: note.join(' ') };
    });

/** How late a change may be shown after its labelled start: the 300 ms hold, the 250 ms gap, the recorder's 10 ms polls. */
const LATE = 1000;

describe('the recordings, classified', () => {
  const cases = [
    { name: 'kaava-env-turns', stream: turnsStream, labels: labels(turnsLabels) },
    { name: 'wt-env-long-turn', stream: wtStream, labels: labels(wtLabels) },
  ];

  it('every waiting spell is one Needs you, shown within a second of its start, and there is no other', () => {
    let total = 0;
    for (const c of cases) {
      const got = states(c.stream).filter((x) => x.state === 'needsYou');
      const want = c.labels.filter((l) => l.state === 'waiting');
      expect(got.length, `${c.name}: ${JSON.stringify(got)}`).toBe(want.length);
      want.forEach((l, i) => expect(got[i].ms - l.from, `${c.name} ${l.note}`).toBeGreaterThanOrEqual(0));
      want.forEach((l, i) => expect(got[i].ms - l.from, `${c.name} ${l.note}`).toBeLessThanOrEqual(LATE));
      total += got.length;
    }
    expect(total, 'two trust dialogs, two permissions, one question').toBe(5);
  });

  it('every working spell that ends at the prompt is one Done, within a second of its end', () => {
    let total = 0;
    for (const c of cases) {
      const got = states(c.stream).filter((x) => x.state === 'done');
      const want = c.labels.filter((l, i) => l.state === 'working' && c.labels[i + 1]?.state === 'idle');
      expect(got.length, `${c.name}: ${JSON.stringify(got)}`).toBe(want.length);
      want.forEach((l, i) => expect([l.note, got[i].ms - l.to >= 0 && got[i].ms - l.to <= LATE]).toEqual([l.note, true]));
      total += got.length;
    }
    expect(total, 'P1, P2, P3, the accidental prompt, P5').toBe(5);
  });

  it('every working spell is shown as Working within a second and a half of its start, and Working only then', () => {
    let total = 0;
    for (const c of cases) {
      const got = states(c.stream).filter((x) => x.state === 'working');
      const want = c.labels.filter((l) => l.state === 'working');
      expect(got.length, `${c.name}: ${JSON.stringify(got)}`).toBe(want.length);
      want.forEach((l, i) => expect([l.note, got[i].ms - l.from >= 0 && got[i].ms - l.from <= LATE + 500]).toEqual([l.note, true]));
      total += got.length;
    }
    expect(total).toBe(8);
  });

  it('no Needs you while working, and the session is in the labelled state through every spell', () => {
    for (const c of cases) {
      const changes = states(c.stream);
      const at = (ms: number): SessionState | 'starting' => changes.filter((x) => x.ms <= ms).at(-1)?.state ?? 'starting';
      const shown = { working: ['working'], waiting: ['needsYou'], idle: ['idle', 'done'] };
      for (const l of c.labels) {
        for (let ms = l.from + LATE; ms < l.to; ms += 100) {
          expect([c.name, l.note, ms, shown[l.state].includes(at(ms))]).toEqual([c.name, l.note, ms, true]);
        }
      }
    }
  });

  it('focus out and in at the prompt raises nothing', () => {
    const changes = states(focusStream);
    expect(changes.filter((x) => x.state === 'needsYou' || x.state === 'done' || x.state === 'working')).toEqual([]);
  });
});
