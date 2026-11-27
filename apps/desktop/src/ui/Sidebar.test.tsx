// @vitest-environment jsdom
// The sidebar's project rows (plan Task 6, DESIGN §7a), rendered from a real store and status
// model: words and glyph shapes for every state, acknowledgement on a visit, keyed rows, and the
// one-time arrival classes.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { byRole, mount } from '../testing/render';
import { createStore, type Actions, type SessionFacts, type Store } from '../state/store';
import type { StatusEvent } from '../state/status';
import { PathBox, Sidebar } from './Sidebar';

type Ev = StatusEvent extends infer E ? (E extends unknown ? Omit<E, 'at'> : never) : never;

interface World {
  store: Store;
  actions: Actions & { openProject: ReturnType<typeof vi.fn> };
  key: (name: string) => string;
  /** Applies events (each a tick later) and publishes. */
  feed: (...events: Ev[]) => void;
  root: HTMLElement;
  row: (name: string) => HTMLButtonElement;
}

let unmount: (() => void) | null = null;
afterEach(() => {
  unmount?.();
  unmount = null;
});

/**
 * Projects by name with their sessions (Claude sessions, ids given); the first is current, and
 * its first session is shown. Every session reports idle signals first, so the Claude adapter
 * knows it.
 */
function world(projects: Record<string, number[]>): World {
  const store = createStore();
  let now = 1_000;
  const feed = (...events: Ev[]): void => {
    for (const e of events) store.feed({ ...e, at: (now += 1_000) } as StatusEvent);
    store.publishNow();
  };
  const keys = new Map<string, string>();
  const facts: SessionFacts[] = [];
  for (const [name, ids] of Object.entries(projects)) {
    const folder = `C:\\Work\\${name}`;
    const key = store.model.add(folder);
    keys.set(name, key);
    for (const id of ids) {
      facts.push({ id, title: `S0${id} · Claude`, program: 'claude', folder, project: key, alive: true, exitCode: null, orphan: false, saveScreen: true, chip: facts.filter((f) => f.project === key).length + 1 });
      feed({ type: 'spawned', session: id, project: key, program: 'claude' }, { type: 'signals', session: id, signals: { title: '✳ Claude Code', cursorHidden: false } });
    }
  }
  store.sessions.value = facts;
  const first = [...keys.values()][0];
  store.current.value = first;
  const firstSession = facts.find((f) => f.project === first);
  if (firstSession) feed({ type: 'shown', session: firstSession.id });
  else feed({ type: 'visited', project: first });
  const actions = {
    activate: vi.fn(), spawn: vi.fn(), kill: vi.fn(), close: vi.fn(), openFolder: vi.fn(), pickFolder: vi.fn(async () => null), focusTerminal: vi.fn(), setLayout: vi.fn(), setTheme: vi.fn(), setAmbient: vi.fn(), setRestoreMode: vi.fn(), setSaveScreen: vi.fn(), clearSaved: vi.fn(), setTerminalColors: vi.fn(), resume: vi.fn(), listConversations: vi.fn(), resumeConversation: vi.fn(), openBrief: vi.fn(), dismissClaudeHint: vi.fn(), minimize: vi.fn(), toggleMaximize: vi.fn(), closeWindow: vi.fn(), setSplit: vi.fn(), showIn: vi.fn(), typeIn: vi.fn(), lockPane: vi.fn(), removePane: vi.fn(), spyDetail: vi.fn(), feed: vi.fn(),
    openProject: vi.fn((project: string) => {
      store.current.value = project;
      feed({ type: 'visited', project });
    }),
  };
  const m = mount(<Sidebar store={store} actions={actions} />);
  unmount = m.unmount;
  const key = (name: string): string => keys.get(name)!;
  const row = (name: string): HTMLButtonElement => {
    const el = [...m.root.querySelectorAll<HTMLButtonElement>('[data-project]')].find((b) => b.dataset.project === key(name));
    if (!el) throw new Error(`no row ${name}`);
    return el;
  };
  return { store, actions, key, feed, root: m.root, row };
}

const working = (session: number): Ev => ({ type: 'signals', session, signals: { title: '◐ Fixing the build', cursorHidden: false } });
const waiting = (session: number): Ev => ({ type: 'signals', session, signals: { title: '✳ Fixing the build', cursorHidden: true } });

