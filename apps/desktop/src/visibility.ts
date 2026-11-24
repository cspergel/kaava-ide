// What the tab shown does while the page is hidden. The page is hidden while the window is
// minimized: the desktop then sets the webview's IsVisible to false (src-tauri lib.rs,
// `Minimized`), and Chromium throttles the page's timers and draws nothing. xterm.js parses its
// writes from timers, so output sent to a hidden page piles up unparsed (and xterm.js throws away
// writes once 50 MB are pending). The tab shown is therefore paused while the page is hidden,
// exactly as a hidden tab is: the supervisor streams it on while its output is light (its queries
// are still answered here) and holds it while it is heavy, and showing the page again resumes it,
// as a tab switch does, which catches it up with everything that arrived meanwhile.

/** The tab shown, as far as hiding and showing the page goes. */
export interface ShownTab {
  /** Its output streams to this client (`SessionView.isStreaming`). */
  streaming: boolean;
  /** It is paused (`SessionView.isPaused`). */
  paused: boolean;
  /** Its session is alive: an ended one writes nothing more, so pausing it would save nothing. */
  alive: boolean;
}

export type VisibilityStep = 'pause' | 'resume' | 'none';

/**
 * What to do with the tab shown when the page has just been hidden (`hidden`) or shown again.
 * `canPause`: the connection is open and the supervisor lists FEATURE_PAUSE (without it nothing
 * changes: every tab streams, as before).
 */
export function visibilityStep(hidden: boolean, tab: ShownTab, canPause: boolean): VisibilityStep {
  if (!canPause) return 'none';
  if (hidden) return tab.streaming && tab.alive ? 'pause' : 'none';
  return tab.paused ? 'resume' : 'none';
}
