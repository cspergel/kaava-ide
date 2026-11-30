// @vitest-environment jsdom
// The Workspaces + with project binders (the user's report: "when i click + to add multiple
// workspaces it just changes the one i'm on"): the real main.ts in the real index.html with a fake
// supervisor that lists FEATURE_BINDERS and answers `save_binder` as the supervisor does.
// - Each folder opened with the + is a project of its own (an explicit binder, kept in state.db):
//   every one added stays listed, the newest is current, and a click on a row swaps to it.
// - A folder already a project's switches to it (no second row); a closed one is opened again.
// - Any number of them: 20 added in a row are all listed, each one click away, after a relaunch too.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, startApp, stubApp } from './testing/fake-socket';
import type { BinderRecord } from './binders/proto';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    activate(): void {}
    onContextLoss(): void {}
    dispose(): void {}
  },
}));

const FEATURES = ['focus', 'kitty', 'pause', 'snapshot', 'persist', 'binders'];
const IDE = 'C:\\Users\\me\\Documents\\Coding Projects\\kaava-IDE';
const ARC = 'C:\\Users\\me\\Documents\\Coding Projects\\ArcMinute';
const NATIVE = 'C:\\Users\\me\\Documents\\Coding Projects\\kaava-native';

const rows = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('#sidebar [data-project]')];
const rowNames = (): string[] => rows().map((r) => r.querySelector('.name')?.textContent ?? '');
const currentName = (): string | undefined => rows().find((r) => r.getAttribute('aria-current') === 'true')?.querySelector('.name')?.textContent ?? undefined;
const types = (ws: FakeSocket): string[] => ws.sent.map((m) => String(m.type));

/**
 * The supervisor's side of binders, as far as the + needs it: `save_binder` with no id makes an
 * explicit, open binder of its folders (state.db's row); with an id, makes that one explicit.
 * `savedFirst`: whether `binder_saved` comes before the new `binders` list (either may).
 */
function fakeBinders(ws: FakeSocket, start: BinderRecord[], savedFirst = false): BinderRecord[] {
  const list = [...start];
  let n = 0;
  const send = ws.send.bind(ws);
  ws.send = (data: string): void => {
    send(data);
    const m = JSON.parse(data) as { type: string; id?: string; roots?: string[] };
    if (m.type === 'save_binder' && m.roots) {
      let id = m.id;
      if (id) {
        const at = list.findIndex((b) => b.id === id);
        list[at] = { ...list[at], explicit: true, roots: m.roots.map((path) => ({ path })) };
      } else {
        id = `new${++n}`;
        list.push({ id, explicit: true, open: true, position: list.length, roots: m.roots.map((path) => ({ path })) });
      }
      const saved = { type: 'binder_saved', id };
      const binders = { type: 'binders', binders: list.map((b) => ({ ...b })) };
      queueMicrotask(() => {
        for (const r of savedFirst ? [saved, binders] : [binders, saved]) ws.receive(r);
      });
    } else if (m.type === 'set_binder_open' && (m as { open?: boolean }).open) {
      const at = list.findIndex((b) => b.id === m.id);
      list[at] = { ...list[at], open: true };
      queueMicrotask(() => ws.receive({ type: 'binders', binders: list.map((b) => ({ ...b })) }));
    }
  };
  return list;
}

async function boot(binders: BinderRecord[] = []): Promise<FakeSocket> {
  const ws = await startApp(FEATURES);
  await vi.waitFor(() => expect(types(ws)).toContain('watch_binders'), { timeout: 1000 });
  ws.receive({ type: 'binders', binders });
  ws.receive({ type: 'membership', entries: [] });
  await vi.waitFor(() => expect(types(ws)).toContain('load_state'), { timeout: 1000 });
  ws.receive({ type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, tabs: [], settings: {} });
  ws.receive({ type: 'sessions', sessions: [] });
  return ws;
}

