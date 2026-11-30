// New project's link (docs/plans/2026-11-29-new-project.md): all the main bundle keeps of it. The
// sheet is its own lazy chunk (ui/NewProject.tsx), opened from the projects menu and Start; it sends
// through `profilesLink.send` and reads its two replies through `take`.

/** In `welcome.features`: the supervisor understands `project_create`. */
export const FEATURE_PROJECT_CREATE = 'project_create';

export const newProjectLink: {
  /** The supervisor lists FEATURE_PROJECT_CREATE (set at each welcome). */
  on: boolean;
  /** The chunk's reader of `project_created` and `project_create_refused` (set when it loads). */
  take: ((raw: string) => boolean) | null;
} = { on: false, take: null };
