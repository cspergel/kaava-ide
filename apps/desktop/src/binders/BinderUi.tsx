// The project binders' UI chunk (the binders plan, Task 6; W11): everything of a project's menus
// and dialogs but its sidebar row and the row's chevron, loaded on the first menu, chevron or All
// projects… (binders/lazy.ts `Part`). Its CSS comes as text (`?inline`, ui/adopt-css.ts).
//
// - **The breadcrumb's ▾** (ProjectMenu): every shown project, and All projects… with binders.
// - **The row's menu** (BinderMenu, a right-click or the row's ⋯): Add folder to project… (the
//   path box), Rename…, Remove folder ▸, Make primary ▸, New Claude tab in ▸, New terminal in ▸.
//   A refusal is said where it was asked, and `taken` offers Move it here.
// - **All projects…** (AllProjects): every binder, the open ones first, then the closed ones by
//   when they were last open; Show for an open one, Forget for a closed one.
// - **The nested lines** (Lines): an expanded row's roots and the worktrees with a tab, each with
//   its tabs' chips. It renders on its own binder's changes only, never on a project switch.
// - **The + menu's other folders** (RootSpawns) and **the tab's Move to project ▸** (MoveTo).
import type { JSX } from 'preact';
import { useState } from 'preact/hooks';
import type { Actions, Rect, Store } from '../state/store';
import type { ProjectKey } from '../state/projects';
import type { SessionId } from '../protocol';
import { Popover, type CloseReason } from '../ui/Popover';
import { Glyph } from '../ui/StateBadge';
import type { PathBox as PathBoxC } from '../ui/Sidebar';
import { chipColour } from '../state/chips';
import { adoptCss } from '../ui/adopt-css';
import css from './binders.css?inline';
import * as glue from './Binders';
import { modelLink } from '../profiles';
import { newProjectLink } from '../newProject';
import { addDirLines, binderKey, binderLines } from './model';
import type { BinderRecord } from './proto';

adoptCss('binders', css);

interface Props {
  store: Store;
  actions: Actions;
}
type Menu = Props & { anchor: Rect; onClose: (r: CloseReason) => void };

/** Renders counted for the tests (a project switch renders no nested line). */
export const renders = { lines: 0 };

/** The breadcrumb's ▾: every shown project, with its state, to switch to; with binders, All projects…. */
export function ProjectMenu({ store, actions, anchor, onClose }: Menu): JSX.Element {
  const rows = new Map(store.status.value.rows.map((r) => [r.project, r]));
  const binders = store.binders.value;
  return (
    <Popover anchor={anchor} role="menu" label="Projects" class="menu" trigger="projects" onClose={onClose}>
      {store.projects.value.map((p) => {
        const row = rows.get(p.key);
        return (
          <button
            type="button"
            role="menuitemradio"
            aria-checked={p.key === store.current.value}
            class="menu-row"
            key={p.key}
            data-autofocus={p.key === store.current.value ? '' : undefined}
            onClick={() => {
              onClose('done');
              actions.openProject(p.key);
            }}
          >
            <Glyph state={row?.state ?? 'idle'} />
            <span class="lbl">{p.name}</span>
            <span class="hint">{row?.counts ?? 'Idle'}</span>
          </button>
        );
      })}
      {(binders || newProjectLink.on) && <div class="menu-sep" />}
      {binders && <AllProjectsRow store={store} anchor={anchor} closed={binders.closed} />}
      {newProjectLink.on && (
        <button type="button" role="menuitem" class="menu-row" title="New project…: a new folder, its git repository and your plans, then the Chief of Staff" onClick={() => (store.overlay.value = { kind: 'newProject', anchor })}>
          <span class="lbl">New project…</span>
          <span class="hint">folder, plans, Chief of Staff</span>
        </button>
      )}
    </Popover>
  );
}

/** "All projects… (2 closed)": the list, in the overlay. */
function AllProjectsRow({ store, anchor, closed }: { store: Store; anchor: Rect; closed: number }): JSX.Element {
  return (
    <button type="button" role="menuitem" class="menu-row" onClick={() => (store.overlay.value = { kind: 'part', part: 'AllProjects', anchor })}>
      <span class="lbl">All projects…</span>
      {closed > 0 && <span class="hint">{closed} closed</span>}
    </button>
  );
}

