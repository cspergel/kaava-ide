// @vitest-environment jsdom
// Alerts on the phone (the phone companion plan, Task 10): the PC's `phone_push` held to
// crates/kaava-ipc/fixtures/phone_push_msgs.json both ways, sent as it is (bridge_allow.json's `own`);
// the permission asked only on the user's tap, never on load; the in-app browser or Safari tab told
// "Add to Home Screen to get alerts" with no switch; nothing sent while the channel is down; Turn off
// says so to the PC; and a tapped notification opens its session.
import { options, render } from 'preact';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import allow from '../../../crates/kaava-ipc/fixtures/bridge_allow.json';
import fixtures from '../../../crates/kaava-ipc/fixtures/phone_push_msgs.json';
import { parsePushState, pushOut, sessionFromHash } from './alerts';
import { parseInMsg } from './bridge';
import { FakeTransport, welcomePhone } from './fake';
import { createPhone, type Phone } from './phone';
import { utc } from './testing';
import { App } from './ui/App';
import type { PushEnv } from './ui/Alerts';

options.debounceRendering = (cb) => cb();
const WAIT = { timeout: 5000, interval: 5 };
type Fixture = { name: string; json: Record<string, unknown> };
const fx = (side: 'server' | 'client', name: string): Record<string, unknown> => (fixtures[side] as Fixture[]).find((f) => f.name === name)!.json;
const ON = fx('server', 'phone_push_on');
const OFF = fx('server', 'phone_push_off');
const SUB = (fx('client', 'phone_push_subscribe').subscription as { endpoint: string; p256dh: string; auth: string });

describe('the messages', () => {
  it("parses the PC's phone_push to exactly itself, and nothing like it", () => {
    for (const f of (fixtures.server as Fixture[]).filter((x) => x.json.type === 'phone_push')) expect([f.name, parseInMsg(JSON.stringify(f.json))]).toEqual([f.name, f.json]);
    for (const bad of [{ ...ON, on: 'yes' }, { ...ON, key: 'not base64url!' }, { ...ON, key: 7 }, { ...ON, refused: 'busy' }, { ...ON, endpoint: 'https://x' }, { type: 'phone_push', on: true }]) expect(parsePushState(bad as Record<string, unknown>), JSON.stringify(bad)).toBeNull();
  });

  it("sends the phone's three exactly as the fixture writes them, each the role's own (sent as it is), never a device", () => {
    expect(pushOut.state()).toEqual(fx('client', 'phone_push_state'));
    expect(pushOut.subscribe({ ...SUB, ...({ expirationTime: null } as object) } as typeof SUB)).toEqual(fx('client', 'phone_push_subscribe'));
    expect(pushOut.unsubscribe()).toEqual(fx('client', 'phone_push_unsubscribe'));
    const rule = new Map((allow.messages as Array<{ rule: string; json: { type: string } }>).map((m) => [m.json.type, m.rule]));
    expect(rule.get('phone_push')).toBe('own');
  });

  it('reads a tapped notification\'s address, and never the pairing fragment', () => {
    expect(sessionFromHash('#session=7')).toBe(7);
    expect(sessionFromHash('#session=0')).toBe(0);
    expect(sessionFromHash('#session=4294967295')).toBe(4294967295);
    for (const bad of ['#session=4294967296', '#session=-1', '#session=7x', '#pair=v1.abc.t', '', '#session=']) expect([bad, sessionFromHash(bad)]).toEqual([bad, null]);
  });
});

let root: HTMLElement;
beforeEach(() => {
  root = document.createElement('div');
  document.body.append(root);
});
afterEach(() => {
  render(null, root);
  root.remove();
});
const $$ = (sel: string): HTMLElement[] => [...root.querySelectorAll<HTMLElement>(sel)];
const buttons = (text: string): HTMLButtonElement[] => $$('button').filter((b) => b.textContent === text) as HTMLButtonElement[];
const text = (): string => root.textContent ?? '';

class FakeEnv implements PushEnv {
  asked = 0;
  subscribed: Uint8Array[] = [];
  unsubscribed = 0;
  constructor(public isInstalled = true, public isSupported = true, public answer: 'granted' | 'denied' | 'default' = 'granted') {}
  installed(): boolean {
    return this.isInstalled;
  }
  supported(): boolean {
    return this.isSupported;
  }
  request(): Promise<'granted' | 'denied' | 'default'> {
    this.asked += 1;
    return Promise.resolve(this.answer);
  }
  subscribe(key: Uint8Array) {
    this.subscribed.push(key);
    return Promise.resolve(SUB);
  }
  unsubscribe(): Promise<void> {
    this.unsubscribed += 1;
    return Promise.resolve();
  }
}

