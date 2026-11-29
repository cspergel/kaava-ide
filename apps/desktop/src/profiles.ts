// Launch profiles' link to the supervisor (docs/plans/2026-11-27-agent-adapters-and-profiles.md,
// Task B4): what the main bundle keeps of them, nothing more. Customize → Profiles is its own lazy
// chunk (ui/Profiles.tsx); while it is not loaded no profiles message is sent or read. A project's
// model and effort keeps its chips' words here (each project's row and its Claude tab's strip:
// ui/ModelChip.tsx); its picker is its own chunk (ui/ProjectModel.tsx).
import { signal } from '@preact/signals';
import { folderKey } from './state/projects';
import { FEATURE_SHELL_COMMAND, type ShellCommand } from './protocol';

/** In `welcome.features`: the supervisor keeps launch profiles and the key store. */
export const FEATURE_PROFILES = 'profiles';

/** A profiles message to the supervisor (the chunk builds them; main only sends). */
export type ProfileMsg = Record<string, unknown> & { type: string };

export const profilesLink: {
  /** The supervisor lists FEATURE_PROFILES (set at each welcome). */
  on: boolean;
  /** The supervisor lists FEATURE_SHELL_COMMAND: shell profiles' commands and suggestions (set at each welcome). */
  shell?: boolean;
  /** Sends a profiles message (set by main.ts). */
  send: ((m: ProfileMsg) => void) | null;
  /** The chunk's reader of the messages main's own parse doesn't know (set when it loads). */
  take: ((raw: string) => boolean) | null;
} = { on: false, send: null, take: null };

/**
 * A shell profile's command for a `spawn`, or null when it may not be sent: the supervisor doesn't
 * list FEATURE_SHELL_COMMAND (an older one would start PowerShell instead, so nothing is sent),
 * it is not connected, the tab is not a shell (a Claude tab starts as Claude Code, exactly as
 * typed), or the command has no program. A copy: program and arguments, each kept as it is.
 */
export function shellSpawn(features: readonly string[], connected: boolean, kind: string, c: ShellCommand): ShellCommand | null {
  if (!connected || kind !== 'shell' || !features.includes(FEATURE_SHELL_COMMAND) || !c.exe.trim()) return null;
  return { exe: c.exe, args: [...c.args] };
}

/** In `welcome.features`: a project's model and effort for its new Claude tabs (ui/ProjectModel.tsx). */
export const FEATURE_PROJECT_MODEL = 'project_model';

/** A project's entry in `project_models`, as far as its chip needs it. */
interface Entry {
  project: string;
  model?: string;
  effort?: string;
  local_effort?: string;
}

/** An alias or a model's name, short: `opus` → Opus, `claude-opus-5-5` → Opus 5.5, `sonnet[1m]` → Sonnet 1M; else as it is. */
const nice = (m: string): string => {
  const x = /^(?:claude-)?(opus|sonnet|haiku|fable)(?:-(\d+)(?:-(\d+))?)?(\[1m\])?$/i.exec(m);
  return x ? x[1][0].toUpperCase() + x[1].slice(1).toLowerCase() + (x[2] ? ` ${x[2]}${x[3] ? `.${x[3]}` : ''}` : '') + (x[4] ? ' 1M' : '') : m;
};

/** A project's chip: "Opus · high", "Default · high" (an effort only), "Opus", or "Default". The effort fixed for new tabs, else this project's Claude default. */
export function chipLabel(e: Omit<Entry, 'project'> | undefined): string {
  const effort = e?.effort ?? e?.local_effort;
  return `${e?.model ? nice(e.model) : 'Default'}${effort ? ` · ${effort}` : ''}`;
}

/** Each project's chip label, by its folder's key ([`folderKey`]). */
const labels = signal<ReadonlyMap<string, string>>(new Map());
export const modelLabel = (folder: string | null | undefined): string => labels.value.get(folderKey(folder)) ?? 'Default';
/** The chips from a `project_models` list (the chunk's reader calls it too). */
export function setLabels(list: readonly Entry[]): void {
  labels.value = new Map(list.map((p) => [folderKey(p.project), chipLabel(p)]));
}

/** Main's reader until the chunk loads: a `project_models` list, for the chips only. */
export const takeLabels = (raw: string): boolean => {
  let m: { type?: unknown; list?: unknown };
  try {
    m = JSON.parse(raw) as typeof m;
  } catch {
    return false;
  }
  if (m?.type !== 'project_models' || !Array.isArray(m.list) || !m.list.every((p: Entry) => typeof p?.project === 'string')) return false;
  setLabels(m.list as Entry[]);
  return true;
};

/** A project's Model and Effort: on with the feature; main's chip reader, then its chunk's reader once loaded. It sends through `profilesLink.send`. */
export const modelLink: { on: boolean; take: ((raw: string) => boolean) | null } = { on: false, take: takeLabels };
