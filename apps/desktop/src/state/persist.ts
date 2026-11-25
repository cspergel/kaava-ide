// What the desktop keeps in the supervisor's state database (Phase 1 plan, Task 6), pure:
//
// - **The layout record** it saves with its tabs (`save_layout`'s `layout`): the preset, the split
//   (its panes by session key), and the tab shown. `parseLayout` reads one back, and refuses
//   anything else.
// - **The one-time move out of localStorage** (D16): the recent folders (`kaava.projects.recent`,
//   and the folder box of older builds, `kaava.cwd`), the preset (`kaava.layout`) and any
//   `kaava.split.*` go to the supervisor, and are removed from localStorage only once a `state`
//   holds them (the write is confirmed). The theme and the ambient light go too, and stay in
//   localStorage as the paint cache, so the first paint is right before the supervisor answers;
//   the supervisor's value is the truth, and a different one is written back to the cache.
import type { Arrangement, PaneIndex } from '../split';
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
  /** The first (left or top) and the second pane's sessions, by key. */
  panes: [string, string];
  typing: PaneIndex | null;
  locked: [boolean, boolean];
}

/** `save_layout`'s `layout`: this client's own JSON. */
export interface LayoutRecord {
  v: 1;
  preset: Layout;
  split: SplitRecord | null;
  /** The tab shown, by its session's key. */
  shown: string | null;
}

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isPane = (v: unknown): v is PaneIndex => v === 0 || v === 1;

/** A layout record as `state` brings it back, or null for anything else (an older or a damaged one). */
export function parseLayout(v: unknown): LayoutRecord | null {
  if (!isObj(v) || v.v !== 1 || (v.preset !== 'agents' && v.preset !== 'focus')) return null;
  if (!(v.shown === null || typeof v.shown === 'string')) return null;
  let split: SplitRecord | null = null;
  if (v.split !== null) {
    const s = v.split;
    if (!isObj(s) || (s.arrangement !== 'side' && s.arrangement !== 'stacked')) return null;
    if (!Array.isArray(s.panes) || s.panes.length !== 2 || !s.panes.every((p) => typeof p === 'string') || s.panes[0] === s.panes[1]) return null;
    if (!(s.typing === null || isPane(s.typing))) return null;
    if (!Array.isArray(s.locked) || s.locked.length !== 2 || !s.locked.every((x) => typeof x === 'boolean')) return null;
    split = { arrangement: s.arrangement, panes: [s.panes[0], s.panes[1]], typing: s.typing, locked: [s.locked[0], s.locked[1]] };
  }
  return { v: 1, preset: v.preset, split, shown: v.shown };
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
