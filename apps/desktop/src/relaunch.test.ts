// @vitest-environment jsdom
// A relaunch over a supervisor that keeps state (Phase 1 plan, Task 6): the real main.ts in the
// real index.html, with the fake supervisor of testing/fake-socket.ts. The kept tabs come back in
// their order, with the preset, the split and the tab shown; a restored shell's tab gets a fresh
// shell; a Claude tab that was running comes back Ended; and every change is saved, once a 300 ms.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, startApp, stubApp } from './testing/fake-socket';
import type { SessionInfo, TabRecord } from './protocol';
import { savedLabel } from './ui/TerminalStrip';
import { answer } from './testing/ask';

/** Every Tauri command main.ts invoked. */
const tauri = vi.hoisted(() => ({ calls: [] as string[] }));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd: string) => {
    tauri.calls.push(cmd);
    return cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' };
  }),
}));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const FEATURES = ['focus', 'kitty', 'pause', 'snapshot', 'persist'];
const A = 'C:\\Work\\Alpha';
const key = (id: number): string => `00000000-0000-4000-8000-${String(id).padStart(12, '0')}`;

/** A session as a supervisor that keeps state lists it; `restored`: kept from an earlier run. */
const kept = (id: number, program: 'shell' | 'claude', restored: boolean, cwd = A): SessionInfo => ({
  session_id: id,
  title: `S${String(id).padStart(2, '0')} · ${program === 'claude' ? 'Claude' : 'Shell'}`,
  program,
  alive: !restored,
  exit_code: null,
  cwd,
  key: key(id),
  ...(restored ? { restored: { screen: 'none' as const, lost: true } } : {}),
});
const tab = (id: number, position: number): TabRecord => ({ position, session_key: key(id), project: A });

