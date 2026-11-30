// A project's Chief of Staff run, as the planning presets and the panel see it (lazy chunks only).
// The user's run of 2026-11-30: while Run plan…'s lead was being interviewed, the Watch view's
// "Open Build Map" showed the Build Map's planning presets (no plan yet), and "Map this project"
// went to the lead as a second prompt; Claude switched to it and dropped the interview. So while a
// project has a run (Run plan…'s "Plan running", or a Chief of Staff lead linked to a live tab:
// `cos.setLeads`), no preset that fills or sends a prompt for the lead is offered: the run's state
// is shown instead.
import { LEAD_NAME } from '../state/cosPrompts';
import { folderKey, type ProjectKey } from '../state/projects';
import type { Store } from '../state/store';
import { walkLink } from '../walkthrough';

export interface CosRun {
  /** The lead's tab (none yet: Run plan… is still starting it). */
  lead?: number;
  /** Run plan… runs it (its Watch view reopens it). */
  walk: boolean;
  /** "The Chief of Staff is writing the plan · the lead is working". */
  words: string;
}

const STATE: Record<string, string> = { working: 'the lead is working', idle: 'the lead is at its prompt', needsYou: 'the lead needs you in its tab' };

/** `project`'s run, or null: none (its presets may show). */
export function cosRun(store: Store, project: ProjectKey): CosRun | null {
  const folder = store.model.get(project)?.folder;
  const walk = !!folder && walkLink.running.value.has(folderKey(folder));
  const linked = store.cos.leads(project).find((l) => l.lead === LEAD_NAME)?.session_id;
  const tab = linked !== undefined ? store.sessions.value.find((f) => f.id === linked && f.alive) : undefined;
  if (!walk && !tab) return null;
  const state = tab ? store.status.value.sessions.get(tab.id)?.state : undefined;
  const words = `The Chief of Staff is writing the plan · ${tab ? (STATE[state ?? ''] ?? 'the lead is starting') : 'the lead is starting'}`;
  return { ...(tab ? { lead: tab.id } : {}), walk, words };
}
