// Run plan… (docs/plans/2026-11-30-run-plan-walkthrough.md): all the main bundle keeps of the
// walkthrough. The sheet is its own lazy chunk (ui/Walkthrough.tsx), opened from the project row,
// the empty screen, Start and the end of New project…; it reads `plan_found` through `take`.
import type { ComponentType } from 'preact';
import { signal } from '@preact/signals';
import type { Actions, Store } from './state/store';

/** In `welcome.features`: the supervisor understands `plan_find`. */
export const FEATURE_PLAN_FIND = 'plan_find';

/** The walkthrough, open: on a folder (null: pick one), at a step, with New project's plans chosen. */
export interface WalkOpen {
  folder: string | null;
  /** New project's plans (`docs/plans/…`), the first preselected. */
  plans?: readonly string[];
  /** New project copied mockups into `docs/cos/mockups/`. */
  mockups?: boolean;
  /** The step to show (0 Project, 1 Plan, 2 Team, 3 How much it asks). */
  step?: number;
}

/** What lane (b)'s Chief of Staff panel takes, where the walkthrough's Watch view shows it. */
export type CosPanelProps = { store: Store; actions: Actions; project: string; folder: string };

export const walkLink = {
  /** The supervisor lists FEATURE_PLAN_FIND (set at each welcome); without it the Plan step uses the survey. */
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

/** Opens the walkthrough (it closes nothing else). */
export const openWalk = (o: WalkOpen): void => void (walkLink.open.value = o);
