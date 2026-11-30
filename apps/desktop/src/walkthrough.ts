// The two doors (the user's ask, 2026-11-30: "2 entryways with customization after"): all the main
// bundle keeps of them. The sheet is its own lazy chunk (ui/Walkthrough.tsx), opened from Start,
// the empty screen, a project row's Run… and New project's Go; it reads `plan_found` through `take`.
import type { ComponentType } from 'preact';
import { signal } from '@preact/signals';
import type { Actions, Store } from './state/store';

/** In `welcome.features`: the supervisor understands `plan_find`. */
export const FEATURE_PLAN_FIND = 'plan_find';

/**
 * The sheet, open on a folder (null: none picked yet). `view`: the two doors (`doors`), door 2 on
 * the folder (`existing`); none: the folder's run (its Watch view), else door 2.
 */
export interface WalkOpen {
  folder: string | null;
  view?: 'doors' | 'existing';
}

/** What the Chief of Staff panel takes, where the Watch view shows it. */
export type CosPanelProps = { store: Store; actions: Actions; project: string; folder: string };

export const walkLink = {
  /** The supervisor lists FEATURE_PLAN_FIND (set at each welcome); without it Use this plan… lists the survey's. */
  on: false,
  /** The chunk's reader of `plan_found` (set when it loads). */
  take: null as ((raw: string) => boolean) | null,
  open: signal<WalkOpen | null>(null),
  /** The folders (state/projects.ts `folderKey`) with a plan running: their row's "Plan running" chip. */
  running: signal<ReadonlySet<string>>(new Set()),
  /**
   * The Chief of Staff right panel, shown in the Watch view: the dock's (ui/CosDock.tsx), set as
   * the Watch view's chunk loads (ui/WalkWatch.tsx `CosPanel`), before that view draws. Null (only
   * a test): the Watch view shows Open Chief of Staff instead.
   */
  cosPanel: null as ComponentType<CosPanelProps> | null,
};

/** Opens the sheet (it closes nothing else). */
export const openWalk = (o: WalkOpen): void => void (walkLink.open.value = o);
