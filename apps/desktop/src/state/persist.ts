// What the desktop keeps in the supervisor's state database (Phase 1 plan, Task 6), pure:
//
// - **The layout record** it saves with its tabs (`save_layout`'s `layout`): the preset, the split
//   (its panes by session key), the tab shown, and each tab's terminal number (`chips`). `parseLayout`
//   reads one back, and refuses anything else. Version 1 throughout: a split of three or four panes,
//   `chips` and `projects` (each other project's own preset and split, DESIGN §7b) were added to it,
//   so a record an older build saved (two panes, no chips, one split) reads as it did, and an older
//   build reading a newer one ignores `projects`.
// - **The one-time move out of localStorage** (D16): the recent folders (`kaava.projects.recent`,
//   and the folder box of older builds, `kaava.cwd`), the preset (`kaava.layout`) and any
//   `kaava.split.*` go to the supervisor, and are removed from localStorage only once a `state`
//   holds them (the write is confirmed). The theme and the ambient light go too, and stay in
//   localStorage as the paint cache, so the first paint is right before the supervisor answers;
//   the supervisor's value is the truth, and a different one is written back to the cache.
import { BOXES, type Arrangement, type PaneIndex } from '../split';
import type { Layout } from './store';

export const RECENT_LOCAL = 'kaava.projects.recent';
export const LEGACY_CWD_LOCAL = 'kaava.cwd';
export const LAYOUT_LOCAL = 'kaava.layout';
export const SPLIT_LOCAL_PREFIX = 'kaava.split.';
/** localStorage key -> setting, kept in both (the paint cache). */
export const PAINT_CACHE: ReadonlyArray<readonly [string, string]> = [
  ['kaava.theme', 'theme'],
  ['kaava.ambient', 'ambient'],
];

export interface SplitRecord {
  arrangement: Arrangement;
  /** The panes' sessions, by key, in pane order (as many as the arrangement has). */
  panes: string[];
  typing: PaneIndex | null;
  locked: boolean[];
}

/** `save_layout`'s `layout`: this client's own JSON. */
export interface LayoutRecord {
  v: 1;
  preset: Layout;
  split: SplitRecord | null;
  /** The tab shown, by its session's key. */
  shown: string | null;
  /** Each tab's terminal number (state/chips.ts), by its session's key; absent in older records. */
  chips?: Record<string, number>;
  /**
   * Each other project's own layout, by project key (state/projects.ts `folderKey`): its preset if
   * one was chosen there, and its split as it was left. Absent in older records. `preset` and
   * `split` above are the current project's.
   */
  projects?: Record<string, ProjectLayout>;
  /**
   * The project binders' own layouts, by binder id (the binders plan, PB10): an explicit binder's
   * preset, split and tab shown, and any binder's expanded row (an implicit one's preset and split
   * stay under `projects`). Absent in older records; an older build ignores it. Kept as it came:
   * the binders' chunk reads it (binders/model.ts `readBinderLayouts`).
   */
  binders?: Record<string, unknown>;
}

/** A project's own layout while it is not current (`LayoutRecord.projects`). */
export interface ProjectLayout {
  preset?: Layout;
  split?: SplitRecord;
}

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

/** A split record, or null for anything else. */
export function parseSplit(s: unknown): SplitRecord | null {
  if (!isObj(s) || typeof s.arrangement !== 'string' || !Object.hasOwn(BOXES, s.arrangement)) return null;
  const n = BOXES[s.arrangement as Arrangement].length;
  const { panes, locked, typing } = s;
  if (!Array.isArray(panes) || panes.length !== n || !panes.every((p) => typeof p === 'string') || new Set(panes).size !== n) return null;
  if (!(typing === null || (Number.isInteger(typing) && (typing as number) >= 0 && (typing as number) < n))) return null;
  if (!Array.isArray(locked) || locked.length !== n || !locked.every((x) => typeof x === 'boolean')) return null;
  return { arrangement: s.arrangement as Arrangement, panes: [...panes], typing: typing as PaneIndex | null, locked: [...locked] };
}

const isPreset = (v: unknown): v is Layout => v === 'agents' || v === 'focus';

/**
 * A layout record as `state` brings it back, or null for anything else (an older or a damaged one).
 * One project's own layout that does not read (an arrangement a later build added) is left out alone.
 */
