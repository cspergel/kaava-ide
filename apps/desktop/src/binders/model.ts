// The desktop's model of project binders (the binders plan, Task 5), pure: no DOM, no timers.
//
// - **Every project is a binder** (PB1). An implicit one is keyed as a project is today, by its
//   folder's key (state/projects.ts `folderKey` of its primary root), so its layout stays where it
//   is (`LayoutRecord.projects`) and an older build reads it as before. An explicit one (named, of
//   several folders, or closed once) is keyed `binder:<id>`, and its layout goes under
//   `LayoutRecord.binders[<id>]` (PB10). Making one explicit moves its entry once.
// - **Which binder a tab is in** is the supervisor's answer (`membership`, PB3); a tab it has not
//   answered for stays in its folder's project, as without the feature.
// - **What a row shows** (PB9): the open binders, the closed ones counted, a chevron only when
//   there is something under it, and the nested lines: each root with its tabs, and under it the
//   worktrees that have a tab.
import { folderKey, folderName, type ProjectKey } from '../state/projects';
import { parseSplit, type LayoutRecord, type ProjectLayout } from '../state/persist';
import type { SessionId } from '../protocol';
import type { BinderRecord, MembershipEntry } from './proto';

/** An explicit binder's project key: `binder:<id>` (never a folder's key: a folder key has no `binder:` drive). */
export const BINDER_KEY = 'binder:';

/** The project key of a binder (see the file's comment). */
export const binderKey = (b: BinderRecord): ProjectKey => (b.explicit ? BINDER_KEY + b.id : folderKey(b.roots[0]?.path));

/** The binder id in an explicit binder's key, or null for a folder's key. */
export const idOfKey = (key: ProjectKey): string | null => (key.startsWith(BINDER_KEY) ? key.slice(BINDER_KEY.length) : null);

/** Whether `folder` is `root` or inside it (keys compared, so case and separators alike). */
export function inside(folder: string | null | undefined, root: string): boolean {
  const f = folderKey(folder);
  const r = folderKey(root);
  if (f === '' || r === '') return false;
  return f === r || f.startsWith(r.endsWith('\\') ? r : `${r}\\`);
}

/** The innermost of `roots` that holds `folder` (its index), or -1. */
export function rootIndex(roots: readonly string[], folder: string | null | undefined): number {
  let best = -1;
  roots.forEach((r, i) => {
    if (inside(folder, r) && (best < 0 || folderKey(r).length > folderKey(roots[best]).length)) best = i;
  });
  return best;
}

export class BinderModel {
  /** Every binder, by id, in the supervisor's order. */
  readonly binders = new Map<string, BinderRecord>();
  /** Each live session's binder, as the supervisor said. */
  readonly members = new Map<SessionId, MembershipEntry>();
  /** Each binder's key as last set (to see one change: the one-time move). */
  private keys = new Map<string, ProjectKey>();

  clear(): void {
    this.binders.clear();
    this.members.clear();
    this.keys.clear();
  }

  /** The whole list (`binders`): the keys that changed, from → to (a binder made explicit). */
  setBinders(list: readonly BinderRecord[]): Array<[from: ProjectKey, to: ProjectKey]> {
    this.binders.clear();
    const changed: Array<[ProjectKey, ProjectKey]> = [];
    const keys = new Map<string, ProjectKey>();
    for (const b of list) {
      this.binders.set(b.id, b);
      const key = binderKey(b);
      keys.set(b.id, key);
      const was = this.keys.get(b.id);
      if (was !== undefined && was !== key) changed.push([was, key]);
    }
    this.keys = keys;
    return changed;
  }

  /** `membership`: the entries given replace those sessions' own (`whole`: the first after a watch, every session's). */
  setMembership(entries: readonly MembershipEntry[], whole: boolean): void {
    if (whole) this.members.clear();
    for (const e of entries) this.members.set(e.session_id, e);
  }

  /** The binder a session is in, if the supervisor said and the binder is known. */
  binderOf(session: SessionId): BinderRecord | undefined {
    const e = this.members.get(session);
    return e ? this.binders.get(e.binder_id) : undefined;
  }