/** Why a save was refused, in words (`binder_refused`). */
export function refusalWords(r: glue.Refusal, nameOf: (id: string) => string): string {
  switch (r.reason) {
    case 'missing':
      return `${r.path ?? 'That folder'} doesn't exist.`;
    case 'not_a_folder':
      return `${r.path ?? 'That'} isn't a folder.`;
    case 'taken':
      return `${r.path ?? 'That folder'} is in ${r.by ? nameOf(r.by) : 'another project'}.`;
    case 'too_many':
      return 'A project holds 16 folders at most.';
    case 'empty':
      return 'A project needs a folder.';
    case 'live_tab':
      return `A tab is running ${r.path ? `in ${leaf(r.path)}` : 'there'}: move it to another project or end it first.`;
    case 'unknown':
      return 'That project is gone.';
  }
}

/** The refusal of the last save, with Move it here for `taken` (PB4). */
function Refused({ store }: { store: Store }): JSX.Element | null {
  void store.binders.value; // published with each refusal
  const r = glue.refusal.value;
  if (!r) return null;
  const nameOf = (id: string): string => glue.model.binders.get(id)?.name ?? store.model.get(binderKeyOf(id))?.name ?? 'another project';
  return (
    <div class="bnd-refused" role="alert">
      <span>{refusalWords(r, nameOf)}</span>
      {r.reason === 'taken' && (
        <span class="row">
          <button type="button" class="btn" onClick={() => glue.takeAnyway()}>
            Move it here
          </button>
          <button type="button" class="btn btn-ghost" onClick={() => (glue.refusal.value = null)}>
            Cancel
          </button>
        </span>
      )}
    </div>
  );
}

const binderKeyOf = (id: string): ProjectKey => {
  const b = glue.model.binders.get(id);
  return b ? binderKey(b) : '';
};

/** A project's folders, read through the store's view, so a part follows each `binders`. */
function rootsOf(store: Store, project: ProjectKey): string[] {
  void store.binders.value;
  return glue.rootsOf(store, project);
}

const leaf = (path: string): string => path.slice(path.replace(/\\+$/, '').lastIndexOf('\\') + 1) || path;

type Open = null | 'add' | 'rename' | 'remove' | 'primary' | 'claude' | 'shell' | 'model';

/**
 * The row's menu (§2.4): a right-click on a project's row. `PathBox`: the sidebar's path box, lent by
 * the overlay layer (imported here, the sidebar's module would split the main bundle).
 */
