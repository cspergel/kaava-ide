// @vitest-environment jsdom
// Customize → Phone's pairing (the phone companion plan, Task 6), with the supervisor's own fixture
// (crates/kaava-ipc/fixtures/pair_msgs.json): Phone off by default and its switch; Pair a phone
// sends one `pair_start`; the offer shows the code and, once an address is typed, a QR whose link
// carries the secret in its fragment only; the six digits and the name, with Pair sending the name
// and Cancel the offer's cancel; the secret and the code gone from the page once the step moves on;
// closing the panel cancels a live offer; Revoke and Unpair all take two taps; a malformed message
// is not taken.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/pair_msgs.json';
import serveFixtures from '../../../../crates/kaava-ipc/fixtures/serve_msgs.json';
import pushFixtures from '../../../../crates/kaava-ipc/fixtures/phone_push_msgs.json';
import { mount } from '../testing/render';
import { world } from '../testing/status-world';
import { phoneStartLink } from '../phoneStart';
import { Overlays } from './mount';
import { originOk, pairUrl, parsePairMsg, phonePair, pushWords, take } from './phonePair';
import { parseServeMsg, takeServe } from './PhoneServe';
import { qrPath } from './phoneQr';

const fx = (name: string): Record<string, unknown> => fixtures.server.find((e) => e.name === name)!.json as Record<string, unknown>;
const SECRET = 'pc3hxgTOHIqP9Rw3ZkwZ9A';

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  Object.assign(phoneStartLink, { on: false, pairOn: false, serveOn: false, pushOn: false, send: null, raw: null, take: null });
  phonePair.testing.value = null;
  phoneStartLink.phoneOn.value = false;
  phonePair.step.value = null;
  phonePair.devices.value = null;
  phonePair.serve.value = null;
  localStorage.clear();
  vi.useRealTimers();
});

async function open(phoneOn = true, serveOn = false) {
  const w = world({ App: [1] });
  const raw = vi.fn();
  const set = vi.fn();
  Object.assign(phoneStartLink, { pairOn: true, serveOn, raw, send: set });
  phoneStartLink.phoneOn.value = phoneOn;
  const m = mount(<Overlays store={w.store} actions={w.actions} />);
  unmounts.push(m.unmount);
  w.store.overlay.value = { kind: 'phone', anchor: { left: 0, top: 0, right: 10, bottom: 10 } };
  await vi.waitFor(() => m.root.querySelector('.phone') ?? Promise.reject(new Error('not yet')), { timeout: 5000, interval: 5 });
  const q = <T extends Element = HTMLElement>(s: string): T | null => m.root.querySelector<T>(s);
  const sent = (): string[] => raw.mock.calls.map((c) => (c[0] as { type: string }).type);
  return { w, root: m.root, raw, set, q, sent };
}

const input = (el: HTMLInputElement, value: string): void => {
  el.value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
};

describe('the messages', () => {
  it('takes the fixture and refuses what does not check', () => {
    for (const e of fixtures.server) expect([e.name, parsePairMsg(JSON.stringify(e.json))?.type]).toEqual([e.name, e.json.type]);
    for (const bad of fixtures.strict) expect(parsePairMsg(JSON.stringify(bad))).toBeNull();
    expect(parsePairMsg(JSON.stringify({ ...fx('pair_offer'), secret: 'short' }))).toBeNull();
    expect(parsePairMsg(JSON.stringify({ ...fx('pair_offer'), code: 'abcdefghjk' }))).toBeNull();
    expect(parsePairMsg(JSON.stringify({ ...fx('pair_pending'), sas: '48291' }))).toBeNull();
    expect(take('{"type":"push_channels"}')).toBe(false);
  });

  it("puts the secret in the link's fragment only, and takes only an https address with nothing after the host", () => {
    const url = new URL(pairUrl('https://desk.tail1234.ts.net/', SECRET));
    expect([url.origin, url.pathname, url.search, url.hash]).toEqual(['https://desk.tail1234.ts.net', '/', '', `#pair=v1.${SECRET}.ts`]);
    for (const ok of ['https://desk.tail1234.ts.net', 'https://desk.tail1234.ts.net:8443', 'http://127.0.0.1:5000']) expect([ok, originOk(ok)]).toEqual([ok, true]);
    for (const bad of ['http://desk.tail1234.ts.net', 'https://desk/x', 'https://desk/?a', 'https://u:p@desk', 'desk.ts.net', 'javascript:alert(1)']) expect([bad, originOk(bad)]).toEqual([bad, false]);
  });
});

