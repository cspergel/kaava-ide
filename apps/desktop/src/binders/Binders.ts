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
import type { Layout, Rect, SessionFacts, Store } from '../state/store';
import { planRestore } from '../restore';
import type { LayoutRecord } from '../state/persist';
import { folderKey, folderName, type ProjectKey } from '../state/projects';
import { BinderModel, binderKey, layoutEntries, rootIndex, rootName, saveLayouts, type BinderLayout } from './model';
import { bindersMsg, parseBindersMsg, type BindersClientMsg, type BinderRecord, type BindersServerMsg } from './proto';

/** A tab as main.ts keeps it, as far as binders need it. */
export interface HostTab {
  view: { info: SessionInfo; pause(): void; stream(): void };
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
  /** A tab for a session (reopen); its project from its binder. */
  createTab(info: SessionInfo): T;
  /** A tab out of the desktop, its session left as it is (close). */
  removeTab(tab: T): void;
  /** A tab closed as its close button does: a live session ended (End them and close). */
  closeTab(tab: T): void;
  /** A kept layout brought back, its tabs made (reopen). */
  restoreLayout(record: LayoutRecord): void;
  /** A project row clicked. */
  openProject(key: ProjectKey): void;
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
/**
 * The folders opened with the + that are not an explicit binder yet (asked for, or refused: too
 * many, missing), by their folder's key: rows meanwhile, so none is replaced by the next.
 */
const adopting = new Set<ProjectKey>();

/** Every message taken, by type (the test hook: W2's counters). */
export const counts: Record<string, number> = {};

/** A welcome listed FEATURE_BINDERS: watch, and resolve once the first answers came (or after READY_MS). */
export function start(h: Host): Promise<void> {
  host = h;
  model.clear();
  adopting.clear();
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
  host?.store.plans.more([]);
  host?.store.binders.value && (host.store.binders.value = null);
  host = null;
  model.clear();
  adopting.clear();
}

/**
 * A `sessions` list without the closed binders' sessions (main.ts's restore): they are kept for a
 * reopen, so they get no tab, and a first restore never removes them as sessions no tab names.
 */
export function open(sessions: SessionInfo[]): SessionInfo[] {
  return host ? sessions.filter((s) => model.binderOf(s.session_id)?.open !== false) : sessions;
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
      rekeyed = adopted(h) || rekeyed;
      bindAll(h);
      seen.binders = true;
      break;
    }
    case 'membership':
      model.setMembership(m.entries, !seen.membership);
      seen.membership = true;
      break;
    case 'binder_state':
      reopened(h, m);
      return;
    case 'binder_closed':
      closed(h, m.id);
      return;
    default:
      answered(m);
      return;
  }
  retab(h, rekeyed);
  publish(h);
  if (seen.binders && seen.membership) ready?.();
}

