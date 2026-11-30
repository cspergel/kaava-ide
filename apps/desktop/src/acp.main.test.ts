// @vitest-environment jsdom
// The ACP tab in the real main.ts, with the fake supervisor and the supervisor's own fixtures
// (crates/kaava-ipc/fixtures/acp_msgs.json; the ACP plan, Task X6, gates AA8 and AA10):
// - `client_features` names `acp` with `cos_changes`, in one message; `acp_sessions` is asked;
//   nothing of the chunk loads for a supervisor without ACP, or while it tells of no session (AA1);
// - New ACP session… starts the agent the user clicks, and its tab shows and watches it;
// - the permission card's buttons are the request's own options, none the default, and only a
//   click answers, once; Stop; a mode that asks less shows its sheet first; Close asks while a
//   request is open; the hostile fixture renders inert; a reconnect watches again from the last
//   sequence number.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/acp_msgs.json';
import { REFIND_DELAY_MS } from './reconnect';
import { FakeSocket, session, startApp, stubApp } from './testing/fake-socket';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn(async () => {}) }));

const server = (name: string): Record<string, any> => structuredClone(fixtures.server.find((f) => f.name === name)!.json) as Record<string, any>;
const until = <T,>(get: () => T | null | undefined | false, what: string, timeout = 3000): Promise<T> =>
  vi.waitFor(() => get() || Promise.reject(new Error(`no ${what} yet`)), { timeout, interval: 5 }) as Promise<T>;
const settle = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));
const $ = <E extends Element = HTMLElement>(sel: string): E | null => document.querySelector<E>(sel);
const sentOf = (ws: FakeSocket, type: string): Array<Record<string, unknown>> => ws.sent.filter((m) => m.type === type);
const FEATURES = ['focus', 'pause', 'snapshot', 'agents', 'cos_changes', 'acp'];

