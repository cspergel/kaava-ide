// A project's model and effort as a chip ("Opus · high", "Default"; the adapters plan, "Decided
// 2026-11-27 (the user): model and effort, easy to change"): on the project's sidebar row and on a
// Claude tab's strip. The main bundle's only piece of it, a ghost button: a click opens the compact
// picker, its own chunk (ui/ProjectModel.tsx).
import type { JSX } from 'preact';
import type { Store } from '../state/store';
import { modelLabel, modelLink } from '../profiles';
import { rectOf } from './Popover';

export function ModelChip({ store, folder, at }: { store: Store; folder: string | null | undefined; at: 'row' | 'strip' }): JSX.Element | null {
  if (!modelLink.on || !folder) return null;
  const label = modelLabel(folder);
  const o = store.overlay.value;
  const open = o?.kind === 'projectModel' && o.folder === folder;
  return (
    <button
      type="button"
      class="btn btn-ghost model-chip"
      data-opens="project-model"
      data-model-chip={at}
      title={`Model and effort for new Claude tabs here: ${label}`}
      aria-label={`Model and effort: ${label}`}
      aria-haspopup="dialog"
      aria-expanded={open}
      onClick={(e) => (store.overlay.value = open ? null : { kind: 'projectModel', anchor: rectOf(e.currentTarget), folder })}
    >
      {label}
    </button>
  );
}