const labels = (): string[] => [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab .label')].map((l) => l.textContent!);

/** The app, welcomed by a supervisor that keeps state, told `state` and then `sessions`. */
async function relaunch(state: Record<string, unknown>, sessions: SessionInfo[]): Promise<FakeSocket> {
  const ws = await startApp(FEATURES);
  expect(ws.sent.at(-1)).toEqual({ type: 'load_state', client: 'desktop' });
  ws.receive({ type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, tabs: [], settings: {}, ...state });
  expect(ws.sent.at(-1)).toEqual({ type: 'list' });
  ws.receive({ type: 'sessions', sessions });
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

describe('a relaunch brings back the kept tabs', () => {
  it('in their saved order, with no Claude spawned on top', async () => {
    const ws = await relaunch({ tabs: [tab(3, 0), tab(1, 1), tab(2, 2)] }, [kept(1, 'claude', true), kept(2, 'claude', true), kept(3, 'claude', true)]);
    expect(labels()).toEqual(['S03 · Claude', 'S01 · Claude', 'S02 · Claude']);
    expect(ws.sent.some((m) => m.type === 'spawn'), 'a default Claude on top of the kept tabs').toBe(false);
  });

  it('Nothing: one fresh Claude tab as today, and the kept sessions removed', async () => {
    const ws = await relaunch({ restore_mode: 'nothing', tabs: [tab(1, 0), tab(2, 1)] }, [kept(1, 'claude', true), kept(2, 'shell', true)]);
    expect(labels()).toEqual([]);
    expect(ws.sent.filter((m) => m.type === 'kill').map((m) => m.session_id)).toEqual([1, 2]);
    expect(ws.sent.filter((m) => m.type === 'spawn').map((m) => m.program)).toEqual(['claude']);
  });

  it("a Claude tab that was running comes back Ended, 'when Kaava closed'", async () => {
    await relaunch({ tabs: [tab(1, 0)] }, [kept(1, 'claude', true)]);
    const button = document.querySelector<HTMLButtonElement>('#tabs button.tab')!;
    await vi.waitFor(() => expect(button.getAttribute('aria-label') ?? button.textContent).toContain('Ended when Kaava closed'));
  });

  it('a restored shell is continued in its own tab (reopen): the same session, alive again, attached afresh', async () => {
    const ws = await relaunch({ tabs: [tab(1, 0), tab(2, 1), tab(3, 2)] }, [kept(1, 'claude', true), kept(2, 'shell', true, 'C:\\Work\\Beta'), kept(3, 'claude', true)]);
    expect(ws.sent.filter((m) => m.type === 'reopen').map((m) => m.session_id)).toEqual([2]);
    expect(ws.sent.some((m) => m.type === 'spawn'), 'a new shell in a new tab').toBe(false);
    // Its saved screen shown first: an ended tab.
    ws.receive({ type: 'attached', session: kept(2, 'shell', true, 'C:\\Work\\Beta'), kitty_flags: 0 });
    const button = (): Element => document.querySelectorAll('#tabs button.tab')[1];
    expect(button().classList.contains('exited')).toBe(true);
    const from = ws.sent.length;
    ws.receive({ type: 'spawned', session: kept(2, 'shell', false, 'C:\\Work\\Beta') });
    expect(labels()).toEqual(['S01 · Claude', 'S02 · Shell', 'S03 · Claude']);
    expect(ws.since(from).slice(0, 2), 'the ended attachment goes before the live one').toEqual(['detach 2', 'pause 2']);
    expect(ws.sent.some((m) => m.type === 'kill'), 'the session was removed').toBe(false);
    expect(button().classList.contains('exited'), 'still shown ended').toBe(false);
  });

  it('restored shells are continued the shown one first, the rest 100 ms apart', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const layout = { v: 1, preset: 'agents', split: null, shown: key(3) };
    const ws = await relaunch({ tabs: [tab(1, 0), tab(2, 1), tab(3, 2)], layout }, [kept(1, 'shell', true), kept(2, 'shell', true), kept(3, 'shell', true)]);
    const reopens = () => ws.sent.filter((m) => m.type === 'reopen').map((m) => m.session_id);
    expect(reopens(), 'the tab shown first, at once').toEqual([3]);
    await vi.advanceTimersByTimeAsync(99);
    expect(reopens()).toEqual([3]);
    await vi.advanceTimersByTimeAsync(1);
    expect(reopens()).toEqual([3, 1]);
    await vi.advanceTimersByTimeAsync(100);
    expect(reopens()).toEqual([3, 1, 2]);
  });

  it('with the preset, the split and the tab shown', async () => {
    const layout = { v: 1, preset: 'focus', split: { arrangement: 'side', panes: [key(2), key(1)], typing: 1, locked: [true, false] }, shown: key(1) };
    await relaunch({ tabs: [tab(1, 0), tab(2, 1), tab(3, 2)], layout }, [kept(1, 'shell', false), kept(2, 'shell', false), kept(3, 'shell', false)]);
    expect(document.querySelector<HTMLElement>('#app')?.dataset.layout).toBe('focus');
    expect(document.querySelector<HTMLElement>('#panes')?.dataset.split).toBe('side');
    const active = [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab.active')].map((b) => b.querySelector('.label')!.textContent);
    expect(active.sort()).toEqual(['S01 · Shell', 'S02 · Shell']);
    const selected = document.querySelector<HTMLButtonElement>('#tabs button.tab[aria-selected="true"] .label');
    expect(selected?.textContent, 'the typing pane is the second: S01').toBe('S01 · Shell');
  });
});

describe('changes are saved to the supervisor, once a 300 ms', () => {
  it('a burst of switches is one save_layout, with the tabs in order and the tab shown', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const ws = await relaunch({ tabs: [tab(1, 0), tab(2, 1)] }, [kept(1, 'shell', false), kept(2, 'shell', false)]);
    await vi.advanceTimersByTimeAsync(1000);
    const from = ws.sent.length;
    const buttons = [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')];
    // Back and forth, ending on the second tab.
    for (let i = 0; i < 6; i++) {
      buttons[i % 2].click();
      await vi.advanceTimersByTimeAsync(20);
    }
    const saves = () => ws.sent.slice(from).filter((m) => m.type === 'save_layout');
    expect(saves(), 'saved before 300 ms').toHaveLength(0);
    await vi.advanceTimersByTimeAsync(300);
    expect(saves()).toHaveLength(1);
    expect(saves()[0]).toMatchObject({ client: 'desktop', tabs: [tab(1, 0), tab(2, 1)], layout: { v: 1, shown: key(2), split: null } });
    await vi.advanceTimersByTimeAsync(3000);
    expect(saves(), 'the same layout saved again').toHaveLength(1);
  });

  it('nothing is saved unless the kept tabs came back: a failed load_state never overwrites them', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const ws = await startApp(FEATURES);
    await vi.advanceTimersByTimeAsync(2000);
    expect(ws.sent.filter((m) => m.type === 'save_layout'), 'saved before the state came').toEqual([]);
    ws.receive({ type: 'error', message: 'load_state failed: disk I/O error' });
    ws.receive({ type: 'sessions', sessions: [kept(1, 'shell', false), kept(2, 'shell', false)] });
    document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')[1].click();
    await vi.advanceTimersByTimeAsync(2000);
    expect(ws.sent.filter((m) => m.type === 'save_layout')).toEqual([]);
  });

  it('a supervisor that keeps no state is sent no save_layout', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const ws = await startApp(['focus', 'kitty', 'pause', 'snapshot']);
    ws.receive({ type: 'sessions', sessions: [kept(1, 'shell', false), kept(2, 'shell', false)] });
    document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')[1].click();
    await vi.advanceTimersByTimeAsync(2000);
    expect(ws.sent.filter((m) => m.type === 'save_layout')).toEqual([]);
  });
});

