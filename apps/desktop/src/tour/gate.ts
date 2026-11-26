// The tour's one piece in the main bundle (plan Task O3): whether this is a first launch, and the
// loader of the tour's own chunk (Tour.tsx), imported only when the tour shows. Once `tour_seen` is
// set, nothing here runs again and the chunk is never imported: no listener, no observer, no timer.
import type { StateMsg } from '../protocol';
import type { Store } from '../state/store';

/** The supervisor's setting (its allow-list), written once when the tour is dismissed. */
export const TOUR_SEEN = 'tour_seen';

/**
 * A first launch: the state database has nothing saved (no tabs, no window, no layout, no setting,
 * `tour_seen` included). An existing install upgraded to a Kaava with the tour has saved something
 * (its window's place at least), so it never gets it (question 1).
 */
export const firstLaunch = (m: StateMsg): boolean => !m.tabs.length && !m.window && m.layout == null && !Object.keys(m.settings).length;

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
 * gone), while the page is shown and no session needs you (the bell's count; else a second later
 * again), the tour opens, unless it has been opened already (by another `soon`: a reconnect's
 * State, or by Customize). `run` (Customize's row): it opens now, from stop 1. The first
 * dismissal writes `tour_seen` (`seen`: false when it could not be sent, to try at the next one).
 */
export function tourGate(store: Store, focusTerminal: () => void, load: () => Promise<TourChunk>, seen: () => boolean, idle: (fn: () => void) => void) {
  /** Never opened, open, or opened and ended. */
  let at: 0 | 1 | 2 = 0;
  let wrote = false;
  const run = (): void => {
    if (at === 1) return;
    at = 1;
    void load().then((m) =>
      m.runTour({
        store,
        focusTerminal,
        onEnd: () => {
          at = 2;
          wrote ||= seen();
        },
      }),
    );
  };
  const soon = (): void => {
    setTimeout(() => idle(() => at || (document.hidden || store.status.value.bell ? soon() : run())), 1000);
  };
  return { run, soon };
}
