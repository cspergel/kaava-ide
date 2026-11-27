// The agents' messages (FEATURE_AGENTS; the adapters plan, §4), over the fixture the supervisor's
// contract test reads too (crates/kaava-ipc/fixtures/agents_msgs.json).
import { describe, expect, it } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/agents_msgs.json';
import { msg, parseServerMsg } from './protocol';

const server = (name: string) => fixtures.server.find((e) => e.name === name)!.json;
const client = (name: string) => fixtures.client.find((e) => e.name === name)!.json;

describe('agents messages', () => {
  it('the list and a Codex tab parse as sent', () => {
    expect(parseServerMsg(JSON.stringify(server('agents')))).toEqual(server('agents'));
    const spawned = parseServerMsg(JSON.stringify(server('spawned_codex')));
    expect(spawned).toEqual(server('spawned_codex'));
    expect(spawned?.type === 'spawned' && spawned.session.agent).toBe('codex');
  });

  it('a malformed list or agent is refused', () => {
    expect(parseServerMsg(JSON.stringify({ type: 'agents', list: [{ id: 'codex' }] }))).toBeNull();
    const s = server('spawned_codex') as { session: Record<string, unknown> };
    expect(parseServerMsg(JSON.stringify({ ...s, session: { ...s.session, agent: 7 } }))).toBeNull();
  });

  it('spawn_agent is built as the supervisor reads it', () => {
    expect(msg.spawnAgent('codex', 'C:\\Work\\Shop', 120, 30)).toEqual(client('spawn_agent'));
  });
});