  /** The project a session is in, or undefined (not answered for: its folder's, as without binders). */
  keyOf(session: SessionId): ProjectKey | undefined {
    const b = this.binderOf(session);
    return b ? binderKey(b) : undefined;
  }

  /** The binder whose project `key` is. */
  byKey(key: ProjectKey): BinderRecord | undefined {
    const id = idOfKey(key);
    if (id !== null) return this.binders.get(id);
    for (const b of this.binders.values()) if (!b.explicit && binderKey(b) === key) return b;
    return undefined;
  }

  /** The open binders, in the sidebar's order (`position`, then the supervisor's). */
  open(): BinderRecord[] {
    return [...this.binders.values()].filter((b) => b.open).sort((a, b) => (a.position ?? Infinity) - (b.position ?? Infinity));
  }

  /** The closed ones, last opened first. */
  closed(): BinderRecord[] {
    return [...this.binders.values()].filter((b) => !b.open).sort((a, b) => (b.last_opened_at ?? 0) - (a.last_opened_at ?? 0));
  }

  /**
   * The rows with something under them (the chevron, PB9): more than one folder, or a worktree
   * with a tab in it (`tabs`: the sessions that have a tab).
   */
  nested(tabs: ReadonlySet<SessionId>): Set<ProjectKey> {
    const out = new Set<ProjectKey>();
    for (const b of this.binders.values()) if (b.open && b.roots.length > 1) out.add(binderKey(b));
    for (const [id, e] of this.members) {
      const b = this.binders.get(e.binder_id);
      if (b?.open && e.via === 'worktree' && tabs.has(id)) out.add(binderKey(b));
    }
    return out;
  }
}

/** A tab as the nested lines need it. */
export interface LineTab {
  id: SessionId;
  folder: string | null;
}

/** One root's line, with its worktrees that have a tab. */
export interface RootLine {
  path: string;
  name: string;
  missing: boolean;
  tabs: SessionId[];
  worktrees: Array<{ path: string; branch?: string; tabs: SessionId[] }>;
}

/**
 * A binder's nested lines (§2.4): each root, in order, with its tabs (by the innermost root that
 * holds their folder), and under it each worktree with a tab (by the supervisor's membership; a
 * worktree outside every root goes under the primary).
 */
export function binderLines(b: BinderRecord, tabs: readonly LineTab[], members: ReadonlyMap<SessionId, MembershipEntry>): RootLine[] {
  const paths = b.roots.map((r) => r.path);
  const lines: RootLine[] = b.roots.map((r) => ({ path: r.path, name: folderName(r.path), missing: r.missing === true, tabs: [], worktrees: [] }));
  for (const t of tabs) {
    const e = members.get(t.id);
    if (!e || e.binder_id !== b.id) continue;
    if (e.via === 'worktree' && e.worktree) {
      const line = lines[Math.max(0, rootIndex(paths, e.worktree.path))];
      let wt = line.worktrees.find((w) => folderKey(w.path) === folderKey(e.worktree!.path));
      if (!wt) line.worktrees.push((wt = { path: e.worktree.path, ...(e.worktree.branch ? { branch: e.worktree.branch } : {}), tabs: [] }));
      wt.tabs.push(t.id);
      continue;
    }
    lines[Math.max(0, rootIndex(paths, t.folder))].tabs.push(t.id);
  }
  return lines;
}

/**
 * PB11's composer fill: one `/add-dir` line (Claude Code's own command) per root of the binder
 * but the one the tab works in (the innermost that holds `folder`, its folder or its worktree's),
 * a path with a space quoted. Kaava never adds `--add-dir`; the user sends these, or not.
 */
export function addDirLines(b: BinderRecord, folder: string | null): string {
  const paths = b.roots.map((r) => r.path);
  const own = rootIndex(paths, folder);
  return paths
    .filter((_, i) => i !== own)
    .map((p) => `/add-dir ${/\s/.test(p) ? `"${p}"` : p}`)
    .join('\n');
}

