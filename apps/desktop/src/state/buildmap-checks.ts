// The Build Map's build and test evidence (the Spy plan, Task 11; the controller plan, MC10): the
// owner tab's own runs, from the repo watcher's states (`store.repos`), in the status bar's words.
// Evidence only: a run is said as it was seen (failed, finished, running), never as "verified".
import type { RepoState } from '../repo';
import { checkWords } from '../ui/StatusBar';
import type { SessionId } from '../protocol';

/** "Build failed", "Tests 877 passed (before the latest changes)": tab `session`'s runs seen. */
export function checkEvidence(repos: ReadonlyMap<string, RepoState | null>, session: SessionId): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const r of repos.values()) {
    if (!r?.checks) continue;
    for (const [key, what] of [['build', 'Build'], ['tests', 'Tests']] as const) {
      const c = r.checks[key];
      // Two folders of one worktree carry the same run once.
      if (!c || c.session_id !== session || seen.has(`${r.root}|${key}`)) continue;
      seen.add(`${r.root}|${key}`);
      out.push(checkWords(what, c) + (c.stale ? ' (before the latest changes)' : ''));
    }
  }
  return out;
}