export function BinderMenu({ store, actions, anchor, onClose, project, PathBox }: Menu & { project: ProjectKey; PathBox: typeof PathBoxC }): JSX.Element {
  const [open, setOpen] = useState<Open>(null);
  const roots = rootsOf(store, project);
  const info = store.model.get(project);
  const [name, setName] = useState(info?.name ?? '');
  const toggle = (o: Open): void => {
    glue.refusal.value = null;
    setOpen(open === o ? null : o);
  };
  const done = (act: () => void): void => {
    onClose('done');
    act();
  };
  const live = (root: string): boolean => glue.liveIn(store, project, root);
  const sub = (o: Open, label: string, list: string[], act: (root: string) => void, off?: (root: string) => string | null): JSX.Element => (
    <>
      <button type="button" role="menuitem" class="menu-row" aria-expanded={open === o} onClick={() => toggle(o)}>
        <span class="lbl">{label}</span>
        <span class="hint">▸</span>
      </button>
      {open === o && (
        <div class="bnd-sub" role="group" aria-label={label}>
          {list.map((r) => {
            const why = off?.(r) ?? null;
            return (
              <button type="button" role="menuitem" class="menu-row" key={r} title={why ?? r} aria-disabled={why !== null} onClick={() => act(r)}>
                <span class="lbl">{leaf(r)}</span>
                {why && <span class="hint">{why}</span>}
              </button>
            );
          })}
        </div>
      )}
    </>
  );
  return (
    <Popover anchor={anchor} role="menu" label={`${info?.name ?? 'Project'} actions`} class="menu bnd-menu" trigger="binder" onClose={onClose}>
      <button type="button" role="menuitem" class="menu-row" aria-expanded={open === 'add'} onClick={() => toggle('add')}>
        <span class="lbl">Add folder to project…</span>
      </button>
      {open === 'add' && <PathBox recent={store.recent.value} browse={actions.pickFolder} onOpen={(f) => glue.addFolder(store, project, f, () => onClose('done'))} />}
      <button type="button" role="menuitem" class="menu-row" aria-expanded={open === 'rename'} onClick={() => toggle('rename')}>
        <span class="lbl">Rename…</span>
      </button>
      {open === 'rename' && (
        <form
          class="bnd-rename"
          onSubmit={(e) => {
            e.preventDefault();
            glue.rename(store, project, name.trim(), () => onClose('done'));
          }}
        >
          <input aria-label="Project name" value={name} spellcheck={false} onInput={(e) => setName((e.currentTarget as HTMLInputElement).value)} />
        </form>
      )}
      {roots.length > 1 && sub('remove', 'Remove folder', roots, (r) => glue.removeFolder(store, project, r, () => onClose('done')), (r) => (live(r) ? 'a tab runs here' : null))}
      {roots.length > 1 && sub('primary', 'Make primary', roots.slice(1), (r) => glue.makePrimary(store, project, r, () => onClose('done')))}
      {sub('claude', 'New Claude tab in', roots, (r) => done(() => actions.spawn('claude', false, r)))}
      {sub('shell', 'New terminal in', roots, (r) => done(() => actions.spawn('shell', false, r)))}
      {/* The project's model and effort for its new Claude tabs (FEATURE_PROJECT_MODEL), per folder. */}
      {modelLink.on &&
        (roots.length > 1 ? (
          sub('model', 'Model and effort for', roots, (r) => (store.overlay.value = { kind: 'projectModel', anchor, folder: r }))
        ) : (
          <button type="button" role="menuitem" class="menu-row" data-opens="binder" onClick={() => (store.overlay.value = { kind: 'projectModel', anchor, folder: roots[0] })}>
            <span class="lbl">Model and effort…</span>
          </button>
        ))}
      <div class="menu-sep" />
      <button type="button" role="menuitem" class="menu-row" onClick={() => done(() => glue.close(store, project, anchor))}>
        <span class="lbl">Close project</span>
      </button>
      <Refused store={store} />
    </Popover>
  );
}

/** When a binder was last open, in words. */
const lastOpen = (b: BinderRecord): string => (b.last_opened_at ? `last open ${new Date(b.last_opened_at).toLocaleDateString()}` : 'never opened');

/** All projects… (§2.4): every binder, open ones first, then closed ones by last opened. */
export function AllProjects({ store, actions, anchor, onClose }: Menu): JSX.Element {
  void store.binders.value; // follows each `binders`
  const open = glue.model.open();
  const closed = glue.model.closed();
  const row = (b: BinderRecord, isOpen: boolean): JSX.Element => {
    const key = binderKey(b);
    return (
      <li key={b.id} class="bnd-all-row" data-binder={b.id}>
        <span class="bnd-all-txt">
          <b>{b.name ?? leaf(b.roots[0].path)}</b>
          <span class="hint">
            {b.roots.map((r) => leaf(r.path)).join(' · ')} · {isOpen ? 'open' : lastOpen(b)}
          </span>
        </span>
        {isOpen ? (
          <button type="button" class="btn btn-ghost" onClick={() => (onClose('done'), actions.openProject(key))}>
            Show
          </button>
        ) : (
          <span class="row">
            <button type="button" class="btn" onClick={() => (onClose('done'), glue.reopen(b.id))}>
              Open
            </button>
            <button type="button" class="btn btn-ghost" onClick={() => glue.forget(b.id)}>
              Forget
            </button>
          </span>
        )}
      </li>
    );
  };
  return (
    <Popover anchor={anchor} role="dialog" label="All projects" class="bnd-all" trigger="all-projects" onClose={onClose}>
      <h2>All projects</h2>
      <ul>
        {open.map((b) => row(b, true))}
        {closed.map((b) => row(b, false))}
      </ul>
      {open.length + closed.length === 0 && <span class="hint">No projects yet.</span>}
      <Refused store={store} />
    </Popover>
  );
}

