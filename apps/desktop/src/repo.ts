// Repo watching (FEATURE_REPO; crates/kaava-ipc/src/repo.rs): the messages, their parser, and the
// glue that keeps the supervisor watching the folders of this window's tabs (the Spy and status bar
// plan, Tasks 10 and 12). In a file of its own so the other lanes' protocol additions don't collide.
//
// Rules (crates/kaava-supervisor/src/repo/watch.rs):
// - `watch_repo` (only if `welcome.features` lists FEATURE_REPO): the supervisor sends `repo` for
//   that folder at once (from what it already knows) and on each change, until `unwatch_repo`. One
//   watch per worktree is shared by every folder in it and every client. At most 64 per connection.
// - `repo.repo` is null when the folder is in no repository (or git is not installed). Every other
//   value is read, never guessed: what git or the state files don't say is left out.
// - `repo_view` says which folder the tab shown is in (its repository is checked most often) and
//   whether the window is minimized (then nothing runs for it until it is shown again).
// - Kaava never fetches: ahead/behind are as of `fetched_at`, the last fetch someone else ran.
import type { Store } from './state/store';

export const FEATURE_REPO = 'repo';
/** The most folders one connection may watch (the supervisor's MAX_WATCHED_REPOS). */
export const MAX_WATCHED = 64;

export interface RepoDirty {
  /** Paths listed (a file both staged and modified is one). */
  changed: number;
  staged: number;
  modified: number;
  untracked: number;
  conflicted: number;
}

export type RepoOp = 'merge' | 'rebase' | 'cherry_pick' | 'revert' | 'am';
export type CheckState = 'running' | 'passed' | 'failed' | 'finished';

/** A build or test run a tab was seen running: never one Kaava ran. */
export interface RepoCheck {
  state: CheckState;
  runner: string;
  command: string;
  passed?: number;
  failed?: number;
  total?: number;
  session_id: number;
  at: number;
  stale: boolean;
}

export interface RepoState {
  root: string;
  branch?: string;
  head?: string;
  upstream?: string;
  ahead?: number;
  behind?: number;
  fetched_at?: number;
  dirty: RepoDirty;
  op?: RepoOp;
  checks?: { build?: RepoCheck; tests?: RepoCheck };
  checked_at: number;
}

export interface RepoMsg {
  type: 'repo';
  path: string;
  repo: RepoState | null;
}

export type RepoClientMsg =
  | { type: 'watch_repo'; path: string }
  | { type: 'unwatch_repo'; path: string }
  | { type: 'repo_view'; shown?: string; minimized?: boolean };

export const repoMsg = {
  watch: (path: string): RepoClientMsg => ({ type: 'watch_repo', path }),
  unwatch: (path: string): RepoClientMsg => ({ type: 'unwatch_repo', path }),
  view: (shown: string | null, minimized: boolean): RepoClientMsg => ({ type: 'repo_view', ...(shown !== null ? { shown } : {}), ...(minimized ? { minimized } : {}) }),
};

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);
const isU32 = (v: unknown): v is number => Number.isInteger(v) && (v as number) >= 0 && (v as number) <= 0xffff_ffff;
const isTime = (v: unknown): v is number => Number.isSafeInteger(v) && (v as number) >= 0;
const opt = (v: unknown, ok: (x: unknown) => boolean): boolean => v === undefined || ok(v);
const isText = (v: unknown): boolean => typeof v === 'string';
const OPS: readonly string[] = ['merge', 'rebase', 'cherry_pick', 'revert', 'am'];
const CHECK_STATES: readonly string[] = ['running', 'passed', 'failed', 'finished'];

const isDirty = (v: unknown): boolean => isObj(v) && ['changed', 'staged', 'modified', 'untracked', 'conflicted'].every((k) => isU32(v[k]));
const isCheck = (v: unknown): boolean =>
  isObj(v) && typeof v.state === 'string' && CHECK_STATES.includes(v.state) && isText(v.runner) && isText(v.command) &&
  opt(v.passed, isU32) && opt(v.failed, isU32) && opt(v.total, isU32) && isU32(v.session_id) && isTime(v.at) && typeof v.stale === 'boolean';
