// Launch profiles' link to the supervisor (docs/plans/2026-11-27-agent-adapters-and-profiles.md,
// Task B4): what the main bundle keeps of them, nothing more. Customize → Profiles is its own lazy
// chunk (ui/Profiles.tsx); while it is not loaded no profiles message is sent or read.

/** In `welcome.features`: the supervisor keeps launch profiles and the key store. */
export const FEATURE_PROFILES = 'profiles';

/** A profiles message to the supervisor (the chunk builds them; main only sends). */
export type ProfileMsg = Record<string, unknown> & { type: string };

export const profilesLink: {
  /** The supervisor lists FEATURE_PROFILES (set at each welcome). */
  on: boolean;
  /** Sends a profiles message (set by main.ts). */
  send: ((m: ProfileMsg) => void) | null;
  /** The chunk's reader of the messages main's own parse doesn't know (set when it loads). */
  take: ((raw: string) => boolean) | null;
} = { on: false, send: null, take: null };

/** In `welcome.features`: a project's model and effort for its new Claude tabs (ui/ProjectModel.tsx). */
export const FEATURE_PROJECT_MODEL = 'project_model';

/** A project's Model and Effort: on with the feature; its chunk's reader once loaded. It sends through `profilesLink.send`. */
export const modelLink: { on: boolean; take: ((raw: string) => boolean) | null } = { on: false, take: null };