/** A tab's chip with its state glyph (the rail's and the tab's number). */
function TabChip({ store, id }: { store: Store; id: SessionId }): JSX.Element | null {
  const facts = store.sessions.value.find((s) => s.id === id);
  if (!facts) return null;
  const state = store.status.value.sessions.get(id)?.state ?? 'idle';
  return (
    <span class="bnd-tab" title={facts.title}>
      <span class={`chip c${chipColour(facts.chip)}`}>{facts.chip}</span>
      <Glyph state={state} />
    </span>
  );
}

/**
 * An expanded row's nested lines (§2.4). It renders again only when a signal it reads changes (its
 * tabs, their states, its binder), never because the sidebar did (a project switch): Preact's
 * signals skip a component whose props are the same.
 */
export function Lines({ store, project }: { store: Store; project: ProjectKey }): JSX.Element | null {
  renders.lines++;
  void store.binders.value; // its binder's folders and membership
  const b = glue.binderAt(project);
  if (!b) return null;
  const tabs = store.sessions.value.filter((s) => s.project === project).map((s) => ({ id: s.id, folder: s.folder }));
  const lines = binderLines(b, tabs, glue.model.members);
  return (
    <ul class="bnd-lines" aria-label={`${b.name ?? leaf(b.roots[0].path)}: its folders`}>
      {lines.map((l) => (
        <li key={l.path} title={l.path}>
          <span class="bnd-line">
            <span class="nm">{l.name}</span>
            {l.missing && <span class="hint">Missing</span>}
            {l.tabs.length === 0 && l.worktrees.length === 0 ? <span class="hint">—</span> : l.tabs.map((id) => <TabChip store={store} id={id} key={id} />)}
          </span>
          {l.worktrees.map((w) => (
            <span class="bnd-line bnd-wt" key={w.path} title={w.path}>
              <span class="nm">└ own copy · {w.branch ?? leaf(w.path)}</span>
              {w.tabs.map((id) => (
                <TabChip store={store} id={id} key={id} />
              ))}
            </span>
          ))}
        </li>
      ))}
    </ul>
  );
}

/** The + menu's rows for the project's other folders (PB11): a new Claude tab or terminal in each. */
export function RootSpawns({ store, actions, onClose }: Props & { onClose: (r: CloseReason) => void }): JSX.Element | null {
  const project = store.current.value;
  const roots = project === null ? [] : rootsOf(store, project).slice(1);
  if (roots.length === 0) return null;
  return (
    <>
      <div class="menu-sep" />
      {roots.flatMap((r) =>
        (['claude', 'shell'] as const).map((program) => (
          <button type="button" role="menuitem" class="menu-row" key={`${program}-${r}`} title={r} onClick={() => (onClose('done'), actions.spawn(program, false, r))}>
            <span class="lbl">{program === 'claude' ? 'New Claude tab' : 'New terminal'}</span>
            <span class="hint">in {leaf(r)}</span>
          </button>
        )),
      )}
    </>
  );
}

/**
 * The composer's fill for PB11 (Give this session the project's other folders…): offered for a
 * linked Claude tab that is Idle, in a binder of more than one folder, while the composer is wired.
 * Choosing it opens the composer to that tab with the lines in its field; nothing is sent until Enter (MC2).
 */
function addDirFill(store: Store, session: SessionId): string | null {
  const s = store.sessions.value.find((x) => x.id === session);
  const b = s && glue.binderAt(s.project);
  if (!s || !b || b.roots.length < 2 || s.program !== 'claude' || !s.alive || s.link !== 'linked' || !store.composer.ready.value) return null;
  if (store.status.value.sessions.get(session)?.state !== 'idle') return null;
  const wt = glue.model.members.get(session)?.worktree?.path;
  return addDirLines(b, wt ?? s.folder) || null;
}