const isState = (v: unknown): v is RepoState =>
  isObj(v) && isText(v.root) && opt(v.branch, isText) && opt(v.head, isText) && opt(v.upstream, isText) && opt(v.ahead, isU32) &&
  opt(v.behind, isU32) && opt(v.fetched_at, isTime) && isDirty(v.dirty) && opt(v.op, (o) => typeof o === 'string' && OPS.includes(o)) &&
  opt(v.checks, (c) => isObj(c) && opt(c.build, isCheck) && opt(c.tests, isCheck)) && isTime(v.checked_at);

/** A `repo` message, or null for anything not exactly one (protocol.ts `parseServerMsg` calls it). */
export function parseRepoMsg(m: Obj): RepoMsg | null {
  return typeof m.path === 'string' && (m.repo === null || isState(m.repo)) ? (m as unknown as RepoMsg) : null;
}

/** A tab, as the watch needs it: its session and its start folder. */
export interface RepoTab {
  id: number;
  cwd: string | null;
}

/**
 * Keeps the supervisor watching the folders of this window's tabs (each Claude tab's latest linked
 * folder, else its start folder: plan D7), the shown tab's first, and writes what it says into the
 * store (`repos`, `repoFolder`). Sends only what changed. main.ts calls `sync` whenever the tabs,
 * the tab shown or the window's visibility change.
 */
export class RepoWatch {
  private on = false;
  private watched = new Set<string>();
  private view = '';
  private linked = new Map<number, string>();

  constructor(
    private readonly send: (m: RepoClientMsg) => void,
    private readonly store: Store,
  ) {}

  /** A new connection: nothing is watched on it yet; `enabled`: its supervisor lists FEATURE_REPO. */
  reset(enabled: boolean): void {
    this.on = enabled;
    this.watched.clear();
    this.view = '';
    this.store.repos.value = new Map();
  }

  /** A Claude tab's link said where Claude works now. True if that changes its folder. */
  noteLink(id: number, cwd: string | undefined): boolean {
    if (!cwd || this.linked.get(id) === cwd) return false;
    this.linked.set(id, cwd);
    return true;
  }

  /** The folder the status bar follows for tab `t`. */
  folderOf(t: RepoTab): string | null {
    return this.linked.get(t.id) ?? t.cwd;
  }

  /** Watches the tabs' folders (the shown one first, 64 at most), and says which is shown. */
  sync(tabs: readonly RepoTab[], shown: number | null, minimized: boolean): void {
    for (const id of [...this.linked.keys()]) if (!tabs.some((t) => t.id === id)) this.linked.delete(id);
    const shownTab = shown === null ? undefined : tabs.find((t) => t.id === shown);
    const folder = shownTab ? this.folderOf(shownTab) : null;
    this.store.repoFolder.value = folder;
    if (!this.on) return;
    const want = new Set<string>();
    if (folder) want.add(folder);
    for (const t of tabs) {
      const f = this.folderOf(t);
      if (f && want.size < MAX_WATCHED) want.add(f);
    }
    let dropped = false;
    for (const f of [...this.watched]) {
      if (want.has(f)) continue;
      this.send(repoMsg.unwatch(f));
      this.watched.delete(f);
      dropped = true;
    }
    if (dropped) {
      const next = new Map(this.store.repos.peek());
      for (const k of next.keys()) if (!this.watched.has(k)) next.delete(k);
      this.store.repos.value = next;
    }
    for (const f of want) {
      if (this.watched.has(f)) continue;
      this.watched.add(f);
      this.send(repoMsg.watch(f));
    }
    const view = JSON.stringify([folder, minimized]);
    if (view !== this.view) {
      this.view = view;
      this.send(repoMsg.view(folder, minimized));
    }
  }

  /** A `repo` message: kept for its folder while it is watched. */
  onRepo(m: RepoMsg): void {
    if (!this.watched.has(m.path)) return;
    const prev = this.store.repos.peek();
    if (prev.has(m.path) && JSON.stringify(prev.get(m.path)) === JSON.stringify(m.repo)) return;
    const next = new Map(prev);
    next.set(m.path, m.repo);
    this.store.repos.value = next;
  }
}
