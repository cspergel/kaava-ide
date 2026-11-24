// Which terminal holds a WebGL renderer. Browsers cap WebGL contexts (Chromium: about 16 per
// page, after which it drops the oldest), so only the visible terminals (one, or a split's two) hold one. Hidden terminals
// are paused by xterm.js (no rendering) and keep parsing their output.

/** What main.ts does to one tab's renderer. */
export interface WebglOps<T> {
  holds(tab: T): boolean;
  /** Loads a WebGL renderer; false if WebGL is unavailable (xterm.js keeps its DOM renderer). */
  load(tab: T): boolean;
  /** Disposes the renderer and frees its context at once (`loseContexts`). */
  release(tab: T): void;
}

/**
 * Makes `target` the only tab with a WebGL renderer. Its renderer is loaded *before* the others
 * are released: the WebGL addon shares one glyph atlas between terminals with the same options
 * (CharAtlasCache.acquireTextureAtlas) and deletes it with its last owner, so loading first reuses
 * it instead of drawing every glyph again.
 */
export function switchWebgl<T>(target: T, tabs: Iterable<T>, ops: WebglOps<T>): void {
  if (!ops.holds(target)) ops.load(target);
  releaseHidden(target, tabs, ops);
}

/**
 * Releases the renderer of every tab but `shown`. main.ts loads the shown tab's at once and calls
 * this a little later (two frames), with the tab shown by then: a tab just hidden is paused by
 * xterm.js only once its IntersectionObserver reports, and until then the DOM renderer that
 * replaces a released WebGL one draws every row of its `display: none` pane, measuring each glyph.
 */
export function releaseHidden<T>(shown: T | null, tabs: Iterable<T>, ops: WebglOps<T>): void {
  releaseAllBut(shown === null ? [] : [shown], tabs, ops);
}

/** As `releaseHidden`, for the tabs on screen: a split's two panes each keep their renderer (Task 15). */
export function releaseAllBut<T>(shown: readonly T[], tabs: Iterable<T>, ops: WebglOps<T>): void {
  for (const tab of tabs) {
    if (!shown.includes(tab) && ops.holds(tab)) ops.release(tab);
  }
}

/**
 * Frees the WebGL contexts of `canvases` now (WEBGL_lose_context) rather than at garbage
 * collection: the WebGL addon's dispose only removes its canvas, and a burst of tab switches would
 * otherwise pile up contexts towards Chromium's cap. 2D canvases (getContext('webgl2') is null for
 * them) are skipped.
 */
export function loseContexts(canvases: Iterable<{ getContext(kind: 'webgl2'): unknown }>): void {
  for (const canvas of canvases) {
    const gl = canvas.getContext('webgl2') as { getExtension(name: string): { loseContext(): void } | null } | null;
    gl?.getExtension('WEBGL_lose_context')?.loseContext();
  }
}