/** Five projects in the background, one per state, and Home (current). */
function everyState(): World {
  const w = world({ Home: [1], NeedsProj: [2], FailProj: [3], DoneProj: [4], WorkProj: [5], IdleProj: [6] });
  w.feed(working(2), waiting(2), { type: 'exited', session: 3, code: 1 }, { type: 'exited', session: 4, code: 0 }, working(5));
  return w;
}

const STATES = [
  ['NeedsProj', 'Needs you', /need(s)? you/i],
  ['FailProj', 'Failed', /failed/i],
  ['DoneProj', 'Done', /done/i],
  ['WorkProj', '1 working', /working/i],
  ['IdleProj', 'Idle', /idle/i],
] as const;

describe('every state of DESIGN §7a has a word and a glyph shape of its own', () => {
  it('expanded: the word is on screen in the row', () => {
    const w = everyState();
    for (const [name, word] of STATES) expect(w.row(name).textContent, name).toContain(word);
    expect(w.row('NeedsProj').querySelector('.sbadge')!.textContent).toBe('Needs you');
    expect(w.row('FailProj').querySelector('.sbadge')!.textContent).toBe('Failed');
    expect(w.row('DoneProj').querySelector('.sbadge')!.textContent).toBe('Done');
    expect(w.row('WorkProj').querySelector('.sbadge'), 'working has no badge').toBeNull();
    expect(w.row('IdleProj').querySelector('.sbadge')).toBeNull();
    // Unseen Needs you and Failed are lit (tint and edge); Done has its badge only (DESIGN §7a).
    expect(STATES.map(([name]) => w.row(name).dataset.lit)).toEqual(['attention', 'error', undefined, undefined, undefined]);
  });

  it('collapsed: no words on screen, each in the accessible name and the tooltip', () => {
    const w = everyState();
    w.store.layout.value = 'focus';
    for (const [name, , spoken] of STATES) {
      const r = w.row(name);
      expect(r.textContent, `${name} shows no words`).toBe('');
      expect(r.getAttribute('aria-label'), name).toMatch(spoken);
      expect(r.getAttribute('aria-label'), name).toContain(name);
      expect(r.title).toBe(r.getAttribute('aria-label'));
    }
    expect(w.row('NeedsProj').getAttribute('aria-label')).toBe('NeedsProj: 1 needs you, new');
  });

  it('colour is never the only difference: every two states differ in glyph shape, and expanded also in words', () => {
    const w = everyState();
    const expanded = STATES.map(([name]) => ({ glyph: w.row(name).querySelector('.line .st')!.className, text: w.row(name).querySelector('.txt')!.textContent!.replace(name, '') }));
    w.store.layout.value = 'focus';
    const collapsed = STATES.map(([name]) => w.row(name).querySelector('.corner')!.className);
    for (let i = 0; i < STATES.length; i++) {
      for (let j = i + 1; j < STATES.length; j++) {
        const pair = `${STATES[i][0]} / ${STATES[j][0]}`;
        expect(expanded[i].glyph, pair).not.toBe(expanded[j].glyph);
        expect(expanded[i].text, pair).not.toBe(expanded[j].text);
        expect(collapsed[i], pair).not.toBe(collapsed[j]);
      }
    }
  });
});

describe('a visit acknowledges', () => {
  it('clicking a row opens the project: its Done and Failed are cleared, its Needs you unlit, the badge kept', () => {
    const w = world({ Home: [1], Mixed: [2, 3, 4] });
    w.feed(working(2), waiting(2), { type: 'exited', session: 3, code: 1 }, { type: 'exited', session: 4, code: 0 });
    const before = w.row('Mixed');
    expect(before.dataset.lit).toBe('attention');
    expect(before.textContent).toContain('1 needs you · 1 failed · 1 done');
    before.click();
    expect(w.actions.openProject).toHaveBeenCalledWith(w.key('Mixed'));
    const after = w.row('Mixed');
    expect(after).toBe(before);
    expect(after.querySelector('.sbadge')!.textContent, 'the agent still waits').toBe('Needs you');
    expect(after.dataset.lit, 'seen').toBeUndefined();
    expect(after.querySelector('.line')!.textContent).toBe('1 needs you');
    expect(after.getAttribute('aria-current')).toBe('true');
    expect(w.row('Home').getAttribute('aria-current')).toBeNull();
  });
});

