// Start (the controller plan, M1.4; DESIGN §5, cut down): a popover at the composer's left with
// the five one-step playbooks (state/playbooks.ts), in its own chunk, loaded the first time Start
// opens. A chip fills To (the project's lead tab), Mode and the text, the caret where the user's
// words go; nothing is sent until Enter. "Start a new Claude tab for this" (MC7) starts a plain
// Claude tab on the click, exactly as the + menu does, and makes it the message's recipient.
// The planning presets (state/playbooks.ts `startRows`) are rows like the chips: before them for an
// existing project (the survey's `existing`), after them for a new folder.
// The two doors come first (2026-11-30): New project… and Run this project… (Map it, Resume, Use
// this plan…), each with no questions before Go.
// Each row is two lines that wrap (start.css): never clipped, never scrolled sideways, its whole
// text in its `title` too.
import type { JSX } from 'preact';
import { useEffect } from 'preact/hooks';
import { fill, startRows } from '../state/playbooks';
import { MODE_LABEL } from '../state/composeLogic';
import { newProjectLink } from '../newProject';
import { openWalk } from '../walkthrough';
import type { Actions, Rect, Store } from '../state/store';
import { Popover, type CloseReason } from './Popover';
import { StartPresets } from './StartPresets';
import { adoptCss } from './adopt-css';
import { cosRun } from './cosRun';
import css from './start.css?inline';

/** The planning presets' ids (state/playbooks.ts `presetOf`): hidden during a Chief of Staff run. */
const PRESET_IDS: readonly string[] = ['map', 'import', 'next', 'resume', 'stabilize'];

interface Props {
  store: Store;
  actions: Actions;
  anchor: Rect;
  onClose: (reason: CloseReason) => void;
}

export function Start({ store, actions, anchor, onClose }: Props): JSX.Element {
  const c = store.composer;
  adoptCss('start', css);
  // The planning presets (planning presets for an existing project): first for an existing project.
  const project = store.current.value;
  useEffect(() => void (project && store.plans.askSurvey(project)), [project]);
  const all = startRows(project ? store.plans.surveys.value.get(project) : undefined);
  // A Chief of Staff run on the project (ui/cosRun.ts): its planning presets are not offered (no
  // second planning prompt for its lead); the chips stay.
  const run = project ? cosRun(store, project) : null;
  const rows = run ? all.rows.filter((p) => !PRESET_IDS.includes(p.id)) : all.rows;
  const sep = run ? -1 : all.sep;
  return (
    <Popover anchor={anchor} up role="menu" label="Start" class="menu start" trigger="start" onClose={onClose}>
      {/* The two doors first: a new project, or run this one. */}
      {newProjectLink.on && (
        <button type="button" role="menuitem" class="menu-row" data-door="new" title="New project…: a name, a folder and your plan, then Go" onClick={() => (onClose('done'), (store.overlay.value = { kind: 'newProject', anchor: null }))}>
          <span class="lbl">New project…</span>
          <span class="hint">name, folder, plan, Go</span>
        </button>
      )}
      <button type="button" role="menuitem" class="menu-row" data-run-plan="" data-door="existing" title="Run this project…: Map it, Resume, or Use this plan…, then Go" onClick={() => (onClose('done'), openWalk({ folder: store.projects.value.find((p) => p.key === project)?.folder ?? null, view: 'existing' }))}>
        <span class="lbl">Run this project…</span>
        <span class="hint">Map it, Resume, or a plan: Go</span>
      </button>
      <div class="menu-sep" />
      <StartPresets store={store} onClose={onClose} part="saved" />
      {rows.map((p, i) => {
        const hint = `${MODE_LABEL[p.mode]} · suits /effort ${p.effort}`;
        return [
          i === sep && <div class="menu-sep" key="sep" />,
          <button
            type="button"
            role="menuitem"
            class="menu-row"
            key={p.id}
            title={`${p.label}: ${hint}`}
            onClick={() => {
              c.play({ mode: p.mode, ...fill(p) });
              onClose('done');
            }}
          >
            <span class="lbl">{p.label}</span>
            <span class="hint">{hint}</span>
          </button>,
        ];
      })}
      <StartPresets store={store} onClose={onClose} part="more" />
      <div class="menu-sep" />
      <button
        type="button"
        role="menuitem"
        class="menu-row"
        title="Start a new Claude tab for this: sends once it is ready"
        onClick={() => {
          c.newTab(() => actions.spawn('claude'));
          onClose('done');
        }}
      >
        <span class="lbl">Start a new Claude tab for this</span>
        <span class="hint">sends once it is ready</span>
      </button>
    </Popover>
  );
}
