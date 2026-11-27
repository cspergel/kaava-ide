// The project binders' handles in the main bundle (the binders plan, W11): the feature's name and
// the two chunks. `Binders` (the model and its glue) loads when a supervisor lists the feature;
// `BinderUi` (the project menus and dialogs) on the first menu, chevron or All projects….
// Nothing else of binders is in the main bundle. (`import()` loads a chunk once, however often asked.)
import { h, type JSX } from 'preact';
import { signal } from '@preact/signals';

export const FEATURE_BINDERS = 'binders';

/** The model's chunk, once loaded. */
export let bindersChunk: typeof import('./Binders') | null = null;
export const loadBinders = () => import('./Binders').then((m) => (bindersChunk = m));

/** The UI's chunk, once loaded. */
export const binderUi = signal<typeof import('./BinderUi') | null>(null);

/** The UI chunk's part `n`, given `props`: nothing until the chunk is loaded (and it is asked for then). */
export function Part(props: { n: keyof typeof import('./BinderUi') } & Record<string, unknown>): JSX.Element | null {
  const C = binderUi.value?.[props.n] as ((p: object) => JSX.Element | null) | undefined;
  if (!C) void import('./BinderUi').then((m) => (binderUi.value = m));
  return C ? h(C, props) : null;
}
