// The alerts' CSS chunk's handle (ui/alerts-css.ts): preloaded on idle after startup (main.ts), or
// loaded by the first toast or queue, then kept.
let loading: Promise<unknown> | null = null;

/** Loads the chunk (once): its CSS is in the page once it resolves. */
export const loadAlertsCss = (): Promise<unknown> => (loading ??= import('./alerts-css'));
