// The Chief of Staff's main-bundle state (state/cos.ts): watched only while a view is open (CS5),
// watched again after a reconnect, the leads sent with the watch, a dismissal, and the protocol's
// envelope check over the shared fixture (crates/kaava-ipc/fixtures/cos_msgs.json).
import { signal } from '@preact/signals';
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

// The E2E run (2026-11-28): after a supervisor restart the tabs had other ids (S03 became S02) and
// the client-only lead link was lost. It follows the session's key now, and is kept in this browser.
describe('the lead link', () => {
  it('follows its session key to the tab it is now, sends that with the watch, and survives a new window', () => {
    const kept = new Map<string, string>();
    vi.stubGlobal('localStorage', { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v) });
    const sessions = signal<readonly { id: number; key?: string }[]>([{ id: 3, key: 'k-lead' }]);
    const cos = createCos(() => 1, { sessions });
    const send = vi.fn();
    cos.connect(send, ['cos']);
    cos.setLeads('p', [{ lead: 'kaava-lead', session_id: 3, key: 'k-lead' }]);
    const off = cos.view('p', 'C:\\Work\\App');
    // The supervisor restarted: the same session is id 2 now, and another tab took id 3.
    sessions.value = [{ id: 3, key: 'k-other' }, { id: 2, key: 'k-lead' }];
    expect(cos.leads('p').map((l) => l.session_id)).toEqual([2]);
    expect(send.mock.calls.at(-1)![0]).toEqual({ type: 'watch_cos', project: 'C:\\Work\\App', leads: [{ lead: 'kaava-lead', session_id: 2 }] });
    off();
    // A new window: the link is found again by its key once the tab is listed, and names no tab before.
    const later = signal<readonly { id: number; key?: string }[]>([]);
    const again = createCos(() => 1, { sessions: later });
    expect(again.leads('p')).toEqual([]);
    later.value = [{ id: 5, key: 'k-lead' }];
    expect(again.leads('p')).toEqual([{ lead: 'kaava-lead', key: 'k-lead', session_id: 5 }]);
    expect(kept.get('kaava.cos.leads')).toBe('{"p":[{"lead":"kaava-lead","key":"k-lead"}]}');
    vi.unstubAllGlobals();
  });

  // E2E run 2 (2026-11-28): Resume gave the lead a new id and key, and the link (Build Map, the sheet) was lost.
  it('follows a Resume of the lead to its new tab, marked loaded, and watches with it', () => {
    const { cos, send } = setup();
    cos.setLeads('p', [{ lead: 'kaava-lead', session_id: 3, key: 'k-old', since: 900 }, { lead: 'kaava-api-lead', session_id: 4 }]);
    const off = cos.view('p', 'C:\\Work\\App');
    cos.resumed(3, 7, 'k-new');
    expect(cos.leads('p')).toEqual([{ lead: 'kaava-lead', session_id: 7, key: 'k-new', since: 900, loaded: 1000 }, { lead: 'kaava-api-lead', session_id: 4 }]);
    expect(send.mock.calls.at(-1)![0]).toEqual({ type: 'watch_cos', project: 'C:\\Work\\App', leads: [{ lead: 'kaava-lead', session_id: 7 }, { lead: 'kaava-api-lead', session_id: 4 }] });
    const n = send.mock.calls.length;
    cos.resumed(9, 10); // not a lead: nothing
    expect(send.mock.calls.length).toBe(n);
    off();
  });

  it("starts the lead's grace when the build prompt is filled, never at the pick (B9)", () => {
    const { cos } = setup();
    cos.setLeads('p', [{ lead: 'kaava-lead', session_id: 1 }]);
    expect(cos.leads('p')[0].since).toBeUndefined();
    cos.started('p', 5000);
    expect(cos.leads('p')[0].since).toBe(5000);
  });

  it("tells where a cos was read: a lead's worktree, or the project again", () => {
    const roots: Array<[string, string | null]> = [];
    const cos = createCos(() => 1, { onRoot: (k, r) => roots.push([k, r]) });
    cos.connect(vi.fn(), ['cos']);
    const off = cos.view('c:\\work\\app', 'C:\\Work\\App');
    cos.take({ type: 'cos', cos: { ...COS.cos, root: 'C:\\Work\\App\\.claude\\worktrees\\kaava-s01-cos-g' } });
    cos.take(COS);
    expect(roots).toEqual([['c:\\work\\app', 'C:\\Work\\App\\.claude\\worktrees\\kaava-s01-cos-g'], ['c:\\work\\app', null]]);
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
