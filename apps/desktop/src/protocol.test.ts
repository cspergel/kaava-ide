import { describe, expect, it } from 'vitest';
import clientFixtures from '../../../crates/kaava-ipc/fixtures/client_msgs.json';
import serverFixtures from '../../../crates/kaava-ipc/fixtures/server_msgs.json';
import frameFixtures from '../../../crates/kaava-ipc/fixtures/output_frames.json';
import { FEATURE_FOCUS, FEATURE_SIGNALS, FEATURE_SNAPSHOT, UNAUTHORIZED, decodeOutput, focusMsg, msg, parseServerMsg, type ClientMsg } from './protocol';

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
  focus: msg.focus(3),
  pause: msg.pause(3),
  resume: msg.resume(3),
  watch_signals: msg.watchSignals(),
};

describe('client messages', () => {
  it('cover exactly the fixture shared with the Rust supervisor', () => {
    expect(Object.keys(built).sort()).toEqual(clientFixtures.map((f) => f.name).sort());
  });
  it('serialize to the fixture JSON', () => {
    for (const f of clientFixtures) expect(JSON.parse(JSON.stringify(built[f.name])), f.name).toEqual(f.json);
  });
});

describe('focusMsg', () => {
  it('is sent only to a supervisor whose welcome lists the feature', () => {
    const welcome = (name: string) => {
      const m = parseServerMsg(JSON.stringify(serverFixtures.find((x) => x.name === name)!.json));
      return m?.type === 'welcome' ? m.features : undefined;
    };
    expect(welcome('welcome')).toContain(FEATURE_FOCUS);
    expect(focusMsg(welcome('welcome'), 7)).toEqual({ type: 'focus', session_id: 7 });
    expect(focusMsg(welcome('welcome_no_features'), 7)).toBeNull();
    // An older supervisor's welcome has no `features` at all; it would answer `focus` with an error.
    const old = parseServerMsg('{"type":"welcome","supervisor_version":"0.0.0"}');
    expect(old).toEqual({ type: 'welcome', supervisor_version: '0.0.0' });
    expect(focusMsg(old?.type === 'welcome' ? old.features : undefined, 7)).toBeNull();
  });
  it('is not sent when no tab is shown', () => {
    expect(focusMsg([FEATURE_FOCUS], null)).toBeNull();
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
    expect([...tags].sort()).toEqual(['activity', 'attached', 'error', 'exited', 'kitty', 'sessions', 'signals', 'spawned', 'welcome']);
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
  it("takes a session's folder (cwd) when it is a string, and a session without one (an older supervisor)", () => {
    const withCwd = parseServerMsg(JSON.stringify(serverFixtures.find((x) => x.name === 'sessions_cwd')!.json));
    expect(withCwd?.type === 'sessions' && withCwd.sessions.map((s) => s.cwd)).toEqual(['C:\\Users\\me\\work\\App', '\\\\server\\share\\x']);
    const without = parseServerMsg(JSON.stringify(serverFixtures.find((x) => x.name === 'spawned')!.json));
    expect(without?.type === 'spawned' && 'cwd' in without.session).toBe(false);
  });
  it('rejects a session whose cwd is not a string', () => {
    const session = { session_id: 1, title: 'S01', program: 'shell', alive: true, exit_code: null };
    for (const cwd of [5, null, true, ['C:\\x'], { path: 'C:\\x' }]) {
      expect(parseServerMsg(JSON.stringify({ type: 'spawned', session: { ...session, cwd } })), String(cwd)).toBeNull();
      expect(parseServerMsg(JSON.stringify({ type: 'sessions', sessions: [{ ...session, cwd }] })), String(cwd)).toBeNull();
    }
    expect(parseServerMsg(JSON.stringify({ type: 'spawned', session: { ...session, cwd: '' } }))).not.toBeNull();
  });
  it("takes a session's key when it is a canonical UUID, and a session without one (an older supervisor)", () => {
    const spawned = parseServerMsg(JSON.stringify(serverFixtures.find((x) => x.name === 'spawned_key')!.json));
    expect(spawned?.type === 'spawned' && spawned.session.key).toBe('0b6f2c1e-8d1a-4c3e-9f00-1234567890ab');
    const listed = parseServerMsg(JSON.stringify(serverFixtures.find((x) => x.name === 'sessions_key')!.json));
    expect(listed?.type === 'sessions' && listed.sessions.map((s) => s.key)).toEqual(['0b6f2c1e-8d1a-4c3e-9f00-1234567890ab', 'f47ac10b-58cc-4372-a567-0e02b2c3d479']);
    const without = parseServerMsg(JSON.stringify(serverFixtures.find((x) => x.name === 'spawned')!.json));
    expect(without?.type === 'spawned' && 'key' in without.session).toBe(false);
  });
  it('rejects a session whose key is not a canonical UUID', () => {
    const session = { session_id: 1, title: 'S01', program: 'shell', alive: true, exit_code: null };
    const ok = '0b6f2c1e-8d1a-4c3e-9f00-1234567890ab';
    const bad = [5, null, true, 'abc', '', ok.toUpperCase(), ok.replace(/-/g, ''), `{${ok}}`, ok.slice(1), `${ok}0`, ` ${ok}`, ok.replace('0b', 'g0'), [ok], { key: ok }];
    for (const key of bad) {
      expect(parseServerMsg(JSON.stringify({ type: 'spawned', session: { ...session, key } })), String(key)).toBeNull();
      expect(parseServerMsg(JSON.stringify({ type: 'sessions', sessions: [{ ...session, key }] })), String(key)).toBeNull();
      expect(parseServerMsg(JSON.stringify({ type: 'attached', session: { ...session, key } })), String(key)).toBeNull();
    }
    expect(parseServerMsg(JSON.stringify({ type: 'attached', session: { ...session, key: ok } }))).not.toBeNull();
  });
  it('rejects text that is not a server message', () => {
    expect(parseServerMsg('not json')).toBeNull();
    expect(parseServerMsg('null')).toBeNull();
    expect(parseServerMsg('[]')).toBeNull();
    expect(parseServerMsg('{"type":"format_disk"}')).toBeNull();
    expect(parseServerMsg('{"type":"hello","token":"x"}')).toBeNull(); // a client message
  });
  it('takes an attached without kitty_flags (an older supervisor) and the kitty flags of a newer one', () => {
    const session = '{"session_id":1,"title":"t","program":"shell","alive":true,"exit_code":null}';
    const old = parseServerMsg(`{"type":"attached","session":${session}}`);
    expect(old?.type === 'attached' && old.kitty_flags).toBe(undefined);
    const f = serverFixtures.find((x) => x.name === 'attached_kitty')!;
    const m = parseServerMsg(JSON.stringify(f.json));
    expect(m?.type === 'attached' && m.kitty_flags).toBe(5);
    for (const bad of ['-1', '256', '1.5', '"5"', 'null']) {
      expect(parseServerMsg(`{"type":"attached","session":${session},"kitty_flags":${bad}}`), bad).toBeNull();
      expect(parseServerMsg(`{"type":"kitty","session_id":1,"flags":${bad}}`), bad).toBeNull();
    }
    expect(parseServerMsg('{"type":"kitty","flags":5}')).toBeNull();
    expect(parseServerMsg('{"type":"kitty","session_id":1,"flags":31}')).toEqual({ type: 'kitty', session_id: 1, flags: 31 });
  });
  it('takes catch_up only as a boolean, and an activity only with a session id', () => {
    const session = '{"session_id":1,"title":"t","program":"shell","alive":true,"exit_code":null}';
    const m = parseServerMsg(JSON.stringify(serverFixtures.find((x) => x.name === 'attached_catch_up')!.json));
    expect(m?.type === 'attached' && m.catch_up).toBe(true);
    for (const bad of ['1', '"true"', 'null']) {
      expect(parseServerMsg(`{"type":"attached","session":${session},"kitty_flags":0,"catch_up":${bad}}`), bad).toBeNull();
    }
    expect(parseServerMsg('{"type":"activity","session_id":2}')).toEqual({ type: 'activity', session_id: 2 });
    expect(parseServerMsg('{"type":"activity"}')).toBeNull();
    expect(parseServerMsg('{"type":"activity","session_id":-1}')).toBeNull();
  });
  it('takes the snapshot size as two u16s, both or neither, never with catch_up', () => {
    const session = '{"session_id":1,"title":"t","program":"shell","alive":true,"exit_code":null}';
    const sized = parseServerMsg(JSON.stringify(serverFixtures.find((x) => x.name === 'attached_snapshot')!.json));
    expect(sized?.type === 'attached' && [sized.cols, sized.rows]).toEqual([120, 30]);
    const max = parseServerMsg(JSON.stringify(serverFixtures.find((x) => x.name === 'attached_snapshot_max')!.json));
    expect(max?.type === 'attached' && [max.cols, max.rows]).toEqual([65535, 65535]);
    const none = parseServerMsg(JSON.stringify(serverFixtures.find((x) => x.name === 'attached_no_size')!.json));
    expect(none?.type === 'attached' && [none.cols, none.rows]).toEqual([undefined, undefined]);
    const attached = (extra: string) => parseServerMsg(`{"type":"attached","session":${session},"kitty_flags":0${extra}}`);
    expect(attached(',"cols":2,"rows":1')).not.toBeNull();
    expect(attached(',"cols":0,"rows":0')).not.toBeNull();
    for (const bad of [',"cols":65536,"rows":30', ',"cols":120,"rows":-1', ',"cols":1.5,"rows":30', ',"cols":"120","rows":30', ',"cols":120,"rows":null']) {
      expect(attached(bad), bad).toBeNull();
    }
    expect(attached(',"cols":120'), 'cols alone').toBeNull();
    expect(attached(',"rows":30'), 'rows alone').toBeNull();
    expect(attached(',"catch_up":true,"cols":120,"rows":30'), 'a size with a catch-up').toBeNull();
    expect(attached(',"catch_up":false,"cols":120,"rows":30')).not.toBeNull();
    const welcome = parseServerMsg(JSON.stringify(serverFixtures.find((x) => x.name === 'welcome')!.json));
    expect(welcome?.type === 'welcome' && welcome.features).toContain(FEATURE_SNAPSHOT);
  });
  it('takes signals with what is known, and rejects mistyped ones', () => {
    const working = parseServerMsg(JSON.stringify(serverFixtures.find((x) => x.name === 'signals_working')!.json));
    expect(working).toEqual({ type: 'signals', session_id: 1, title: '◐ Basic arithmetic question', cursor_hidden: false });
    const rang = parseServerMsg(JSON.stringify(serverFixtures.find((x) => x.name === 'signals_no_title')!.json));
    expect(rang?.type === 'signals' && [rang.title, rang.progress, rang.bell]).toEqual([undefined, { state: 1, value: 50 }, true]);
    expect(parseServerMsg('{"type":"signals","session_id":2}')).toEqual({ type: 'signals', session_id: 2 });
    const signals = (extra: string) => parseServerMsg(`{"type":"signals","session_id":2${extra}}`);
    for (const bad of [',"title":5', ',"title":null', ',"cursor_hidden":"yes"', ',"cursor_hidden":1', ',"bell":1', ',"progress":5', ',"progress":{"state":1}', ',"progress":{"state":1,"value":101}', ',"progress":{"state":5,"value":1}', ',"progress":{"state":-1,"value":1}']) {
      expect(signals(bad), bad).toBeNull();
    }
    expect(signals(',"progress":{"state":4,"value":100}')).not.toBeNull();
    expect(parseServerMsg('{"type":"signals"}')).toBeNull();
    expect(parseServerMsg('{"type":"signals","session_id":-1}')).toBeNull();
    const welcome = parseServerMsg(JSON.stringify(serverFixtures.find((x) => x.name === 'welcome_signals')!.json));
    expect(welcome?.type === 'welcome' && welcome.features).toContain(FEATURE_SIGNALS);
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
    expect(parseServerMsg('{"type":"welcome","supervisor_version":"1","features":"focus"}')).toBeNull();
    expect(parseServerMsg('{"type":"welcome","supervisor_version":"1","features":[1]}')).toBeNull();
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