describe('localStorage moves to the supervisor once (D16)', () => {
  it('the first state is sent what localStorage holds; the next removes it, but for the paint cache', async () => {
    localStorage.setItem('kaava.projects.recent', JSON.stringify(['C:\\Work\\Alpha']));
    localStorage.setItem('kaava.theme', 'light');
    const ws = await relaunch({}, []);
    const sets = ws.sent.filter((m) => m.type === 'set_setting').map((m) => [m.key, m.value]);
    expect(sets).toEqual([
      ['recent_folders', JSON.stringify(['C:\\Work\\Alpha'])],
      ['theme', 'light'],
    ]);
    expect(localStorage.getItem('kaava.projects.recent'), 'removed before the supervisor confirmed').not.toBeNull();
    // The next launch: the supervisor holds them.
    const again = await relaunch({ settings: { recent_folders: JSON.stringify(['C:\\Work\\Alpha']), theme: 'light' } }, []);
    expect(again.sent.filter((m) => m.type === 'set_setting')).toEqual([]);
    expect(localStorage.getItem('kaava.projects.recent')).toBeNull();
    expect(localStorage.getItem('kaava.theme'), 'the paint cache').toBe('light');
  });

  it('a folder opened from then on goes to the supervisor, not to localStorage', async () => {
    const ws = await relaunch({ settings: { recent_folders: JSON.stringify(['C:\\Work\\Alpha']) } }, []);
    document.querySelector<HTMLButtonElement>('#sidebar [aria-label="Open a folder as a project"]')!.click();
    const input = document.querySelector<HTMLInputElement>('#overlays input[aria-label="Folder to open as a project"]')!;
    input.value = 'C:\\Work\\Beta';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.form!.requestSubmit();
    expect(ws.sent.filter((m) => m.type === 'set_setting').at(-1)).toEqual({ type: 'set_setting', key: 'recent_folders', value: JSON.stringify(['C:\\Work\\Beta', 'C:\\Work\\Alpha']) });
    expect(localStorage.getItem('kaava.projects.recent')).toBeNull();
  });
});

describe('Customize: When Kaava starts', () => {
  const rows = (): HTMLButtonElement[] => {
    const group = document.querySelector('[aria-labelledby="cz-restore"]');
    return group ? [...group.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]')] : [];
  };
  const openCustomize = (): void => document.querySelector<HTMLButtonElement>('[data-opens="customize"]')!.click();

  it('shows the kept mode, and a choice is sent to the supervisor', async () => {
    const ws = await relaunch({ restore_mode: 'tabs' }, []);
    openCustomize();
    expect(rows().map((r) => [r.querySelector('.lbl')!.textContent, r.getAttribute('aria-checked')])).toEqual([
      ['Nothing', 'false'],
      ['Tabs', 'true'],
      ['Tabs and screens', 'false'],
    ]);
    rows()[2].click();
    expect(ws.sent.at(-1)).toEqual({ type: 'set_setting', key: 'restore_mode', value: 'tabs_and_screens' });
    expect(rows()[2].getAttribute('aria-checked')).toBe('true');
  });

  it('a supervisor that keeps no state has no such row', async () => {
    await startApp(['focus', 'kitty', 'pause', 'snapshot']);
    openCustomize();
    expect(document.querySelector('[role="menu"]')).not.toBeNull();
    expect(rows()).toEqual([]);
  });
});

describe('the screens are saved before the window goes', () => {
  it("closing the window asks the supervisor to save every screen; its answer is told to Rust once", async () => {
    const ws = await relaunch({}, [kept(1, 'shell', false)]);
    tauri.calls = [];
    document.querySelector<HTMLButtonElement>('#topbar button.close[aria-label="Close"]')!.click();
    expect(ws.sent.at(-1)).toEqual({ type: 'flush' });
    ws.receive({ type: 'flushed' });
    expect(tauri.calls.filter((c) => c === 'end_session_flushed')).toHaveLength(1);
    ws.receive({ type: 'flushed' });
    expect(tauri.calls.filter((c) => c === 'end_session_flushed'), 'a flushed nobody asked for').toHaveLength(1);
  });

  it('a supervisor that keeps no state is not asked', async () => {
    const ws = await startApp(['focus', 'kitty', 'pause', 'snapshot']);
    document.querySelector<HTMLButtonElement>('#topbar button.close[aria-label="Close"]')!.click();
    expect(ws.sent.some((m) => m.type === 'flush')).toBe(false);
  });
});