/** The Workspaces +, a folder typed in its path box, Enter. */
async function plus(folder: string): Promise<void> {
  document.querySelector<HTMLButtonElement>('#sidebar [data-opens="pathbox"]')!.click();
  const input = await vi.waitFor(() => document.querySelector<HTMLInputElement>('#overlays input[aria-label="Folder to open as a project"]') ?? Promise.reject(new Error('no path box')), { timeout: 1000 });
  input.value = folder;
  input.dispatchEvent(new Event('input', { bubbles: true }));
  input.closest('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
  await new Promise((r) => setTimeout(r, 0)); // the supervisor's answers
}

const click = (name: string): void => rows().find((r) => r.querySelector('.name')?.textContent === name)!.click();

beforeEach(() => {
  stubApp();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

describe('the Workspaces + with binders', () => {
  for (const savedFirst of [false, true]) {
    it(`adds each folder as a project of its own, the newest current, every one listed and a click away (binder_saved ${savedFirst ? 'first' : 'last'})`, async () => {
      const ws = await boot();
      const kept = fakeBinders(ws, [], savedFirst);
      await plus(IDE);
      expect(currentName()).toBe('kaava-IDE');
      await plus(ARC);
      expect(currentName()).toBe('ArcMinute');
      await plus(NATIVE);
      expect(rowNames()).toEqual(['kaava-IDE', 'ArcMinute', 'kaava-native']);
      expect(currentName()).toBe('kaava-native');
      // Each one an explicit binder: kept by the supervisor, so it comes back.
      expect(kept.map((b) => [b.roots[0].path, b.explicit, b.open])).toEqual([[IDE, true, true], [ARC, true, true], [NATIVE, true, true]]);
      for (const name of ['ArcMinute', 'kaava-IDE', 'kaava-native']) {
        click(name);
        expect(currentName()).toBe(name);
        expect(rowNames()).toEqual(['kaava-IDE', 'ArcMinute', 'kaava-native']);
      }
    });
  }

  it('a folder that is already a project switches to it, with no second row', async () => {
    const ws = await boot();
    fakeBinders(ws, []);
    await plus(IDE);
    await plus(ARC);
    const saves = types(ws).filter((t) => t === 'save_binder').length;
    await plus(IDE.toUpperCase() + '\\');
    expect(types(ws).filter((t) => t === 'save_binder').length, 'nothing saved again').toBe(saves);
    expect(rowNames()).toEqual(['kaava-IDE', 'ArcMinute']);
    expect(currentName()).toBe('kaava-IDE');
  });

  it("a folder with tabs (an implicit binder's) is made explicit, not a second project", async () => {
    const ws = await boot([{ id: 'imp', explicit: false, open: true, position: 0, roots: [{ path: ARC }] }]);
    fakeBinders(ws, [{ id: 'imp', explicit: false, open: true, position: 0, roots: [{ path: ARC }] }]);
    await plus(ARC);
    expect(ws.sent.filter((m) => m.type === 'save_binder')).toEqual([{ type: 'save_binder', id: 'imp', roots: [ARC] }]);
    await plus(IDE);
    expect(rowNames()).toEqual(['ArcMinute', 'kaava-IDE']);
  });

  it('a closed project is opened again rather than made twice', async () => {
    const closed: BinderRecord = { id: 'arc', explicit: true, open: false, roots: [{ path: ARC }], last_opened_at: 1 };
    const ws = await boot([closed]);
    fakeBinders(ws, [closed]);
    await plus(ARC);
    expect(ws.sent.filter((m) => m.type === 'save_binder')).toEqual([]);
    expect(ws.sent.filter((m) => m.type === 'set_binder_open').at(-1)).toEqual({ type: 'set_binder_open', id: 'arc', open: true });
  });

  it('keeps any number: 20 added in a row are all listed and swapped between, and all come back after a relaunch', async () => {
    const folders = Array.from({ length: 20 }, (_, i) => `D:\\Work\\Project${String(i + 1).padStart(2, '0')}`);
    const names = folders.map((f) => f.slice(f.lastIndexOf('\\') + 1));
    const ws = await boot();
    const kept = fakeBinders(ws, []);
    const t0 = performance.now();
    for (const f of folders) await plus(f);
    const took = performance.now() - t0;
    expect(rowNames()).toEqual(names);
    expect(currentName()).toBe('Project20');
    for (const name of [names[0], names[9], names[19], names[4]]) {
      click(name);
      expect(currentName()).toBe(name);
    }
    expect(rowNames()).toHaveLength(20);
    expect(took, '20 adds stay quick').toBeLessThan(5000);
    // A relaunch: the supervisor lists the binders it kept; every one is a row again.
    await boot(kept.map((b) => ({ ...b })));
    expect(rowNames()).toEqual(names);
    click('Project07');
    expect(currentName()).toBe('Project07');
  });
});
