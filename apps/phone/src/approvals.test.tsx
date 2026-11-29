// @vitest-environment jsdom
// Phone approvals, the Claude path (the ACP plan's §2.7, Task X9): the session's waiting card
// ("Waiting: permission · Bash · `…`", from the Spy's lead tool, the command shown only here, any
// hidden character made visible), Open in Claude first and focused when a Needs you's tap opened
// the app, CP13's words when Remote Control is off, the tap's address, and the per-phone skip
// switch (off by default). Kaava answers nothing: nothing here sends a key or an answer.
import { options, render } from 'preact';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/phone_push_msgs.json';
import { tapFromHash, sessionFromHash, pushOut, parsePushState } from './alerts';
import { FakeTransport, welcomePhone } from './fake';
import { visibleText } from './model';
import { createPhone } from './phone';
import { rig, utc } from './testing';
import { App } from './ui/App';
import type { PushEnv } from './ui/Alerts';

options.debounceRendering = (cb) => cb();
const WAIT = { timeout: 5000, interval: 5 };
type Fixture = { name: string; json: Record<string, unknown> };
const fx = (side: 'server' | 'client', name: string): Record<string, unknown> => (fixtures[side] as Fixture[]).find((f) => f.name === name)!.json;
const LINK = 'https://claude.ai/code/session_01AbCdEfGhIjKlMnOpQrStUv?from=cli';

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
const text = (): string => root.textContent ?? '';

/** Session 3 needs you (the pretend bridge's workspace); the PC lists the Spy and links. */
function waitingRig() {
  const r = rig();
  r.t.deliver(welcomePhone(['signals', 'spy', 'remote_link']));
  r.pump();
  return r;
}

const spy = (id: number, tool: Record<string, unknown> | null) => ({ type: 'spy', session_id: id, spy: { lead: { ...(tool ? { tool } : {}), tools: 3 }, children: [], folded: { done: 0, failed: 0, lost: 0 } } });

describe('the waiting card', () => {
  it('watches the Spy when the PC lists it', () => {
    const r = waitingRig();
    expect(r.t.sent.map((m) => m.type)).toContain('watch_spy');
  });

  it('shows what a waiting session waits on, with its command, only while it needs you', async () => {
    const r = waitingRig();
    r.t.deliver(spy(3, { name: 'Bash', target: 'pnpm test --filter api', since: 1, waiting: 'permission prompt' }));
    r.phone.openSession(3);
    render(<App phone={r.phone} />, root);
    await vi.waitFor(() => expect($$('.waiting').map((p) => p.textContent)).toEqual(['Waiting: permission · Bash · pnpm test --filter api']), WAIT);
    expect($$('.waiting code').map((c) => c.textContent)).toEqual(['pnpm test --filter api']);
    // The Spy says it no longer waits: no card.
    r.t.deliver(spy(3, { name: 'Bash', target: 'pnpm test --filter api', since: 1 }));
    await vi.waitFor(() => expect($$('.waiting')).toEqual([]), WAIT);
    // A session that doesn't need you shows no card, whatever its tool says.
    r.t.deliver(spy(1, { name: 'Edit', target: 'src/a.ts', since: 1, waiting: 'permission prompt' }));
    r.phone.openSession(1);
    await vi.waitFor(() => expect(text()).toContain('S01'), WAIT);
    expect($$('.waiting')).toEqual([]);
  });

  it('a question and another dialog say their kind; agent text shows its hidden characters, as text', async () => {
    const r = waitingRig();
    r.t.deliver(spy(3, { name: 'AskUserQuestion', since: 1, waiting: 'input needed' }));
    r.phone.openSession(3);
    render(<App phone={r.phone} />, root);
    await vi.waitFor(() => expect($$('.waiting').map((p) => p.textContent)).toEqual(['Waiting: question · AskUserQuestion']), WAIT);
    r.t.deliver(spy(3, { name: 'Bash', target: 'rm -rf x‮<img src=x onerror=alert(1)>​', since: 1, waiting: 'plan approval' }));
    await vi.waitFor(() => expect($$('.waiting').map((p) => p.textContent)).toEqual(['Waiting: dialog · Bash · rm -rf x\\u{202e}<img src=x onerror=alert(1)>\\u{200b}']), WAIT);
    expect(root.querySelector('img')).toBeNull();
    expect(visibleText('a\u0007b⁦c')).toBe('a\\u{7}b\\u{2066}c');
  });
});