describe("saved screens: Clear, and “Don't save this tab's screen” (Task 9)", () => {
  const openMenu = (): void => document.querySelector<HTMLButtonElement>('#terminal [data-opens="session"], [data-opens="session"]')!.click();
  const menuRow = (label: string): HTMLButtonElement | undefined =>
    [...document.querySelectorAll<HTMLButtonElement>('#overlays [role="menu"] button')].find((b) => b.querySelector('.lbl')?.textContent === label);
  const openCustomize = (): void => document.querySelector<HTMLButtonElement>('[data-opens="customize"]')!.click();

  it("the tab's menu turns its saving off and on, and clears its saved screen", async () => {
    const ws = await relaunch({ tabs: [tab(1, 0)] }, [kept(1, 'shell', false)]);
    openMenu();
    const row = menuRow('Don’t save this tab’s screen')!;
    expect(row.getAttribute('aria-checked')).toBe('false');
    row.click();
    expect(ws.sent.at(-1)).toEqual({ type: 'set_save_screen', session_id: 1, on: false });
    openMenu();
    expect(menuRow('Don’t save this tab’s screen')!.getAttribute('aria-checked')).toBe('true');
    menuRow('Don’t save this tab’s screen')!.click();
    expect(ws.sent.at(-1)).toEqual({ type: 'set_save_screen', session_id: 1, on: true });
    openMenu();
    menuRow('Clear this tab’s saved screen')!.click();
    expect(ws.sent.at(-1)).toEqual({ type: 'clear_saved', session_id: 1 });
  });

  it("a restored tab's strip says when its screen was saved, only for a screen that is saved", async () => {
    const at = Date.UTC(2026, 10, 24, 12, 0);
    await relaunch({ tabs: [tab(1, 0)] }, [{ ...kept(1, 'claude', true), restored: { screen: 'saved', saved_at: at, lost: true } }]);
    expect(document.querySelector('#strip .saved')?.textContent).toBe(`Saved ${savedLabel(at)}`);
  });

  it('no saved line for a restored tab whose screen is not there', async () => {
    await relaunch({ tabs: [tab(1, 0)] }, [{ ...kept(1, 'claude', true), restored: { screen: 'unreadable', saved_at: Date.UTC(2026, 10, 24), lost: true } }]);
    expect(document.querySelector('#strip .role')).not.toBeNull();
    expect(document.querySelector('#strip .saved')).toBeNull();
  });

  it('a session kept with saving off shows it checked', async () => {
    await relaunch({ tabs: [tab(1, 0)] }, [{ ...kept(1, 'shell', false), save_screen: false }]);
    openMenu();
    expect(menuRow('Don’t save this tab’s screen')!.getAttribute('aria-checked')).toBe('true');
  });

  it('Clear saved screens asks first; only a yes clears them all', async () => {
    const ws = await relaunch({ retention_days: 30 }, []);
    openCustomize();
    expect(document.querySelector('#overlays')!.textContent).toContain('kept for 30 days');
    expect(document.querySelector('#overlays')!.textContent).toContain('Kaava’s saved screens are encrypted. Claude Code keeps its own transcripts.');
    document.querySelector<HTMLButtonElement>('[data-clear-saved]')!.click();
    expect(await answer('cancel')).toBe('Clear every saved screen? The tabs stay; their last screens are deleted.');
    expect(ws.sent.some((m) => m.type === 'clear_saved'), 'cleared without a yes').toBe(false);
    openCustomize();
    document.querySelector<HTMLButtonElement>('[data-clear-saved]')!.click();
    expect(ws.sent.some((m) => m.type === 'clear_saved'), 'cleared before an answer').toBe(false);
    await answer('ok');
    expect(ws.sent.at(-1)).toEqual({ type: 'clear_saved' });
  });

  it('switching to a mode that restores no screens clears them; back to Tabs and screens does not', async () => {
    const ws = await relaunch({}, []);
    openCustomize();
    const modes = () => [...document.querySelectorAll<HTMLButtonElement>('[aria-labelledby="cz-restore"] [role="menuitemradio"]')];
    modes()[1].click(); // Tabs
    expect(ws.sent.slice(-2)).toEqual([{ type: 'set_setting', key: 'restore_mode', value: 'tabs' }, { type: 'clear_saved' }]);
    modes()[2].click(); // Tabs and screens
    expect(ws.sent.at(-1)).toEqual({ type: 'set_setting', key: 'restore_mode', value: 'tabs_and_screens' });
  });

  it('a supervisor that keeps no state offers none of it', async () => {
    const ws = await startApp(['focus', 'kitty', 'pause', 'snapshot']);
    ws.receive({ type: 'sessions', sessions: [kept(1, 'shell', false)] });
    openMenu();
    expect(menuRow('Don’t save this tab’s screen')).toBeUndefined();
    expect(menuRow('Clear this tab’s saved screen')).toBeUndefined();
  });
});
