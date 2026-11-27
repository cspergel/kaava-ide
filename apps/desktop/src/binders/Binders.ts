// The project binders in the desktop (the binders plan, Tasks 5 and 7): the `binders` chunk,
// loaded only when the supervisor lists FEATURE_BINDERS (binders/lazy.ts). main.ts hands it a
// `Host` (the few things of its own it needs) and every binders message; it writes the store's
// `binders` view and moves tabs between projects when the supervisor says a tab's binder changed.
//
// - **At a welcome** (`start`): `watch_binders`, then main.ts waits (at most READY_MS) for the
//   first `binders` and `membership` before it asks for its state and the sessions, so every tab is
//   made in its binder's project and every kept layout finds its tabs.
// - **A tab moves** only when the supervisor says so (PB3): its split pane parked elsewhere is left,
//   its state and alerts go with it (`moved`), and a tab on screen is followed into its project.
// - **A binder made explicit** (named, a folder added, closed) changes its key from its folder's to
//   `binder:<id>`: its parked split, preset, last tab shown and expanded state move with it, once.
import type { ClientMsg, SessionId, SessionInfo } from '../protocol';
import { paneOf, removePaneAt, type Split } from '../split';
import type { Layout, Store } from '../state/store';
import type { LayoutRecord } from '../state/persist';
import type { ProjectKey } from '../state/projects';
import { BinderModel, binderKey, layoutEntries, rootName, saveLayouts, type BinderLayout } from './model';
import { bindersMsg, parseBindersMsg, type BindersClientMsg, type BinderRecord, type BindersServerMsg } from './proto';

/** A tab as main.ts keeps it, as far as binders need it. */
export interface HostTab {
  view: { info: SessionInfo };
  project: ProjectKey;
  orphan: boolean;
}

/** What main.ts lends the chunk. */
export interface Host<T extends HostTab = HostTab> {
  store: Store;
  send(m: ClientMsg | BindersClientMsg): void;
  /** Every tab, in order (main.ts's own array). */
  order: T[];
  /** Each other project's split, parked (main.ts's own map). */
  parked: Map<ProjectKey, Split<T>>;
  /** Each project's preset (main.ts's own map). */
  presets: Map<ProjectKey, Layout>;
  activate(tab: T): void;
  isShown(tab: T): boolean;
  filterTabs(): void;
  syncSessions(): void;
  /** Remove from split: the pane's session runs on, the other panes stay. */
  removePane(pane: number): void;
}

/** How long a welcome waits for the first `binders` and `membership` (then goes on by folder). */
export const READY_MS = 2000;

export const model = new BinderModel();
let host: Host | null = null;
let ready: (() => void) | null = null;
let seen = { binders: false, membership: false };
/** The rows expanded (PB9), by project key: collapsed by default. */
export const expanded = new Set<ProjectKey>();
/** Each closed binder's own layout, kept while it is closed (PB10). */
export const closedLayouts = new Map<string, BinderLayout>();
/** Every message taken, by type (the test hook: W2's counters). */
export const counts: Record<string, number> = {};

/** A welcome listed FEATURE_BINDERS: watch, and resolve once the first answers came (or after READY_MS). */
export function start(h: Host): Promise<void> {
  host = h;
  model.clear();
  seen = { binders: false, membership: false };
  h.send(bindersMsg.watch());
  return new Promise((resolve) => {
    const timer = setTimeout(done, READY_MS);
    function done(): void {
      clearTimeout(timer);
      ready = null;
      resolve();
    }
    ready = done;
  });
}

/** A welcome without the feature (an older supervisor): binders are gone, projects are folders again. */
export function stop(): void {
  host?.store.binders.value && (host.store.binders.value = null);
  host = null;
  model.clear();
}

/** The project of a session's tab, if the supervisor said (else main.ts uses its folder's). */
export function keyOf(info: SessionInfo): ProjectKey | undefined {
  return host ? model.keyOf(info.session_id) : undefined;
}

/**
 * A control frame main.ts's protocol.ts did not take: a binders message, checked whole here, is
 * carried out (true); anything else is not one (false).
 */
export function take(text: string): boolean {
  let raw: unknown;
  try {
    raw = JSON.parse(text);
  } catch {
    return false;
  }
  const m = parseBindersMsg(raw);
  if (!m) return false;
  counts[m.type] = (counts[m.type] ?? 0) + 1;
  if (host) apply(host, m);
  return true;
}

function apply(h: Host, m: BindersServerMsg): void {
  let rekeyed = false;
  switch (m.type) {
    case 'binders': {
      for (const [from, to] of model.setBinders(m.binders)) rekeyed = rekey(h, from, to) || rekeyed;
      bindAll(h);
      seen.binders = true;
      break;
    }
    case 'membership':
      model.setMembership(m.entries, !seen.membership);
      seen.membership = true;
      break;
    default:
      return;
  }
  retab(h, rekeyed);
  publish(h);
  if (seen.binders && seen.membership) ready?.();
}

/** Each open binder's project is told its primary folder and its name (the sidebar's row). */
function bindAll(h: Host): void {
  for (const b of model.open()) h.store.model.bind(binderKey(b), b.roots[0].path, b.name);
}

