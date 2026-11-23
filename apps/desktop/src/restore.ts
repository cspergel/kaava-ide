// What a `sessions` reply (the answer to the `list` sent after every welcome) does to the tabs:
// on the first connection and after every reconnect alike, the client takes the supervisor's list
// as the truth. Pure: main.ts carries out the plan.
import type { Program, SessionId, SessionInfo } from './protocol';

export interface RestorePlan {
  /** Sessions with no tab yet: make one (in the supervisor's order). */
  create: SessionInfo[];
  /** Every listed session: attach it (each `attached` resets its terminal, the replay follows). */
  attach: SessionId[];
  /** Tabs whose session is gone: show them as ended, keep them until closed, never attach them. */
  orphan: SessionId[];
  /** Sessions to spawn. */
  spawn: Program[];
}

/**
 * @param first the first connection since Kaava started (or since the sessions ended): a supervisor
 *   with no sessions then gets a Claude tab, as on a fresh start.
 * @param tabIds the sessions that have a tab.
 * @param pending what the user asked to spawn while there was no connection; spawned instead of
 *   the default Claude.
 */
export function planRestore({ first, tabIds, sessions, pending }: { first: boolean; tabIds: SessionId[]; sessions: SessionInfo[]; pending: Program[] }): RestorePlan {
  const listed = new Set(sessions.map((s) => s.session_id));
  const have = new Set(tabIds);
  const spawn: Program[] = pending.length > 0 ? [...pending] : first && sessions.length === 0 ? ['claude'] : [];
  return {
    create: sessions.filter((s) => !have.has(s.session_id)),
    attach: sessions.map((s) => s.session_id),
    orphan: tabIds.filter((id) => !listed.has(id)),
    spawn,
  };
}
