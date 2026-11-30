// @vitest-environment jsdom
// New project's first prompt and Claude Code's trust dialog (the user's report, 2026-11-30: "when
// doing new project the initial input doesnt go since i need to approve claude for the folder
// first"): the real main.ts in the real index.html with the fake supervisor. The user sends the
// first prompt to a new folder's Claude tab while it shows "Do you trust the files in this
// folder?"; the supervisor holds it (`trust_folder`) and never types into the dialog. The composer
// says so, offers Show that tab (never Send now: the dialog is the user's to answer), sends the
// message exactly once (the supervisor types it at the prompt after the answer), and says when it
// was cancelled because Claude exited at the question.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, session, startApp, stubApp } from './testing/fake-socket';
import { CANCELLED_UNTRUSTED, TRUST_WAIT } from './state/composeLogic';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    activate(): void {}
    onContextLoss(): void {}
    dispose(): void {}
  },
}));

const FEATURES = ['focus', 'kitty', 'pause', 'snapshot', 'signals', 'compose'];
const IDLE = '✳ Claude Code';

async function launch(): Promise<FakeSocket> {
  const ws = await startApp(FEATURES);
  ws.receive({ type: 'sessions', sessions: [session(2, 'C:\\Work\\new-app', 'claude'), session(3, 'C:\\Work\\new-app', 'claude')] });
  // S02 at the trust dialog: no title of Claude's prompt yet, its cursor hidden. S03 at its prompt.
  ws.receive({ type: 'signals', session_id: 2, title: 'claude', cursor_hidden: true });
  ws.receive({ type: 'signals', session_id: 3, title: IDLE, cursor_hidden: false });
  return ws;
}

const until = <T,>(get: () => T | null | undefined | false, what: string, timeout = 5000): Promise<T> =>
  vi.waitFor(() => get() || Promise.reject(new Error(`no ${what} yet`)), { timeout, interval: 5 }) as Promise<T>;
const button = (root: ParentNode, label: string): HTMLButtonElement | undefined => [...root.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent === label);
const tabOf = (id: number): HTMLElement => [...document.querySelectorAll<HTMLElement>('.tab')].find((t) => t.querySelector('.label')?.textContent?.startsWith(`S0${id}`))!;
const receipts = (): HTMLElement | null => document.querySelector<HTMLElement>('ul.cmp-receipts');
const composes = (ws: FakeSocket): Array<Record<string, unknown>> => ws.sent.filter((m) => m.type === 'compose');

/** Ctrl+Shift+Enter, the field addressed to `to`, `text` typed and Enter: the user's send. */
async function send(ws: FakeSocket, to: number, text: string): Promise<string> {
  document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', keyCode: 13, ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }));
  const area = await until(() => document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Message"]'), 'composer');
  area.value = text;
  area.dispatchEvent(new Event('input', { bubbles: true }));
  // To: the tab picked (the chip's own picker is the composer's tests' business).
  const field = document.querySelector<HTMLElement>('[aria-label="Message team"]')!;
  if (!field.textContent?.includes(`S0${to}`)) throw new Error(`the composer is not addressed to S0${to}: ${field.textContent}`);
  const before = composes(ws).length;
  area.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', keyCode: 13, bubbles: true, cancelable: true }));
  const m = await until(() => composes(ws)[before], 'compose');
  expect(m).toMatchObject({ to: [to], text, hold: true });
  return m.id as string;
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

describe('a first prompt for a tab at the trust dialog', () => {
  it('waits with a note and Show that tab, and is sent once, by the supervisor, after the user answers', async () => {
    const ws = await launch();
    tabOf(2).click();
    const id = await send(ws, 2, 'Read docs/plans first, then interview me');
    ws.receive({ type: 'receipt', id, session_id: 2, state: 'held', reason: 'trust_folder' });
    const row = await until(() => receipts()?.textContent?.includes(TRUST_WAIT) && receipts(), 'the trust note');
    expect(row.textContent).toContain('Waiting: trust this folder in the Claude tab first');
    expect(button(row, 'Send now'), 'Send now could not send it: the dialog is the user’s').toBeUndefined();
    // The user looks elsewhere, then Show that tab brings S02 (its dialog) back.
    tabOf(3).click();
    await until(() => tabOf(3).classList.contains('active') && !tabOf(2).classList.contains('active'), 'S03 shown');
    button(row, 'Show that tab')!.click();
    await until(() => tabOf(2).classList.contains('active'), 'S02 shown');
    // Nothing sent by Kaava meanwhile: no second compose, no send_held.
    expect(composes(ws)).toHaveLength(1);
    expect(ws.sent.filter((m) => m.type === 'send_held' || m.type === 'input')).toEqual([]);
    // The user trusts the folder in the tab; the supervisor types the held message at the prompt.
    ws.receive({ type: 'signals', session_id: 2, title: IDLE, cursor_hidden: false });
    ws.receive({ type: 'receipt', id, session_id: 2, state: 'sent' });
    await until(() => receipts()?.textContent?.includes('Sent') && !receipts()!.textContent!.includes(TRUST_WAIT), 'Sent');
    expect(button(receipts()!, 'Show that tab')).toBeUndefined();
    expect(composes(ws), 'sent exactly once').toHaveLength(1);
  });

  it('says it was cancelled when Claude exits at the question (the folder not trusted)', async () => {
    const ws = await launch();
    tabOf(2).click();
    const id = await send(ws, 2, 'never typed');
    ws.receive({ type: 'receipt', id, session_id: 2, state: 'held', reason: 'trust_folder' });
    await until(() => receipts()?.textContent?.includes(TRUST_WAIT), 'the trust note');
    ws.receive({ type: 'receipt', id, session_id: 2, state: 'cancelled', reason: 'trust_folder' });
    const row = await until(() => receipts()?.textContent?.includes(CANCELLED_UNTRUSTED) && receipts(), 'the cancelled note');
    expect(row.textContent).toContain('the folder was not trusted');
    expect(button(row, 'Show that tab')).toBeUndefined();
    expect(button(row, 'Cancel')).toBeUndefined();
    expect(composes(ws)).toHaveLength(1);
  });
});