/**
 * The breadcrumb's root (§2.4, "Shop ▾ / web"): a tab's folder's name when it is in one of its
 * binder's roots that is not the primary; null otherwise (the primary, a worktree, one folder).
 */
export function rootName(b: BinderRecord | undefined, entry: MembershipEntry | undefined, folder: string | null): string | null {
  if (!b || b.roots.length < 2 || entry?.via === 'worktree') return null;
  const at = rootIndex(b.roots.map((r) => r.path), folder);
  return at > 0 ? folderName(b.roots[at].path) : null;
}

/** A binder's own layout (`LayoutRecord.binders[<id>]`): a project's, its tab shown, and its row expanded. */
export interface BinderLayout extends ProjectLayout {
  /** The tab it showed, by its session's key (an explicit binder's). */
  shown?: string;
  /** Its sidebar row expanded into its folders (PB9; any binder's). */
  expanded?: boolean;
}

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

/** `LayoutRecord.binders` as kept: each entry that reads (one that does not is left out alone). */
export function readBinderLayouts(v: unknown): Record<string, BinderLayout> {
  const out: Record<string, BinderLayout> = {};
  if (!isObj(v)) return out;
  for (const [id, p] of Object.entries(v)) {
    if (!isObj(p)) continue;
    const own: BinderLayout = {};
    if (p.preset === 'agents' || p.preset === 'focus') own.preset = p.preset;
    const s = parseSplit(p.split);
    if (s) own.split = s;
    if (typeof p.shown === 'string') own.shown = p.shown;
    if (p.expanded === true) own.expanded = true;
    if (Object.keys(own).length > 0) out[id] = own;
  }
  return out;
}

/**
 * The layout record about to be saved, its other projects (`projects`) by main.ts's project keys,
 * split by PB10: an explicit binder's under `binders[<id>]`, every other one under `projects` as
 * before. `extra`: each binder's tab shown and expanded row, and each closed binder's own layout
 * (kept while it is closed: it has no tab to keep it), by binder id.
 */
export function saveLayouts(record: LayoutRecord, extra: ReadonlyMap<string, BinderLayout>): void {
  const projects: Record<string, ProjectLayout> = {};
  const binders: Record<string, BinderLayout> = {};
  for (const [key, own] of Object.entries(record.projects ?? {})) {
    const id = idOfKey(key);
    if (id === null) projects[key] = own;
    else binders[id] = own;
  }
  for (const [id, own] of extra) binders[id] = { ...binders[id], ...own };
  delete record.projects;
  delete record.binders;
  if (Object.keys(projects).length > 0) record.projects = projects;
  if (Object.keys(binders).length > 0) record.binders = binders;
}

/**
 * A kept record's other projects' layouts, by the key each has now (PB10): `binders[<id>]` for an
 * explicit binder; `projects[<folder key>]` as it is for an implicit one. A binder made explicit
 * since, with no preset or split under `binders` yet, takes its folder's entry: the one-time move
 * (an entry it has already is never overwritten). A closed binder's goes to `closed`; a forgotten
 * one's is dropped; an implicit one's `binders` entry gives only its expanded row.
 */
export function layoutEntries(record: LayoutRecord, model: BinderModel, closed: Map<string, BinderLayout>): Array<[ProjectKey, BinderLayout]> {
  const out: Array<[ProjectKey, BinderLayout]> = [];
  const own = readBinderLayouts(record.binders);
  const moved = new Map<string, BinderLayout>();
  for (const [key, layout] of Object.entries(record.projects ?? {})) {
    const b = [...model.binders.values()].find((x) => x.explicit && folderKey(x.roots[0].path) === key);
    if (!b) out.push([key, layout]);
    else if (!own[b.id]?.preset && !own[b.id]?.split) moved.set(b.id, layout);
  }
  for (const b of model.binders.values()) {
    const layout = b.explicit ? { ...moved.get(b.id), ...own[b.id] } : own[b.id]?.expanded ? { expanded: true } : {};
    if (Object.keys(layout).length === 0) continue;
    if (b.open) out.push([binderKey(b), layout]);
    else closed.set(b.id, layout);
  }
  return out;
}
