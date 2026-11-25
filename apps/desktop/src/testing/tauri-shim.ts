// The Tauri APIs main.ts uses, stood in for the comparison page's build only (`vite build --mode
// compare`, vite.config.ts aliases them here; plan Task 16): the app runs in headless Edge with a
// fake supervisor (scripts/fake-supervisor.mjs) whose port the page's URL names (`?port=N`). Never
// in the app's own build.
const port = Number(new URLSearchParams(location.search).get('port') ?? 0);

/** `ensure_supervisor` and `find_supervisor`: the fake's endpoint. The rest: their fallbacks. */
export async function invoke<T>(cmd: string): Promise<T> {
  if (cmd === 'ensure_supervisor' || cmd === 'find_supervisor') return { port, token: 'compare' } as T;
  if (cmd === 'caret_blink') return null as T; // Windows' caret blink off: the screenshots are still
  // A page may stand in for Windows Terminal's scheme (`window.__compareScheme`, wt_scheme.rs's reply shape).
  const scheme = (window as { __compareScheme?: unknown }).__compareScheme;
  if (cmd === 'terminal_font') return { face: 'Cascadia Mono', sizePt: 12, sizePx: 16, weight: 400, lineHeight: 1, profile: null, ...(scheme ? { scheme } : {}) } as T;
  return undefined as T;
}

/** No window: main.ts takes this as jsdom's case (no caption state to follow). */
export function getCurrentWindow(): never {
  throw new Error('no Tauri window in the comparison build');
}

export async function openUrl(): Promise<void> {}
