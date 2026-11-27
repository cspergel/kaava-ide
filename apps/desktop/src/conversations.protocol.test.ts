// Kaava's conversation picker's messages (FEATURE_CONVERSATIONS), against the fixture shared with
// crates/kaava-ipc/tests/conversations_contract.rs: the client's builders send exactly its JSON,
// and the server's replies parse to exactly it; a mistyped one is dropped.
import { describe, expect, it } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/conversations_msgs.json';
import { FEATURE_CONVERSATIONS, msg, parseServerMsg, type ClientMsg } from './protocol';

const A = '475f712f-ca6b-429a-b5e9-acf779222fa9';

describe('the conversation picker’s messages', () => {
  it('are built exactly as the fixture', () => {
    const built: Record<string, ClientMsg> = {
      conversations: msg.conversations('C:\\Work\\Shop'),
      resume_in: msg.resumeIn('C:\\Work\\Shop', A, 'resume', 120, 30),
      resume_agent_conversation: msg.resumePicked(4, 'resume', A),
    };
    expect(Object.keys(built).sort()).toEqual(fixtures.client.map((f) => f.name).sort());
    for (const f of fixtures.client) expect(JSON.parse(JSON.stringify(built[f.name])), f.name).toEqual(f.json);
    expect(FEATURE_CONVERSATIONS).toBe('conversations');
  });

  it('parse exactly as the fixture, and a mistyped one is dropped', () => {
    for (const f of fixtures.server) expect(parseServerMsg(JSON.stringify(f.json)), f.name).toEqual(f.json);
    const ok = fixtures.server[0].json as { conversations: Array<Record<string, unknown>> };
    const c = ok.conversations[0];
    for (const bad of [{ ...c, id: 'not-a-uuid' }, { ...c, prompt: 5 }, { ...c, last_at: -1 }, { ...c, bytes: '1 KB' }, { ...c, branch: null }]) {
      expect(parseServerMsg(JSON.stringify({ type: 'conversations', cwd: 'C:\\x', conversations: [bad] })), JSON.stringify(bad)).toBeNull();
    }
    expect(parseServerMsg(JSON.stringify({ type: 'conversations', cwd: 5, conversations: [] }))).toBeNull();
  });
});
