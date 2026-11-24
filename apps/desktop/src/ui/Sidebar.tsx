// The Workspaces sidebar: one row per project (the folders sessions run in, ProjectRow), keyed by
// project so a row keeps its element (and a running arrival animation) whatever changes around
// it, and the + path box that opens a folder as a project, with the recent folders.
import { useLayoutEffect, useRef, useState } from 'preact/hooks';
import type { JSX } from 'preact';
import type { Actions, Store } from '../state/store';
import { Icon } from './icons';
import { ProjectRow } from './ProjectRow';

export function Sidebar({ store, actions }: { store: Store; actions: Actions }): JSX.Element {
  const [boxOpen, setBoxOpen] = useState(false);
  const plus = useRef<HTMLButtonElement>(null);
  const current = store.current.value;
  const collapsed = store.collapsed.value;
  const rows = new Map(store.status.value.rows.map((r) => [r.project, r]));
  const close = (): void => {
    setBoxOpen(false);
    plus.current?.focus();
  };
  return (
    <>
      <div class="side-head">
        <h2>Workspaces</h2>
        {!collapsed && (
          <button ref={plus} type="button" class="icon-btn" aria-label="Open a folder as a project" title="Open a folder as a project" aria-expanded={boxOpen} onClick={() => setBoxOpen(!boxOpen)}>
            <Icon name="plus" />
          </button>
        )}
      </div>
      {boxOpen && !collapsed && (
        <PathBox
          recent={store.recent.value}
          onOpen={(folder) => {
            setBoxOpen(false);
            actions.openFolder(folder);
          }}
          onCancel={close}
        />
      )}
      <ul class="projects">
        {store.projects.value.map((p) => (
          <li key={p.key}>
            <ProjectRow project={p} view={rows.get(p.key)} current={p.key === current} collapsed={collapsed} onOpen={() => actions.openProject(p.key)} />
          </li>
        ))}
      </ul>
    </>
  );
}

/** A folder path box (no folder dialog: that would need a plugin), and the recent folders. */
export function PathBox({ recent, onOpen, onCancel }: { recent: readonly string[]; onOpen: (folder: string) => void; onCancel: () => void }): JSX.Element {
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
      onKeyDown={(e) => {
        if (e.key === 'Escape') {
          e.preventDefault();
          onCancel();
        }
      }}
    >
      <input
        aria-label="Folder to open as a project"
        placeholder="C:\path\to\project"
        spellcheck={false}
        ref={input}
        value={value}
        onInput={(e) => setValue((e.currentTarget as HTMLInputElement).value)}
      />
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
