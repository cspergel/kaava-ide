// @vitest-environment jsdom
// Resume in the app (Phase 1 plan, Task 11): the real main.ts with the fake supervisor. An ended
// Claude tab's strip offers Resume (linked) or Choose conversation… (not linked); one click in its
// own folder, a question elsewhere; each refusal's way out. A Resume reuses its tab (decided
// 2026-11-27, the user: D9 and D13 as changed): its place, its chip, its pane, no "Before · " tab;
// the old screen and brief stay one click away under Brief, and the old session goes once its brief
// is in.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, startApp, stubApp } from './testing/fake-socket';
import { answer, asked as question, shownAsk } from './testing/ask';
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

// The page never blocks on a dialog: a call to one fails the test.
const blocking = vi.fn(() => {
  throw new Error('a blocking dialog');
});
beforeEach(() => {
  stubApp();
  blocking.mockClear();
  for (const name of ['confirm', 'alert', 'prompt']) vi.stubGlobal(name, blocking);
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
    await new Promise((r) => setTimeout(r, 0));
    expect(shownAsk()).toBeNull();
  });

  it('elsewhere, it asks first, and resumes only on yes', async () => {
    const ws = await app();
    ws.receive({ type: 'resume_ready', session_id: 1, folder: 'C:\\Elsewhere', start_folder: false });
    expect(ws.sent.some((m) => m.type === 'resume_agent'), 'sent before an answer').toBe(false);
    expect(await answer('cancel')).toBe('Resume in C:\\Elsewhere?');
    expect(ws.sent.some((m) => m.type === 'resume_agent')).toBe(false);
    ws.receive({ type: 'resume_ready', session_id: 1, folder: 'C:\\Elsewhere', start_folder: false });
    await answer('ok');
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_agent', session_id: 1, mode: 'resume' });
  });

  it("Choose conversation… runs Claude's own picker", async () => {
    const ws = await app();
    show(2);
    stripButton()!.click();
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_agent', session_id: 3, mode: 'choose' });
  });

  // Changed 2026-11-27 (the user: "Resume reuses the tab"): this asserted the fresh tab right after
  // the old one, the old one "Before · S01" with Dismiss.
  it('reuses the tab: its place, its chip, shown; no Before tab; the old session goes once its brief is kept', async () => {
    const ws = await app();
    show(0);
    const chip = (): string => tabs()[0].querySelector('.chip')!.textContent!;
    const before = chip();
    const from = ws.sent.length;
    ws.receive({ type: 'resumed', from: 1, session: { ...session(9, true), title: 'S09 · Claude Code' } });
    expect(labels()).toEqual(['S09 · Claude Code', 'S02 · Claude Code', 'S03 · Claude Code']);
    expect(labels().some((l) => l.startsWith('Before')), 'no Before tab').toBe(false);
    expect(chip(), 'its chip').toBe(before);
    expect(tabs()[0].getAttribute('aria-selected')).toBe('true');
    expect(ws.since(from)).toContain('attach 9');
    expect(ws.since(from), 'its brief first, its session kept until then').toContain('brief 1');
    expect(ws.since(from)).not.toContain('kill 1');
    ws.receive({ type: 'brief', session_id: 1, brief: { saved: true, last_prompt: 'fix the lint' } });
    expect(ws.sent.at(-1), 'then it goes (a Dismiss done for the user)').toEqual({ type: 'kill', session_id: 1 });
    expect(document.querySelector('.brief'), 'kept, not opened').toBeNull();
    expect(stripButton(), 'live: no Resume, no Dismiss').toBeNull();
  });

  it('the old screen and brief stay one click away under Brief', async () => {
    const ws = await app();
    show(0);
    ws.receive({ type: 'attached', session: session(1, false), kitty_flags: 0 });
    ws.receiveOutput(1, 'old screen line one\r\n  second line');
    const pane = (): Element => document.querySelector('#panes .pane.active .xterm-rows')!;
    await vi.waitFor(() => expect(pane().textContent).toContain('second line'), { timeout: 2000, interval: 5 });
    ws.receive({ type: 'resumed', from: 1, session: { ...session(9, true), title: 'S09 · Claude Code' } });
    ws.receive({ type: 'brief', session_id: 1, brief: { saved: true, last_prompt: 'fix the lint' } });
    const briefBtn = (): HTMLButtonElement | null => document.querySelector('#strip button.brief-open');
    expect(briefBtn()?.title).toBe('Before this Resume: its last screen and brief');
    const sent = ws.sent.length;
    briefBtn()!.click();
    expect(ws.sent.length, 'from memory: nothing asked of the supervisor').toBe(sent);
    const panel = await vi.waitFor(() => document.querySelector<HTMLElement>('.brief') ?? Promise.reject(new Error('no brief')), { timeout: 2000, interval: 5 });
    expect(panel.querySelector('h2')!.textContent).toBe('Before this Resume');
    expect(panel.textContent).toContain('fix the lint');
    expect(panel.querySelector('.brief-screen')!.textContent).toBe('old screen line one\n  second line');
    // A tab with no Resume behind it has no Brief while it runs.
    show(1);
    expect(briefBtn()).toBeNull();
  });

  it('in a split it takes the same pane; the other pane stays', async () => {
    const ws = await app();
    show(0);
    document.querySelector<HTMLButtonElement>('#tab-actions [data-opens="split"]')!.click();
    const pick = [...document.querySelectorAll<HTMLButtonElement>('#overlays [role="menuitem"], #overlays [role="menuitemradio"]')].find((b) => /Side by side/.test(b.textContent ?? ''));
    pick!.click();
    const heads = (): string[] => [...document.querySelectorAll('#paneheads .ph-title, #paneheads .title')].map((e) => e.textContent ?? '');
    const panesBefore = document.querySelectorAll('#panes .pane.active').length;
    expect(panesBefore).toBe(2);
    ws.receive({ type: 'resumed', from: 1, session: { ...session(9, true), title: 'S09 · Claude Code' } });
    expect(document.querySelectorAll('#panes .pane.active').length, 'still two panes').toBe(2);
    expect(labels()[0]).toBe('S09 · Claude Code');
    expect(tabs()[0].classList.contains('active'), 'on screen, in its pane').toBe(true);
    expect(heads().join(' ')).not.toMatch(/S01/);
  });


  it('each refusal has its way out', async () => {
    const ws = await app();
    ws.receive({ type: 'resume_refused', session_id: 1, reason: 'live_here', live_session: 2 });
    expect(tabs()[1].getAttribute('aria-selected')).toBe('true');
    ws.receive({ type: 'resume_refused', session_id: 1, reason: 'live_elsewhere' });
    expect(await answer('ok')).toBe('This conversation is open in another terminal. Fork it into a new conversation instead?');
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_agent', session_id: 1, mode: 'fork' });
    ws.receive({ type: 'resume_refused', session_id: 1, reason: 'folder_missing', folder: 'C:\\Gone' });
    expect(await answer('ok')).toBe(`C:\\Gone is gone. Resume in ${A}?`);
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_agent', session_id: 1, mode: 'resume', folder: A });
    ws.receive({ type: 'resume_refused', session_id: 3, reason: 'not_linked' });
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_agent', session_id: 3, mode: 'choose' });
    // Nothing to resume: the brief opens instead (Task 12).
    ws.receive({ type: 'resume_refused', session_id: 1, reason: 'no_transcript' });
    expect(ws.sent.at(-1)).toEqual({ type: 'brief', session_id: 1 });
  });
});