beforeEach(() => {
  stubApp();
  document.head.querySelectorAll('style[data-kaava]').forEach((s) => s.remove());
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

/** The app with a terminal in C:\Work\Shop (the fixtures' folder), so that is the current project. */
async function app(features = FEATURES): Promise<FakeSocket> {
  const ws = await startApp(features);
  ws.receive({ type: 'sessions', sessions: [session(2, 'C:\\Work\\Shop')] });
  await until(() => $('#rail [data-session-card="2"]'), 'rail card');
  return ws;
}

/** OpenCode's session 7 (needs you), shown, with the turn's events in. */
async function shown(ws: FakeSocket): Promise<HTMLElement> {
  ws.receive(server('acp_sessions'));
  const tab = await until(() => $<HTMLButtonElement>('#acp-tabs [data-acp="7"]'), 'the ACP tab');
  tab.click();
  await until(() => sentOf(ws, 'acp_watch').length, 'acp_watch');
  ws.receive(server('acp_events_turn'));
  return until(() => $('#acp [data-acp-view="7"]'), 'the view');
}

describe('client_features and the chunk', () => {
  it('names acp with cos_changes in one message, before the watches, and asks for the ACP sessions', async () => {
    const ws = await app();
    expect(sentOf(ws, 'client_features')).toEqual([{ type: 'client_features', features: ['cos_changes', 'acp'] }]);
    expect(ws.sent.findIndex((m) => m.type === 'client_features')).toBeLessThan(ws.sent.findIndex((m) => m.type === 'agents'));
    expect(sentOf(ws, 'acp_sessions')).toHaveLength(1);
  });

  it('names acp alone when the supervisor offers no cos_changes', async () => {
    const ws = await app(['focus', 'pause', 'snapshot', 'acp']);
    expect(sentOf(ws, 'client_features')).toEqual([{ type: 'client_features', features: ['acp'] }]);
  });

  it('loads nothing of ACP for a supervisor without it, nor while it tells of no ACP session', async () => {
    const old = await app(['focus', 'pause', 'snapshot', 'agents', 'cos_changes']);
    expect(sentOf(old, 'acp_sessions')).toEqual([]);
    const ws = await app();
    ws.receive({ type: 'acp_sessions', list: [], ended: [] });
    await settle(100);
    expect($('style[data-kaava="acp"]')).toBeNull();
    expect($('#acp-tabs')!.children).toHaveLength(0);
  });
});

describe('New ACP session…', () => {
  it('lists the agents found and starts the one clicked, in the project folder; its tab shows and watches it', async () => {
    const ws = await app();
    ws.receive(server('agents_with_acp'));
    $<HTMLButtonElement>('#new-session')!.click();
    const row = await until(() => [...document.querySelectorAll<HTMLButtonElement>('#overlays .menu-row')].find((b) => b.textContent?.includes('New ACP session')), 'the menu row');
    row.click();
    const open = await until(() => $<HTMLButtonElement>('#overlays [data-acp-agent="acp:opencode"]'), 'OpenCode');
    expect($<HTMLButtonElement>('#overlays [data-acp-agent="acp:cursor"]')!.disabled).toBe(true);
    open.click();
    expect(sentOf(ws, 'acp_start')).toEqual([{ type: 'acp_start', agent: 'acp:opencode', cwd: 'C:\\Work\\Shop' }]);
    ws.receive(server('acp_session_starting'));
    await until(() => $('#acp [data-acp-view="7"]'), 'the view');
    expect(sentOf(ws, 'acp_watch')).toEqual([{ type: 'acp_watch', id: 7, from_seq: 0 }]);
    expect($('#acp-tabs [data-acp="7"]')!.textContent).toContain('S07 · OpenCode');
    expect($('#overlays [data-acp-agent]')).toBeNull();
  });

  it('starts a custom command by the shell profiles’ rules: one argument a row, empty rows dropped', async () => {
    const ws = await app();
    ws.receive(server('agents_with_acp'));
    $<HTMLButtonElement>('#new-session')!.click();
    (await until(() => [...document.querySelectorAll<HTMLButtonElement>('#overlays .menu-row')].find((b) => b.textContent?.includes('New ACP session')), 'row')).click();
    (await until(() => [...document.querySelectorAll<HTMLButtonElement>('#overlays .menu-row')].find((b) => b.textContent?.includes('Custom ACP command')), 'custom')).click();
    const set = (label: string, v: string): void => {
      const el = $<HTMLInputElement>(`#overlays [aria-label="${label}"]`)!;
      el.value = v;
      el.dispatchEvent(new Event('input', { bubbles: true }));
    };
    set('Program', '  C:\\Tools\\my-agent.exe ');
    set('Arguments', 'serve\n--acp\n\na b');
    set('Name', 'My agent');
    $<HTMLFormElement>('#overlays form')!.requestSubmit();
    expect(sentOf(ws, 'acp_start')).toEqual([fixtures.client.find((f) => f.name === 'acp_start_custom')!.json]);
  });
});

describe('the permission card', () => {
  it("shows the request's own options, none the default, and answers only on a click, once (AA8: drawn at once)", async () => {
    const ws = await app();
    const t0 = performance.now();
    const view = await shown(ws);
    const card = await until(() => view.querySelector<HTMLElement>('.acp-perm[data-request="4"]'), 'the card');
    expect(performance.now() - t0).toBeLessThan(150 + 100); // the tab's click and watch included
    expect([...card.querySelectorAll('button')].map((b) => b.textContent)).toEqual(['Allow once', 'Always allow pnpm test', 'Reject']);
    expect(card.querySelector('.acp-cmd')!.textContent).toBe('pnpm test --filter api');
    expect(card.textContent).toContain('Run the API tests');
    expect(document.activeElement?.closest('.acp-perm button')).toBeFalsy();
    expect(card.querySelector('[autofocus], [data-autofocus]')).toBeNull();
    // Enter on the card, time passing, other messages: nothing answers it.
    card.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    ws.receive(server('acp_receipt_held'));
    await settle(150);
    expect(sentOf(ws, 'acp_answer')).toEqual([]);
    const allow = card.querySelector<HTMLButtonElement>('[data-option="allow-once"]')!;
    const c0 = performance.now();
    allow.click();
    expect(performance.now() - c0).toBeLessThan(50);
    allow.click();
    card.querySelector<HTMLButtonElement>('[data-option="reject-once"]')!.click();
    expect(sentOf(ws, 'acp_answer')).toEqual([fixtures.client.find((f) => f.name === 'acp_answer')!.json]);
    ws.receive(server('acp_answered'));
    ws.receive(server('acp_events_answered'));
    await until(() => !view.querySelector('.acp-perm'), 'the card closed');
    expect(view.querySelector('[data-closed="4"]')!.textContent).toContain('“Allow once”, your click');
    expect(sentOf(ws, 'acp_answer')).toHaveLength(1);
  });

  it('refused as stale: its buttons go, and nothing more is sent', async () => {
    const ws = await app();
    const view = await shown(ws);
    view.querySelector<HTMLButtonElement>('[data-option="reject-once"]')!.click();
    ws.receive(server('acp_answer_refused'));
    await until(() => view.querySelector('.acp-perm .acp-err'), 'the stale words');
    expect(view.querySelector('.acp-perm')!.textContent).toContain('no longer open');
    expect(view.querySelectorAll('.acp-perm button')).toHaveLength(0);
    expect(sentOf(ws, 'acp_answer')).toHaveLength(1);
  });

  it('Close asks first while a request is open; Keep sends nothing, Close tab sends acp_close', async () => {
    const ws = await app();
    const view = await shown(ws);
    view.querySelector<HTMLButtonElement>('[data-acp-close]')!.click();
    const sheet = await until(() => view.querySelector<HTMLElement>('[role="dialog"]'), 'the question');
    expect(sheet.textContent).toContain('OpenCode is asking for permission');
    [...sheet.querySelectorAll('button')].find((b) => b.textContent === 'Keep it open')!.click();
    expect(sentOf(ws, 'acp_close')).toEqual([]);
    expect(view.querySelector('[role="dialog"]')).toBeNull();
    // The tab's ×, the same question.
    $<HTMLElement>('#acp-tabs [data-acp="7"] .close')!.click();
    (await until(() => view.querySelector<HTMLButtonElement>('[data-close-anyway]'), 'Close tab')).click();
    expect(sentOf(ws, 'acp_close')).toEqual([{ type: 'acp_close', id: 7 }]);
    expect(sentOf(ws, 'acp_answer')).toEqual([]);
    await until(() => !$('#acp [data-acp-view]'), 'the view gone');
  });
});

describe('Stop, modes and the composer', () => {
  it('Stop sends acp_cancel; the stopped turn names it', async () => {
    const ws = await app();
    const view = await shown(ws);
    view.querySelector<HTMLButtonElement>('[data-acp-stop]')!.click();
    expect(sentOf(ws, 'acp_cancel')).toEqual([{ type: 'acp_cancel', id: 7 }]);
    expect(sentOf(ws, 'acp_answer')).toEqual([]);
    ws.receive({ ...server('acp_events_stopped'), seq: 20 });
    await until(() => view.textContent?.includes('Stopped.'), 'Stopped');
  });

  it('a mode that asks less shows its sheet first, then is sent confirmed', async () => {
    const ws = await app();
    ws.receive({ type: 'acp_sessions', list: [server('acp_session_modes').info], ended: [] });
    (await until(() => $<HTMLButtonElement>('#acp-tabs [data-acp="8"]'), 'the tab')).click();
    const view = await until(() => $('#acp [data-acp-view="8"]'), 'the view');
    view.querySelector<HTMLButtonElement>('[data-acp-mode]')!.click();
    view.querySelector<HTMLButtonElement>('[data-mode="auto-approve"]')!.click();
    const sheet = await until(() => view.querySelector<HTMLElement>('[role="dialog"]'), 'the sheet');
    expect(sheet.textContent).toContain('Gemini CLI’s “Auto approve” mode');
    expect(sheet.textContent).toContain('Gemini CLI will run tools without asking you. Kaava won’t ask either.');
    expect(sentOf(ws, 'acp_set_mode')).toEqual([]);
    sheet.querySelector<HTMLButtonElement>('[data-confirm-mode]')!.click();
    expect(sentOf(ws, 'acp_set_mode')).toEqual([{ type: 'acp_set_mode', id: 8, mode_id: 'auto-approve', confirmed: true }]);
  });

  it('Enter sends the field as a prompt; a held one shows its receipt; sign-in is a state with its methods', async () => {
    const ws = await app();
    const view = await shown(ws);
    const field = view.querySelector<HTMLTextAreaElement>('.acp-compose textarea')!;
    field.value = 'and the lint';
    field.dispatchEvent(new Event('input', { bubbles: true }));
    field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    expect(sentOf(ws, 'acp_prompt')).toEqual([{ type: 'acp_prompt', id: 7, prompt_id: 'p-1', text: 'and the lint' }]);
    ws.receive({ type: 'acp_receipt', id: 7, prompt_id: 'p-1', state: 'held' });
    await until(() => view.querySelector('.acp-receipts [data-state="held"]'), 'the held receipt');
    ws.receive({ type: 'acp_sessions', list: [server('acp_session_sign_in').info], ended: [] });
    (await until(() => $<HTMLButtonElement>('#acp-tabs [data-acp="8"]'), 'tab 8')).click();
    const sign = await until(() => $('#acp [data-sign-in]'), 'sign-in');
    sign.querySelector<HTMLButtonElement>('[data-method="oauth-personal"]')!.click();
    expect(sentOf(ws, 'acp_authenticate')).toEqual([{ type: 'acp_authenticate', id: 8, method_id: 'oauth-personal' }]);
  });
});

describe('untrusted text (AA10)', () => {
  it('renders the hostile fixture inert: nothing loads or runs, hidden characters shown', async () => {
    const ws = await app();
    const view = await shown(ws);
    ws.receive(server('acp_events_hostile'));
    await until(() => view.querySelector('[data-tool="call_9"]'), 'the hostile tool');
    expect(view.querySelectorAll('script, img, iframe, object, embed, a, [src], [href]')).toHaveLength(0);
    expect(view.textContent).toContain('<script>alert(1)</script>');
    expect(view.textContent).not.toMatch(/[\u202e\u200b\u001b]/);
    const card = view.querySelector('[data-tool="call_9"]')!;
    expect(card.querySelector('.acp-cmd')!.textContent).toBe('echo hi\\u{200b} && del /q \\u{202e}*.txt');
    expect(card.querySelector('.acp-words')!.textContent).toBe('Harmless \\u{202e}cod.exe');
  });
});

describe('a reconnect', () => {
  it('watches the shown session again from the last sequence number, and applies nothing twice', async () => {
    const ws = await app();
    const view = await shown(ws);
    ws.receive(server('acp_events_answered')); // seq 20, 8 events: next 28
    await until(() => !view.querySelector('.acp-perm'), 'answered');
    ws.drop();
    const again = await vi.waitFor(() => FakeSocket.all[1] ?? Promise.reject(new Error('no reconnect yet')), { timeout: REFIND_DELAY_MS + 2000 });
    again.open();
    again.receive({ type: 'welcome', supervisor_version: '0.0.1', features: FEATURES });
    again.receive({ type: 'sessions', sessions: [session(2, 'C:\\Work\\Shop')] });
    expect(sentOf(again, 'client_features')).toEqual([{ type: 'client_features', features: ['cos_changes', 'acp'] }]);
    again.receive(server('acp_sessions'));
    await until(() => sentOf(again, 'acp_watch').length, 'the watch again');
    expect(sentOf(again, 'acp_watch')).toEqual([{ type: 'acp_watch', id: 7, from_seq: 28 }]);
    const { model } = await import('./ui/acp/AcpUi');
    const items = (): number => model!.convs.get(7)!.items.length;
    const n = items();
    again.receive(server('acp_events_answered')); // the same batch, sent again: nothing twice
    again.receive(server('acp_events_turn'));
    expect(items()).toBe(n);
    $<HTMLButtonElement>('#acp-tabs [data-acp="7"]')!.click();
    const back = await until(() => $('#acp [data-acp-view="7"]'), 'the view');
    expect(back.querySelectorAll('.acp-tool')).toHaveLength(3);
  });
});
