// The radar's actions on the wire (Tasks 6-7), against the supervisor's own fixture
// (crates/kaava-ipc/fixtures/radar_actions_msgs.json, checked both ways by
// tests/radar_actions_contract.rs), and Q9's ask-once rule.
import { describe, expect, it } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/radar_actions_msgs.json';
import { parseServerMsg } from '../protocol';
import { refusedWords } from './collisionViews';
import { INTERRUPT_ASK_KEY, asksFirst, isolateMsg, parseIsolateMsg, parseRadarActionMsg, radarActionMsg } from './radarActions';

const server = (name: string): Record<string, unknown> => fixtures.server.find((f) => f.name === name)!.json as Record<string, unknown>;
const client = (name: string): unknown => fixtures.client.find((f) => f.name === name)!.json;

describe('the radar actions on the wire', () => {
  it('builds exactly the fixture client messages', () => {
    expect(radarActionMsg.interrupt(3)).toEqual(client('interrupt'));
    expect(radarActionMsg.setHold(3, true)).toEqual(client('set_hold'));
    expect(radarActionMsg.setHold(0xffff_ffff, false)).toEqual(client('release'));
  });

  it('reads every fixture server message whole, through the protocol parser too', () => {
    for (const f of fixtures.server) expect(parseServerMsg(JSON.stringify(f.json)), f.name).toEqual(f.json);
    expect(parseRadarActionMsg(server('interrupted'))).toEqual({ type: 'interrupted', session_id: 3 });
    expect(parseRadarActionMsg(server('interrupt_refused'))).toEqual({ type: 'interrupt_refused', session_id: 2, reason: 'not_working' });
  });

  it('refuses a bad id, an unknown reason, a missing reason and a non-boolean held', () => {
    expect(parseRadarActionMsg({ type: 'interrupted', session_id: -1 })).toBeNull();
    expect(parseRadarActionMsg({ type: 'interrupted', session_id: 0x1_0000_0000 })).toBeNull();
    expect(parseRadarActionMsg({ type: 'interrupt_refused', session_id: 2, reason: 'busy' })).toBeNull();
    expect(parseRadarActionMsg({ type: 'interrupt_refused', session_id: 2 })).toBeNull();
    expect(parseRadarActionMsg({ type: 'receipt' })).toBeNull();
    const held = server('spawned_held') as { session: Record<string, unknown> };
    expect(parseServerMsg(JSON.stringify({ ...held, session: { ...held.session, held: 'yes' } }))).toBeNull();
    // The boundary: the largest id is read.
    expect(parseRadarActionMsg({ type: 'interrupted', session_id: 0xffff_ffff })).not.toBeNull();
  });

  it('says why an Interrupt was refused, never that it happened', () => {
    expect(refusedWords('S03', 'not_working')).toContain("S03 isn't working");
    expect(refusedWords('S03', 'needs_you')).toBe('S03 is waiting for you: answer it first. Esc there would answer its question.');
    for (const r of ['not_working', 'needs_you', 'settling', 'ended', 'not_claude'] as const) expect(refusedWords('S03', r)).not.toMatch(/interrupted/i);
  });
});

describe("Q9: Interrupt's question, once per session", () => {
  it('asks the first time for each session, never once confirmed, never after "don\'t ask again"', () => {
    expect(asksFirst(new Set(), false, 3)).toBe(true);
    expect(asksFirst(new Set([3]), false, 3)).toBe(false);
    expect(asksFirst(new Set([3]), false, 2)).toBe(true);
    expect(asksFirst(new Set(), true, 3)).toBe(false);
    expect(INTERRUPT_ASK_KEY).toBe('kaava.interrupt.noAsk');
  });
});

describe('Isolate on the wire (Task 7)', () => {
  it('builds exactly the fixture client messages', () => {
    expect(isolateMsg.check(3)).toEqual(client('isolate_check'));
    const want = client('isolate') as { prompt: string };
    expect(isolateMsg.isolate(3, '3-0', want.prompt)).toEqual(want);
  });

  it('reads each isolate message whole, and refuses a bad word, a missing field, a bad file', () => {
    for (const n of ['isolate_plan', 'isolate_plan_bare', 'isolate_refused', 'isolate_refused_stale', 'isolated', 'isolate_pending']) expect(parseIsolateMsg(server(n)), n).toEqual(server(n));
    const plan = server('isolate_plan');
    expect(parseIsolateMsg({ ...plan, rung: 'teleport' })).toBeNull();
    expect(parseIsolateMsg({ ...plan, plan_id: '' })).toBeNull();
    expect(parseIsolateMsg({ ...plan, prompt: undefined })).toBeNull();
    expect(parseIsolateMsg({ ...plan, files: [{ path: 'a', also_by: [-1] }] })).toBeNull();
    expect(parseIsolateMsg({ ...server('isolate_refused'), reason: 'busy' })).toBeNull();
    expect(parseIsolateMsg({ ...server('isolate_pending'), reason: 'moved' })).toBeNull();
    expect(parseIsolateMsg({ ...server('isolated'), new_session_id: undefined })).toBeNull();
  });
});