/** A binder's key changed (it was made explicit): what main.ts keeps by it moves with it, once. Whether a tab moved. */
function rekey(h: Host, from: ProjectKey, to: ProjectKey): boolean {
  const s = h.parked.get(from);
  if (s) h.parked.set(to, s);
  h.parked.delete(from);
  const p = h.presets.get(from);
  if (p !== undefined) h.presets.set(to, p);
  h.presets.delete(from);
  const last = h.store.model.lastShown(from);
  if (last !== null) h.store.model.setShown(to, last);
  if (expanded.delete(from)) expanded.add(to);
  const tabs = h.order.filter((t) => t.project === from);
  for (const t of tabs) move(h, t, to);
  if (h.store.current.peek() === from) h.store.current.value = to;
  return tabs.length > 0;
}

/** One tab into project `to` (out of any parked split of another project). */
function move(h: Host, t: HostTab, to: ProjectKey): void {
  t.project = to;
  for (const [p, s] of h.parked) {
    if (p === to) continue;
    const at = paneOf(s, t);
    if (at === null) continue;
    const rest = removePaneAt(s, at);
    if (rest) h.parked.set(p, rest);
    else h.parked.delete(p);
  }
  h.store.feed({ type: 'moved', at: Date.now(), session: t.view.info.session_id, project: to });
}

/** Every tab whose binder the supervisor says differs from its project now moves (PB3); `moved`: some already did. */
function retab(h: Host, moved: boolean): void {
  const follow: HostTab[] = [];
  for (const t of h.order) {
    if (t.orphan) continue;
    const want = model.keyOf(t.view.info.session_id);
    if (want === undefined || want === t.project) continue;
    // One on screen: out of the split shown, then followed (it stays shown, in its project now).
    if (h.isShown(t)) follow.push(t);
    const pane = h.store.split.peek()?.panes.findIndex((p) => p.session === t.view.info.session_id) ?? -1;
    if (pane >= 0) h.removePane(pane);
    move(h, t, want);
    moved = true;
  }
  if (!moved) return;
  h.filterTabs();
  h.syncSessions();
  for (const t of follow) h.activate(t);
}

/** The store's view for the chrome (state/store.ts `BindersView`). */
function publish(h: Host): void {
  counts.publish = (counts.publish ?? 0) + 1;
  const tabs = new Set(h.order.filter((t) => !t.orphan).map((t) => t.view.info.session_id));
  const root = new Map<SessionId, string>();
  for (const t of h.order) {
    const id = t.view.info.session_id;
    const name = rootName(model.binderOf(id), model.members.get(id), t.view.info.cwd ?? null);
    if (name) root.set(id, name);
  }
  h.store.binders.value = {
    open: model.open().filter((b) => b.explicit).map(binderKey),
    closed: model.closed().length,
    expanded: new Set(expanded),
    nested: model.nested(tabs),
    folders: new Map(model.open().filter((b) => b.roots.length > 1).map((b) => [binderKey(b), b.roots.length])),
    root,
  };
}

/** The chevron: a row expanded or collapsed (kept with the layout). */
export function toggle(key: ProjectKey): void {
  if (!expanded.delete(key)) expanded.add(key);
  if (host) publish(host);
}

/** Move to project ▸, or a tab dropped on a row: the supervisor records it (PB3 rule 1); its `membership` moves it. */
export function moveTab(session: SessionId, to: ProjectKey): void {
  const b = model.byKey(to);
  if (host && b && model.keyOf(session) !== to) host.send(bindersMsg.moveTab(session, b.id));
}

/** The binder of a project, if the supervisor has one for it. */
export const binderAt = (key: ProjectKey): BinderRecord | undefined => model.byKey(key);

/**
 * The layout record about to be saved (main.ts's, its `projects` by project key): split by PB10,
 * with each binder's tab shown and expanded state, and the closed binders' own layouts.
 */
export function save(record: LayoutRecord): void {
  const h = host;
  if (!h) return;
  const extra = new Map(closedLayouts);
  const keyOfSession = (id: SessionId | null): string | undefined => h.order.find((t) => !t.orphan && t.view.info.session_id === id)?.view.info.key;
  for (const b of model.open()) {
    const key = binderKey(b);
    const own: BinderLayout = {};
    const shown = key !== h.store.current.peek() ? keyOfSession(h.store.model.lastShown(key)) : undefined;
    if (b.explicit && shown) own.shown = shown;
    if (expanded.has(key)) own.expanded = true;
    if (Object.keys(own).length > 0) extra.set(b.id, own);
  }
  saveLayouts(record, extra);
}

/** A kept record's other projects by their keys now (main.ts's restoreLayout); a binder's shown tab and expanded state come back. */
export function entries(record: LayoutRecord): Array<[ProjectKey, BinderLayout]> {
  const h = host;
  const out = layoutEntries(record, model, closedLayouts);
  if (!h) return out;
  for (const [key, own] of out) {
    if (own.expanded) expanded.add(key);
    const tab = own.shown === undefined ? undefined : h.order.find((t) => !t.orphan && t.view.info.key === own.shown && t.project === key);
    if (tab) h.store.model.setShown(key, tab.view.info.session_id);
  }
  publish(h);
  return out;
}
