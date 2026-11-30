// @vitest-environment jsdom
// No network in the PWA but the bridge (the phone companion plan, CP10 and PH10): the whole app
// run through a session (the workspace, a review, Peek, the background, a drop and a reconnect)
// with every way a page can reach the network replaced by a recorder. Nothing may be called: the
// only channel is the one handed to it (Task 6's will be the bridge's, on this origin).
import { options, render } from 'preact';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { FakeTransport } from './fake';
import { pump, rig } from './testing';
import { App } from './ui/App';

options.debounceRendering = (cb) => cb();

const calls: string[] = [];
const recorder = (name: string) =>
  function (this: unknown, ...args: unknown[]): never {
    calls.push(`${name} ${String(args[0])}`);
    throw new Error(`${name} called`);
  };

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  calls.length = 0;
});

describe('the network', () => {
  it('is never touched by the app: no fetch, XHR, WebSocket, EventSource, beacon, image or script load', async () => {
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null); // jsdom draws no canvas
    vi.stubGlobal('fetch', recorder('fetch'));
    vi.stubGlobal('XMLHttpRequest', recorder('XMLHttpRequest'));
    vi.stubGlobal('WebSocket', recorder('WebSocket'));
    vi.stubGlobal('EventSource', recorder('EventSource'));
    vi.stubGlobal('RTCPeerConnection', recorder('RTCPeerConnection'));
    Object.defineProperty(navigator, 'sendBeacon', { value: recorder('sendBeacon'), configurable: true });
    const added: string[] = [];
    const watch = new MutationObserver((ms) => {
      for (const m of ms) for (const n of m.addedNodes) if (n instanceof Element && n.matches('img, script, link, iframe, video, audio, source')) added.push(n.outerHTML);
    });
    watch.observe(document, { childList: true, subtree: true });

    const root = document.createElement('div');
    document.body.append(root);
    const r = rig();
    render(<App phone={r.phone} />, root);
    root.querySelectorAll<HTMLButtonElement>('button.row')[1].click();
    [...root.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent === 'Show the review')!.click();
    [...root.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent === 'Peek at its screen')!.click();
    r.pump();
    await vi.waitFor(() => (root.querySelector('.rv') && root.querySelector('canvas.pk-screen') ? true : Promise.reject(new Error('not yet'))), { timeout: 5000, interval: 5 });
    r.vis.set(true);
    r.vis.set(false);
    r.t.drop();
    const t2 = new FakeTransport();
    r.phone.attach(t2);
    pump(t2, { n: 0 });
    await new Promise((res) => setTimeout(res, 50));
    watch.disconnect();
    render(null, root);
    root.remove();

    expect(calls).toEqual([]);
    expect(added).toEqual([]);
    // It did run: the channel carried the whole session.
    expect(r.t.since()).toEqual(expect.arrayContaining(['hello_phone', 'load_state', 'list', 'review_open 2', 'peek_start 2', 'peek_stop 2']));
    expect(t2.since()).toContain('list');
  });

  it('the recorder itself catches a call (so the test above can fail)', () => {
    vi.stubGlobal('fetch', recorder('fetch'));
    expect(() => fetch('https://example.invalid/')).toThrow();
    expect(calls).toEqual(['fetch https://example.invalid/']);
  });
});
