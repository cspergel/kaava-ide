// What a `sessions` reply (the answer to the `list` sent after every welcome) does to the tabs:
// on the first connection and after every reconnect alike, the client takes the supervisor's list
// as the truth. Pure: main.ts carries out the plan.
//
// With a supervisor that keeps state (Phase 1 plan, Task 6), the first restore also has the tabs it
// kept (`saved`: the restore mode and the tabs of `state`), and the list has the sessions it kept
// for them (`SessionInfo.restored`: ended, no process):
// - *Nothing:* as before, a fresh Claude tab when nothing runs; the restored sessions are removed.
// - *Tabs* and *Tabs and screens:* every saved tab comes back, in its saved order, before any tab
//   of a session started since. A restored shell's tab gets a fresh shell in its saved folder
//   (`fresh`); a restored Claude tab, or another agent's (Codex), comes back ended. A saved tab whose session is not listed is
//   dropped; a restored session no saved tab names is removed. No default Claude on top of them.
import type { Program, RestoreMode, SessionId, SessionInfo, TabRecord } from './protocol';

export interface RestorePlan {
  /** Sessions with no tab yet: make one (in the supervisor's order). */
  create: SessionInfo[];
  /** Every listed session: attach it (each `attached` resets its terminal, the replay follows). */
  attach: SessionId[];
  /** Tabs whose session is gone: show them as ended, keep them until closed, never attach them. */
  orphan: SessionId[];
  /** Sessions to spawn. */
  spawn: Program[];
  /** Restored sessions no tab will show: remove them (`kill`). Only with saved state. */
  drop?: SessionId[];
  /**
   * Restored shells whose tab gets a fresh shell in its saved folder (no old screen, as Windows
   * Terminal's `persistedLayout`): spawn one there, put it in that tab's place, remove the old one.
   */
  fresh?: { replaces: SessionId; cwd: string | null }[];
}

/** What a supervisor that keeps state kept: the restore mode and the saved tabs. */
export interface SavedTabs {
  mode: RestoreMode;
  tabs: TabRecord[];
}

/**
 * @param first the first connection since Kaava started (or since the sessions ended): a supervisor
 *   with no sessions then gets a Claude tab, as on a fresh start.
 * @param tabIds the sessions that have a tab.
 * @param pending what the user asked to spawn while there was no connection; spawned instead of
 *   the default Claude.
 * @param saved what a supervisor that keeps state kept (the first restore only; null otherwise).
 */
export function planRestore({ first, tabIds, sessions, pending, saved = null }: { first: boolean; tabIds: SessionId[]; sessions: SessionInfo[]; pending: Program[]; saved?: SavedTabs | null }): RestorePlan {
  const have = new Set(tabIds);
  const restoring = saved !== null && saved.mode !== 'nothing';
  const byKey = new Map(sessions.filter((s) => s.key !== undefined).map((s) => [s.key!, s]));
  // The saved tabs, in their order, that name a listed session.
  const savedOrder = restoring
    ? [...saved.tabs].sort((a, b) => a.position - b.position).flatMap((t) => (byKey.has(t.session_key) ? [byKey.get(t.session_key)!] : []))
    : [];
  const inSaved = new Set(savedOrder.map((s) => s.session_id));
  // Restored sessions are shown only as saved tabs; any other is removed.
  const drop = sessions.filter((s) => s.restored !== undefined && !inSaved.has(s.session_id) && !have.has(s.session_id)).map((s) => s.session_id);
  const dropped = new Set(drop);
  const kept = sessions.filter((s) => !dropped.has(s.session_id));
  const ordered = [...savedOrder, ...kept.filter((s) => !inSaved.has(s.session_id))];
  const listed = new Set(kept.map((s) => s.session_id));
  // Only a plain shell is continued. A non-Claude agent's tab (Codex: `program` shell, `agent` set,
  // AP14) comes back ended as a Claude tab does, its Resume its adapter's on the user's click: a
  // `reopen` would put PowerShell where the agent was.
  const fresh = savedOrder.filter((s) => s.restored !== undefined && s.program === 'shell' && s.agent === undefined && !have.has(s.session_id)).map((s) => ({ replaces: s.session_id, cwd: s.cwd ?? null }));
  const spawn: Program[] = pending.length > 0 ? [...pending] : first && ordered.length === 0 ? ['claude'] : [];
  return {
    create: ordered.filter((s) => !have.has(s.session_id)),
    // A restored session has nothing to stream; attaching it shows its end (and, from Task 8, its last screen).
    attach: ordered.map((s) => s.session_id),
    orphan: tabIds.filter((id) => !listed.has(id)),
    spawn,
    ...(saved !== null ? { drop, fresh } : {}),
  };
}
