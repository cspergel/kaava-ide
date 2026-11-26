// The Workspaces sidebar: one row per project (the folders sessions run in, ProjectRow), keyed by
// project so a row keeps its element (and a running arrival animation) whatever changes around
// it, and the + that opens the path box (in the overlay layer): a folder to open as a project,
// typed or picked with Browse… (Windows' folder picker), with the recent folders.
import { useLayoutEffect, useRef, useState } from 'preact/hooks';
import type { JSX } from 'preact';
import type { Actions, Store } from '../state/store';
import { Icon } from './icons';
import { rectOf } from './Popover';
import { ProjectRow } from './ProjectRow';

export function Sidebar({ store, actions }: { store: Store; actions: Actions }): JSX.Element {
  const current = store.current.value;
  const collapsed = store.collapsed.value;
  const rows = new Map(store.status.value.rows.map((r) => [r.project, r]));
  const open = store.overlay.value?.kind === 'pathbox';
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
          title="Open a folder as a project"
          aria-haspopup="dialog"
          aria-expanded={open}
          onClick={(e) => (store.overlay.value = open ? null : { kind: 'pathbox', anchor: rectOf(e.currentTarget) })}
        >
          <Icon name="plus" />
        </button>
      </div>
      <ul class="projects">
        {store.projects.value.map((p) => (
          <li key={p.key}>
            <ProjectRow project={p} view={rows.get(p.key)} current={p.key === current} collapsed={collapsed} onOpen={() => actions.openProject(p.key)} />
          </li>
        ))}
      </ul>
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
 */
export function PathBox({ recent, onOpen, browse }: { recent: readonly string[]; onOpen: (folder: string) => void; browse: () => Promise<string | null> }): JSX.Element {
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
      <div class="pathrow">
        <input
          aria-label="Folder to open as a project"
          placeholder="C:\path\to\project"
          spellcheck={false}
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