// Kaava's own conversation picker (the resume-ux lane), with a supervisor that lists conversations.
describe('a restored tab whose worktree is gone (the E2E hang)', () => {
  const WT = 'C:\\Work\\Alpha\\.claude\\worktrees\\fix-lint';
  it('Resume asks in the page, the page goes on meanwhile, and only OK resumes', async () => {
    const ws = await startApp(['focus', 'pause', 'snapshot', 'signals', 'agent_link']);
    // As after a supervisor restart: the tab kept, ended, linked, in its worktree's folder.
    ws.receive({ type: 'sessions', sessions: [{ ...session(1, false), cwd: WT }, session(2, true)] });
    ws.receive({ type: 'link', session_id: 1, link: { state: 'linked', conversation_id: CONV, cwd: WT } });
    show(0);
    stripButton()!.click();
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_check', session_id: 1 });
    ws.receive({ type: 'resume_refused', session_id: 1, reason: 'folder_missing', folder: WT });
    expect(await question()).toBe(`${WT} is gone. Resume in ${WT}?`);
    expect(blocking, 'no window.confirm, alert or prompt').not.toHaveBeenCalled();
    // Focus on its words, not a button: a key typed for the terminal can't answer it.
    expect(document.activeElement?.classList.contains('ask-text')).toBe(true);
    // Not blocked: the page takes the supervisor's next message while the question is up.
    ws.receive({ type: 'spawned', session: session(4, true) });
    await vi.waitFor(() => expect(tabs()).toHaveLength(3), { timeout: 2000, interval: 5 });
    const dialog = shownAsk()!;
    expect(dialog.getAttribute('role')).toBe('dialog');
    // The new tab took the keyboard; back in the question, Tab stays in it.
    dialog.querySelector<HTMLElement>('.ask-text')!.focus();
    expect(ws.sent.filter((m) => m.type === 'resume_agent'), 'nothing before a click').toEqual([]);
    // Tab goes round its two choices and stays in it.
    const ok = dialog.querySelector<HTMLButtonElement>('[data-ask="ok"]')!;
    const cancel = dialog.querySelector<HTMLButtonElement>('[data-ask="cancel"]')!;
    expect([ok.textContent, cancel.textContent]).toEqual(['OK', 'Cancel']);
    const tab = (shift = false): void => void document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', shiftKey: shift, bubbles: true, cancelable: true }));
    tab();
    expect(document.activeElement).toBe(ok);
    tab();
    expect(document.activeElement).toBe(cancel);
    tab();
    expect(document.activeElement).toBe(ok);
    tab(true);
    expect(document.activeElement).toBe(cancel);
    // Esc is its Cancel: nothing resumed, the question gone.
    document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    await vi.waitFor(() => expect(shownAsk()).toBeNull(), { timeout: 2000, interval: 5 });
    expect(ws.sent.filter((m) => m.type === 'resume_agent')).toEqual([]);
    // Asked again, OK resumes it in its folder as the supervisor named it.
    ws.receive({ type: 'resume_refused', session_id: 1, reason: 'folder_missing', folder: WT });
    await answer('ok');
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_agent', session_id: 1, mode: 'resume', folder: WT });
    expect(blocking).not.toHaveBeenCalled();
  });

  it('a click elsewhere leaves it unanswered: nothing resumed', async () => {
    const ws = await app();
    ws.receive({ type: 'resume_refused', session_id: 1, reason: 'folder_missing', folder: WT });
    await question();
    document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    await vi.waitFor(() => expect(shownAsk()).toBeNull(), { timeout: 2000, interval: 5 });
    expect(ws.sent.filter((m) => m.type === 'resume_agent')).toEqual([]);
  });

  it('two questions at once come one after the other', async () => {
    const ws = await app();
    ws.receive({ type: 'resume_refused', session_id: 1, reason: 'live_elsewhere' });
    ws.receive({ type: 'resume_refused', session_id: 1, reason: 'folder_missing', folder: WT });
    expect(await answer('cancel')).toMatch(/^This conversation is open in another terminal/);
    expect(await answer('ok')).toBe(`${WT} is gone. Resume in ${A}?`);
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_agent', session_id: 1, mode: 'resume', folder: A });
  });
});

