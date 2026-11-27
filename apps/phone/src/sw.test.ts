// The service worker (public/sw.js), run in a sandbox with a stand-in `self`, `fetch` and
// `caches`: it touches this origin's GETs only; network first, the kept copy when the PC can't be
// reached; it keeps only the PC's own answers.
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { describe, expect, it } from 'vitest';

const SOURCE = readFileSync(new URL('../public/sw.js', import.meta.url), 'utf8');
const ORIGIN = 'https://desk.tail1234.ts.net';

function worker(net: (url: string) => Promise<{ ok: boolean; type: string; body: string; clone(): unknown }>) {
  const handlers = new Map<string, (e: unknown) => void>();
  const store = new Map<string, unknown>();
  const fetched: string[] = [];
  const self = {
    location: { origin: ORIGIN },
    addEventListener: (type: string, fn: (e: unknown) => void) => handlers.set(type, fn),
    skipWaiting: () => {},
    clients: { claim: async () => {} },
  };
  const caches = { open: async () => ({ put: async (req: { url: string }, res: unknown) => void store.set(req.url, res), match: async (req: { url: string }) => store.get(req.url) }) };
  const Response = { error: () => ({ error: true }) };
  const fetch = (req: { url: string }) => {
    fetched.push(req.url);
    return net(req.url);
  };
  runInNewContext(SOURCE, { self, caches, fetch, Response, URL });
  const request = async (url: string, method = 'GET'): Promise<{ handled: boolean; res?: unknown }> => {
    let answer: Promise<unknown> | undefined;
    const waits: Promise<unknown>[] = [];
    handlers.get('fetch')!({ request: { url, method }, respondWith: (p: Promise<unknown>) => (answer = p), waitUntil: (p: Promise<unknown>) => waits.push(p) });
    if (!answer) return { handled: false };
    const res = await answer;
    await Promise.all(waits);
    return { handled: true, res };
  };
  return { request, fetched, store };
}

const ok = (body: string, type = 'basic') => async () => ({ ok: true, type, body, clone() { return { body, copy: true }; } });

describe('the service worker', () => {
  it('leaves another origin and anything but a GET alone (no fetch of its own)', async () => {
    const w = worker(ok('x'));
    expect(await w.request('https://example.com/a.js')).toEqual({ handled: false });
    expect(await w.request('http://desk.tail1234.ts.net/a.js')).toEqual({ handled: false }); // another scheme is another origin
    expect(await w.request(`${ORIGIN}/api`, 'POST')).toEqual({ handled: false });
    expect(w.fetched).toEqual([]);
  });

  it("this origin's GET: from the PC first, and keeps a copy", async () => {
    const w = worker(ok('app'));
    const r = await w.request(`${ORIGIN}/assets/index.js`);
    expect(r.handled).toBe(true);
    expect((r.res as { body: string }).body).toBe('app');
    expect(w.store.get(`${ORIGIN}/assets/index.js`)).toEqual({ body: 'app', copy: true });
  });

  it('the PC unreachable: the kept copy; none kept: an error, never a guess', async () => {
    let up = true;
    const w = worker(async (url) => {
      if (!up) throw new Error('offline');
      return ok(url)();
    });
    await w.request(`${ORIGIN}/`);
    up = false;
    expect((await w.request(`${ORIGIN}/`)).res).toEqual({ body: `${ORIGIN}/`, copy: true });
    expect((await w.request(`${ORIGIN}/never.js`)).res).toEqual({ error: true });
  });

  it('keeps no answer that is not the PC\'s own (opaque or failed)', async () => {
    const w = worker(ok('x', 'opaque'));
    await w.request(`${ORIGIN}/a`);
    expect(w.store.size).toBe(0);
  });
});
