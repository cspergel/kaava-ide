// @vitest-environment jsdom
// main.ts's review block (the review cards plan, Task 7), in jsdom with a fake WebSocket and Tauri
// (main.test.ts's way): `watch_reviews` once per connection, only to a supervisor that lists
// FEATURE_REVIEW; a Done or ended agent card's click asks for its review (`review_open`) and shows
// no other terminal; Approve is sent once; `reviewed` collapses the card; and Ask for changes is not
// offered while no composer is wired, even when the supervisor lists `compose`.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/review_msgs.json';
import type { SessionInfo } from './protocol';
import { REFIND_DELAY_MS } from './reconnect';
import INDEX_HTML from '../index.html?raw';
import { stubBrowser } from './testing/dom-terminal';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

type Listener = (ev: { data?: unknown }) => void;
class FakeSocket {
  static readonly OPEN = 1;
  static all: FakeSocket[] = [];
  readyState = 0;
  binaryType = '';
  sent: Array<Record<string, unknown>> = [];
  private listeners = new Map<string, Listener[]>();
  constructor(readonly url: string) {
    FakeSocket.all.push(this);
  }
  addEventListener(type: string, fn: Listener): void {
    this.listeners.set(type, [...(this.listeners.get(type) ?? []), fn]);
  }
  send(data: string): void {
    this.sent.push(JSON.parse(data) as Record<string, unknown>);
  }
  close(): void {
    this.readyState = 3;
  }
  private emit(type: string, ev: { data?: unknown } = {}): void {
    for (const fn of this.listeners.get(type) ?? []) fn(ev);
  }
  open(): void {
    this.readyState = FakeSocket.OPEN;
    this.emit('open');
  }
  receive(m: object): void {
    this.emit('message', { data: JSON.stringify(m) });
  }
  drop(): void {
    this.readyState = 3;
    this.emit('close');
  }
  /** The review messages sent so far, as `type id`. */
  reviews(): string[] {
    return this.sent.filter((m) => String(m.type).startsWith('review') || m.type === 'watch_reviews').map((m) => (m.session_id === undefined ? String(m.type) : `${m.type} ${m.session_id}`));
  }
}

const INDEX_BODY = INDEX_HTML.replace(/^[\s\S]*<body>|<\/body>[\s\S]*$/g, '').replace(/<script[\s\S]*?<\/script>/g, '');
const claude = (id: number, alive = true): SessionInfo => ({ session_id: id, title: `S0${id} · Claude`, program: 'claude', alive, exit_code: alive ? null : 0 });

async function start(features: string[]): Promise<FakeSocket> {
  vi.resetModules();
  FakeSocket.all = [];
  document.body.innerHTML = INDEX_BODY;
  await import('./main');
  const ws = await vi.waitFor(() => FakeSocket.all[0] ?? Promise.reject(new Error('no socket yet')));
  ws.open();
  ws.receive({ type: 'welcome', supervisor_version: '0.0.1', features });
  return ws;
}

/** Terminal `id`'s card in the rail, once the chrome has drawn it (a bounded wait). */
const card = async (id: number): Promise<HTMLButtonElement> =>
  vi.waitFor(() => document.querySelector<HTMLButtonElement>(`#rail [data-session-card="${id}"] .card-open`) ?? Promise.reject(new Error(`no card ${id}: ${document.querySelector('#rail')?.textContent}`)), { timeout: 2000, interval: 5 });
/** Its card, once it says it has a review (the chevron). */
const reviewable = async (id: number): Promise<HTMLButtonElement> =>
  vi.waitFor(async () => {
    const b = await card(id);
    return b.querySelector('.rv') ? b : Promise.reject(new Error(`card ${id} not reviewable: ${b.textContent}`));
  }, { timeout: 2000, interval: 5 });
const review = async (): Promise<HTMLElement> =>
  vi.waitFor(() => document.querySelector<HTMLElement>('#rail section.review') ?? Promise.reject(new Error('no review yet')), { timeout: 5000, interval: 5 });
const SHARED = fixtures.server.find((f) => f.name === 'review_shared')!.json;

