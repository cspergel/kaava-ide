// Quit Kaava… (Customize, or Ctrl+Q outside the terminal; docs/plans/2026-11-25-phase1-persistence-recovery.md,
// "Decided 2026-11-27 (the user): Quit Kaava"), its own chunk: a small dialog.
// - **Keep sessions running:** the window closes, as its X does; the supervisor and the sessions run on.
// - **End all sessions and quit:** it names the live tabs; then `shutdown`, so the supervisor saves
//   their screens and ends them as it does at any stop, and the window closes once it has gone.
//   Nothing else is ended: only Kaava's own sessions, never another process.
// - **Cancel.** With no live session, just Quit (and Cancel).
// Also the one-time note after the first close with the X while sessions ran, shown at the next
// launch (closing the window is never held up for it).
import type { JSX } from 'preact';
import css from './quit.css?inline';
import { adoptCss } from './adopt-css';
import { Popover, type CloseReason } from './Popover';
import { projectName } from './names';
import type { Actions, Rect, Store } from '../state/store';

interface Props {
  store: Store;
  actions: Actions;
  anchor: Rect | null;
  onClose: (r: CloseReason) => void;
}

/** The tabs a quit would end: live, and the supervisor's (not one whose supervisor is gone). */
export const liveTabs = (store: Store): Array<{ id: number; words: string }> =>
  store.sessions.value.filter((s) => s.alive && !s.orphan).map((s) => ({ id: s.id, words: `${projectName(store, s.project)}: ${s.title}` }));

export function QuitDialog({ store, actions, anchor, onClose }: Props): JSX.Element {
  adoptCss('quit', css);
  const live = liveTabs(store);
  const ending = store.quitting.value;
  return (
    <Popover anchor={anchor} align="end" role="dialog" label="Quit Kaava" class="menu quit" trigger="quit" onClose={onClose}>
      <div class="menu-title">Quit Kaava</div>
      {live.length ? (
        <>
          <div class="menu-note">
            {live.length === 1 ? 'One session is running:' : `${live.length} sessions are running:`}
          </div>
          <ul class="quit-tabs" aria-label="Live tabs" data-live>
            {live.map((t) => (
              <li key={t.id}>{t.words}</li>
            ))}
          </ul>
          <div class="menu-note">Ending them saves their screens; next time Kaava offers them back, with Resume for Claude.</div>
          <div class="quit-acts">
            <button type="button" class="btn" disabled={ending} data-autofocus onClick={() => actions.quit?.('keep')}>
              Keep sessions running
            </button>
            <button type="button" class="btn btn-quiet" disabled={ending} onClick={() => actions.quit?.('end')}>
              End all sessions and quit
            </button>
            <button type="button" class="btn btn-ghost" disabled={ending} onClick={() => onClose('escape')}>
              Cancel
            </button>
          </div>
        </>
      ) : (
        <div class="quit-acts">
          <button type="button" class="btn btn-quiet" disabled={ending} data-autofocus onClick={() => actions.quit?.('end')}>
            Quit
          </button>
          <button type="button" class="btn btn-ghost" disabled={ending} onClick={() => onClose('escape')}>
            Cancel
          </button>
        </div>
      )}
      {ending && (
        <div class="menu-note" role="status" data-ending>
          Ending sessions and saving their screens…
        </div>
      )}
    </Popover>
  );
}

/** The one-time note, at the launch after the first close with the X while sessions ran. Never takes the keyboard. */
export function QuitNote({ store }: { store: Store }): JSX.Element {
  adoptCss('quit', css);
  return (
    <div class="quit-note" role="status" data-quit-note>
      <span>Sessions are still running. Quit Kaava… ends them.</span>
      <span class="hint">Customize, or Ctrl+Q</span>
      <button type="button" class="btn btn-ghost" onClick={() => (store.quitNote.value = false)}>
        Got it
      </button>
    </div>
  );
}
