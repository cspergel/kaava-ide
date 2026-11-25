// @vitest-environment jsdom
// The Claude link in the app (Phase 1 plan, Task 10): the real main.ts with the fake supervisor.
// With `agent_link`, it asks for the links once its tabs exist; a linked Claude card says
// "Conversation saved", an unlinked one "Not linked" (and its tab's accessible name says so);
// a pending one, and a shell, say nothing.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, startApp, stubApp } from './testing/fake-socket';
import type { SessionInfo } from './protocol';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const A = 'C:\\Work\\Alpha';
const session = (id: number, program: 'shell' | 'claude'): SessionInfo => ({
  session_id: id,
  title: `S${String(id).padStart(2, '0')} · ${program === 'claude' ? 'Claude Code' : 'Shell'}`,
  program,
  alive: true,
  exit_code: null,
  cwd: A,
});
const CONV = '475f712f-ca6b-429a-b5e9-acf779222fa9';

async function app(features: string[]): Promise<FakeSocket> {
  const ws = await startApp(features);
  ws.receive({ type: 'sessions', sessions: [session(1, 'claude'), session(2, 'claude'), session(3, 'shell')] });
  return ws;
}

const card = (id: number): string => document.querySelector(`[data-session-card="${id}"]`)?.textContent ?? '';
const tabName = (i: number): string => document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')[i]?.getAttribute('aria-label') ?? '';

beforeEach(() => {
  stubApp();
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('the Claude link', () => {
  it('is asked for once the tabs exist, and only from a supervisor that links', async () => {
    const ws = await app(['focus', 'pause', 'snapshot', 'signals', 'agent_link']);
    expect(ws.sent.filter((m) => m.type === 'watch_links')).toHaveLength(1);
    const old = await app(['focus', 'pause', 'snapshot', 'signals']);
    expect(old.sent.some((m) => m.type === 'watch_links')).toBe(false);
  });

  it('shows on the cards: Conversation saved, Not linked, nothing while pending or for a shell', async () => {
    const ws = await app(['focus', 'pause', 'snapshot', 'signals', 'agent_link']);
    ws.receive({ type: 'link', session_id: 1, link: { state: 'pending' } });
    ws.receive({ type: 'link', session_id: 2, link: { state: 'pending' } });
    for (const id of [1, 2, 3]) expect(card(id)).not.toMatch(/Conversation saved|Not linked/);
    ws.receive({ type: 'link', session_id: 1, link: { state: 'linked', conversation_id: CONV, cwd: A } });
    ws.receive({ type: 'link', session_id: 2, link: { state: 'not_linked' } });
    expect(card(1)).toContain('Conversation saved');
    expect(card(1)).not.toContain('Not linked');
    expect(card(2)).toContain('Not linked');
    expect(card(3)).not.toMatch(/Conversation saved|Not linked/);
  });

  it("adds 'not linked' to an unlinked tab's accessible name only", async () => {
    const ws = await app(['focus', 'pause', 'snapshot', 'signals', 'agent_link']);
    ws.receive({ type: 'link', session_id: 1, link: { state: 'linked', conversation_id: CONV } });
    ws.receive({ type: 'link', session_id: 2, link: { state: 'not_linked' } });
    // The status model publishes on its own (trailing) timer: the names come with it.
    await vi.waitFor(() => expect(tabName(1)).toMatch(/^S02 · Claude Code: .*, not linked$/));
    expect(tabName(0)).toMatch(/^S01 · Claude Code: /);
    expect(tabName(0)).not.toContain('not linked');
    expect(tabName(2)).toMatch(/^S03 · Shell: /);
    expect(tabName(2)).not.toContain('not linked');
  });

  it('drops a link message that is not one', async () => {
    const ws = await app(['focus', 'pause', 'snapshot', 'signals', 'agent_link']);
    ws.receive({ type: 'link', session_id: 1, link: { state: 'linked', conversation_id: 'not-a-uuid' } });
    ws.receive({ type: 'link', session_id: 1, link: { state: 'everything' } });
    expect(card(1)).not.toMatch(/Conversation saved|Not linked/);
  });
});