beforeEach(() => {
  vi.stubGlobal('requestIdleCallback', () => 0);
  stubBrowser();
  vi.stubGlobal('WebSocket', FakeSocket);
  vi.stubGlobal('ResizeObserver', class { observe(): void {} disconnect(): void {} });
  vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => (cb(performance.now()), 0));
  vi.spyOn(console, 'warn').mockImplementation(() => {});
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("main.ts's review block", () => {
  it('sends `watch_reviews` once per connection to a supervisor that lists `review`, and never to one that does not', async () => {
    const ws = await start(['review']);
    ws.receive({ type: 'sessions', sessions: [claude(1)] });
    ws.receive({ type: 'sessions', sessions: [claude(1)] });
    expect(ws.reviews()).toEqual(['watch_reviews']);
    ws.drop();
    const again = await vi.waitFor(() => FakeSocket.all[1] ?? Promise.reject(new Error('no reconnect yet')), { timeout: REFIND_DELAY_MS + 2000 });
    again.open();
    again.receive({ type: 'welcome', supervisor_version: '0.0.1', features: [] });
    again.receive({ type: 'sessions', sessions: [claude(1)] });
    expect(again.reviews()).toEqual([]);
  });

  it("asks for an ended agent tab's review on its card's click, switches no terminal, approves once, and collapses on `reviewed`", async () => {
    const ws = await start(['review', 'compose', 'focus']);
    ws.receive({ type: 'sessions', sessions: [claude(1), claude(2, false)] });
    const focus = ws.sent.filter((m) => m.type === 'focus').length;
    (await reviewable(2)).click();
    expect(ws.reviews()).toEqual(['watch_reviews', 'review_open 2']);
    ws.receive({ ...SHARED, session_id: 2 });
    const p = await review();
    expect(p.textContent).toContain('Edited by S02');
    // Shown terminal unchanged: no focus message for another tab.
    expect(ws.sent.filter((m) => m.type === 'focus').length).toBe(focus);
    // `compose` listed and the composer wired (the controller plan, M1.3): an ended tab's card
    // offers Resume and send.
    expect([...p.querySelectorAll('button')].map((b) => b.textContent)).toEqual(['Approve', 'Resume and send', 'Open']);
    const approve = [...p.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent === 'Approve')!;
    approve.click();
    approve.click();
    expect(ws.reviews()).toEqual(['watch_reviews', 'review_open 2', 'review_approve 2']);
    ws.receive({ type: 'reviewed', session_id: 2, at: 1764166200000 });
    await vi.waitFor(() => (document.querySelector('#rail section.review') === null ? true : Promise.reject(new Error('still open'))), { timeout: 2000, interval: 5 });
    expect((await card(2)).querySelector('.rvd')?.textContent).toMatch(/^✓ Reviewed /);
  });

  it('offers no Ask for changes from a supervisor without compose; with it, Resume and send resumes the tab first and sends nothing', async () => {
    const ws = await start(['review', 'focus']);
    ws.receive({ type: 'sessions', sessions: [claude(1), claude(2, false)] });
    (await reviewable(2)).click();
    ws.receive({ ...SHARED, session_id: 2 });
    expect([...(await review()).querySelectorAll('button')].map((b) => b.textContent)).toEqual(['Approve', 'Open']);
  });

  it('Resume and send resumes the ended tab (its Resume check) and types nothing', async () => {
    const ws = await start(['review', 'compose', 'focus']);
    ws.receive({ type: 'sessions', sessions: [claude(1), claude(2, false)] });
    (await reviewable(2)).click();
    ws.receive({ ...SHARED, session_id: 2 });
    const resume = [...(await review()).querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent === 'Resume and send')!;
    resume.click();
    expect(ws.sent.filter((m) => m.type === 'resume_check' || m.type === 'compose')).toEqual([{ type: 'resume_check', session_id: 2 }]);
  });

  it('closes the review on a second click, and closes the one open before opening another', async () => {
    const ws = await start(['review']);
    ws.receive({ type: 'sessions', sessions: [claude(1), claude(2, false), claude(3, false)] });
    (await reviewable(2)).click();
    (await reviewable(3)).click();
    await vi.waitFor(async () => ((await card(3)).getAttribute('aria-expanded') === 'true' ? true : Promise.reject(new Error('not expanded'))), { timeout: 2000, interval: 5 });
    (await card(3)).click();
    expect(ws.reviews()).toEqual(['watch_reviews', 'review_open 2', 'review_close 2', 'review_open 3', 'review_close 3']);
  });

  it('draws a card seen in the last minute from its last review at once, then asks for the new one (V6)', async () => {
    // The clock moved on by `skew` (the real one runs too: the waits below use it).
    const real = Date.now.bind(Date);
    let skew = 0;
    vi.spyOn(Date, 'now').mockImplementation(() => real() + skew);
    const ws = await start(['review']);
    ws.receive({ type: 'sessions', sessions: [claude(1), claude(2, false)] });
    const drawn = (): boolean => document.querySelector('#rail section.review .rv-sec[data-sec="changes"]') !== null;
    const collapse = async (): Promise<void> => {
      (await card(2)).click();
      await vi.waitFor(async () => ((await card(2)).getAttribute('aria-expanded') === 'false' ? true : Promise.reject(new Error('still expanded'))), { timeout: 2000, interval: 5 });
      await new Promise((ok) => setTimeout(ok, 50)); // the slot's own cleanup, after its unmount
    };
    (await reviewable(2)).click();
    ws.receive({ ...SHARED, session_id: 2 });
    await vi.waitFor(() => (drawn() ? true : Promise.reject(new Error('not drawn'))), { timeout: 5000, interval: 5 });
    await collapse();
    // Seen 30 s ago: drawn from its last review with no message from the supervisor, which is
    // asked for the new one.
    skew += 30_000;
    const sent = ws.reviews().length;
    (await card(2)).click();
    await vi.waitFor(() => (drawn() ? true : Promise.reject(new Error('the card seen before is not drawn at once'))), { timeout: 500, interval: 5 });
    expect(ws.reviews().slice(sent)).toEqual(['review_open 2']);
    await collapse();
    // Closed over a minute ago: the shell ("Reading the review…") until the supervisor's comes.
    skew += 61_000;
    (await card(2)).click();
    await review();
    await new Promise((ok) => setTimeout(ok, 50));
    expect(drawn(), 'a review kept past its minute').toBe(false);
    ws.receive({ ...SHARED, session_id: 2 });
    await vi.waitFor(() => (drawn() ? true : Promise.reject(new Error('not drawn'))), { timeout: 2000, interval: 5 });
  }, 15_000);
});
