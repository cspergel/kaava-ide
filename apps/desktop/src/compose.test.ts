import { describe, expect, it } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/compose_msgs.json';
import { composeMsg, type ComposeClientMsg } from './compose';
import { parseServerMsg } from './protocol';

// The fixture is shared with crates/kaava-ipc/tests/compose_contract.rs, which checks that the Rust
// side parses and produces exactly the same JSON.

const built: Record<string, ComposeClientMsg> = {
  compose: composeMsg.compose('m1', [1, 3], 'Plan this first and wait for my go-ahead before editing: add offline reading', true),
  compose_now: composeMsg.compose('card-7.review', [2], '/effort low', false),
  cancel_held: composeMsg.cancelHeld('m1', 3),
  send_held: composeMsg.sendHeld('m1', 3),
};

describe('the composer messages', () => {
  it('build exactly the client fixture shared with the Rust supervisor', () => {
    expect(Object.keys(built).sort()).toEqual(fixtures.client.map((f) => f.name).sort());
    for (const f of fixtures.client) expect(JSON.parse(JSON.stringify(built[f.name])), f.name).toEqual(f.json);
  });

  it('parse every server fixture, as is', () => {
    for (const f of fixtures.server) expect(parseServerMsg(JSON.stringify(f.json)), f.name).toEqual(f.json);
  });

  it('refuse a receipt that is not exactly one', () => {
    const good = { type: 'receipt', id: 'm1', session_id: 3, state: 'held', reason: 'working' };
    expect(parseServerMsg(JSON.stringify(good))).not.toBeNull();
    for (const bad of [
      { ...good, state: 'typed' },
      { ...good, reason: 'busy' },
      { ...good, id: '' },
      { ...good, id: 7 },
      { ...good, session_id: -1 },
      { ...good, session_id: 1.5 },
      { ...good, session_id: 4294967296 },
    ]) {
      expect(parseServerMsg(JSON.stringify(bad)), JSON.stringify(bad)).toBeNull();
    }
    expect(parseServerMsg(JSON.stringify({ ...good, session_id: 4294967295 })), 'the largest id').not.toBeNull();
  });
});
