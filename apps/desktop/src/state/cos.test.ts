// The Chief of Staff's main-bundle state (state/cos.ts): watched only while a view is open (CS5),
// watched again after a reconnect, the leads sent with the watch, a dismissal, and the protocol's
// envelope check over the shared fixture (crates/kaava-ipc/fixtures/cos_msgs.json).
import { describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/cos_msgs.json';
import { parseServerMsg } from '../protocol';
import { createCos, type CosMsg } from './cos';

const COS = fixtures.server.find((e) => e.name === 'cos')!.json as unknown as CosMsg;

function setup(): { cos: ReturnType<typeof createCos>; send: ReturnType<typeof vi.fn> } {
  const cos = createCos(() => 1000);
  const send = vi.fn();
  cos.connect(send, ['cos']);
  return { cos, send };
}

describe('the watch', () => {
  it('starts with the first view of a project and ends with its last; nothing is watched without one', () => {
    const { cos, send } = setup();
    expect(send).not.toHaveBeenCalled();
    const a = cos.view('c:\\work\\app', 'C:\\Work\\App');
    const b = cos.view('c:\\work\\app', 'C:\\Work\\App');
    expect(send.mock.calls).toEqual([[{ type: 'watch_cos', project: 'C:\\Work\\App' }]]);
    a();
    a(); // a release twice is one
    expect(send).toHaveBeenCalledTimes(1);
    b();
    expect(send.mock.calls[1]).toEqual([{ type: 'unwatch_cos', project: 'C:\\Work\\App' }]);
  });

  it('keeps a message only while a view of its project is open', () => {
    const { cos } = setup();
    cos.take(COS);
    expect(cos.byProject.value.size).toBe(0);
    const off = cos.view('c:\\work\\app', 'C:\\Work\\App');
    cos.take(COS);
    expect(cos.byProject.value.get('c:\\work\\app')).toBe(COS.cos);
    expect(cos.now.value).toBe(1000);
    off();
    expect(cos.byProject.value.size).toBe(0);
  });

  it('sends nothing while the supervisor does not list the feature; a reconnect watches what is open again', () => {
    const cos = createCos();
    const send = vi.fn();
    cos.connect(send, ['plan']);
    const off = cos.view('k', 'C:\\Work\\App');
    expect(send).not.toHaveBeenCalled();
    cos.connect(null, []);
    cos.connect(send, ['cos']);
    expect(send.mock.calls).toEqual([[{ type: 'watch_cos', project: 'C:\\Work\\App' }]]);
    off();
  });

  it('sends the leads the client knows, and again when they change while watched', () => {
    const { cos, send } = setup();
    cos.setLeads('k', [{ lead: 'kaava-lead', session_id: 1 }]);
    expect(send).not.toHaveBeenCalled();
    const off = cos.view('k', 'C:\\Work\\App');
    cos.setLeads('k', [{ lead: 'kaava-lead', session_id: 1 }, { lead: 'kaava-desktop-lead', session_id: 4 }]);
    expect(send.mock.calls.map((c) => c[0])).toEqual([
      { type: 'watch_cos', project: 'C:\\Work\\App', leads: [{ lead: 'kaava-lead', session_id: 1 }] },
      fixtures.client.find((e) => e.name === 'watch_cos')!.json,
    ]);
    off();
  });

  it("dismisses an offer as the fixture's messages say: Never for this, and Not now", () => {
    const { cos, send } = setup();
    const off = cos.view('k', 'C:\\Work\\App');
    cos.dismiss('k', 'tries:T04', true);
    cos.dismiss('k', 'R3', false);
    expect(send.mock.calls.slice(1).map((c) => c[0])).toEqual([fixtures.client.find((e) => e.name === 'offer_dismiss_never')!.json, fixtures.client.find((e) => e.name === 'offer_dismiss_not_now')!.json]);
    off();
  });
});

describe('the envelope', () => {
  it("parses the fixture's cos messages, and refuses one without its cos", () => {
    for (const e of fixtures.server.filter((x) => x.json.type === 'cos')) expect(parseServerMsg(JSON.stringify(e.json)), e.name).not.toBeNull();
    expect(parseServerMsg(JSON.stringify({ type: 'cos' }))).toBeNull();
    expect(parseServerMsg(JSON.stringify({ type: 'cos', cos: { project: 3 } }))).toBeNull();
  });
});
