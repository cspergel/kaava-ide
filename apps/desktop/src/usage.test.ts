import { describe, expect, it } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/usage_msgs.json';
import type { UsageClientMsg } from './usage';
import { checkSnippet, checkUsage, usageMsg } from './usage-check';
import { parseServerMsg } from './protocol';

// The fixture is shared with crates/kaava-ipc/tests/usage_contract.rs, which checks that the Rust
// side parses and produces exactly the same JSON.

const built: Record<string, UsageClientMsg> = {
  watch_usage: usageMsg.watch(),
  set_usage_ceiling: usageMsg.set('ceiling_5h_usd', '18.5'),
  clear_usage_ceiling: usageMsg.set('ceiling_5h_tokens', ''),
  statusline_snippet: usageMsg.snippet(),
};

const good = () => JSON.parse(JSON.stringify(fixtures.server.find((f) => f.name === 'usage_estimate_no_ceiling')!.json)) as Record<string, any>;

describe('the usage messages', () => {
  it('build exactly the client fixture shared with the Rust supervisor', () => {
    expect(Object.keys(built).sort()).toEqual(fixtures.client.map((f) => f.name).sort());
    for (const f of fixtures.client) expect(JSON.parse(JSON.stringify(built[f.name])), f.name).toEqual(f.json);
  });

  it('parse every server fixture, as is, and check every body', () => {
    expect(fixtures.server.length).toBe(5);
    for (const f of fixtures.server) {
      expect(parseServerMsg(JSON.stringify(f.json)), f.name).toEqual(f.json);
      const body = 'usage' in f.json ? checkUsage(f.json.usage) : checkSnippet(f.json.snippet);
      expect(body, f.name).toBe(true);
    }
  });

  it('take only an object as the body in the main bundle (the chunk checks its fields)', () => {
    expect(parseServerMsg(JSON.stringify({ type: 'usage', usage: 7 }))).toBeNull();
    expect(parseServerMsg(JSON.stringify({ type: 'usage', usage: [] }))).toBeNull();
    expect(parseServerMsg(JSON.stringify({ type: 'statusline_snippet' }))).toBeNull();
    expect(parseServerMsg(JSON.stringify({ type: 'statusline_snippet', snippet: {} })), 'an object: the chunk decides').not.toBeNull();
  });

  it('refuse a word not known, never guessing what a number means', () => {
    expect(checkUsage(good().usage)).toBe(true);
    const edits: Array<(j: Record<string, any>) => void> = [
      (j) => (j.usage.five_hour.source = 'guess'),
      (j) => (j.usage.five_hour.warn = 'panic'),
      (j) => (j.usage.five_hour.no_forecast = 'tired'),
      (j) => (j.usage.other.kinds = ['phone']),
      (j) => (j.usage.share_unit = 'euros'),
      (j) => (j.usage.sessions[0].session_id = -1),
      (j) => (j.usage.sessions[0].session_id = 4294967296),
      (j) => (j.usage.five_hour.level_tokens = 1.5),
      (j) => delete j.usage.five_hour.idle,
      (j) => (j.usage.five_hour.level_cost_eq = 'a lot'),
      (j) => (j.usage.exact = null),
    ];
    for (const e of edits) {
      const j = good();
      e(j);
      expect(checkUsage(j.usage), e.toString()).toBe(false);
    }
    const top = good();
    top.usage.sessions[0].session_id = 4294967295;
    expect(checkUsage(top.usage), 'the largest id').toBe(true);
    expect(checkSnippet({ already: false }), 'no installed_path').toBe(false);
    expect(checkUsage({ ...top.usage, seven_day: undefined }), 'the weekly window may be absent').toBe(true);
    expect(checkUsage({ ...top.usage, five_hour: undefined }), 'the 5-hour window may not').toBe(false);
  });
});
