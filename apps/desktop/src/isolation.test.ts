// @vitest-environment jsdom
// "New isolated session" (docs/research/2026-11-24-repo-safety.md, the user's decision 1) in the
// real main.ts with the fake supervisor: offered only by a supervisor that lists `worktree`, it
// asks for a short name and sends `spawn_isolated` (the supervisor builds `claude --worktree`); the
// tab shows the worktree marker and its branch; the repository's .gitignore is asked about with a
// clear yes or no, and the answer is sent as given; a refusal is said, with its reason.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, session, startApp, stubApp } from './testing/fake-socket';
import { answer, asked, shownAsk } from './testing/ask';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const A = 'C:\\Work\\Alpha';
const WITH = ['focus', 'pause', 'snapshot', 'signals', 'agent_link', 'worktree'];

const tabs = (): HTMLButtonElement[] => [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')];
const rows = (): string[] => [...document.querySelectorAll('#overlays [role="menuitem"] .lbl')].map((l) => l.textContent ?? '');
const openNew = (): void => document.querySelector<HTMLButtonElement>('#new-session')!.click();
const row = (label: string): HTMLButtonElement => [...document.querySelectorAll<HTMLButtonElement>('#overlays [role="menuitem"]')].find((b) => b.querySelector('.lbl')?.textContent === label)!;
const isolatedInfo = { ...session(2, A, 'claude'), worktree: { name: 'kaava-s02-fix-lint', branch: 'worktree-kaava-s02-fix-lint' } };

async function app(features = WITH): Promise<FakeSocket> {
  const ws = await startApp(features);
  ws.receive({ type: 'sessions', sessions: [session(1, A, 'claude')] });
  ws.receive({ type: 'attached', session: session(1, A, 'claude'), kitty_flags: 0, cols: 80, rows: 24 });
  return ws;
}

beforeEach(() => {
  stubApp();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

describe('New isolated session', () => {
  it('is offered by a supervisor that lists worktree, and by no other', async () => {
    await app(['focus', 'pause', 'snapshot', 'signals', 'agent_link']);
    openNew();
    expect(rows()).not.toContain('New isolated session');
    await app();
    openNew();
    expect(rows()).toContain('New isolated session');
  });

  it("asks for a short name and sends spawn_isolated in the project's folder; a cancel sends nothing", async () => {
    const ws = await app();
    let from = ws.sent.length;
    openNew();
    row('New isolated session').click();
    expect(await asked()).toBe('New isolated session: Claude Code works in its own worktree of this repository, on a branch of its own.\n\nA short name for it (optional):');
    // Its field has the keyboard; nothing goes before OK.
    expect(document.activeElement?.classList.contains('ask-field')).toBe(true);
    expect(ws.sent.slice(from)).toEqual([]);
    await answer('ok', '  Fix lint ');
    const sent = ws.sent.slice(from);
    expect(sent).toHaveLength(1);
    expect(sent[0]).toMatchObject({ type: 'spawn_isolated', cwd: A, name: 'Fix lint' });
    expect(Object.keys(sent[0]).sort()).toEqual(['cols', 'cwd', 'name', 'rows', 'type']);
    // No name: none sent (the supervisor names it kaava-sNN).
    from = ws.sent.length;
    openNew();
    row('New isolated session').click();
    await answer('ok', '');
    expect(ws.sent.slice(from).map((m) => [m.type, 'name' in m])).toEqual([['spawn_isolated', false]]);
    // Enter in its field is its OK.
    from = ws.sent.length;
    openNew();
    row('New isolated session').click();
    await asked();
    const field = shownAsk()!.querySelector<HTMLInputElement>('.ask-field')!;
    field.value = 'by-enter';
    field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    expect(ws.sent.slice(from)).toMatchObject([{ type: 'spawn_isolated', name: 'by-enter' }]);
    await new Promise((r) => setTimeout(r, 0));
    from = ws.sent.length;
    openNew();
    row('New isolated session').click();
    await answer('cancel', 'not this');
    expect(ws.sent.slice(from), 'a cancel started something').toEqual([]);
  });

  it("the isolated tab shows the worktree marker and its branch; a plain tab has none", async () => {
    const ws = await app();
    ws.receive({ type: 'spawned', session: isolatedInfo });
    const [plain, isolated] = tabs();
    expect(plain.querySelector('.wt')).toBeNull();
    const wt = isolated.querySelector<HTMLElement>('.wt')!;
    expect(wt.textContent?.trim()).toBe('worktree-kaava-s02-fix-lint');
    expect(wt.querySelector('svg')).not.toBeNull();
    expect(wt.title).toContain('worktree-kaava-s02-fix-lint');
    await vi.waitFor(() => expect(isolated.getAttribute('aria-label')).toMatch(/, own copy on worktree-kaava-s02-fix-lint$/));
    expect(plain.getAttribute('aria-label')).not.toContain('own copy');
  });

  it('asks about the repository\'s .gitignore with a yes or no, and sends the answer as given', async () => {
    const ws = await app();
    ws.receive({ type: 'spawned', session: isolatedInfo });
    for (const yes of [true, false]) {
      const from = ws.sent.length;
      ws.receive({ type: 'worktree_ignore', path: A });
      const words = await asked();
      expect(words).toMatch(/\.claude\/worktrees\/[\s\S]*\.gitignore/);
      expect(words).toContain("OK adds that one line. Cancel leaves .gitignore as it is; Kaava won't ask again for this repository.");
      expect(ws.sent.slice(from), 'sent before an answer').toEqual([]);
      await answer(yes ? 'ok' : 'cancel');
      expect(ws.sent.slice(from)).toEqual([{ type: 'ignore_worktrees', path: A, add: yes }]);
    }
    // A click elsewhere answers nothing: nothing sent, so it can be asked again.
    const from = ws.sent.length;
    ws.receive({ type: 'worktree_ignore', path: A });
    await asked();
    document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    await vi.waitFor(() => expect(shownAsk()).toBeNull(), { timeout: 2000, interval: 5 });
    expect(ws.sent.slice(from)).toEqual([]);
  });

  it('a refusal is said with its reason, and the connection is not shown as failed', async () => {
    const ws = await app();
    ws.receive({ type: 'error', message: "not isolated: the project's folder is in no git repository" });
    expect(await asked()).toBe("No isolated session: the project's folder is in no git repository.");
    expect([...shownAsk()!.querySelectorAll('button')].map((b) => b.textContent), 'a notice: OK alone').toEqual(['OK']);
    await answer('ok');
    expect(shownAsk()).toBeNull();
    expect(document.querySelector('#status')!.textContent).not.toMatch(/^Error/);
  });
});
