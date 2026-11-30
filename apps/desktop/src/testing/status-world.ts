// A real store and status model for the chrome's component tests: projects by name with Claude
// sessions, events fed in (each a second after the last, on the clock in use), and actions that
// carry out what main.ts would do to the store (visits, shows). No DOM: tests mount what they need.
import { vi } from 'vitest';
import { createStore, type Actions, type SessionFacts, type Store } from '../state/store';
import type { StatusEvent } from '../state/status';

export type Ev = StatusEvent extends infer E ? (E extends unknown ? Omit<E, 'at'> : never) : never;

export interface World {
  store: Store;
  actions: Actions & Record<Exclude<keyof Actions, 'peek'>, ReturnType<typeof vi.fn>>;
  key: (name: string) => string;
  /** Applies events, each stamped with the clock's time, and publishes. */
  feed: (...events: Ev[]) => void;
}

/** Claude signals: a turn running, a turn waiting on the user (permission, question). */
export const working = (session: number): Ev => ({ type: 'signals', session, signals: { title: '◐ Fixing the build', cursorHidden: false } });
export const waiting = (session: number): Ev => ({ type: 'signals', session, signals: { title: '✳ Fixing the build', cursorHidden: true } });

/** Projects by name with their sessions' ids; the first is current and its first session shown. */
export function world(projects: Record<string, number[]>): World {
  const store = createStore();
  const feed = (...events: Ev[]): void => {
    for (const e of events) store.feed({ ...e, at: Date.now() } as StatusEvent);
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
      feed({ type: 'spawned', session: id, project: key, program: 'claude', title: `S0${id} · Claude` }, { type: 'signals', session: id, signals: { title: '✳ Claude Code', cursorHidden: false } });
    }
  }
  store.sessions.value = facts;
  const first = [...keys.values()][0];
  store.current.value = first;
  const shown = facts.find((f) => f.project === first);
  if (shown) {
    store.shown.value = shown.id;
    feed({ type: 'shown', session: shown.id });
  } else feed({ type: 'visited', project: first });
  const actions = {
    activate: vi.fn((id: number) => {
      const f = store.sessions.peek().find((s) => s.id === id);
      if (!f) return;
      store.current.value = f.project;
      store.shown.value = id;
      feed({ type: 'shown', session: id });
    }),
    spawn: vi.fn(), kill: vi.fn(), close: vi.fn(), openFolder: vi.fn(), pickFolder: vi.fn(async () => null), focusTerminal: vi.fn(), refit: vi.fn(), setLayout: vi.fn(), setTheme: vi.fn(), setAmbient: vi.fn(), setRestoreMode: vi.fn(), setSaveScreen: vi.fn(), clearSaved: vi.fn(), setTerminalColors: vi.fn(), resume: vi.fn(), listConversations: vi.fn(), resumeConversation: vi.fn(), openBrief: vi.fn(), dismissClaudeHint: vi.fn(), minimize: vi.fn(), toggleMaximize: vi.fn(), closeWindow: vi.fn(),
    // The Windows notification's (the messages sent are main.ts's).
    setOsNotify: vi.fn((on: boolean) => void (store.osNotify.value = on)), osNotifyStatus: vi.fn(), osNotifyShortcut: vi.fn(),
    setSplit: vi.fn(), showIn: vi.fn(), typeIn: vi.fn(), lockPane: vi.fn(), removePane: vi.fn(), spyDetail: vi.fn(), showTour: vi.fn(), quit: vi.fn(),
    // The review cards, as main.ts carries them out on the store (the messages sent are main.ts's).
    reviewOpen: vi.fn((id: number) => {
      store.review.open.value = id;
      store.review.current.value = null;
    }),
    reviewClose: vi.fn((id: number) => {
      if (store.review.open.peek() !== id) return;
      store.review.open.value = null;
      store.review.current.value = null;
    }),
    reviewApprove: vi.fn((id: number) => {
      store.review.approving.value = id;
    }),
    askForChanges: vi.fn(),
    // The quota forecaster's (the messages sent are main.ts's).
    usageSend: vi.fn(), lowerEffort: vi.fn(), copyText: vi.fn(), openUrl: vi.fn(), interruptMany: vi.fn(),
    // The collision radar (the messages sent and the split made are main.ts's).
    dismissCollision: vi.fn(),
    showBoth: vi.fn(),
    openProject: vi.fn((project: string) => {
      store.current.value = project;
      feed({ type: 'visited', project });
    }),
    feed: vi.fn((e: StatusEvent) => {
      store.feed(e);
      store.publishNow();
    }),
  };
  return { store, actions, key: (name) => keys.get(name)!, feed };
}
