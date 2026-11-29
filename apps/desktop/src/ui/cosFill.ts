// What the Chief of Staff's buttons share (the Graph view, the Log, the offers, the review's two
// axes; each in a lazy chunk, so this imports nothing of the main bundle but types): the lead's tab,
// and the one way they act, **filling the composer** (R2, CS1). Nothing here sends: the composer's
// own Enter or ➤ does, the user's.
import { useEffect } from 'preact/hooks';
import { fillAt } from '../state/cosView';
import type { PlaybookInfo, RunsLink, TeamSpec } from '../runs';
import type { ProjectKey } from '../state/projects';
import type { Store } from '../state/store';

/**
 * The lead's tab in `project`: the one the Chief of Staff sheet named (`cos.leads`), else the tab
 * whose worktree branch is the plan's integration branch, else none (the composer then picks the
 * project's lead tab itself, the Claude tab with the lowest chip).
 */
export function leadTab(store: Store, project: ProjectKey, integration?: string): number | undefined {
  const named = store.cos.leads(project)[0]?.session_id;
  if (named !== undefined) return named;
  return integration ? store.sessions.value.find((s) => s.project === project && s.alive && s.worktree === integration)?.id : undefined;
}

/** Puts `text` (its `▌` the caret) in the composer, To `to` (else the project's lead tab), Mode Ask. Sends nothing. */
export function fill(store: Store, text: string, to?: number): void {
  const c = store.composer;
  store.plans.close();
  c.summon(to !== undefined ? [to] : undefined);
  c.play({ mode: 'ask', ...fillAt(text), ...(to !== undefined ? { to: [to] } : {}) });
}

/** Watches `project`'s Chief of Staff folder while the calling view is mounted (none without a folder). */
export function useCosWatch(store: Store, project: ProjectKey, folder: string | null | undefined, on = true): void {
  useEffect(() => (on && folder ? store.cos.view(project, folder) : undefined), [project, folder, on]);
}

/**
 * The team as last approved for `folder` (the agent files' Approve, kept by Team Builder's preview
 * even with no Save: E2E run 4), else its newest saved team.
 */
export function approvedTeam(runs: RunsLink | undefined, folder: string | null): TeamSpec | undefined {
  const a = runs?.approved?.value;
  const saved = teamOf(runs, folder);
  return a && a.folder === folder && (!saved || a.at >= saved.info.updated) ? a.spec : saved?.spec;
}

/** The project's newest saved team (a playbook with a tree, for this folder or every project). */
export function teamOf(runs: RunsLink | undefined, folder: string | null): { id: string; spec: TeamSpec; info: PlaybookInfo } | null {
  // A folder compared as state/projects.ts `folderKey` does (its case and its slashes), without importing the main bundle.
  const key = (f: string | null): string => (f ?? '').trim().replace(/\//g, '\\').replace(/\\+$/, '').toLowerCase();
  const t = (runs?.playbooks.value ?? []).filter((b) => b.team && (!b.project || key(b.project) === key(folder))).sort((a, b) => b.updated - a.updated)[0];
  return t?.team ? { id: t.id, spec: t.team, info: t } : null;
}
