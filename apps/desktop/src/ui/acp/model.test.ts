// The ACP tabs' model (Task X6) over the supervisor's own fixtures (crates/kaava-ipc/fixtures/
// acp_msgs.json): what it sends is exactly the fixtures' client messages, only on the user's acts;
// a permission request is answered once and only by `answer`; Stop; a mode that asks less waits
// for its sheet; Close asks while a request is open; events from a sequence number apply once,
// and a watch again after a reconnect starts from the last one.
import { beforeEach, describe, expect, it } from 'vitest';
import fixtures from '../../../../../crates/kaava-ipc/fixtures/acp_msgs.json';
import { Model, ordered, type Perm } from './model';

const server = (name: string): Record<string, unknown> => structuredClone(fixtures.server.find((f) => f.name === name)!.json) as Record<string, unknown>;
const client = (name: string): Record<string, unknown> => fixtures.client.find((f) => f.name === name)!.json as Record<string, unknown>;

let sent: Array<Record<string, unknown>>;
let m: Model;
beforeEach(() => {
  sent = [];
  m = new Model((x) => sent.push(x));
  m.take(server('acp_sessions'));
});
const ofType = (t: string): Array<Record<string, unknown>> => sent.filter((x) => x.type === t);
const perm = (id: number, req: string): Perm => m.convs.get(id)!.items.find((x): x is Perm => x.k === 'perm' && x.request_id === req)!;

describe('the messages', () => {
  it('reads every server fixture, and sends nothing for any of them but the watches asked', () => {
    for (const f of fixtures.server) if (f.name !== 'agents_with_acp') expect(m.take(structuredClone(f.json) as Record<string, unknown>), f.name).toBe(true);
    expect(sent).toEqual([]);
  });

  it("sends the fixtures' client messages, exactly, for the user's acts", () => {
    m.watch(7);
    expect(sent.pop()).toEqual(client('acp_watch'));
    m.take(server('acp_events_turn'));
    expect(m.submit(7, 'Run the API tests and fix what fails.')).toBe(true);
    expect(sent.pop()).toEqual(client('acp_prompt'));
    expect(m.answer(7, '4', 'allow-once')).toBe(true);
    expect(sent.pop()).toEqual(client('acp_answer'));
    m.stop(7);
    expect(sent.pop()).toEqual(client('acp_cancel'));
    m.take(server('acp_events_answered'));
    m.close(7);
    expect(sent.shift()).toEqual(client('acp_close'));
    expect(sent.shift()).toEqual(client('acp_unwatch'));
    m.resume(3);
    expect(sent.pop()).toEqual(client('acp_resume'));
    m.start('acp:custom', 'C:\\Work\\Shop', { command: { exe: 'C:\\Tools\\my-agent.exe', args: ['serve', '--acp', 'a b'] }, label: 'My agent' });
    expect(sent.pop()).toEqual(client('acp_start_custom'));
    m.take(server('acp_session_modes'));
    m.pickMode(8, m.sessions.get(8)!.modes![1]);
    m.confirmMode(8);
    expect(sent.pop()).toEqual({ ...client('acp_set_mode_confirmed'), id: 8 });
  });
});

describe('the conversation', () => {
  it('appends message chunks by role and message id, replaces a tool card by its id, and keeps the plan', () => {
    m.take(server('acp_events_turn'));
    m.take({ type: 'acp_events', id: 7, seq: 20, events: [{ type: 'message', role: 'agent', message_id: 'm1', text: ' Then fix.' }] });
    const c = m.convs.get(7)!;
    const msgs = c.items.filter((x) => x.k === 'msg');
    expect(msgs.map((x) => [x.role, x.text])).toEqual([
      ['user', 'Run the API tests and fix what fails.'],
      ['thought', 'The tests are in api/.'],
      ['agent', "I'll run the tests first. Then fix."],
    ]);
    expect(c.plan?.map((e) => e.content)).toEqual(['Run the tests', 'Fix the failures']);
    m.take({ ...server('acp_events_answered'), seq: 21 });
    const tools = c.items.filter((x) => x.k === 'tool');
    expect(tools.map((x) => [x.tool.tool_call_id, x.tool.status])).toEqual([
      ['call_1', 'completed'],
      ['call_2', 'completed'],
      ['call_3', 'completed'],
    ]);
    expect(m.sessions.get(7)!.current_mode).toBe('plan');
    expect(c.usage).toEqual({ used: 53000, size: 200000, cost: { amount: 0.045, currency: 'USD' } });
  });

  it('applies events from the next sequence number only, and watches again from it after a reconnect', () => {
    m.watch(7);
    m.take(server('acp_events_turn')); // seq 12, 8 events
    const n = m.convs.get(7)!.items.length;
    expect(m.convs.get(7)!.next).toBe(20);
    m.take(server('acp_events_turn')); // the same batch again: nothing twice
    expect(m.convs.get(7)!.items.length).toBe(n);
    m.reset();
    sent = [];
    m.take(server('acp_sessions'));
    expect(ofType('acp_watch')).toEqual([{ type: 'acp_watch', id: 7, from_seq: 20 }]);
    m.take(server('acp_events_answered')); // seq 20
    expect(perm(7, '4').closed).toEqual({ outcome: 'selected', option_id: 'allow-once' });
    expect(m.convs.get(7)!.next).toBe(28);
  });
});