describe('Customize → Phone', () => {
  it('is off by default: no pairing until Phone is on, and the switch sends the setting', async () => {
    const p = await open(false);
    expect(p.q('[data-phone-on]')!.getAttribute('aria-checked')).toBe('false');
    expect(p.q('[data-pair-start]')).toBeNull();
    expect(p.sent()).toEqual(['phone_devices']);
    p.q<HTMLButtonElement>('[data-phone-on]')!.click();
    expect(p.set).toHaveBeenCalledWith('phone', 'on');
  });

  it('pairs: the code, the QR with the secret in its fragment, the six digits, then Pair with the name', async () => {
    const p = await open();
    p.q<HTMLButtonElement>('[data-pair-start]')!.click();
    expect(p.sent()).toEqual(['phone_devices', 'pair_start']);
    expect(take(JSON.stringify(fx('pair_offer')))).toBe(true);
    await vi.waitFor(() => p.q('[data-pair-code]') ?? Promise.reject(new Error('no offer shown')));
    expect(p.q('[data-pair-code]')!.textContent).toBe('ABCDE-FGHJK');
    expect(p.q('svg.ph-qr')).toBeNull(); // no address yet: no QR
    input(p.q<HTMLInputElement>('.ph-pair input[type="url"]')!, 'https://desk.tail1234.ts.net');
    await vi.waitFor(() => p.q('svg.ph-qr path') ?? Promise.reject(new Error('no QR')), { timeout: 5000, interval: 5 });
    expect(p.q('svg.ph-qr path')!.getAttribute('d')).toBe(qrPath(`https://desk.tail1234.ts.net/#pair=v1.${SECRET}.ts`).d);
    expect(p.q('[data-pair-left]')!.textContent).toMatch(/^\d+:\d\d$/);
    // The handshake finished on the phone.
    take(JSON.stringify(fx('pair_pending')));
    await vi.waitFor(() => p.q('[data-pair-sas]') ?? Promise.reject(new Error('no SAS')));
    expect(p.q('[data-pair-sas]')!.textContent).toBe('482 917');
    expect(p.root.textContent).not.toContain('ABCDE-FGHJK');
    expect(p.root.innerHTML).not.toContain(SECRET);
    expect(p.q('svg.ph-qr')).toBeNull();
    input(p.q<HTMLInputElement>('[data-pair-pending] input')!, '  Work phone ');
    p.q<HTMLButtonElement>('[data-pair-confirm]')!.click();
    expect(p.raw).toHaveBeenLastCalledWith({ type: 'pair_confirm', offer_id: 'po-0123456789abcdef', name: 'Work phone' });
    take(JSON.stringify(fx('pair_ended')));
    await vi.waitFor(() => p.q('[data-pair-ended="paired"]') ?? Promise.reject(new Error('not ended')));
  });

  it("another offer's messages are not this sheet's, and a refusal is said", async () => {
    const p = await open();
    p.q<HTMLButtonElement>('[data-pair-start]')!.click();
    take(JSON.stringify(fx('pair_offer')));
    take(JSON.stringify({ ...fx('pair_pending'), offer_id: 'po-other' }));
    expect(phonePair.step.value?.step).toBe('offer');
    take(JSON.stringify(fx('pair_ended_tries')));
    await vi.waitFor(() => p.q('[data-pair-ended="tries"]') ?? Promise.reject(new Error('not ended')));
    expect(p.root.textContent).toContain('5 times');
  });

  it('closing the panel cancels a live offer, and its secret goes with it', async () => {
    const p = await open();
    p.q<HTMLButtonElement>('[data-pair-start]')!.click();
    take(JSON.stringify(fx('pair_offer')));
    p.w.store.overlay.value = null;
    await vi.waitFor(() => (p.raw.mock.calls.some((c) => (c[0] as { type: string }).type === 'pair_cancel') ? true : Promise.reject(new Error('no cancel'))));
    expect(p.raw).toHaveBeenLastCalledWith({ type: 'pair_cancel', offer_id: 'po-0123456789abcdef' });
    expect(phonePair.step.value).toBeNull();
  });

  it('lists the paired phones; Revoke and Unpair all each take two taps', async () => {
    const p = await open();
    take(JSON.stringify(fx('phone_devices')));
    await vi.waitFor(() => p.q('[data-device]') ?? Promise.reject(new Error('no devices')));
    expect([...p.root.querySelectorAll('[data-device] .lbl')].map((e) => e.textContent)).toEqual(['iPhone (Safari)', 'Pixel']);
    expect(p.root.textContent).toContain('last connected never');
    p.q<HTMLButtonElement>('[data-revoke="ph-0123456789abcdef"]')!.click();
    expect(p.sent()).not.toContain('phone_revoke');
    await vi.waitFor(() => p.q('[data-revoke-confirm]') ?? Promise.reject(new Error('no confirm')));
    p.q<HTMLButtonElement>('[data-revoke-confirm]')!.click();
    expect(p.raw).toHaveBeenLastCalledWith({ type: 'phone_revoke', device_id: 'ph-0123456789abcdef' });
    p.q<HTMLButtonElement>('[data-unpair-all]')!.click();
    expect(p.sent()).not.toContain('phone_unpair_all');
    await vi.waitFor(() => p.q('[data-unpair-all-confirm]') ?? Promise.reject(new Error('no confirm')));
    p.q<HTMLButtonElement>('[data-unpair-all-confirm]')!.click();
    expect(p.raw).toHaveBeenLastCalledWith({ type: 'phone_unpair_all' });
  });
});

