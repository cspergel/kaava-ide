// The projects model, pure (no DOM, no timers): a project is the folder its sessions run in (the
// supervisor's `SessionInfo.cwd`). Grouping, worktrees and binders are Phase 1's project model.
//
// - Folders are compared as Windows compares paths: case-insensitively, `/` and `\` alike, without
//   a trailing separator; a UNC path stays one.
// - A project is named after its folder's last segment; two shown projects with the same name each
//   get their parent folder in it.
// - Projects keep the order they were first seen in, so a project whose sessions all closed comes
//   back in its place when one reopens.
// - The recent folders (`kaava.projects.recent`, Decision 7's stopgap storage) let a project with
//   no live session be opened again.

export type ProjectKey = string;

/** The key of the one project for sessions that report no folder (an older supervisor). */
export const NO_FOLDER: ProjectKey = '';
/** Its name. */
export const NO_FOLDER_NAME = 'Sessions';

/** `C:\Work\App\` as written, with `\` separators and no trailing one (a drive root keeps its `\`). */
function tidy(folder: string): string {
  let f = folder.trim().replace(/\//g, '\\');
  const unc = f.startsWith('\\\\');
  f = (unc ? '\\\\' : '') + f.slice(unc ? 2 : 0).replace(/\\{2,}/g, '\\');
  f = f.replace(/\\+$/, '');
  if (/^[a-z]:$/i.test(f)) f += '\\';
  return f;
}

/** The project's key for a session's folder: `NO_FOLDER` when it has none. */
export function folderKey(folder: string | null | undefined): ProjectKey {
  if (folder === null || folder === undefined || folder.trim() === '') return NO_FOLDER;
  return tidy(folder).toLowerCase();
}

/** The folder's last segment (`C:\Work\DippMe` → `DippMe`); a drive root is itself. */
export function folderName(folder: string): string {
  const f = tidy(folder);
  if (/^[a-z]:\\$/i.test(f)) return f;
  return f.slice(f.lastIndexOf('\\') + 1) || f;
}

/** The parent folder's last segment, for telling two same-named projects apart. */
function parentName(folder: string): string {
  const f = tidy(folder);
  const parent = f.slice(0, f.lastIndexOf('\\'));
  return parent ? folderName(parent) : '';
}

export interface ProjectInfo {
  key: ProjectKey;
  /** As first written (tidied), or null for the sessions with no folder. */
  folder: string | null;
  name: string;
}

export class Projects {
  private seen: ProjectKey[] = [];
  private folders = new Map<ProjectKey, string | null>();
  private shown = new Map<ProjectKey, number>();
  private named = new Map<ProjectKey, string>();

  /**
   * The project `key` is a project binder's (the binders plan, PB1; binders/model.ts): its primary
   * folder, and its name if the user gave it one. Added in order if new.
   */
  bind(key: ProjectKey, folder: string, name?: string): void {
    if (!this.folders.has(key)) this.seen.push(key);
    this.folders.set(key, tidy(folder));
    if (name) this.named.set(key, name);
    else this.named.delete(key);
  }

  /** The project of `folder`, added in order if new. */
  add(folder: string | null | undefined): ProjectKey {
    const key = folderKey(folder);
    if (!this.folders.has(key)) {
      this.seen.push(key);
      this.folders.set(key, key === NO_FOLDER ? null : tidy(folder!));
    }
    return key;
  }

  has(key: ProjectKey): boolean {
    return this.folders.has(key);
  }

  /** `keys`' projects in the order first seen, named among themselves. */
  list(keys: Iterable<ProjectKey>): ProjectInfo[] {
    const wanted = new Set(keys);
    const shown = this.seen.filter((k) => wanted.has(k));
    const base = new Map(shown.map((k) => [k, this.baseName(k)]));
    const clash = (k: ProjectKey): boolean => shown.some((o) => o !== k && base.get(o)!.toLowerCase() === base.get(k)!.toLowerCase());
    return shown.map((key) => {
      const folder = this.folders.get(key)!;
      const parent = folder && clash(key) && !this.named.has(key) ? parentName(folder) : '';
      return { key, folder, name: parent ? `${parent}\\${base.get(key)}` : base.get(key)! };
    });
  }

  get(key: ProjectKey): ProjectInfo | undefined {
    return this.folders.has(key) ? { key, folder: this.folders.get(key)!, name: this.baseName(key) } : undefined;
  }

  private baseName(key: ProjectKey): string {
    const folder = this.folders.get(key);
    return this.named.get(key) ?? (folder ? folderName(folder) : NO_FOLDER_NAME);
  }

  /** The project's last shown session, or null. */
  lastShown(key: ProjectKey): number | null {
    return this.shown.get(key) ?? null;
  }

  setShown(key: ProjectKey, session: number): void {
    this.shown.set(key, session);
  }
}

/** localStorage, or a stand-in in tests. */
export interface KeyValue {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

export const RECENT_KEY = 'kaava.projects.recent';
export const RECENT_MAX = 10;

/** The recent folders, most recent first; [] when storage throws or holds anything else. */
export function loadRecent(storage: KeyValue): string[] {
  try {
    const v: unknown = JSON.parse(storage.getItem(RECENT_KEY) ?? '[]');
    return Array.isArray(v) ? v.filter((f): f is string => typeof f === 'string' && f.trim() !== '').slice(0, RECENT_MAX) : [];
  } catch {
    return [];
  }
}

/** Puts `folder` first in the recent folders (once, at most `RECENT_MAX`); never throws. */
export function pushRecent(storage: KeyValue, folder: string): string[] {
  if (folder.trim() === '') return loadRecent(storage);
  const key = folderKey(folder);
  const list = [folder, ...loadRecent(storage).filter((f) => folderKey(f) !== key)].slice(0, RECENT_MAX);
  try {
    storage.setItem(RECENT_KEY, JSON.stringify(list));
  } catch {
    /* storage unavailable: the list lasts for this run only */
  }
  return list;
}