describe('a permission request', () => {
  beforeEach(() => m.take(server('acp_events_turn')));

  it('is open, its options in kind order, and nothing answers it but answer()', () => {
    expect(m.open(7).map((p) => p.request_id)).toEqual(['4']);
    expect(ordered(perm(7, '4').options).map((o) => o.kind)).toEqual(['allow_once', 'allow_always', 'reject_once']);
    m.take(server('acp_receipt_held'));
    m.take(server('acp_session_modes'));
    expect(ofType('acp_answer')).toEqual([]);
  });

  it('is answered once: a second click, another option, or an option not its own sends nothing', () => {
    expect(m.answer(7, '4', 'nope')).toBe(false);
    expect(m.answer(7, '4', 'reject-once')).toBe(true);
    expect(m.answer(7, '4', 'reject-once')).toBe(false);
    expect(m.answer(7, '4', 'allow-once')).toBe(false);
    m.take(server('acp_answered'));
    expect(m.answer(7, '4', 'allow-once')).toBe(false);
    expect(ofType('acp_answer')).toEqual([{ type: 'acp_answer', id: 7, request_id: '4', option_id: 'reject-once' }]);
  });

  it('closed by the agent or refused as stale takes no answer', () => {
    m.take({ type: 'acp_events', id: 7, seq: 20, events: [{ type: 'permission_closed', request_id: '4', outcome: 'withdrawn' }] });
    expect(m.answer(7, '4', 'allow-once')).toBe(false);
    m.take({ type: 'acp_events', id: 7, seq: 21, events: [{ type: 'permission', request_id: '5', tool: { tool_call_id: 'c5' }, options: [{ option_id: 'ok', name: 'OK', kind: 'allow_once' }] }] });
    expect(m.answer(7, '5', 'ok')).toBe(true);
    m.take({ type: 'acp_answer_refused', id: 7, request_id: '5', reason: 'stale' });
    expect(perm(7, '5').refused).toBe('stale');
    expect(m.answer(7, '5', 'ok')).toBe(false);
    expect(ofType('acp_answer')).toHaveLength(1);
  });

  it('makes Close ask first; Close anyway sends acp_close, and Keep sends nothing', () => {
    expect(m.close(7)).toBe(false);
    expect(m.convs.get(7)!.closeAsk).toBe(true);
    m.keepOpen(7);
    expect(ofType('acp_close')).toEqual([]);
    expect(m.close(7, true)).toBe(true);
    expect(ofType('acp_close')).toEqual([client('acp_close')]);
  });
});

describe('Stop, modes and prompts', () => {
  it('Stop sends acp_cancel only while a turn runs', () => {
    m.take(server('acp_session_modes')); // id 8, idle
    m.stop(8);
    expect(ofType('acp_cancel')).toEqual([]);
    m.stop(7); // needs_you
    expect(ofType('acp_cancel')).toEqual([{ type: 'acp_cancel', id: 7 }]);
  });

  it('a mode that asks less waits for its sheet; a refusal "confirm" shows it; another mode is sent at once', () => {
    m.take(server('acp_session_modes'));
    const [plain, auto] = m.sessions.get(8)!.modes!;
    m.pickMode(8, auto);
    expect(ofType('acp_set_mode')).toEqual([]);
    expect(m.convs.get(8)!.confirm?.id).toBe('auto-approve');
    m.cancelMode(8);
    expect(ofType('acp_set_mode')).toEqual([]);
    // A mode the supervisor says asks less (unpicked before): its refusal brings the sheet.
    m.take({ type: 'acp_session', info: { ...(server('acp_session_modes').info as object), current_mode: 'auto-approve' } });
    m.pickMode(8, plain);
    expect(ofType('acp_set_mode')).toEqual([{ type: 'acp_set_mode', id: 8, mode_id: 'default' }]);
    m.take(server('acp_act_refused_confirm'));
    expect(m.convs.get(8)!.confirm?.id).toBe('default');
    m.confirmMode(8);
    expect(ofType('acp_set_mode').pop()).toEqual({ type: 'acp_set_mode', id: 8, mode_id: 'default', confirmed: true });
  });

  it('a prompt is held, then sent, or refused with its reason', () => {
    m.submit(7, 'one');
    m.submit(7, 'two');
    m.submit(7, 'three');
    const ids = ofType('acp_prompt').map((p) => p.prompt_id);
    expect(ids).toEqual(['p-1', 'p-2', 'p-3']);
    m.take(server('acp_receipt_held'));
    expect(m.convs.get(7)!.pending.find((p) => p.prompt_id === 'p-2')!.state).toBe('held');
    m.take(server('acp_receipt_sent'));
    m.take(server('acp_receipt_refused'));
    expect(m.convs.get(7)!.pending.map((p) => [p.prompt_id, p.state, p.reason])).toEqual([
      ['p-1', 'sending', undefined],
      ['p-3', 'refused', 'too_many_held'],
    ]);
    expect(m.submit(7, '   ')).toBe(false);
  });
});
