import { describe, expect, it } from 'vitest';
import clientFixtures from '../../../crates/kaava-ipc/fixtures/client_msgs.json';
import serverFixtures from '../../../crates/kaava-ipc/fixtures/server_msgs.json';
import frameFixtures from '../../../crates/kaava-ipc/fixtures/output_frames.json';
import { UNAUTHORIZED, decodeOutput, msg, parseServerMsg, type ClientMsg } from './protocol';

// The fixtures are shared with crates/kaava-ipc/tests/{contract,server_contract}.rs, which check that
// the Rust side parses and produces exactly the same JSON and frames.

const built: Record<string, ClientMsg> = {
  hello: msg.hello('t0k'),
  spawn: msg.spawn('claude', 'C:\\work', 120, 40),
  spawn_no_cwd: msg.spawn('shell', null, 80, 24),
  list: msg.list(),
  attach: msg.attach(3),
  detach: msg.detach(3),
  input: msg.input(3, '\u0003'),
  resize: msg.resize(3, 100, 30),
  kill: msg.kill(3),
  shutdown: msg.shutdown(),
};

describe('client messages', () => {
  it('cover exactly the fixture shared with the Rust supervisor', () => {
    expect(Object.keys(built).sort()).toEqual(clientFixtures.map((f) => f.name).sort());
  });
  it('serialize to the fixture JSON', () => {
    for (const f of clientFixtures) expect(JSON.parse(JSON.stringify(built[f.name])), f.name).toEqual(f.json);
  });
});

describe('parseServerMsg', () => {
  it('parses every message the Rust supervisor produces (shared fixture)', () => {
    const tags = new Set<string>();
    for (const f of serverFixtures) {
      const parsed = parseServerMsg(JSON.stringify(f.json));
      expect(parsed, f.name).toEqual(f.json);
      tags.add(parsed!.type);
    }
    expect([...tags].sort()).toEqual(['attached', 'error', 'exited', 'sessions', 'spawned', 'welcome']);
  });
  it('keeps exit codes above 2^31 (NTSTATUS values such as 0xC000013A) exact', () => {
    const f = serverFixtures.find((x) => x.name === 'sessions')!;
    const m = parseServerMsg(JSON.stringify(f.json));
    expect(m?.type === 'sessions' && m.sessions[1].exit_code).toBe(0xc000013a);
  });
  it('knows the exact refusal the server sends before closing an unauthenticated socket', () => {
    const f = serverFixtures.find((x) => x.name === 'error_unauthorized')!;
    const m = parseServerMsg(JSON.stringify(f.json));
    expect(m?.type === 'error' && m.message === UNAUTHORIZED).toBe(true);
  });
  it('rejects text that is not a server message', () => {
    expect(parseServerMsg('not json')).toBeNull();
    expect(parseServerMsg('null')).toBeNull();
    expect(parseServerMsg('[]')).toBeNull();
    expect(parseServerMsg('{"type":"format_disk"}')).toBeNull();
    expect(parseServerMsg('{"type":"hello","token":"x"}')).toBeNull(); // a client message
  });
  it('rejects a known type with missing or mistyped fields', () => {
    expect(parseServerMsg('{"type":"exited","exit_code":0}')).toBeNull();
    expect(parseServerMsg('{"type":"exited","session_id":"1","exit_code":0}')).toBeNull();
    expect(parseServerMsg('{"type":"exited","session_id":1}')).toBeNull();
    expect(parseServerMsg('{"type":"attached","session":null}')).toBeNull();
    expect(parseServerMsg('{"type":"attached","session":{"session_id":1,"title":"t","program":"vim","alive":true,"exit_code":null}}')).toBeNull();
    expect(parseServerMsg('{"type":"spawned","session":{"session_id":1,"title":"t","program":"shell","alive":"yes","exit_code":null}}')).toBeNull();
    expect(parseServerMsg('{"type":"sessions","sessions":[{"session_id":1}]}')).toBeNull();
    expect(parseServerMsg('{"type":"sessions"}')).toBeNull();
    expect(parseServerMsg('{"type":"error"}')).toBeNull();
    expect(parseServerMsg('{"type":"welcome"}')).toBeNull();
  });
  it('accepts only u32 session ids and exit codes, as the Rust side does', () => {
    const exited = (id: string, code: string) => parseServerMsg(`{"type":"exited","session_id":${id},"exit_code":${code}}`);
    expect(exited('0', '0')).toEqual({ type: 'exited', session_id: 0, exit_code: 0 });
    expect(exited('4294967295', '4294967295')).toEqual({ type: 'exited', session_id: 4294967295, exit_code: 4294967295 });
    for (const bad of ['-1', '1.5', '4294967296', '1e300', '"7"', 'true']) {
      expect(exited(bad, '0'), `session_id ${bad}`).toBeNull();
      expect(exited('1', bad), `exit_code ${bad}`).toBeNull();
    }
    const session = (id: string) =>
      parseServerMsg(`{"type":"attached","session":{"session_id":${id},"title":"t","program":"shell","alive":true,"exit_code":null}}`);
    expect(session('5')).not.toBeNull();
    expect(session('-5')).toBeNull();
    expect(session('5.5')).toBeNull();
    expect(session('4294967296')).toBeNull();
  });
});

describe('decodeOutput', () => {
  const buf = (bytes: number[]) => new Uint8Array(bytes).buffer;
  it('decodes every frame the Rust encoder produces (shared fixture)', () => {
    for (const f of frameFixtures) {
      const d = decodeOutput(buf(f.frame));
      expect(d?.sessionId, f.name).toBe(f.session_id);
      expect(Array.from(d!.data), f.name).toEqual(f.payload);
    }
  });
  it('returns a view into the received buffer, not a copy (no per-byte work on the hot path)', () => {
    const frame = buf([9, 0, 0, 0, 1, 2, 3]);
    const d = decodeOutput(frame)!;
    expect(d.data.buffer).toBe(frame);
    expect(d.data.byteOffset).toBe(4);
    expect(d.data.byteLength).toBe(3);
  });
  it('rejects frames shorter than the header', () => {
    expect(decodeOutput(buf([1, 0, 0]))).toBeNull();
    expect(decodeOutput(buf([]))).toBeNull();
  });
});
