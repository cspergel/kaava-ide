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
import { mount } from '../testing/render';
import { world } from '../testing/status-world';
import { phoneStartLink } from '../phoneStart';
import { Overlays } from './mount';
import { originOk, pairUrl, parsePairMsg, phonePair, take } from './phonePair';
import { qrPath } from './phoneQr';

const fx = (name: string): Record<string, unknown> => fixtures.server.find((e) => e.name === name)!.json as Record<string, unknown>;
const SECRET = 'pc3hxgTOHIqP9Rw3ZkwZ9A';

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  Object.assign(phoneStartLink, { on: false, pairOn: false, send: null, raw: null, take: null });
  phoneStartLink.phoneOn.value = false;
  phonePair.step.value = null;
  phonePair.devices.value = null;
  localStorage.clear();
});

async function open(phoneOn = true) {
  const w = world({ App: [1] });
  const raw = vi.fn();
  const set = vi.fn();
  Object.assign(phoneStartLink, { pairOn: true, raw, send: set });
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