/** Each open binder's project is told its primary folder and its name (the sidebar's row). */
function bindAll(h: Host): void {
  for (const b of model.open()) h.store.model.bind(binderKey(b), b.roots[0].path, b.name);
  // Their other folders' plans are watched too, each by its folder's key (PB13: Mission Control's sub-lines).
  h.store.plans.more(model.open().flatMap((b) => b.roots.slice(1).map((r) => ({ key: folderKey(r.path), folder: r.path, name: folderName(r.path) }))));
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
  // The chevron and the breadcrumb depend on the tabs too (made after the first answers): asked
  // when drawn, of the tabs as they are then (the chrome draws on each change of the sessions).
  const tabs = (): Set<SessionId> => new Set(h.order.filter((t) => !t.orphan).map((t) => t.view.info.session_id));
  h.store.binders.value = {
    open: [...model.open().filter((b) => b.explicit).map(binderKey), ...adopting],
    closed: model.closed().length,
    expanded: new Set(expanded),
    nested: (key) => model.nested(tabs()).has(key),
    folders: new Map(model.open().filter((b) => b.roots.length > 1).map((b) => [binderKey(b), b.roots.length])),
    root: (id, folder) => rootName(model.binderOf(id), model.members.get(id), folder),
    others: (key) => model.byKey(key)?.roots.slice(1).map((r) => r.path) ?? [],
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

/** A tab dragged (main.ts's drag type: its session id). */
const TAB_DRAG = 'application/x-kaava-tab';
/** The project of the sidebar row an event is on (`data-project`), if any. */
const rowOf = (e: Event): ProjectKey | undefined => (e.target as Element | null)?.closest?.<HTMLElement>('[data-project]')?.dataset.project;

/** The sidebar's list, a right-click: the row's menu at the pointer (§2.4). */
export function rowMenu(e: MouseEvent): void {
  const project = rowOf(e);
  if (!host || project === undefined) return;
  e.preventDefault();
  host.store.overlay.value = { kind: 'part', part: 'BinderMenu', anchor: { top: e.clientY, bottom: e.clientY, left: e.clientX, right: e.clientX }, project };
}

/** The sidebar's list, a tab dragged over a row: it may drop there. */
export function rowDrag(e: DragEvent): void {
  if (rowOf(e) !== undefined && e.dataTransfer?.types.includes(TAB_DRAG)) e.preventDefault();
}

/** The sidebar's list, a tab dropped on a row: Move to project (PB3 rule 1). */
export function rowDrop(e: DragEvent): void {
  const project = rowOf(e);
  const id = e.dataTransfer?.getData(TAB_DRAG);
  if (project === undefined || !id) return;
  e.preventDefault();
  moveTab(Number(id), project);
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

// ---- The row's menu and All projects… (Task 6): saves, refusals, Forget. ----

/** Why the last save, Forget or move changed nothing (`binder_refused`), said where it was asked. */
export type Refusal = Pick<Extract<BindersServerMsg, { type: 'binder_refused' }>, 'reason' | 'path' | 'by'>;
let said: Refusal | null = null;
/**
 * The refusal to say (null: none). Setting it publishes the store's view, which the parts that say
 * it read (no signal of the chunk's own: `@preact/signals` imported here splits the main bundle).
 */
export const refusal = {
  get value(): Refusal | null {
    return said;
  },
  set value(r: Refusal | null) {
    said = r;
    if (host) publish(host);
  },
  peek: (): Refusal | null => said,
};
type Save = Parameters<typeof bindersMsg.save>[0];
/** The save waiting for its answer: sent again with `move` on Move it here; `done` on `binder_saved`. */
let pending: { save: Save; done: () => void } | null = null;

/** Takes the answers to saves and Forget (from `apply`). */
function answered(m: BindersServerMsg): void {
  if (m.type === 'binder_saved') {
    pending?.done();
    pending = null;
    refusal.value = null;
  } else if (m.type === 'binder_refused') {
    refusal.value = { reason: m.reason, ...(m.path !== undefined ? { path: m.path } : {}), ...(m.by !== undefined ? { by: m.by } : {}) };
  } else if (m.type === 'binder_forgotten') {
    closedLayouts.delete(m.id);
    refusal.value = null;
  }
}

function sendSave(save: Save, done: () => void): void {
  if (!host) return;
  refusal.value = null;
  pending = { save, done };
  host.send(bindersMsg.save(save));
}

/** A project's folders: its binder's, or (none yet) its own folder. */
export function rootsOf(store: Store, project: ProjectKey): string[] {
  const b = model.byKey(project);
  if (b) return b.roots.map((r) => r.path);
  const f = store.model.get(project)?.folder;
  return f ? [f] : [];
}

/** Whether a live tab of `project` runs in `root` (the innermost of its roots that holds the tab's folder). */
export function liveIn(store: Store, project: ProjectKey, root: string): boolean {
  const roots = rootsOf(store, project);
  const at = roots.findIndex((r) => folderKey(r) === folderKey(root));
  return at >= 0 && store.sessions.peek().some((s) => s.project === project && s.alive && model.members.get(s.id)?.via !== 'worktree' && rootIndex(roots, s.folder) === at);
}

/** Add folder to project… (PB4: a folder another project holds is refused `taken`, then Move it here). */
export function addFolder(store: Store, project: ProjectKey, folder: string, done: () => void): void {
  const roots = rootsOf(store, project);
  if (roots.some((r) => folderKey(r) === folderKey(folder))) return done();
  const b = model.byKey(project);
  sendSave({ ...(b ? { id: b.id } : {}), roots: [...roots, folder] }, done);
}

/** Rename… (an empty name gives the project its folder's name back). */
export function rename(store: Store, project: ProjectKey, name: string, done: () => void): void {
  const b = model.byKey(project);
  sendSave({ ...(b ? { id: b.id } : {}), name, roots: rootsOf(store, project) }, done);
}

/** Remove folder ▸ (the record only): refused here at once for the folder of a live tab, as the supervisor would. */
export function removeFolder(store: Store, project: ProjectKey, root: string, done: () => void): void {
  const b = model.byKey(project);
  if (!b) return;
  if (liveIn(store, project, root)) {
    refusal.value = { reason: 'live_tab', path: root };
    return;
  }
  sendSave({ id: b.id, roots: rootsOf(store, project).filter((r) => folderKey(r) !== folderKey(root)) }, done);
}

/** Make primary ▸: that folder first. */
export function makePrimary(store: Store, project: ProjectKey, root: string, done: () => void): void {
  const b = model.byKey(project);
  if (!b) return;
  sendSave({ id: b.id, roots: [root, ...rootsOf(store, project).filter((r) => folderKey(r) !== folderKey(root))], primary: root }, done);
}

/** Move it here (PB4): the refused save again, taking the folder from the project that holds it. */
export function takeAnyway(): void {
  if (!pending || refusal.peek()?.reason !== 'taken') return;
  sendSave({ ...pending.save, move: true }, pending.done);
}

/** Forget project (a closed one: the record only; refused while it has a live tab). */
export function forget(id: string): void {
  refusal.value = null;
  host?.send(bindersMsg.forget(id));
}

// ---- The Workspaces + (the user's report: each + replaced the project shown). ----

/**
 * A folder opened with the Workspaces + (or a recent one): a project of its own, listed with the
 * others until the user closes it, and kept in state.db across launches (an explicit binder, PB1).
 * - Already a project's folder: that project (a closed one is opened again, as All projects… does).
 * - An implicit binder's (a tab runs there): that binder made explicit, its key moving once (`rekey`).
 * - Else a new binder of that folder alone.
 * Returns the project to show now (the folder's own key until the binder is listed), null when the
 * supervisor's answer shows it (a reopen), or undefined without binders (the folder's key then).
 */
export function adopt(folder: string): ProjectKey | null | undefined {
  const h = host;
  if (!h) return undefined;
  const k = folderKey(folder);
  if (adopting.has(k)) return k;
  const b = [...model.binders.values()].find((x) => x.roots.some((r) => folderKey(r.path) === k));
  if (b?.explicit) {
    if (b.open) return binderKey(b);
    reopen(b.id);
    return null;
  }
  adopting.add(k);
  h.send(bindersMsg.save(b ? { id: b.id, roots: b.roots.map((r) => r.path) } : { roots: [folder] }));
  publish(h);
  return k;
}

/** Each folder being adopted whose explicit binder is now listed: what main.ts keeps by its folder moves to it. Whether a tab moved. */
function adopted(h: Host): boolean {
  let moved = false;
  for (const k of adopting) {
    const b = model.open().find((x) => x.explicit && x.roots.some((r) => folderKey(r.path) === k));
    if (!b) continue;
    adopting.delete(k);
    const to = binderKey(b);
    if (to !== k) moved = rekey(h, k, to) || moved;
  }
  return moved;
}

// ---- Close and reopen (Task 7; §2.6, PB7, PB8). ----

/** How long End them and close waits for the tabs it ended (then the project stays open, and says so). */
export const END_MS = 5000;
/** How long Resume all waits for one conversation's answer before it goes on to the next. */
export const RESUME_MS = 10000;

/** The live tabs of a project, Working ones first (risk 9: the popover names them in that order). */
export function liveTabs(store: Store, project: ProjectKey): SessionFacts[] {
  const states = store.status.peek().sessions;
  const working = (s: SessionFacts): number => Number(states.get(s.id)?.state === 'working');
  return store.sessions.peek().filter((s) => s.project === project && s.alive).sort((a, b) => working(b) - working(a));
}

/** The binder being closed (its tabs' project then), between the flush and `binder_closed`. */
let closing: { id: string; key: ProjectKey } | null = null;

/** Close project (PB7): with no live tab, closed at once; with some, asked first (CloseBinder). */
export function close(store: Store, project: ProjectKey, anchor: Rect): void {
  const b = model.byKey(project);
  if (!host || !b) return;
  if (liveTabs(store, project).length === 0) closeNow(b.id, project);
  else store.overlay.value = { kind: 'part', part: 'CloseBinder', anchor, project };
}

/** End them and close: each live tab ended as a tab close would; the project closed once they have. */
export function endAndClose(store: Store, project: ProjectKey): void {
  const h = host;
  const b = model.byKey(project);
  if (!h || !b) return;
  const live = liveTabs(store, project);
  for (const s of live) {
    const t = h.order.find((x) => x.view.info.session_id === s.id);
    if (t) h.closeTab(t);
  }
  const ended = (): boolean => !store.sessions.peek().some((s) => s.project === project && s.alive);
  if (ended()) return closeNow(b.id, project);
  let stop = (): void => undefined;
  const timer = setTimeout(() => {
    stop();
    refusal.value = { reason: 'live_tab' };
  }, END_MS);
  stop = store.sessions.subscribe(() => {
    if (!ended()) return;
    clearTimeout(timer);
    queueMicrotask(() => stop());
    closeNow(b.id, project);
  });
}

/** Flushed first (each screen the latest), then closed (`flushed` → `set_binder_open false`). */
function closeNow(id: string, key: ProjectKey): void {
  if (!host) return;
  closing = { id, key };
  host.send({ type: 'flush' });
}

/** Messages main.ts takes itself, told here too: the flush answered, a Resume's answer. */
export function told(m: { type: string; from?: SessionId; session_id?: SessionId }): void {
  if (m.type === 'flushed' && closing && host) host.send(bindersMsg.setOpen(closing.id, false));
  if ((m.type === 'resumed' && m.from === resuming) || (m.type === 'resume_refused' && m.session_id === resuming)) resumeNext();
}

/** `binder_closed`: its tabs leave the desktop (their sessions are the supervisor's, kept for a reopen), its layout kept. */
function closed(h: Host, id: string): void {
  const b = model.binders.get(id);
  const keys = new Set([closing?.id === id ? closing.key : '', b ? binderKey(b) : ''].filter(Boolean));
  closing = null;
  const tabs = h.order.filter((t) => keys.has(t.project) || model.members.get(t.view.info.session_id)?.binder_id === id);
  const key = tabs[0]?.project ?? [...keys][0];
  if (key === undefined) return;
  // Another project is shown first: the closing one's split is parked, and kept from there.
  if (h.store.current.peek() === key) {
    const other = h.store.projects.peek().find((p) => p.key !== key);
    if (other) h.openProject(other.key);
  }
  const s = h.parked.get(key);
  const keyOf = (t: HostTab): string | undefined => t.view.info.key;
  const panes = s?.panes.map(keyOf);
  const own: BinderLayout = {};
  const preset = h.presets.get(key);
  if (preset) own.preset = preset;
  if (s && panes && panes.every((k) => k !== undefined)) own.split = { arrangement: s.arrangement, panes: panes as string[], typing: s.typing, locked: [...s.locked] };
  const shown = tabs.find((t) => t.view.info.session_id === h.store.model.lastShown(key));
  if (shown && keyOf(shown)) own.shown = keyOf(shown);
  if (expanded.has(key)) own.expanded = true;
  closedLayouts.set(id, own);
  h.presets.delete(key);
  h.parked.delete(key);
  for (const t of tabs) {
    model.members.delete(t.view.info.session_id);
    h.send({ type: 'detach', session_id: t.view.info.session_id });
    h.removeTab(t);
  }
  if (b) b.open = false;
  publish(h);
}

/** When the reopen was clicked (W4: `kaava:reopen`, to the first tab drawn). */
let reopenAt = 0;

/** Open, in All projects… (PB8): the supervisor answers with the binder's restorable tabs. */
export function reopen(id: string): void {
  if (!host) return;
  reopenAt = performance.now();
  host.send(bindersMsg.setOpen(id, true));
}

/** The reopened binder's Claude tabs, ended, each waiting for its Resume (PB8). */
let offer: { project: ProjectKey; sessions: SessionId[] } | null = null;

/** The offer's sessions (the ResumeAll popover lists them). */
export const offered = (): readonly SessionId[] => offer?.sessions ?? [];

/**
 * `binder_state` (§2.6): Phase 1's restore for that binder alone. Its tabs come back in order (no
 * Claude started: a Claude tab comes back ended, with its Resume), its layout with them; a shell
 * is continued under its saved screen (`reopen`) as at a launch, in the restore mode chosen.
 */
function reopened(h: Host, m: Extract<BindersServerMsg, { type: 'binder_state' }>): void {
  const b = model.binders.get(m.id);
  if (b) {
    b.open = true;
    bindAll(h);
  }
  for (const s of m.sessions) model.members.set(s.session_id, { session_id: s.session_id, binder_id: m.id, via: 'tab' });
  const plan = planRestore({ first: false, tabIds: [], sessions: m.sessions, pending: [], saved: { mode: h.store.restoreMode.peek() ?? 'tabs', tabs: m.tabs } });
  const tabs = plan.create.map((s) => h.createTab(s));
  for (const id of plan.drop ?? []) h.send({ type: 'kill', session_id: id });
  const own = closedLayouts.get(m.id) ?? {};
  closedLayouts.delete(m.id);
  if (own.expanded && tabs[0]) expanded.add(tabs[0].project);
  if (tabs.length > 0) h.restoreLayout({ v: 1, preset: own.preset ?? h.store.layout.peek(), split: own.split ?? null, shown: own.shown ?? tabs[0].view.info.key ?? null });
  else if (b) h.openProject(binderKey(b));
  for (const id of plan.attach) {
    const t = h.order.find((x) => x.view.info.session_id === id);
    if (!t) continue;
    if (h.isShown(t)) {
      h.send({ type: 'attach', session_id: id });
      t.view.stream();
    } else {
      h.send({ type: 'pause', session_id: id });
      t.view.pause();
    }
  }
  (plan.fresh ?? []).forEach((f, i) => setTimeout(() => h.send({ type: 'reopen', session_id: f.replaces }), i * 100));
  const ended = tabs.filter((t) => t.view.info.program === 'claude' && !t.view.info.alive).map((t) => t.view.info.session_id);
  offer = ended.length > 0 && tabs[0] ? { project: tabs[0].project, sessions: ended } : null;
  publish(h);
  // Resume all (N), offered once: one confirmed click that lists each conversation (PB8).
  if (offer) {
    const r = document.querySelector('#strip')?.getBoundingClientRect();
    h.store.overlay.value = { kind: 'part', part: 'ResumeAll', anchor: r ? { top: r.top, bottom: r.bottom, left: r.left, right: r.right } : { top: 80, bottom: 80, left: 300, right: 300 }, project: offer.project };
  }
  const at = reopenAt;
  requestAnimationFrame(() => performance.measure('kaava:reopen', { start: at, end: performance.now(), detail: { tabs: tabs.length } }));
}

/** Resume all: one at a time, each through Phase 1's checks (`resume_check`); a refusal is said on its tab and the rest go on. */
let queue: SessionId[] = [];
let resuming: SessionId | null = null;
let resumeTimer: ReturnType<typeof setTimeout> | undefined;

export function resumeAll(sessions: readonly SessionId[]): void {
  if (!host || resuming !== null) return;
  offer = null;
  queue = [...sessions];
  resumeNext();
}

function resumeNext(): void {
  clearTimeout(resumeTimer);
  resuming = queue.shift() ?? null;
  if (resuming === null || !host) return;
  host.send({ type: 'resume_check', session_id: resuming });
  resumeTimer = setTimeout(resumeNext, RESUME_MS);
}
