// A project's row in the sidebar (DESIGN §7a): folder icon in the state colour, name, the badge
// (solid Needs you or Failed, tinted Done), the counts line, the lit tint and edge while unseen,
// and the one-time arrival motion. 48 px, whatever its state, so a change never moves the list.
// Collapsed (Focus, or a narrow window): the icon tile with the glyph on the folder's corner; the
// words are in the tooltip and the accessible name.
import type { JSX } from 'preact';
import type { ProjectInfo } from '../state/projects';
import type { ProjectRowView } from '../state/status';
import { Icon } from './icons';
import { Glyph, STATE_KIND, StateBadge } from './StateBadge';

export interface ProjectRowProps {
  project: ProjectInfo;
  /** The status model's view of the row (none yet: idle). */
  view: ProjectRowView | undefined;
  current: boolean;
  collapsed: boolean;
  onOpen: () => void;
  /** A project binder of more than one folder: how many ("3 folders · 1 needs you", PB9). */
  folders?: number;
}

const BADGE_STATE = { 'Needs you': 'needsYou', Failed: 'failed', '✓ Done': 'done' } as const;

export function ProjectRow({ project, view, current, collapsed, onOpen, folders }: ProjectRowProps): JSX.Element {
  const state = view?.state ?? 'idle';
  const kind = STATE_KIND[state];
  const label = view?.label ?? `${project.name}: idle`;
  // Lit (unseen): Needs you and Failed take the tint and edge; Done only its badge (DESIGN §7a).
  const lit = view?.lit && (state === 'needsYou' || state === 'failed') ? kind : undefined;
  const arrival = view?.arrival === 'pulse' ? ' pulse' : view?.arrival === 'highlight' ? ` flash${state === 'failed' ? ' err' : ''}` : '';
  return (
    <button
      type="button"
      class={`proj${arrival}`}
      data-project={project.key}
      data-state={kind}
      data-lit={lit}
      aria-current={current ? 'true' : undefined}
      aria-label={label}
      title={collapsed ? label : (project.folder ?? project.name)}
      onClick={onOpen}
    >
      <span class="ico">
        <Icon name="folder" class="fold" />
        {collapsed && <Glyph state={state} class="corner" />}
      </span>
      {!collapsed && (
        <span class="txt">
          <span class="l1">
            <span class="name">{project.name}</span>
            {view?.badge && <StateBadge state={BADGE_STATE[view.badge]} />}
          </span>
          <span class="line">
            <Glyph state={state} />
            <span>{folders ? `${folders} folders · ${view?.counts ?? 'Idle'}` : (view?.counts ?? 'Idle')}</span>
          </span>
        </span>
      )}
    </button>
  );
}