const pushes = (t: FakeTransport) => t.sent.filter((m) => m.type === 'phone_push');

function live(env: PushEnv, features = ['signals', 'phone_push']): { phone: Phone; t: FakeTransport } {
  const phone = createPhone({ clock: utc, now: () => Date.UTC(2026, 10, 27, 14, 0) });
  const t = new FakeTransport();
  phone.attach(t);
  t.deliver(welcomePhone(features));
  t.deliver({ type: 'state', restore_mode: 'tabs', retention_days: 7, tabs: [], settings: {} });
  render(<App phone={phone} pushEnv={env} />, root);
  return { phone, t };
}

describe('alerts', () => {
  it('asks the PC once a channel, only when it lists phone_push, and never asks the browser on load', async () => {
    const env = new FakeEnv();
    const { t } = live(env);
    expect(pushes(t)).toEqual([fx('client', 'phone_push_state')]);
    t.deliver(OFF);
    await vi.waitFor(() => expect(buttons('Turn on alerts')).toHaveLength(1), WAIT);
    expect([env.asked, env.subscribed.length]).toEqual([0, 0]);
    render(null, root);
    const other = live(new FakeEnv(), ['signals']);
    expect(pushes(other.t)).toEqual([]);
    expect(text()).not.toContain('alerts');
  });

  it('turns on with one tap: the permission once, the subscription with the PC\'s key, sent as the fixture writes it', async () => {
    const env = new FakeEnv();
    const { t } = live(env);
    t.deliver(OFF);
    await vi.waitFor(() => expect(buttons('Turn on alerts')).toHaveLength(1), WAIT);
    buttons('Turn on alerts')[0].click();
    await vi.waitFor(() => expect(pushes(t)).toHaveLength(2), WAIT);
    expect(env.asked).toBe(1);
    expect(env.subscribed).toHaveLength(1);
    expect(env.subscribed[0].length).toBe(65);
    expect(env.subscribed[0][0]).toBe(4);
    expect(pushes(t)[1]).toEqual(fx('client', 'phone_push_subscribe'));
    t.deliver(ON);
    await vi.waitFor(() => expect(buttons('Turn off alerts')).toHaveLength(1), WAIT);
    expect(text()).toContain('Alerts on');
    // Turn off: the browser's subscription goes, and the PC is told.
    buttons('Turn off alerts')[0].click();
    await vi.waitFor(() => expect(pushes(t)).toHaveLength(3), WAIT);
    expect(env.unsubscribed).toBe(1);
    expect(pushes(t)[2]).toEqual(fx('client', 'phone_push_unsubscribe'));
    expect(env.asked).toBe(1);
  });

  it('in Safari\'s tab or an in-app browser: "Add to Home Screen to get alerts", and no switch', async () => {
    for (const env of [new FakeEnv(false, true), new FakeEnv(true, false), new FakeEnv(false, false)]) {
      const { t } = live(env);
      t.deliver(OFF);
      await vi.waitFor(() => expect(text()).toContain('Add to Home Screen to get alerts'), WAIT);
      expect([...buttons('Turn on alerts'), ...buttons('Turn off alerts')]).toEqual([]);
      expect(env.asked).toBe(0);
      render(null, root);
    }
  });

  it('a denied permission is said, and nothing is subscribed or sent', async () => {
    const env = new FakeEnv(true, true, 'denied');
    const { t } = live(env);
    t.deliver(OFF);
    await vi.waitFor(() => expect(buttons('Turn on alerts')).toHaveLength(1), WAIT);
    buttons('Turn on alerts')[0].click();
    await vi.waitFor(() => expect(text()).toContain('Notifications are blocked for Kaava in Settings.'), WAIT);
    expect([env.subscribed.length, pushes(t).length]).toEqual([0, 1]);
  });

  it("the PC's refusal is said in words", async () => {
    const env = new FakeEnv();
    const { t } = live(env);
    t.deliver(fx('server', 'phone_push_refused_host'));
    await vi.waitFor(() => expect(text()).toContain("The PC won't send to this phone's push service."), WAIT);
  });

  it('with the channel down, the switch is off and a tap sends nothing; the reply waits for a new channel', async () => {
    const env = new FakeEnv();
    const { phone, t } = live(env);
    t.deliver(OFF);
    await vi.waitFor(() => expect(buttons('Turn on alerts')).toHaveLength(1), WAIT);
    t.drop();
    await vi.waitFor(() => expect(buttons('Turn on alerts')[0].disabled).toBe(true), WAIT);
    buttons('Turn on alerts')[0].click();
    expect(env.asked).toBe(0);
    expect(phone.sendPush(pushOut.unsubscribe())).toBe(false);
    expect(pushes(t)).toHaveLength(1);
    expect(text()).toContain('Alerts can be changed once the PC is connected.');
  });
});

