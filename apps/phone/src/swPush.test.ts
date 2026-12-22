// The service worker's alerts (public/sw.js; the phone companion plan, Task 10), run in a sandbox with
// a stand-in `self`: a push shows the PC's words exactly (crates/kaava-ipc/fixtures/phone_push_msgs.json's
// payloads), a payload it can't read still shows a plain one, and a tap opens the right session.
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { describe, expect, it } from 'vitest';
import pushFixtures from '../../../crates/kaava-ipc/fixtures/phone_push_msgs.json';

const SOURCE = readFileSync(new URL('../public/sw.js', import.meta.url), 'utf8');
const ORIGIN = 'https://desk.tail1234.ts.net';

type Shown = { title: string; options: { body: string; tag: string; data: { session: number | null; kind?: string; link?: string } } };
type Client = { url: string; posted: unknown[]; focused: number; postMessage(m: unknown): void; focus(): Promise<void> };

function pushWorker(clientUrls: string[] = [], refuse: (u: string) => boolean = () => false) {
  const handlers = new Map<string, (e: unknown) => void>();
  const shown: Shown[] = [];
  const opened: string[] = [];
  const clients: Client[] = clientUrls.map((url) => ({
    url,
    posted: [] as unknown[],
    focused: 0,
    postMessage(m) {
      this.posted.push(m);
    },
    async focus() {
      this.focused += 1;
      // A focus refused (no user activation) must not stop the tap's work.
      throw new Error('not allowed');
    },
  }));
  const self = {
    location: { origin: ORIGIN },
    addEventListener: (type: string, fn: (e: unknown) => void) => handlers.set(type, fn),
    skipWaiting: () => {},
    registration: { showNotification: async (title: string, options: Shown['options']) => void shown.push({ title, options }) },
    clients: { claim: async () => {}, matchAll: async () => clients, openWindow: async (u: string) => {
      opened.push(u);
      if (refuse(u)) throw new Error('not allowed');
    } },
  };
  runInNewContext(SOURCE, { self, caches: {}, fetch: () => Promise.reject(new Error('no')), Response: {}, URL });
  const fire = async (type: string, event: Record<string, unknown>): Promise<void> => {
    const waits: Promise<unknown>[] = [];
    handlers.get(type)!({ ...event, waitUntil: (p: Promise<unknown>) => waits.push(p) });
    await Promise.all(waits);
  };
  const push = (data: { json(): unknown } | null) => fire('push', { data });
  const text = (t: string) => ({ json: () => JSON.parse(t) as unknown });
  const click = async (n: Shown) => {
    let closed = false;
    await fire('notificationclick', { notification: { data: n.options.data, close: () => (closed = true) } });
    return closed;
  };
  return { push, text, click, shown, opened, clients };
}

const payload = (name: string) => (pushFixtures.payload as Array<{ name: string; json: Record<string, unknown> }>).find((p) => p.name === name)!.json;

describe("the service worker's alerts", () => {
  it("shows the PC's payload exactly: its title and words, tagged by session, nothing else", async () => {
    const w = pushWorker();
    await w.push(w.text(JSON.stringify({ ...payload('done'), prompt: 'MARKER-PROMPT fix the tests', file: 'C:\\secret\\MARKER.txt' })));
    expect(w.shown).toEqual([{ title: 'Kaava', options: { body: 'App · S02 Done', tag: 'kaava-7', data: { session: 7 } } }]);
    expect(JSON.stringify(w.shown)).not.toContain('MARKER');
    await w.push(w.text(JSON.stringify(payload('test'))));
    expect(w.shown[1]).toEqual({ title: 'Kaava', options: { body: 'Kaava · a test message: push works', tag: 'kaava-test', data: { session: null } } });
  });

  it('a payload it cannot read still shows one plain notification (iOS needs one per push), never a guess', async () => {
    const w = pushWorker();
    const bad = [null, w.text('not json'), w.text('[1]'), w.text('{"title":"Kaava"}'), w.text(JSON.stringify({ title: 'K', body: 'x'.repeat(513) }))];
    for (const b of bad) await w.push(b);
    expect(w.shown.map((s) => [s.title, s.options.body, s.options.data.session])).toEqual(bad.map(() => ['Kaava', 'Something changed: open Kaava', null]));
    // A session number out of range: the words, and no session to open.
    await w.push(w.text(JSON.stringify({ title: 'Kaava', body: 'App · S02 Done', session: -1 })));
    expect(w.shown[5].options).toEqual({ body: 'App · S02 Done', tag: 'kaava-test', data: { session: null } });
    // The boundary: 512 characters of words and session 0 are taken as they are.
    await w.push(w.text(JSON.stringify({ title: 'Kaava', body: 'y'.repeat(512), session: 0 })));
    expect(w.shown[6].options).toEqual({ body: 'y'.repeat(512), tag: 'kaava-0', data: { session: 0 } });
  });

  it("a tap tells this origin's open window which session to open, and focuses it; the notification closes", async () => {
    const w = pushWorker(['https://example.com/', `${ORIGIN}/`]);
    await w.push(w.text(JSON.stringify(payload('done'))));
    expect(await w.click(w.shown[0])).toBe(true);
    expect(w.clients[1].posted).toEqual([{ type: 'kaava-open', session: 7 }]);
    expect(w.clients[1].focused).toBe(1);
    expect(w.clients[0].posted).toEqual([]);
    expect(w.opened).toEqual([]);
  });

  it('a tap with no window of this origin opens one at the session (a test opens the app)', async () => {
    const w = pushWorker(['https://example.com/']);
    await w.push(w.text(JSON.stringify(payload('done'))));
    await w.click(w.shown[0]);
    await w.push(w.text(JSON.stringify(payload('test'))));
    await w.click(w.shown[1]);
    expect(w.opened).toEqual(['./#session=7', './']);
  });
});

// Kaava Remote (docs/design/phone-remote, section 11): a question is answered in Kaava, whatever asks.
describe("the service worker's Needs you", () => {
  it('opens Kaava at that tab, never Claude: a link in the payload is neither kept nor opened', async () => {
    for (const name of ['needs_you_permission', 'needs_you_question', 'needs_you_dialog']) {
      const w = pushWorker();
      const p = payload(name);
      await w.push(w.text(JSON.stringify(p)));
      expect(w.shown[0].options).toEqual({ body: p.body, tag: `kaava-${p.session}`, data: { session: p.session } });
      await w.click(w.shown[0]);
      expect(w.opened).toEqual([`./#session=${p.session}`]);
    }
  });
});