// ---- Tailscale (Task 7): the read-only Serve check, in words, with the command to copy ----
const serveFx = (name: string): string => JSON.stringify(serveFixtures.server.find((e) => e.name === name)!.json);
const PC_URL = 'https://pc.example-tailnet.ts.net';

describe('the Tailscale check', () => {
  it('reads every state of the fixture and refuses what does not check', () => {
    for (const e of serveFixtures.server) expect([e.name, parseServeMsg(JSON.stringify(e.json))?.serve.state]).toEqual([e.name, e.json.serve.state]);
    for (const bad of serveFixtures.strict) expect(parseServeMsg(JSON.stringify(bad))).toBeNull();
    const ready = serveFixtures.server.find((e) => e.name === 'ready')!.json;
    // Not a ts.net name, not https, or a command that is not the one: not taken.
    for (const url of ['https://evil.example', 'http://pc.example-tailnet.ts.net', 'https://pc.example-tailnet.ts.net.evil.example', 'https://pc.ts.net'])
      expect(parseServeMsg(JSON.stringify({ ...ready, serve: { ...ready.serve, url } })), url).toBeNull();
    const notSetUp = serveFixtures.server.find((e) => e.name === 'not_set_up')!.json;
    for (const command of ['tailscale serve reset', 'tailscale serve --bg 41234; calc', 'tailscale up'])
      expect(parseServeMsg(JSON.stringify({ ...notSetUp, serve: { ...notSetUp.serve, command } })), command).toBeNull();
  });

  it('is asked for on open and on Check again only, never on a timer', async () => {
    // Every interval and timeout the panel sets from here on is a fake one, run below for 30 minutes
    // (vi.waitFor keeps real ones of its own).
    vi.useFakeTimers({ toFake: ['setInterval', 'setTimeout'] });
    const p = await open(true, true);
    // Asked once the row's chunk is in (its answer is read only then).
    await vi.waitFor(() => (vi.advanceTimersByTime(20), p.q('[data-serve="checking"]') ?? Promise.reject(new Error('no row'))));
    expect(p.q('[data-serve="checking"]')!.textContent).toContain('Checking Tailscale');
    expect(p.sent()).toEqual(['phone_devices', 'phone_serve']);
    takeServe(serveFx('not_installed'));
    await vi.waitFor(() => (vi.advanceTimersByTime(20), p.q('[data-serve="not_installed"]') ?? Promise.reject(new Error('not shown'))));
    for (let i = 0; i < 30; i++) vi.advanceTimersByTime(60_000);
    vi.useRealTimers();
    expect(p.sent()).toEqual(['phone_devices', 'phone_serve']);
    p.q<HTMLButtonElement>('[data-serve-check]')!.click();
    expect(p.sent()).toEqual(['phone_devices', 'phone_serve', 'phone_serve']);
  });

  it('says not installed, with the download link opened only on its click', async () => {
    const p = await open(true, true);
    takeServe(serveFx('not_installed'));
    await vi.waitFor(() => p.q('[data-serve="not_installed"]') ?? Promise.reject(new Error('not shown')));
    expect(p.q('[data-serve] [role="status"]')!.textContent).toMatch(/^Tailscale not installed\./);
    expect(p.w.actions.openUrl).not.toHaveBeenCalled();
    p.q<HTMLButtonElement>('[data-serve-download]')!.click();
    expect(p.w.actions.openUrl).toHaveBeenCalledWith('https://tailscale.com/download');
    expect(p.q('[data-serve-command]')).toBeNull();
  });

  it('says Serve is not set up with the exact command and Copy, and names a moved port', async () => {
    const p = await open(true, true);
    takeServe(serveFx('not_set_up'));
    await vi.waitFor(() => p.q('[data-serve-command]') ?? Promise.reject(new Error('no command')));
    expect(p.q('[data-serve] [role="status"]')!.textContent).toMatch(/^Serve not set up: run this once/);
    expect(p.q('[data-serve-command]')!.textContent).toBe('tailscale serve --bg 41234');
    p.q<HTMLButtonElement>('[data-serve-copy]')!.click();
    expect(p.w.actions.copyText).toHaveBeenCalledWith('tailscale serve --bg 41234');
    // Copy is all: nothing is sent to run it.
    expect(p.sent()).toEqual(['phone_devices', 'phone_serve']);
    takeServe(serveFx('not_set_up_moved'));
    await vi.waitFor(() => (p.root.textContent?.includes('Port 40000 was taken, so Kaava now uses 41234') ? true : Promise.reject(new Error('no move'))));
    expect(p.root.textContent).toContain('to http://127.0.0.1:40000 now');
    expect(p.root.textContent).toContain('HTTPS certificates');
  });

  it('once ready, fills in the QR address itself, with a typed one as the fallback', async () => {
    const p = await open(true, true);
    takeServe(serveFx('ready'));
    await vi.waitFor(() => p.q('[data-serve="ready"]') ?? Promise.reject(new Error('not ready')));
    expect(p.q('[data-serve] [role="status"]')!.textContent).toBe(`Ready at ${PC_URL}.`);
    p.q<HTMLButtonElement>('[data-pair-start]')!.click();
    take(JSON.stringify(fx('pair_offer')));
    await vi.waitFor(() => p.q('svg.ph-qr path') ?? Promise.reject(new Error('no QR')), { timeout: 5000, interval: 5 });
    expect(p.q('[data-pair-origin]')!.textContent).toBe(PC_URL);
    expect(p.q('.ph-pair input[type="url"]')).toBeNull();
    expect(p.q('svg.ph-qr path')!.getAttribute('d')).toBe(qrPath(`${PC_URL}/#pair=v1.${SECRET}.ts`).d);
    // The fallback: another address, typed.
    p.q<HTMLButtonElement>('[data-pair-manual]')!.click();
    await vi.waitFor(() => p.q('.ph-pair input[type="url"]') ?? Promise.reject(new Error('no field')));
    input(p.q<HTMLInputElement>('.ph-pair input[type="url"]')!, 'https://desk.tail1234.ts.net');
    await vi.waitFor(() => (p.q('svg.ph-qr path')?.getAttribute('d') === qrPath(`https://desk.tail1234.ts.net/#pair=v1.${SECRET}.ts`).d ? true : Promise.reject(new Error('old QR'))), { timeout: 5000, interval: 5 });
  });

  it('is not asked for while Phone is off, nor by a supervisor without it', async () => {
    const off = await open(false, true);
    expect(off.sent()).toEqual(['phone_devices']);
    expect(off.q('[data-serve]')).toBeNull();
    for (const u of unmounts) u();
    unmounts = [];
    const old = await open(true, false);
    expect(old.sent()).toEqual(['phone_devices']);
    expect(old.q('[data-serve]')).toBeNull();
  });
});