describe('Open in Claude first, from a Needs you tap', () => {
  it('opened from the tap: Open in Claude is first and focused, its link the session\'s own', async () => {
    const r = waitingRig();
    r.t.deliver({ type: 'remote_link', session_id: 3, url: LINK });
    r.phone.openWhenKnown(3, true);
    render(<App phone={r.phone} />, root);
    await vi.waitFor(() => expect($$('a.open')).toHaveLength(1), WAIT);
    const a = $$('a.open')[0] as HTMLAnchorElement;
    expect([a.textContent, a.getAttribute('href')]).toEqual(['Open in Claude', LINK]);
    expect(document.activeElement).toBe(a);
    // It comes before the session's actions and sections.
    const article = root.querySelector('article.session')!;
    const order = [...article.querySelectorAll('a.open, .waiting, section, button.act')];
    expect(order[0]).toBe(a);
    // Back, then opened as usual: the heading takes the focus again.
    r.phone.back();
    r.phone.openSession(3);
    await vi.waitFor(() => expect(document.activeElement?.tagName).toBe('H2'), WAIT);
  });

  it("Remote Control off for that session: CP13's words, and no link", async () => {
    const r = waitingRig();
    r.phone.openWhenKnown(3, true);
    render(<App phone={r.phone} />, root);
    await vi.waitFor(() => expect(text()).toContain("Remote Control isn't on for this session. Turn it on in Claude (/remote-control) on the PC."), WAIT);
    expect($$('a.open')).toEqual([]);
  });

  it("reads the tap's address: the session, and whether Open in Claude comes first", () => {
    expect(tapFromHash('#session=3&open=claude')).toEqual({ session: 3, claude: true });
    expect(tapFromHash('#session=3')).toEqual({ session: 3, claude: false });
    expect(sessionFromHash('#session=3&open=claude')).toBe(3);
    for (const bad of ['#session=3&open=chrome', '#session=3&open=claude&x', '#open=claude', '#session=&open=claude']) expect([bad, tapFromHash(bad)]).toEqual([bad, null]);
  });
});

class Env implements PushEnv {
  installed = () => true;
  supported = () => true;
  request = () => Promise.resolve('granted' as const);
  subscribe = () => Promise.resolve({ endpoint: 'https://web.push.apple.com/x', p256dh: 'P', auth: 'A' });
  unsubscribe = () => Promise.resolve();
}

describe('the skip switch (per phone, off by default)', () => {
  it('parses and sends as the fixtures write it', () => {
    expect(pushOut.skipLinked(true)).toEqual(fx('client', 'phone_push_skip_linked_on'));
    expect(pushOut.skipLinked(false)).toEqual(fx('client', 'phone_push_skip_linked_off'));
    expect(parsePushState(fx('server', 'phone_push_on_skip_linked'))).toEqual(fx('server', 'phone_push_on_skip_linked'));
    expect(parsePushState({ ...fx('server', 'phone_push_on'), skip_linked: false })).toBeNull();
  });

  it('shows only while alerts are on, off by default; one tap sends it once, and the PC\'s answer sets it', async () => {
    const phone = createPhone({ clock: utc, now: () => Date.UTC(2026, 10, 27, 14, 0) });
    const t = new FakeTransport();
    phone.attach(t);
    t.deliver(welcomePhone(['signals', 'phone_push']));
    t.deliver({ type: 'state', restore_mode: 'tabs', retention_days: 7, tabs: [], settings: {} });
    render(<App phone={phone} pushEnv={new Env()} />, root);
    t.deliver(fx('server', 'phone_push_off'));
    await vi.waitFor(() => expect(text()).toContain('Alerts off.'), WAIT);
    expect($$('label.skip')).toEqual([]);
    t.deliver(fx('server', 'phone_push_on'));
    await vi.waitFor(() => expect($$('label.skip input')).toHaveLength(1), WAIT);
    const box = $$('label.skip input')[0] as HTMLInputElement;
    expect(box.checked).toBe(false);
    box.click();
    const pushes = () => t.sent.filter((m) => m.type === 'phone_push');
    await vi.waitFor(() => expect(pushes().at(-1)).toEqual(fx('client', 'phone_push_skip_linked_on')), WAIT);
    expect(pushes().filter((m) => m.op === 'skip_linked')).toHaveLength(1);
    t.deliver(fx('server', 'phone_push_on_skip_linked'));
    await vi.waitFor(() => expect(($$('label.skip input')[0] as HTMLInputElement).checked).toBe(true), WAIT);
  });
});