describe('rows are keyed by project', () => {
  it('a state change keeps every row element; a row above going keeps the rows below', () => {
    const w = world({ Home: [1], Alpha: [2], Beta: [3], Gamma: [4] });
    const [home, alpha, beta, gamma] = ['Home', 'Alpha', 'Beta', 'Gamma'].map((n) => w.row(n));
    w.feed({ type: 'exited', session: 3, code: 1 });
    expect(w.row('Beta').dataset.lit).toBe('error');
    expect([w.row('Home'), w.row('Alpha'), w.row('Beta'), w.row('Gamma')]).toEqual([home, alpha, beta, gamma]);
    expect(w.row('Gamma') === gamma && w.row('Beta') === beta).toBe(true);
    // Alpha's only session closes: its row goes; Beta's and Gamma's elements stay theirs.
    w.store.sessions.value = w.store.sessions.peek().filter((s) => s.id !== 2);
    w.feed({ type: 'removed', session: 2 });
    expect(w.root.querySelectorAll('[data-project]')).toHaveLength(3);
    expect(w.row('Beta')).toBe(beta);
    expect(w.row('Gamma')).toBe(gamma);
    expect(beta.dataset.lit, 'its state went with it').toBe('error');
  });
});

describe('the arrival motion is one-time', () => {
  it('Done highlights on the publish of its event and not on the next, on the same element', () => {
    const w = world({ Home: [1], Beta: [2, 3] });
    const beta = w.row('Beta');
    w.feed({ type: 'exited', session: 2, code: 0 });
    expect(beta.classList.contains('flash')).toBe(true);
    expect(beta.classList.contains('err')).toBe(false);
    w.feed({ type: 'activity', session: 3 });
    expect(w.row('Beta')).toBe(beta);
    expect(beta.classList.contains('flash')).toBe(false);
    expect(beta.dataset.state, 'the steady state stays').toBe('done');
  });

  it('Failed highlights red; Needs you pulses; neither lasts past the next publish', () => {
    const w = world({ Home: [1], Beta: [2], Gamma: [3] });
    w.feed({ type: 'exited', session: 2, code: 2 });
    expect(w.row('Beta').className).toBe('proj flash err');
    w.feed(working(3), waiting(3));
    expect(w.row('Gamma').classList.contains('pulse')).toBe(true);
    expect(w.row('Beta').classList.contains('flash')).toBe(false);
    w.feed({ type: 'windowFocus', focused: true });
    expect(w.row('Gamma').classList.contains('pulse')).toBe(false);
    expect(w.row('Gamma').dataset.lit).toBe('attention');
  });
});

describe('the path box: Browse… opens Windows’ folder picker', () => {
  function pathBox(picked: Promise<string | null>): { browse: ReturnType<typeof vi.fn>; onOpen: ReturnType<typeof vi.fn>; root: HTMLElement } {
    const browse = vi.fn(() => picked);
    const onOpen = vi.fn();
    const m = mount(<PathBox recent={['C:\\Work\\Alpha']} onOpen={onOpen} browse={browse} />);
    unmount = m.unmount;
    return { browse, onOpen, root: m.root };
  }
  const browseButton = (root: HTMLElement): HTMLButtonElement => byRole(root, 'button', 'Browse…')[0] as HTMLButtonElement;
  /** Lets the picker's promise settle and its `then` run. */
  const settle = async (): Promise<void> => {
    for (let i = 0; i < 3; i++) await Promise.resolve();
  };

  it('a folder picked opens as Enter does, once', async () => {
    const p = pathBox(Promise.resolve('D:\\New\\Gamma'));
    expect(p.browse).not.toHaveBeenCalled();
    browseButton(p.root).click();
    expect(p.browse).toHaveBeenCalledTimes(1);
    await settle();
    expect(p.onOpen).toHaveBeenCalledWith('D:\\New\\Gamma');
    expect(p.onOpen).toHaveBeenCalledTimes(1);
  });

  it('a cancel opens nothing, and the typed box and the recent folders stay', async () => {
    const p = pathBox(Promise.resolve(null));
    browseButton(p.root).click();
    expect(p.browse).toHaveBeenCalledTimes(1);
    await settle();
    expect(p.onOpen).not.toHaveBeenCalled();
    expect(p.root.querySelector('input[aria-label="Folder to open as a project"]')).not.toBeNull();
    expect(byRole(p.root, 'button', 'C:\\Work\\Alpha')).toHaveLength(1);
  });

  it('it is a plain button: it never submits the typed path', async () => {
    const p = pathBox(new Promise(() => {}));
    const input = p.root.querySelector<HTMLInputElement>('input')!;
    input.value = 'C:\\Typed';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    expect(browseButton(p.root).type).toBe('button');
    browseButton(p.root).click();
    await settle();
    expect(p.onOpen).not.toHaveBeenCalled();
  });
});
