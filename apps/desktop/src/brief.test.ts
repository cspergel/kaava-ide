// @vitest-environment jsdom
// The recovery brief in the app (Phase 1 plan, Task 12): the real main.ts with the fake supervisor.
// Brief on an ended Claude tab's strip asks for it; the panel shows each section there is
// something in, and nothing else; Close closes it; a Resume with nothing to resume opens it.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, startApp, stubApp } from './testing/fake-socket';
import type { BriefInfo, SessionInfo } from './protocol';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const session = (id: number, alive: boolean): SessionInfo => ({ session_id: id, title: `S0${id} · Claude Code`, program: 'claude', alive, exit_code: alive ? null : 0, cwd: 'C:\\Work' });

async function app(): Promise<FakeSocket> {
  const ws = await startApp(['focus', 'pause', 'snapshot', 'signals', 'agent_link']);
  ws.receive({ type: 'sessions', sessions: [session(1, false), session(2, true)] });
  return ws;
}

const panel = (): HTMLElement | null => document.querySelector('.brief[role="dialog"]');
/** The panel is drawn from its own chunk (ui/mount.tsx `LazyBrief`): waited for, at most 1 s. */
const shown = (): Promise<HTMLElement> => vi.waitFor(() => panel() ?? Promise.reject(new Error('no brief yet')), { timeout: 1000 });
const headings = (): string[] => [...(panel()?.querySelectorAll('h3') ?? [])].map((h) => h.textContent ?? '');
const tabs = (): HTMLButtonElement[] => [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')];

const FULL: BriefInfo = {
  saved: true,
  last_prompt: 'Run the shell command ping',
  in_flight: 'PowerShell: ping -n 30 127.0.0.1 (interrupted: outcome unknown)',
  files: ['C:\\Work\\notes.txt'],
  compacted: 'compacted at 2026-11-25T04:07:21.085Z (manual)',
  git: { branch_then: 'main', branch_now: 'main', log: ['abc1234 second commit'], diff_stat: [' a.txt | 1 +'], status: ['# branch.oid x', '1 .M N... a.txt'] },
};

beforeEach(() => {
  stubApp();
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('the brief', () => {
  it('is asked for from an ended Claude tab only', async () => {
    const ws = await app();
    tabs()[1].click();
    expect(document.querySelector('#strip .brief-open')).toBeNull();
    tabs()[0].click();
    (document.querySelector('#strip .brief-open') as HTMLButtonElement).click();
    expect(ws.sent.at(-1)).toEqual({ type: 'brief', session_id: 1 });
  });

  it('shows the sections there is something in, and closes', async () => {
    const ws = await app();
    expect(panel()).toBeNull();
    ws.receive({ type: 'brief', session_id: 1, brief: FULL });
    await shown();
    expect(headings()).toEqual(['Last prompt', 'In flight', 'Files touched', 'Compaction', 'Git']);
    const text = panel()!.textContent!;
    expect(text).toContain('interrupted: outcome unknown');
    expect(text).toContain('abc1234 second commit');
    expect(text).toContain('1 .M N... a.txt');
    expect(text).not.toContain('# branch.oid');
    expect(text).not.toContain('No conversation was saved');
    [...panel()!.querySelectorAll('button')].find((b) => b.textContent === 'Close')!.click();
    expect(panel()).toBeNull();
  });

  it('says when no conversation was saved, with what git says', async () => {
    const ws = await app();
    ws.receive({ type: 'brief', session_id: 1, brief: { saved: false, git: { branch_now: 'main', log: [] } } });
    await shown();
    expect(headings()).toEqual(['Git']);
    expect(panel()!.textContent).toContain('No conversation was saved for this tab');
    expect(panel()!.textContent).toContain('No commit since the tab started.');
  });

  it('drops a brief that is not one', async () => {
    const ws = await app();
    // The panel's chunk loaded first (a brief opened and closed), so a brief taken would show at once.
    ws.receive({ type: 'brief', session_id: 1, brief: FULL });
    (await shown()).querySelector<HTMLButtonElement>('button')!.click();
    expect(panel()).toBeNull();
    ws.receive({ type: 'brief', session_id: 1, brief: { saved: 'yes' } });
    ws.receive({ type: 'brief', session_id: 1, brief: { saved: true, files: [1, 2] } });
    expect(panel()).toBeNull();
  });

  it('is a dialog: it takes the keyboard when it opens; Esc closes it and gives the keyboard back to the terminal', async () => {
    const ws = await app();
    tabs()[1].click(); // the live tab shown: its terminal has the keyboard
    const terminal = document.activeElement;
    expect(terminal?.tagName).toBe('TEXTAREA');
    ws.receive({ type: 'brief', session_id: 1, brief: FULL });
    const p = await shown();
    expect(document.activeElement?.textContent).toBe('Close');
    p.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    expect(panel(), 'another key leaves it open').not.toBeNull();
    p.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(panel()).toBeNull();
    expect(document.activeElement).toBe(terminal);
  });
});
