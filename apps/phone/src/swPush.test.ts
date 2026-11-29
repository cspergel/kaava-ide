// The service worker's alerts (public/sw.js; the phone companion plan, Task 10), run in a sandbox with
// a stand-in `self`: a push shows the PC's words exactly (crates/kaava-ipc/fixtures/phone_push_msgs.json's
// payloads), a payload it can't read still shows a plain one, and a tap opens the right session.
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { describe, expect, it } from 'vitest';
import bridgeMsgs from '../../../crates/kaava-ipc/fixtures/bridge_msgs.json';
import pushFixtures from '../../../crates/kaava-ipc/fixtures/phone_push_msgs.json';
import { parsePushPayload } from './alerts';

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

// Phone approvals, the Claude path (the ACP plan's §2.7, Task X9; gates PA1, PA2).
describe("the service worker's Needs you: the tool in the words, the link never shown, a tap that opens it", () => {
  const LINK = 'https://claude.ai/code/session_01AbCdEfGhIjKlMnOpQrStUv?from=cli';
  const linkCases = bridgeMsgs.remote_link_cases as Array<{ url: string; ok: boolean }>;

  it("shows the PC's words exactly; the link is in the notification's data only, never in what is shown", async () => {
    const w = pushWorker();
    await w.push(w.text(JSON.stringify(payload('needs_you_permission'))));
    expect(w.shown[0]).toEqual({ title: 'Kaava', options: { body: 'App · S03 needs you · Bash', tag: 'kaava-3', data: { session: 3, kind: 'permission', link: LINK } } });
    expect(w.shown[0].title + w.shown[0].options.body).not.toContain('claude.ai');
    await w.push(w.text(JSON.stringify(payload('needs_you_question'))));
    expect(w.shown[1].options).toEqual({ body: 'App · S04 has a question', tag: 'kaava-4', data: { session: 4, kind: 'question', link: 'https://claude.ai/code/session_01AbC' } });
    await w.push(w.text(JSON.stringify(payload('needs_you_dialog'))));
    expect(w.shown[2].options.data).toEqual({ session: 5, kind: 'dialog' });
  });

  it('a hostile field is dropped (the same rule as alerts.ts parsePushPayload), the words still shown', async () => {
    for (const h of pushFixtures.payload_hostile) {
      const w = pushWorker();
      await w.push(w.text(JSON.stringify(h.json)));
      const want: Record<string, unknown> = { session: 3 };
      if (h.kind !== null) want.kind = h.kind;
      if (h.link !== null) want.link = h.link;
      expect([h.why, w.shown[0].options.data]).toEqual([h.why, want]);
      expect([h.why, w.shown[0].options.body]).toEqual([h.why, h.json.body]);
      const p = parsePushPayload(h.json);
      expect([h.why, p?.tool ?? null, p?.kind ?? null, p?.link ?? null]).toEqual([h.why, h.tool, h.kind, h.link]);
    }
  });

  it("PA2: each of bridge.rs's link fixtures: the worker opens only a good one; a bad one opens the session view", async () => {
    expect(linkCases.some((c) => c.ok) && linkCases.some((c) => !c.ok)).toBe(true);
    for (const c of linkCases) {
      const w = pushWorker();
      await w.push(w.text(JSON.stringify({ title: 'Kaava', body: 'App · S03 needs you · Bash', session: 3, tool: 'Bash', kind: 'permission', link: c.url })));
      await w.click(w.shown[0]);
      expect([c.url, w.opened]).toEqual([c.url, c.ok ? [c.url] : ['./#session=3&open=claude']]);
      expect([c.url, parsePushPayload({ title: 'Kaava', body: 'x', session: 3, kind: 'permission', link: c.url })?.link ?? null]).toEqual([c.url, c.ok ? c.url : null]);
    }
  });

  it("the link is checked again at the tap, whatever the notification's data says", async () => {
    const w = pushWorker();
    await w.click({ title: 'Kaava', options: { body: 'x', tag: 'kaava-3', data: { session: 3, kind: 'permission', link: 'https://claude.ai.example.com/code/s' } } });
    await w.click({ title: 'Kaava', options: { body: 'x', tag: 'kaava-3', data: { session: 3, kind: 'nope', link: LINK } } });
    expect(w.opened).toEqual(['./#session=3&open=claude', './#session=3']);
  });

  it('one tap, one window: the link alone, nothing else opened and no window told', async () => {
    const w = pushWorker([`${ORIGIN}/`]);
    await w.push(w.text(JSON.stringify(payload('needs_you_permission'))));
    expect(await w.click(w.shown[0])).toBe(true);
    expect(w.opened).toEqual([LINK]);
    expect(w.clients[0].posted).toEqual([]);
  });

  it('where opening the link fails, the app opens at the session with Open in Claude first', async () => {
    const w = pushWorker([], (u) => u.startsWith('https://claude.ai/'));
    await w.push(w.text(JSON.stringify(payload('needs_you_permission'))));
    await w.click(w.shown[0]);
    expect(w.opened).toEqual([LINK, './#session=3&open=claude']);
    const open = pushWorker([`${ORIGIN}/`], () => true);
    await open.push(open.text(JSON.stringify(payload('needs_you_permission'))));
    await open.click(open.shown[0]);
    expect(open.clients[0].posted).toEqual([{ type: 'kaava-open', session: 3, claude: true }]);
  });

  it('a session with no link: the tap opens its view (which says Remote Control is off), never a guess', async () => {
    const w = pushWorker();
    await w.push(w.text(JSON.stringify(payload('needs_you_permission_no_link'))));
    await w.click(w.shown[0]);
    expect(w.opened).toEqual(['./#session=3&open=claude']);
    // A Done is as before: the session, no Open in Claude first.
    await w.push(w.text(JSON.stringify(payload('done'))));
    await w.click(w.shown[1]);
    expect(w.opened[1]).toBe('./#session=7');
  });
});