describe("Kaava's conversation picker", () => {
  const C1 = '2488c0af-87b6-4c99-9c91-69d76b18fc88';
  const list = (cwd: string) => ({ type: 'conversations', cwd, conversations: [
    { id: C1, prompt: 'Plan the release', last_at: Date.now() - 60_000, branch: 'main', bytes: 2048 },
    { id: CONV, prompt: 'Fix the lint', last_at: Date.now() - 7_200_000, bytes: 900 },
  ] });
  const picker = (): HTMLElement | null => document.querySelector('[role="dialog"][aria-label="Resume a conversation"]');
  const options = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('[role="option"]')];
  /** Bounded: the picker's chunk and the effects that ask for the list come after a render. */
  const until = <T,>(fn: () => T | null | undefined, what: string): Promise<T> => vi.waitFor(() => fn() ?? Promise.reject(new Error(`no ${what} yet`)), { timeout: 2000, interval: 5 });
  const asked = (ws: FakeSocket, cwd: string, from = 0) => until(() => ws.sent.slice(from).find((m) => m.type === 'conversations' && m.cwd === cwd), `conversations of ${cwd}`);

  async function pickerApp(): Promise<FakeSocket> {
    const ws = await startApp(['focus', 'pause', 'snapshot', 'signals', 'agent_link', 'conversations']);
    ws.receive({ type: 'sessions', sessions: [session(1, false), session(2, true), session(3, false)] });
    ws.receive({ type: 'link', session_id: 1, link: { state: 'linked', conversation_id: CONV, cwd: A } });
    ws.receive({ type: 'link', session_id: 3, link: { state: 'not_linked' } });
    return ws;
  }

  it('Choose conversation… opens it on the folder’s conversations, never Claude’s picker; a pick resumes exactly that one', async () => {
    const ws = await pickerApp();
    show(2);
    const from = ws.sent.length;
    stripButton()!.click();
    await asked(ws, A, from);
    expect(ws.sent.slice(from), 'no resume_agent choose, nothing started').toEqual([{ type: 'conversations', cwd: A }]);
    ws.receive(list(A));
    await until(picker, 'picker');
    expect(picker()!.style.getPropertyValue('--pop-y'), 'it hangs under the strip’s button').not.toBe('');
    expect(options().map((o) => o.title)).toEqual(['Plan the release', 'Fix the lint']);
    options()[0].click();
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_agent', session_id: 3, mode: 'resume', conversation: C1 });
    expect(picker(), 'closed on the pick').toBeNull();
    // Its way out keeps the conversation picked: live elsewhere, fork that one.
    ws.receive({ type: 'resume_refused', session_id: 3, reason: 'live_elsewhere' });
    await answer('ok');
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_agent', session_id: 3, mode: 'fork', conversation: C1 });
    expect(ws.sent.filter((m) => m.type === 'resume_agent' && m.mode === 'choose')).toEqual([]);
  });

  it('a Resume refused as not linked opens it too', async () => {
    const ws = await pickerApp();
    const from = ws.sent.length;
    ws.receive({ type: 'resume_refused', session_id: 3, reason: 'not_linked' });
    await asked(ws, A, from);
    await until(picker, 'picker');
    expect(ws.sent.filter((m) => m.type === 'resume_agent'), 'Claude’s own picker never runs').toEqual([]);
  });

  it('the empty project offers Resume a conversation… only when its folder has some; a pick resumes it in a new tab', async () => {
    const ws = await pickerApp();
    const gamma = 'D:\\New\\Gamma';
    const opened = ws.sent.length;
    document.querySelector<HTMLButtonElement>('#sidebar [aria-label="Open a folder as a project"]')!.click();
    const input = document.querySelector<HTMLInputElement>('#overlays input[aria-label="Folder to open as a project"]')!;
    input.value = gamma;
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.form!.requestSubmit();
    const empty = (): HTMLElement => document.querySelector('#term-empty')!;
    expect(empty().textContent).toContain('No session in Gamma yet');
    await asked(ws, gamma, opened);
    expect(ws.sent.slice(opened).filter((m) => m.type === 'conversations'), 'asked once, as it shows').toEqual([{ type: 'conversations', cwd: gamma }]);
    const resumeBtn = (): HTMLButtonElement | undefined => [...empty().querySelectorAll('button')].find((b) => b.textContent === 'Resume a conversation…');
    ws.receive({ type: 'conversations', cwd: gamma, conversations: [] });
    expect(resumeBtn(), 'no conversations: no button').toBeUndefined();
    ws.receive(list(A));
    expect(resumeBtn(), 'another folder’s: no button').toBeUndefined();
    ws.receive(list(gamma));
    expect([...empty().querySelectorAll('button')].map((b) => b.textContent)).toEqual(['Run Gamma…', 'New Claude session', 'New shell', 'Resume a conversation…']);
    resumeBtn()!.click();
    await until(picker, 'picker');
    ws.receive(list(gamma));
    await until(() => (options().length === 2 ? options() : null), 'options');
    const before = ws.sent.length;
    const search = document.querySelector<HTMLInputElement>('input[type="search"]')!;
    search.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    search.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    const sent = ws.sent.slice(before);
    expect(sent).toHaveLength(1);
    expect(sent[0]).toMatchObject({ type: 'resume_in', cwd: gamma, conversation: CONV, mode: 'resume' });
    expect(Number.isInteger(sent[0].cols) && Number.isInteger(sent[0].rows)).toBe(true);
    // Refused (session 0: no tab), live elsewhere: Fork that one, on yes only.
    ws.receive({ type: 'resume_refused', session_id: 0, reason: 'live_elsewhere' });
    await answer('cancel');
    expect(ws.sent.length - before).toBe(1);
    ws.receive({ type: 'resume_refused', session_id: 0, reason: 'live_elsewhere' });
    await answer('ok');
    expect(ws.sent.at(-1)).toMatchObject({ type: 'resume_in', cwd: gamma, conversation: CONV, mode: 'fork' });
  });

  it('without the feature, Choose conversation… is Claude’s own picker, as before', async () => {
    const ws = await app();
    show(2);
    stripButton()!.click();
    expect(ws.sent.at(-1)).toEqual({ type: 'resume_agent', session_id: 3, mode: 'choose' });
  });
});