// ---- Web Push (Task 10): per phone, whether its alerts are on, and Send test ----
const pfx = (name: string): Record<string, unknown> => pushFixtures.server.find((e) => e.name === name)!.json as Record<string, unknown>;
const utc = (t: number): string => new Date(t).toISOString().slice(11, 16);

describe("a phone's alerts", () => {
  it('takes the fixture with push, and refuses a push of another shape', () => {
    expect(parsePairMsg(JSON.stringify(pfx('phone_devices_push')))?.type).toBe('phone_devices');
    expect(parsePairMsg(JSON.stringify(pfx('pair_refused_no_push')))?.type).toBe('pair_refused');
    const d = (pfx('phone_devices_push').devices as Record<string, unknown>[])[0];
    for (const push of [{}, { since: -1 }, { since: 1, last: { state: 'maybe', at: 1 } }, { since: 1, last: { state: 'sent', at: 1, detail: 3 } }, 'on']) {
      expect(parsePairMsg(JSON.stringify({ type: 'phone_devices', devices: [{ ...d, push }] })), JSON.stringify(push)).toBeNull();
    }
  });

  it('says on since when and the last send, or off and where to turn them on', () => {
    const [a, b, c] = (parsePairMsg(JSON.stringify(pfx('phone_devices_push'))) as { devices: Parameters<typeof pushWords>[0][] }).devices;
    expect(pushWords(a, utc)).toBe('Alerts on since 14:23 · last sent 14:25');
    expect(pushWords(b, utc)).toBe('Alerts on since 14:23 · failed 14:26: HTTP 403');
    expect(pushWords(c, utc)).toBe('Alerts off (turn them on in the Kaava app on the phone)');
  });

  it('shows Send test only with the feature and only for a phone whose alerts are on; one tap sends one test to that phone', async () => {
    const { root, raw, q } = await open();
    take(JSON.stringify(pfx('phone_devices_push')));
    await vi.waitFor(() => expect(root.querySelectorAll('[data-device]')).toHaveLength(3), { timeout: 5000, interval: 5 });
    // An older supervisor (no phone_push): no word about alerts, and no button.
    expect(root.querySelectorAll('[data-push-test]')).toHaveLength(0);
    expect(root.textContent).not.toContain('Alerts');
    phoneStartLink.pushOn = true;
    phonePair.devices.value = [...phonePair.devices.value!];
    await vi.waitFor(() => expect(root.querySelectorAll('[data-push-test]')).toHaveLength(2), { timeout: 5000, interval: 5 });
    expect(q('[data-push-test="ph-00000000000000aa"]')).toBeNull();
    expect(q('[data-push="ph-00000000000000aa"]')!.textContent).toBe('Alerts off (turn them on in the Kaava app on the phone)');
    raw.mockClear();
    q<HTMLButtonElement>('[data-push-test="ph-0123456789abcdef"]')!.click();
    expect(raw.mock.calls.map((c) => c[0])).toEqual([pushFixtures.client.find((e) => e.name === 'phone_push_test')!.json]);
    // While it waits, a second tap sends nothing more.
    await vi.waitFor(() => expect(q<HTMLButtonElement>('[data-push-test="ph-0123456789abcdef"]')!.disabled).toBe(true), { timeout: 5000, interval: 5 });
    // The PC refuses: said by that phone.
    take(JSON.stringify(pfx('pair_refused_no_push')));
    await vi.waitFor(() => expect(q('[data-push="ph-0123456789abcdef"]')!.textContent).toContain('Alerts are off on that phone'), { timeout: 5000, interval: 5 });
    expect(q('[data-push="ph-fedcba9876543210"]')!.textContent).not.toContain('Alerts are off on that phone');
  });
});
