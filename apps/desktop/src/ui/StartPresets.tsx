// Start's presets (the controller plan, M2.4; "Decided 2026-11-27"): the shown project's saved
// presets first, above the one-step chips, and after them the built-in multi-step presets and
// **Edit presets…**, which opens Strategy Studio for the project. A preset opens Studio to run it
// (its dry run, a goal, Run plan); nothing is sent from here. In Start's chunk; shown only while the
// supervisor keeps playbooks (FEATURE_PLAYBOOKS).
import type { JSX } from 'preact';
import { runsLink, type PlaybookInfo } from '../runs';
import { bind, folderOf, presetsFor } from '../state/runs';
import type { Store } from '../state/store';

bind(runsLink);

interface Props {
  store: Store;
  onClose: (reason: 'done') => void;
  /** `saved`: the project's own presets (first in the menu); `more`: the built-ins and Edit presets…. */
  part: 'saved' | 'more';
}

const hint = (p: PlaybookInfo): string => `${p.steps.length} step${p.steps.length === 1 ? '' : 's'} · each sent on your click`;

export function StartPresets({ store, onClose, part }: Props): JSX.Element | null {
  const project = store.current.value;
  const folder = folderOf(store, project);
  if (!runsLink.on.value || project === null || folder === null) return null;
  const open = (id?: string, preview = false): void => {
    runsLink.studio.value = { project, folder, ...(id ? { id } : {}), preview };
    onClose('done');
  };
  const rows = presetsFor(runsLink.playbooks.value, folder).filter((p) => p.builtin === (part === 'more'));
  const row = (p: PlaybookInfo): JSX.Element => (
    <button type="button" role="menuitem" class="menu-row" key={p.id} title={`${p.name}: ${hint(p)}`} onClick={() => open(p.id, true)}>
      <span class="lbl">{p.name}</span>
      <span class="hint">{hint(p)}</span>
    </button>
  );
  if (part === 'saved') return rows.length > 0 ? <>{[...rows.map(row), <div class="menu-sep" key="sep" />]}</> : null;
  return (
    <>
      {rows.map(row)}
      <button type="button" role="menuitem" class="menu-row" title="Edit presets…: Strategy Studio" onClick={() => open(presetsFor(runsLink.playbooks.peek(), folder).find((p) => !p.builtin)?.id)}>
        <span class="lbl">Edit presets…</span>
        <span class="hint">Strategy Studio</span>
      </button>
    </>
  );
}
