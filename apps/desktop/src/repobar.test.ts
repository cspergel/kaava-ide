// @vitest-environment jsdom
// The status bar's repository, end to end in the real main.ts with the fake supervisor (plan Task
// 12): a supervisor that lists `repo` is asked to watch each tab's folder and told which is shown;
// its `repo` message shows in the bar; another tab shown changes the bar from what is known, with no
// new watch; a Claude tab's linked folder is followed (D7); the window minimized says so; a
// supervisor without the feature is sent nothing.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, session, startApp, stubApp } from './testing/fake-socket';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const A = 'C:\\Work\\Alpha';
const WT = 'C:\\Work\\Alpha\\.claude\\worktrees\\kaava-s02';
const B = 'C:\\Work\\Beta';
const WITH = ['focus', 'pause', 'snapshot', 'signals', 'agent_link', 'repo'];
const state = (root: string, branch: string, changed = 0) => ({
  root, branch, head: '9e6ccc4', dirty: { changed, staged: 0, modified: changed, untracked: 0, conflicted: 0 }, checked_at: 1,
});
const repoSent = (ws: FakeSocket, from = 0) => ws.sent.slice(from).filter((m) => typeof m.type === 'string' && /repo/.test(m.type as string));
const bar = (): string => document.querySelector('#statusbar .sb.repo')?.textContent ?? '';
const tabs = (): HTMLButtonElement[] => [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')];

async function app(features = WITH): Promise<FakeSocket> {
  const ws = await startApp(features);
  ws.receive({ type: 'sessions', sessions: [session(1, A, 'claude'), session(2, A, 'shell')] });
  ws.receive({ type: 'attached', session: session(1, A, 'claude'), kitty_flags: 0, cols: 80, rows: 24 });
  return ws;
}

function setVisibility(s: 'hidden' | 'visible'): void {
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => s });
  document.dispatchEvent(new Event('visibilitychange'));
}

beforeEach(() => {
  stubApp();
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  delete (document as { visibilityState?: unknown }).visibilityState;
  localStorage.clear();
});

describe("the status bar's repository, in the app", () => {
  it("watches the tabs' folder once and says it is shown; the bar shows what the supervisor says", async () => {
    const ws = await app();
    const sent = repoSent(ws);
    expect(sent.filter((m) => m.type === 'watch_repo')).toEqual([{ type: 'watch_repo', path: A }]);
    expect(sent.at(-1)).toEqual({ type: 'repo_view', shown: A });
    expect(bar()).toBe('');
    ws.receive({ type: 'repo', path: A, repo: state(A, 'main', 3) });
    expect(bar()).toContain('main');
    expect(bar()).toContain('3 changed');
    // A malformed message changes nothing.
    ws.receive({ type: 'repo', path: A, repo: { root: A } });
    expect(bar()).toContain('3 changed');
  });

  it("follows the shown tab's folder from what is known, and a linked Claude tab's folder (D7)", async () => {
    const ws = await app();
    ws.receive({ type: 'spawned', session: session(3, B, 'shell') });
    ws.receive({ type: 'repo', path: A, repo: state(A, 'main') });
    ws.receive({ type: 'repo', path: B, repo: state(B, 'feature/x') });
    expect(bar()).toContain('feature/x'); // the new tab is shown
    const from = ws.sent.length;
    tabs()[0].click();
    expect(bar()).toContain('main');
    expect(repoSent(ws, from)).toEqual([{ type: 'repo_view', shown: A }]);
    // Claude says it works in its worktree now: that folder is watched and followed.
    ws.receive({ type: 'link', session_id: 1, link: { state: 'linked', conversation_id: '0b6f2c1e-8d1a-4c3e-9f00-1234567890ab', cwd: WT } });
    const moved = repoSent(ws, from);
    expect(moved).toContainEqual({ type: 'watch_repo', path: WT });
    expect(moved.at(-1)).toEqual({ type: 'repo_view', shown: WT });
    expect(bar()).toBe('');
    ws.receive({ type: 'repo', path: WT, repo: state(WT, 'worktree-kaava-s02') });
    expect(bar()).toContain('worktree-kaava-s02');
  });

  it('says when the window is minimized and when it is back', async () => {
    const ws = await app();
    const from = ws.sent.length;
    setVisibility('hidden');
    expect(repoSent(ws, from)).toEqual([{ type: 'repo_view', shown: A, minimized: true }]);
    setVisibility('visible');
    expect(repoSent(ws, from).at(-1)).toEqual({ type: 'repo_view', shown: A });
  });

  it('sends nothing repo to a supervisor that does not list the feature', async () => {
    const ws = await app(['focus', 'pause', 'snapshot', 'signals', 'agent_link']);
    expect(repoSent(ws)).toEqual([]);
    ws.receive({ type: 'repo', path: A, repo: state(A, 'main') });
    expect(bar()).toBe('');
  });
});
