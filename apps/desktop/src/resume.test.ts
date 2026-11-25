// @vitest-environment jsdom
// Resume in the app (Phase 1 plan, Task 11): the real main.ts with the fake supervisor. An ended
// Claude tab's strip offers Resume (linked) or Choose conversation… (not linked); one click in its
// own folder, a question elsewhere; the fresh tab right after the old one, shown; the old one kept
// as "Before · " with Dismiss; each refusal's way out.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, startApp, stubApp } from './testing/fake-socket';
import type { SessionInfo } from './protocol';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const A = 'C:\\Work\\Alpha';
const CONV = '475f712f-ca6b-429a-b5e9-acf779222fa9';
const session = (id: number, alive: boolean): SessionInfo => ({ session_id: id, title: `S0${id} · Claude Code`, program: 'claude', alive, exit_code: alive ? null : 0, cwd: A });

async function app(): Promise<FakeSocket> {
  const ws = await startApp(['focus', 'pause', 'snapshot', 'signals', 'agent_link']);
  ws.receive({ type: 'sessions', sessions: [session(1, false), session(2, true), session(3, false)] });
  ws.receive({ type: 'link', session_id: 1, link: { state: 'linked', conversation_id: CONV, cwd: A } });
  ws.receive({ type: 'link', session_id: 3, link: { state: 'not_linked' } });
  return ws;
}

const tabs = (): HTMLButtonElement[] => [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')];
const labels = (): string[] => tabs().map((b) => b.querySelector('.label')!.textContent!);
const stripButton = (): HTMLButtonElement | null => document.querySelector('#strip button.resume');
const show = (i: number): void => tabs()[i].click();

let confirm: ReturnType<typeof vi.fn>;
beforeEach(() => {
  stubApp();
  confirm = vi.fn(() => true);
  vi.stubGlobal('confirm', confirm);
  vi.stubGlobal('alert', vi.fn());
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('Resume', () => {
  it('the strip offers Resume on an ended linked tab, Choose conversation… on an unlinked one, nothing on a live one', async () => {
    await app();
    show(0);
    expect(stripButton()?.textContent).toBe('Resume');
    show(1);
    expect(stripButton()).toBeNull();
    show(2);
    expect(stripButton()?.textContent).toBe('Choose conversation…');
  });

  it('one click in its own folder: checked, then resumed, with no question', async () => {
    const ws = await app();
    show(0);
    stripButton()!.click();
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_check', session_id: 1 });
    ws.receive({ type: 'resume_ready', session_id: 1, folder: A, start_folder: true });
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_agent', session_id: 1, mode: 'resume' });
    expect(confirm).not.toHaveBeenCalled();
  });

  it('elsewhere, it asks first, and resumes only on yes', async () => {
    const ws = await app();
    confirm.mockReturnValueOnce(false);
    ws.receive({ type: 'resume_ready', session_id: 1, folder: 'C:\\Elsewhere', start_folder: false });
    expect(confirm).toHaveBeenCalledWith('Resume in C:\\Elsewhere?');
    expect(ws.sent.some((m) => m.type === 'resume_agent')).toBe(false);
    ws.receive({ type: 'resume_ready', session_id: 1, folder: 'C:\\Elsewhere', start_folder: false });
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_agent', session_id: 1, mode: 'resume' });
  });

  it("Choose conversation… runs Claude's own picker", async () => {
    const ws = await app();
    show(2);
    stripButton()!.click();
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_agent', session_id: 3, mode: 'choose' });
  });

  it('the fresh tab goes right after the old one and is shown; the old one is Before, and Dismiss closes it', async () => {
    const ws = await app();
    ws.receive({ type: 'resumed', from: 1, session: { ...session(9, true), title: 'S09 · Claude Code' } });
    expect(labels()).toEqual(['Before · S01 · Claude Code', 'S09 · Claude Code', 'S02 · Claude Code', 'S03 · Claude Code']);
    expect(tabs()[1].getAttribute('aria-selected')).toBe('true');
    expect(ws.sent.at(-1)).toMatchObject({ session_id: 9 });
    show(0);
    expect(stripButton()?.textContent).toBe('Dismiss');
    stripButton()!.click();
    expect(labels()).toEqual(['S09 · Claude Code', 'S02 · Claude Code', 'S03 · Claude Code']);
  });

  it('each refusal has its way out', async () => {
    const ws = await app();
    ws.receive({ type: 'resume_refused', session_id: 1, reason: 'live_here', live_session: 2 });
    expect(tabs()[1].getAttribute('aria-selected')).toBe('true');
    ws.receive({ type: 'resume_refused', session_id: 1, reason: 'live_elsewhere' });
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_agent', session_id: 1, mode: 'fork' });
    ws.receive({ type: 'resume_refused', session_id: 1, reason: 'folder_missing', folder: 'C:\\Gone' });
    expect(confirm).toHaveBeenLastCalledWith(`C:\\Gone is gone. Resume in ${A}?`);
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_agent', session_id: 1, mode: 'resume', folder: A });
    ws.receive({ type: 'resume_refused', session_id: 3, reason: 'not_linked' });
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_agent', session_id: 3, mode: 'choose' });
    const sent = ws.sent.length;
    ws.receive({ type: 'resume_refused', session_id: 1, reason: 'no_transcript' });
    expect(window.alert).toHaveBeenCalledWith('Nothing to resume: this session never got a prompt.');
    expect(ws.sent.length).toBe(sent);
  });
});
