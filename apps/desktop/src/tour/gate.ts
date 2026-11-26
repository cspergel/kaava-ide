// The tour's one piece in the main bundle (plan Task O3): whether this is a first launch, and the
// loader of the tour's own chunk (Tour.tsx), imported only when the tour shows. Once `tour_seen` is
// set, nothing here runs again and the chunk is never imported: no listener, no observer, no timer.
import type { StateMsg } from '../protocol';
import type { Store } from '../state/store';
import type { SessionId } from '../state/status';

/** The supervisor's setting (its allow-list), written once when the tour is dismissed. */
export const TOUR_SEEN = 'tour_seen';

/**
 * A first launch: the state database has nothing saved (no tabs, no window, no layout, no setting,
 * `tour_seen` included) and this webview holds none of Kaava's own keys. An existing install
 * upgraded to a Kaava with the tour has saved something, so it never gets it (question 1).
 */
export const firstLaunch = (m: StateMsg, localKeys: readonly string[]): boolean =>
  m.tabs.length === 0 && !m.window && m.layout == null && Object.keys(m.settings).length === 0 && !localKeys.some((k) => k.startsWith('kaava.'));

/** A session shown on screen (the tab shown, or a pane of the split) that needs you, if any. */
export function needsYouShown(store: Store): SessionId | null {
  const shown = store.split.value?.panes.map((p) => p.session) ?? [store.shown.value];
  return shown.find((id) => id !== null && store.status.value.sessions.get(id)?.state === 'needsYou') ?? null;
}

/** What the chunk is given. */
export interface TourHost {
  store: Store;
  /** The keyboard back to the terminal. */
  focusTerminal(): void;
  /** Skip, Done or Esc. */
  onEnd(): void;
}

export interface TourChunk {
  runTour(host: TourHost): void;
}

/** The tour's own chunk: the one dynamic import (main.ts hands it to `tourGate`). */
export const loadTour = (): Promise<TourChunk> => import('./Tour');

/**
 * `soon` (a first launch): one second after, in idle time (`idle`, which may drop it: a window
 * gone), while the page is `shown` and no session on screen needs you (else a second later
 * again), the tour opens. `run` (Customize's row): it
 * opens now, from stop 1. The first dismissal writes `tour_seen` (`seen`: false when it could not
 * be sent, to try at the next one).
 */
export function tourGate(store: Store, focusTerminal: () => void, load: () => Promise<TourChunk>, seen: () => boolean, idle: (fn: () => void) => void, shown: () => boolean) {
  let open = false;
  let wrote = false;
  let pending = false;
  const run = (): void => {
    if (open) return;
    open = true;
    void load().then((m) =>
      m.runTour({
        store,
        focusTerminal,
        onEnd: () => {
          open = false;
          wrote ||= seen();
        },
      }),
    );
  };
  const later = (): void => {
    setTimeout(() => idle(() => (shown() && needsYouShown(store) === null ? run() : later())), 1000);
  };
  return {
    run,
    soon: () => {
      if (pending) return;
      pending = true;
      later();
    },
  };
}