describe("the browser's subscription", () => {
  type Sub = { key: number[]; gone: boolean; options: { applicationServerKey: ArrayBuffer | null }; unsubscribe(): Promise<boolean>; toJSON(): unknown };
  function fakeWindow(kept: number[] | null, refuseFirst = false) {
    const log: string[] = [];
    let current: Sub | null = null;
    const make = (key: number[]): Sub => ({
      key,
      gone: false,
      options: { applicationServerKey: new Uint8Array(key).buffer },
      unsubscribe() {
        this.gone = true;
        log.push(`unsubscribe ${this.key[0]}`);
        if (current === this) current = null;
        return Promise.resolve(true);
      },
      toJSON: () => ({ endpoint: `https://web.push.apple.com/k${key[0]}`, keys: { p256dh: 'P', auth: 'A' } }),
    });
    if (kept) current = make(kept);
    let refused = !refuseFirst;
    const pushManager = {
      getSubscription: () => Promise.resolve(current),
      subscribe: (o: { applicationServerKey: Uint8Array }) => {
        const key = [...o.applicationServerKey];
        if (!refused) {
          refused = true;
          log.push('subscribe refused');
          return Promise.reject(new Error('InvalidStateError'));
        }
        log.push(`subscribe ${key[0]}`);
        current = make(key);
        return Promise.resolve(current);
      },
    };
    const w = { navigator: { serviceWorker: { ready: Promise.resolve({ pushManager }) } }, PushManager: class {}, Notification: { requestPermission: () => Promise.resolve('granted') }, matchMedia: () => ({ matches: true }) };
    return { w: w as unknown as Window & typeof globalThis, log };
  }

  it('reuses a subscription made with the same key, and replaces one made with another (Unpair all made a new key)', async () => {
    const { browserPushEnv } = await import('./ui/Alerts');
    const same = fakeWindow([4, 1]);
    expect(await browserPushEnv(same.w).subscribe(new Uint8Array([4, 1]))).toEqual({ endpoint: 'https://web.push.apple.com/k4', p256dh: 'P', auth: 'A' });
    expect(same.log).toEqual([]);
    const other = fakeWindow([9, 9]);
    expect((await browserPushEnv(other.w).subscribe(new Uint8Array([4, 1]))).endpoint).toBe('https://web.push.apple.com/k4');
    expect(other.log).toEqual(['unsubscribe 9', 'subscribe 4']);
    // The boundary: a key one byte longer is another key.
    const longer = fakeWindow([4, 1, 0]);
    await browserPushEnv(longer.w).subscribe(new Uint8Array([4, 1]));
    expect(longer.log).toEqual(['unsubscribe 4', 'subscribe 4']);
  });

  it('a subscribe the browser refuses (an old key it still holds) drops the old one and tries once more, never more', async () => {
    const { browserPushEnv } = await import('./ui/Alerts');
    const f = fakeWindow(null, true);
    expect((await browserPushEnv(f.w).subscribe(new Uint8Array([4, 1]))).endpoint).toBe('https://web.push.apple.com/k4');
    expect(f.log).toEqual(['subscribe refused', 'subscribe 4']);
  });
});

describe('a tapped notification', () => {
  it("opens its session once the PC names it, and only that one", () => {
    const phone = createPhone({ clock: utc, now: () => Date.UTC(2026, 10, 27, 14, 0) });
    const t = new FakeTransport();
    phone.openWhenKnown(7);
    phone.attach(t);
    t.deliver(welcomePhone(['signals']));
    t.deliver({ type: 'state', restore_mode: 'tabs', retention_days: 7, tabs: [], settings: {} });
    expect(phone.open.value).toBeNull();
    const s = (id: number) => ({ session_id: id, title: `S0${id}`, program: 'claude', alive: true, exit_code: null, cwd: 'C:\\work\\App' });
    t.deliver({ type: 'sessions', sessions: [s(2)] });
    expect(phone.open.value).toBeNull();
    t.deliver({ type: 'sessions', sessions: [s(2), s(7)] });
    expect(phone.open.value).toBe(7);
    // Asked again for a session already known: at once.
    phone.openWhenKnown(2);
    expect(phone.open.value).toBe(2);
  });
});
