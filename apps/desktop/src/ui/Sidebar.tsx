// The Workspaces sidebar: one row per project (the folders sessions run in, ProjectRow), keyed by
// project so a row keeps its element (and a running arrival animation) whatever changes around
// it, and the + that opens the path box (in the overlay layer): a folder to open as a project,
// typed or picked with Browse… (Windows' folder picker), with the recent folders; and, when the
// supervisor lists `project_create`, New project… at its top (a new folder, its git repository
// and your plans, then the Chief of Staff), where a user looks to add a workspace.
import { useLayoutEffect, useRef, useState } from 'preact/hooks';
import type { JSX } from 'preact';
import type { Actions, Store } from '../state/store';
import { Icon } from './icons';
import { rectOf } from './Popover';
import { ProjectRow } from './ProjectRow';
import { ModelChip } from './ModelChip';
import { Part, bindersChunk } from '../binders/lazy';
import { newProjectLink } from '../newProject';
import { folderKey } from '../state/projects';
import { openWalk, walkLink } from '../walkthrough';


export function Sidebar({ store, actions }: { store: Store; actions: Actions }): JSX.Element {
  const current = store.current.value;
  const collapsed = store.collapsed.value;
  const rows = new Map(store.status.value.rows.map((r) => [r.project, r]));
  const open = store.overlay.value?.kind === 'pathbox';
  const b = store.binders.value;
  const running = walkLink.running.value;
  return (
    <>
      <div class="side-head">
        <h2>Workspaces</h2>
        <button
          type="button"
          class="icon-btn"
          data-opens="pathbox"
          data-tour="add"
          aria-label="Open a folder as a project"
          title={newProjectLink.on ? 'Add a folder as a project, or start a new project' : 'Open a folder as a project'}
          aria-haspopup="dialog"
          aria-expanded={open}
          onClick={(e) => (store.overlay.value = open ? null : { kind: 'pathbox', anchor: rectOf(e.currentTarget) })}
        >
          <Icon name="plus" />
        </button>
      </div>
      {/* Project binders: a row's menu on a right-click, a tab dropped on a row moves there (PB3 rule 1). */}
      <ul class="projects" onContextMenu={bindersChunk?.rowMenu} onDragOver={bindersChunk?.rowDrag} onDrop={bindersChunk?.rowDrop}>
        {store.projects.value.map((p) => (
          <li key={p.key}>
            <ProjectRow project={p} view={rows.get(p.key)} current={p.key === current} collapsed={collapsed} onOpen={() => actions.openProject(p.key)} folders={b?.folders.get(p.key)} />
            {/* Its model and effort, beside the row (never inside its button): a click opens the picker. */}
            {!collapsed && <ModelChip store={store} folder={p.folder} at="row" />}
            {/* Run plan… (the walkthrough) beside the current row; "Plan running" on a row whose plan runs reopens it. */}
            {!collapsed && p.folder && (running.has(folderKey(p.folder)) ? (
              <button type="button" class="btn btn-ghost" data-plan-running="" aria-label={`${p.name}: plan running, show it`} onClick={() => openWalk({ folder: p.folder })}>
                Plan running
              </button>
            ) : (
              p.key === current && (
                <button type="button" class="btn btn-ghost" data-run-plan="" aria-label={`Run plan in ${p.name}…`} onClick={() => openWalk({ folder: p.folder, step: 0 })}>
                  Run plan…
                </button>
              )
            ))}
            {/* The chevron only when something is under the row (PB9); its lines when expanded. */}
            {b?.nested(p.key) && !collapsed && (
              <>
                <button type="button" class="icon-btn proj-chev" aria-expanded={b.expanded.has(p.key)} aria-label={`${p.name}: its folders`} onClick={() => bindersChunk?.toggle(p.key)}>
                  <Icon name="chevDown" />
                </button>
                {b.expanded.has(p.key) && <Part n="Lines" store={store} project={p.key} />}
              </>
            )}
          </li>
        ))}
      </ul>
      {b && !collapsed && (
        <button type="button" class="btn btn-ghost" data-opens="all-projects" onClick={(e) => (store.overlay.value = { kind: 'part', part: 'AllProjects', anchor: rectOf(e.currentTarget) })}>
          All projects…{b.closed > 0 && ` (${b.closed} closed)`}
        </button>
      )}
      {/* Mission Control (the controller plan, M1.7): the destination row, while the supervisor
          reads plans. Existing button classes only: the main CSS gains nothing. */}
      {store.plans.on.value && (
        <button type="button" class="btn btn-ghost" data-mission="" title="Every project's build plan and attention, Needs you first" aria-pressed={store.plans.open.value?.view === 'mission'} onClick={() => store.plans.openMission()}>
          <Icon name="grid" />
          {!collapsed && 'Mission Control'}
        </button>
      )}
    </>
  );
}

/**
 * A folder path box with Browse… (Windows' own folder picker, `browse`: lib.rs `pick_folder`, modal
 * to the window), and the recent folders. A folder picked opens as Enter does; a cancel does nothing.
 * With `onNew`, a New project… row first (a folder that does not exist yet: Kaava makes it).
 */
export function PathBox({ recent, onOpen, browse, onNew }: { recent: readonly string[]; onOpen: (folder: string) => void; browse: () => Promise<string | null>; onNew?: () => void }): JSX.Element {
  const [value, setValue] = useState('');
  const input = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => input.current?.focus(), []);
  return (
    <form
      class="pathbox"
      onSubmit={(e) => {
        e.preventDefault();
        if (value.trim()) onOpen(value.trim());
      }}
    >
      {onNew && (
        <>
          <button type="button" class="menu-row" data-new-project="" title="New project…: a new folder, its git repository and your plans, then the Chief of Staff" onClick={onNew}>
            <span class="lbl">New project…</span>
            <span class="hint">folder, plans, Chief of Staff</span>
          </button>
          <span class="hint">Or add a folder that exists:</span>
        </>
      )}
      <div class="pathrow">
        <input
          aria-label="Folder to open as a project"
          placeholder="C:\path\to\project"
          spellcheck={false}
          data-autofocus=""
          ref={input}
          value={value}
          onInput={(e) => setValue((e.currentTarget as HTMLInputElement).value)}
        />
        <button type="button" class="btn" onClick={() => void browse().then((f) => f && onOpen(f))}>
          Browse…
        </button>
      </div>
      {recent.length > 0 ? (
        <ul class="recent" aria-label="Recent folders">
          {recent.map((f) => (
            <li key={f}>
              <button type="button" title={f} onClick={() => onOpen(f)}>
                {f}
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <span class="hint">Enter opens it; new sessions start there.</span>
      )}
    </form>
  );
}
