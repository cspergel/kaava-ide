// The header row (breadcrumb: project ▾ / session, and at the right the status pill and Customize),
// the top bar (brand, the Terminal view, the theme button, the bell and the caption buttons: the
// window's own title bar), and the project menu the breadcrumb opens.
import type { JSX } from 'preact';
import type { Actions, Rect, Store } from '../state/store';
import { Bell, StatusPill } from './Alerts';
import { CaptionButtons } from './Caption';
import { CustomizeButton, ThemeButton } from './Customize';
import { Icon } from './icons';
import { Popover, rectOf, type CloseReason } from './Popover';
import { Glyph } from './StateBadge';

interface Props {
  store: Store;
  actions: Actions;
}

export function TopBar(props: Props): JSX.Element {
  return (
    <>
      <div class="brand">
        <Icon name="brand" class="mark" />
        <b>Kaava</b>
      </div>
      {/* The session views: Terminal is the only one built (the others need data: Decision 5). */}
      <span class="view" aria-current="page">
        <Icon name="terminal" />
        Terminal
      </span>
      {/* The right of the bar: the theme, the bell, and the Windows caption buttons. */}
      <div class="top-right">
        <ThemeButton {...props} />
        <Bell {...props} />
        <CaptionButtons {...props} />
      </div>
    </>
  );
}

export function Header(props: Props): JSX.Element {
  const { store } = props;
  const project = store.projects.value.find((p) => p.key === store.current.value);
  const session = store.sessions.value.find((s) => s.id === store.shown.value);
  const open = store.overlay.value?.kind === 'projects';
  return (
    <>
      <div class="crumbs">
        <button
          type="button"
          class="proj-name"
          data-opens="projects"
          aria-haspopup="menu"
          aria-expanded={open}
          title={project?.folder ?? undefined}
          disabled={store.projects.value.length === 0}
          onClick={(e) => (store.overlay.value = open ? null : { kind: 'projects', anchor: rectOf(e.currentTarget) })}
        >
          <Icon name="folder" />
          <span class="nm">{project?.name ?? 'Kaava'}</span>
          {store.projects.value.length > 0 && <Icon name="chevDown" class="chev" />}
        </button>
        {session && (
          <span class="path">
            <span class="slash">/</span>
            <span>{session.title}</span>
          </span>
        )}
      </div>
      <div class="header-right">
        <StatusPill {...props} />
        <CustomizeButton {...props} />
      </div>
    </>
  );
}

/** The breadcrumb's ▾: every shown project, with its state, to switch to. */
export function ProjectMenu({ store, actions, anchor, onClose }: Props & { anchor: Rect; onClose: (r: CloseReason) => void }): JSX.Element {
  const rows = new Map(store.status.value.rows.map((r) => [r.project, r]));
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
    </Popover>
  );
}