export function parseLayout(v: unknown): LayoutRecord | null {
  if (!isObj(v) || v.v !== 1 || !isPreset(v.preset)) return null;
  if (!(v.shown === null || typeof v.shown === 'string')) return null;
  const split = v.split === null ? null : parseSplit(v.split);
  if (v.split !== null && !split) return null;
  const out: LayoutRecord = { v: 1, preset: v.preset, split, shown: v.shown };
  if (v.chips !== undefined) {
    if (!isObj(v.chips) || !Object.values(v.chips).every((n) => Number.isInteger(n) && (n as number) > 0)) return null;
    out.chips = { ...(v.chips as Record<string, number>) };
  }
  if (isObj(v.projects)) {
    out.projects = {};
    for (const [key, p] of Object.entries(v.projects)) {
      if (!isObj(p)) continue;
      const own: ProjectLayout = {};
      if (isPreset(p.preset)) own.preset = p.preset;
      const s = parseSplit(p.split);
      if (s) own.split = s;
      if (own.preset || own.split) out.projects[key] = own;
    }
  }
  if (isObj(v.binders)) out.binders = v.binders;
  return out;
}

/** What localStorage holds, as the move reads it. */
export interface LocalView {
  keys(): string[];
  get(key: string): string | null;
}

/** What one `state` asks of the move. */
export interface Migration {
  /** `set_setting`s to send. */
  settings: Array<[key: string, value: string]>;
  /** The preset to put in the next layout record, until the supervisor holds one. */
  preset: Layout | null;
  /** localStorage keys to remove now: the supervisor holds what they held. */
  remove: string[];
  /** The paint cache to write: the supervisor's value differs from it. */
  paint: Array<[localKey: string, value: string]>;
}

/** The recent folders localStorage holds (the list, then the folder box of older builds), deduplicated. */
function localRecent(local: LocalView): string[] {
  let list: string[] = [];
  try {
    const v: unknown = JSON.parse(local.get(RECENT_LOCAL) ?? '[]');
    if (Array.isArray(v)) list = v.filter((x): x is string => typeof x === 'string' && x.trim() !== '');
  } catch {
    /* not a list: nothing to move */
  }
  const legacy = (local.get(LEGACY_CWD_LOCAL) ?? '').trim();
  if (legacy && !list.some((f) => f.toLowerCase() === legacy.toLowerCase())) list.push(legacy);
  return list;
}

/** The move, given what localStorage holds and what the supervisor's `state` holds (see the file's comment). */
export function migrate(local: LocalView, state: { settings: Record<string, string>; layout?: unknown }): Migration {
  const out: Migration = { settings: [], preset: null, remove: [], paint: [] };
  const keys = local.keys();
  // The recent folders: moved, then removed once the supervisor holds a list.
  const hasLocalRecent = keys.includes(RECENT_LOCAL) || keys.includes(LEGACY_CWD_LOCAL);
  if (state.settings.recent_folders !== undefined) {
    if (keys.includes(RECENT_LOCAL)) out.remove.push(RECENT_LOCAL);
    if (keys.includes(LEGACY_CWD_LOCAL)) out.remove.push(LEGACY_CWD_LOCAL);
  } else if (hasLocalRecent) {
    const list = localRecent(local);
    if (list.length > 0) out.settings.push(['recent_folders', JSON.stringify(list)]);
  }
  // The preset and the split: in the layout record; removed once the supervisor holds one.
  const saved = parseLayout(state.layout);
  if (saved) {
    if (keys.includes(LAYOUT_LOCAL)) out.remove.push(LAYOUT_LOCAL);
    out.remove.push(...keys.filter((k) => k.startsWith(SPLIT_LOCAL_PREFIX)));
  } else {
    const preset = local.get(LAYOUT_LOCAL);
    if (preset === 'agents' || preset === 'focus') out.preset = preset;
  }
  // The paint cache: the supervisor learns it once; from then on its value is written back.
  for (const [localKey, setting] of PAINT_CACHE) {
    const mine = local.get(localKey);
    const theirs = state.settings[setting];
    if (theirs === undefined) {
      if (mine !== null) out.settings.push([setting, mine]);
    } else if (mine !== theirs) {
      out.paint.push([localKey, theirs]);
    }
  }
  return out;
}
