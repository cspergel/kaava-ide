// One `render()` per static container of index.html. The chrome reads the store and calls
// actions; it never renders into #panes or #tabs (main.ts's), so it can never re-create an
// xterm.js host, take focus from a terminal's textarea, or reflow a terminal.
import { render, type JSX } from 'preact';
import type { Actions, Store } from '../state/store';
import { Icon } from './icons';
import { AttentionQueue, Toast } from './Alerts';
import { Header, ProjectMenu, TopBar } from './Header';
import { Popover, type CloseReason } from './Popover';
import { PathBox, Sidebar } from './Sidebar';
import './shell.css';

interface Props {
  store: Store;
  actions: Actions;
}

/** New sessions, in the current project's folder. */
function TabActions({ actions }: Props): JSX.Element {
  return (
    <>
      <button type="button" id="new-claude" class="btn btn-ghost" onClick={() => actions.spawn('claude')}>
        <Icon name="plus" /> Claude
      </button>
      <button type="button" id="new-shell" class="btn btn-ghost" onClick={() => actions.spawn('shell')}>
        <Icon name="plus" /> Shell
      </button>
    </>
  );
}

/** The current project has no session yet (or its last one was closed). */
function Empty({ store, actions }: Props): JSX.Element | null {
  if (store.shown.value !== null || store.current.value === null) return null;
  const project = store.projects.value.find((p) => p.key === store.current.value);
  return (
    <div class="empty">
      <span>No session in {project?.name ?? 'this project'} yet.</span>
      <span class="row">
        <button type="button" class="btn btn-quiet" onClick={() => actions.spawn('claude')}>
          New Claude session
        </button>
        <button type="button" class="btn" onClick={() => actions.spawn('shell')}>
          New shell
        </button>
      </span>
    </div>
  );
}

function Rail({ store }: Props): JSX.Element {
  const project = store.projects.value.find((p) => p.key === store.current.value);
  return (
    <>
      <h2>{project ? `Sessions in ${project.name}` : 'Sessions'}</h2>
      <p class="note">Subagents and teammates appear here once Kaava can read Claude's session transcripts.</p>
    </>
  );
}

/**
 * The overlay layer: the toast, and the one open popover. Closing one with Esc (or its close
 * button) gives the keyboard back to the terminal; a click outside leaves focus where it went.
 */
export function Overlays({ store, actions }: Props): JSX.Element {
  const o = store.overlay.value;
  const close = (reason: CloseReason): void => {
    store.overlay.value = null;
    if (reason === 'escape') actions.focusTerminal();
  };
  return (
    <>
      <Toast store={store} actions={actions} />
      {o?.kind === 'queue' && <AttentionQueue store={store} actions={actions} overlay={o} onClose={close} key="queue" />}
      {o?.kind === 'projects' && <ProjectMenu store={store} actions={actions} anchor={o.anchor} onClose={close} key="projects" />}
      {o?.kind === 'pathbox' && (
        <Popover anchor={o.anchor} role="dialog" label="Open a folder" class="pathpop" trigger="pathbox" onClose={close} key="pathbox">
          <PathBox
            recent={store.recent.value}
            onOpen={(folder) => {
              close('done');
              actions.openFolder(folder);
            }}
          />
        </Popover>
      )}
    </>
  );
}

export function mountChrome(store: Store, actions: Actions, doc: Document = document): void {
  const props = { store, actions };
  const at = (selector: string, node: JSX.Element): void => {
    const el = doc.querySelector(selector);
    if (el) render(node, el);
  };
  at('#topbar', <TopBar {...props} />);
  at('#sidebar', <Sidebar {...props} />);
  at('#header', <Header {...props} />);
  at('#tab-actions', <TabActions {...props} />);
  at('#term-empty', <Empty {...props} />);
  at('#rail', <Rail {...props} />);
  at('#overlays', <Overlays {...props} />);
}