/** The tab's ⋯ menu's Move to project ▸ (§2.4), and PB11's composer fill: every other open project. */
export function MoveTo({ store, session, onClose }: { store: Store; session: SessionId; onClose: (r: CloseReason) => void }): JSX.Element | null {
  const [open, setOpen] = useState(false);
  const here = store.sessions.value.find((s) => s.id === session)?.project;
  const others = store.projects.value.filter((p) => p.key !== here && glue.binderAt(p.key));
  const fill = addDirFill(store, session);
  if (others.length === 0 && !fill) return null;
  return (
    <>
      {fill && (
        <>
          <div class="menu-sep" />
          <button type="button" role="menuitem" class="menu-row" title={fill} onClick={() => (onClose('done'), store.composer.askFor(session), (store.composer.text.value = fill))}>
            <span class="lbl">Give this session the project’s other folders…</span>
          </button>
        </>
      )}
      <div class="menu-sep" />
      <button type="button" role="menuitem" class="menu-row" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span class="lbl">Move to project</span>
        <span class="hint">▸</span>
      </button>
      {open && (
        <div class="bnd-sub" role="group" aria-label="Move to project">
          {others.map((p) => (
            <button type="button" role="menuitem" class="menu-row" key={p.key} onClick={() => (onClose('done'), glue.moveTab(session, p.key))}>
              <span class="lbl">{p.name}</span>
            </button>
          ))}
        </div>
      )}
    </>
  );
}

/** A tab's state in words, for the close popover ("Working", "Shell"). */
const STATE_WORDS: Record<string, string> = { working: 'Working', needsYou: 'Needs you', idle: 'Idle', starting: 'Starting', done: 'Done', failed: 'Failed', ended: 'Ended' };

/**
 * Close project?, with live tabs (§2.6, PB7): it names them, Working ones first; Keep them running
 * (the default: the project stays open, nothing is sent), End them and close, or Cancel.
 */
export function CloseBinder({ store, anchor, onClose, project }: Menu & { project: ProjectKey }): JSX.Element {
  const live = glue.liveTabs(store, project);
  const name = store.model.get(project)?.name ?? 'this project';
  const states = store.status.value.sessions;
  return (
    <Popover anchor={anchor} role="dialog" label={`Close ${name}?`} class="bnd-close" trigger="binder" onClose={onClose}>
      <h2>Close {name}?</h2>
      <p class="hint">Running:</p>
      <ul class="bnd-running">
        {live.map((s) => (
          <li key={s.id}>
            <span class={`chip c${chipColour(s.chip)}`}>{s.chip}</span> {s.title} ({STATE_WORDS[states.get(s.id)?.state ?? 'idle'] ?? 'Running'})
          </li>
        ))}
      </ul>
      <span class="row">
        <button type="button" class="btn btn-quiet" data-autofocus="" onClick={() => onClose('done')}>
          Keep them running
        </button>
        <button type="button" class="btn" onClick={() => (onClose('done'), glue.endAndClose(store, project))}>
          End them and close
        </button>
        <button type="button" class="btn btn-ghost" onClick={() => onClose('escape')}>
          Cancel
        </button>
      </span>
    </Popover>
  );
}

/**
 * Resume all (N) (PB8), offered once when a project reopens with ended Claude tabs: every
 * conversation listed; one click resumes them one at a time, each through Phase 1's checks.
 */
export function ResumeAll({ store, anchor, onClose }: Menu): JSX.Element | null {
  const ids = glue.offered();
  const facts = store.sessions.value.filter((s) => ids.includes(s.id) && !s.alive);
  if (facts.length === 0) return null;
  return (
    <Popover anchor={anchor} role="dialog" label="Resume all" class="bnd-close" trigger="resume-all" onClose={onClose}>
      <h2>Resume {facts.length === 1 ? 'this conversation' : `these ${facts.length} conversations`}?</h2>
      <ul class="bnd-running">
        {facts.map((s) => (
          <li key={s.id}>
            <span class={`chip c${chipColour(s.chip)}`}>{s.chip}</span> {s.title}
          </li>
        ))}
      </ul>
      <p class="hint">One at a time. One open elsewhere is offered as a fork instead.</p>
      <span class="row">
        <button type="button" class="btn btn-quiet" data-autofocus="" onClick={() => (onClose('done'), glue.resumeAll(facts.map((s) => s.id)))}>
          Resume all ({facts.length})
        </button>
        <button type="button" class="btn btn-ghost" onClick={() => onClose('escape')}>
          Cancel
        </button>
      </span>
    </Popover>
  );
}
