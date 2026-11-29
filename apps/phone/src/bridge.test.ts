import { describe, expect, it } from 'vitest';
import allow from '../../../crates/kaava-ipc/fixtures/bridge_allow.json';
import phoneMsgs from '../../../crates/kaava-ipc/fixtures/phone_msgs.json';
import serverMsgs from '../../../crates/kaava-ipc/fixtures/server_msgs.json';
import { out, parseInMsg, parsePhoneMsg, versionWords } from './bridge';
import { pushOut } from './alerts';

type Fixture = { name: string; json: Record<string, unknown> };
const welcome = (phoneMsgs.bridge as Fixture[]).find((f) => f.name === 'welcome_phone')!.json;

describe("the companion's own messages (phone_msgs.json, lane P-B's)", () => {
  it("parses every bridge → phone fixture to exactly itself", () => {
    for (const f of phoneMsgs.bridge as Fixture[]) expect([f.name, parseInMsg(JSON.stringify(f.json))]).toEqual([f.name, f.json]);
  });

  it("sends the phone → bridge messages exactly as the fixtures write them", () => {
    const phone = Object.fromEntries((phoneMsgs.phone as Fixture[]).map((f) => [f.name, f.json]));
    expect(out.hello()).toEqual(phone.hello_phone);
    expect(out.ping()).toEqual(phone.ping);
  });

  it('refuses a near miss of each, never half-understood', () => {
    expect(parsePhoneMsg({ ...welcome, v: 0 })).toBeNull();
    expect(parsePhoneMsg({ ...welcome, v: 1.5 })).toBeNull();
    expect(parsePhoneMsg({ ...welcome, transport: 'lan' })).toBeNull();
    expect(parsePhoneMsg({ ...welcome, pc: 'away' })).toBeNull();
    expect(parsePhoneMsg({ ...welcome, features: ['a', 1] })).toBeNull();
    expect(parsePhoneMsg({ ...welcome, pc_name: undefined })).toBeNull();
    expect(parsePhoneMsg({ type: 'pc', state: 'asleep', at: -1 })).toBeNull();
    expect(parsePhoneMsg({ type: 'pc', state: 'asleep', at: 1.5 })).toBeNull();
    expect(parsePhoneMsg({ type: 'pc', state: 'off', at: 1 })).toBeNull();
    expect(parsePhoneMsg({ type: 'phone_refused', reason: 'too_old' })).toBeNull();
    expect(parsePhoneMsg({ type: 'act_refused', id: 7, reason: 'stale' })).toBeNull();
    expect(parsePhoneMsg({ type: 'act_refused', id: 'a1', reason: 'busy' })).toBeNull();
    expect(parsePhoneMsg({ type: 'rev', session_id: -1, rev: 1 })).toBeNull();
    expect(parsePhoneMsg({ type: 'rev', session_id: 3, rev: -1 })).toBeNull();
    expect(parsePhoneMsg({ type: 'rev', session_id: 0, rev: 0 })).toEqual({ type: 'rev', session_id: 0, rev: 0 });
  });

  it("parses the supervisor's own messages with the desktop's parser, and drops what it can't read", () => {
    for (const f of serverMsgs as Fixture[]) expect([f.name, parseInMsg(JSON.stringify(f.json))]).toEqual([f.name, f.json]);
    expect(parseInMsg('not json')).toBeNull();
    expect(parseInMsg('[1]')).toBeNull();
    expect(parseInMsg(JSON.stringify({ type: 'exited', session_id: -1, exit_code: 0 }))).toBeNull();
    expect(parseInMsg(JSON.stringify({ type: 'output' }))).toBeNull();
  });

  it('says the one thing to do on another major version, nothing on the same', () => {
    expect(versionWords(1)).toBeNull();
    expect(versionWords(2)).toBe('Reload the app: Kaava on the PC is newer.');
    expect(versionWords(0)).toBe('Update Kaava on the PC: this app is newer.');
  });

  it("asks only for what bridge_allow.json lets the role read as it is, never an action or a refused one", () => {
    const rule = new Map<string, string>();
    for (const m of allow.messages as Array<{ rule: string; json: { type: string } }>) rule.set(m.json.type, m.rule);
    const asks = [out.list(), out.loadState(), out.watchSignals(), out.watchReviews(), out.reviewOpen(2), out.reviewClose(2), out.watchCollisions(), out.watchUsage(), out.peekStart(3, 2), out.peekStop(3)];
    for (const m of asks) expect([m.type, rule.get(m.type)]).toEqual([m.type, 'read']);
    // The desktop's reader handshake (CM-A1) is refused from the phone: it never sends it.
    expect(rule.get('client_features')).toBe('refused');
    // And each ask is exactly a fixture's shape (the same keys).
    for (const m of asks) {
      const f = (allow.messages as Array<{ json: Record<string, unknown> }>).find((x) => x.json.type === m.type)!.json;
      expect([m.type, Object.keys(m).sort()]).toEqual([m.type, Object.keys(f).sort()]);
    }
    // Web Push's three (Task 10): the role's own, sent as it is; the bridge adds the paired device.
    for (const m of [pushOut.state(), pushOut.subscribe({ endpoint: 'https://web.push.apple.com/x', p256dh: 'K', auth: 'A' }), pushOut.unsubscribe()]) {
      expect([m.op, rule.get(m.type)]).toEqual([m.op, 'own']);
      expect('device' in m).toBe(false);
    }
  });
});
