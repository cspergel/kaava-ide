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
import { chipFacts, chipWords } from '../plan';

interface Props {
  store: Store;
  actions: Actions;
}

export function TopBar(props: Props): JSX.Element {
  return (
    <>
      <div class="brand">
        {/* The prototype's mark: one gold stroke, deep to strong (the accent tokens). */}
        <svg class="mark" viewBox="0 0 32 32" aria-hidden="true" focusable="false">
          <defs>
            <linearGradient id="kgold" x1="0" y1="1" x2="1" y2="0">
              <stop offset="0" style={{ stopColor: 'var(--k-accent-deep)' }} />
              <stop offset="1" style={{ stopColor: 'var(--k-accent-strong)' }} />
            </linearGradient>
          </defs>
          <path d="M3.5 23.5c4.2-1.4 7.6-6 10.4-13.2 1.6 4.9 3.5 7.6 6.2 7.6 2.8 0 4.7-3.3 6.6-8.6" fill="none" stroke="url(#kgold)" stroke-width="3.4" stroke-linecap="round" stroke-linejoin="round" />
        </svg>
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
      <div class="header-right" data-tour="status">
        <PlanChip {...props} />
        <StatusPill {...props} />
        <CustomizeButton {...props} />
      </div>
    </>
  );
}

/**
 * The Build Map's header chip (the controller plan, M1.6): the current project's phase and its
 * tasks done, as counts ("Phase 2/4 · 6/10"); a click opens the map. When its plan names a phase;
 * and, once the supervisor has read that the project has no plan yet, "No plan · Create", which
 * opens the map's empty state (its Create a build plan). No new style (the main bundle's CSS is at
 * its budget), and nothing of its own runs: it renders on the plan messages only.
 */
export function PlanChip({ store }: Props): JSX.Element | null {
  const key = store.current.value;
  const msg = key === null ? undefined : store.plans.byProject.value.get(key);
  const facts = chipFacts(msg?.plan);
  if (key === null || !msg || (msg.plan && !facts)) return null;
  const open = () => store.plans.openMap(key);
  if (!facts) {
    return (
      <button type="button" class="btn btn-ghost" data-plan-chip="none" title="No build plan in this project yet: open the Build Map to create one" onClick={open}>
        {msg.error ? 'Plan unreadable' : 'No plan · Create'}
      </button>
    );
  }
  return (
    <button type="button" class="btn btn-ghost" data-plan-chip="" title={`Build Map: phase ${facts.phase} of ${facts.phases}, ${facts.name}; ${facts.done} of ${facts.tasks} tasks done`} onClick={open}>
      {chipWords(facts)}
    </button>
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
