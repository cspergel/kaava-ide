// The `usage` chunk's handle (the quota forecaster): loaded the first time a `usage` comes or the
// popover opens, then kept. main.ts hands it each message; the overlay layer draws its popover,
// sheet and toast from it.
export type UsageChunk = typeof import('./Usage');

/** The chunk, once loaded. */
export let usageChunk: UsageChunk | null = null;
let loading: Promise<UsageChunk> | null = null;

/** Loads the chunk (once): every caller gets the same promise, so messages are taken in order. */
export const loadUsage = (): Promise<UsageChunk> =>
  (loading ??= import('./Usage').then((m) => (usageChunk = m)));
