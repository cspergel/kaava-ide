// Customize → Turn on Windows notifications… (the review cards plan, Task 9, "Decided 2026-11-28"):
// one lazy chunk. Windows shows a toast from a program that isn't installed only under an id a
// Start-menu shortcut carries, so this says exactly what Create makes (the file, what it points
// at, its id; no registry entry) and makes it only on that click. Remove shortcut removes only the
// one Kaava made. What the supervisor last said is the store's (`os_notify`); this sends the clicks.
import type { JSX } from 'preact';
import { useEffect } from 'preact/hooks';
import css from './winNotify.css?inline';
import { adoptCss } from './adopt-css';
import { Popover, type CloseReason } from './Popover';
import type { Actions, Rect, Store } from '../state/store';

export function WinNotify({ store, actions, anchor, onClose }: { store: Store; actions: Actions; anchor: Rect; onClose: (r: CloseReason) => void }): JSX.Element {
  adoptCss('win-notify', css);
  // The shortcut may have been made or deleted outside Kaava since: asked again on each open.
  useEffect(() => actions.osNotifyStatus?.(), []);
  const known = store.osShortcut.value;
  const s = known?.shortcut;
  return (
    <Popover anchor={anchor} align="end" role="dialog" label="Windows notifications" class="menu win-notify" trigger="customize" onClose={onClose}>
      <div class="menu-title">Windows notifications</div>
      {!s ? (
        <div class="wn-note">Asking Kaava’s background process…</div>
      ) : (
        <>
          <div class="wn-note">
            Windows shows Kaava’s notifications only once Kaava has a shortcut in your Start menu. Create makes this one file:
            <span class="wn-path" data-wn-path="">
              {s.path}
            </span>
          </div>
          <div class="wn-note">
            pointing at
            <span class="wn-path" data-wn-target="">
              {s.target}
            </span>
          </div>
          <div class="wn-note">
            with the app id
            <span class="wn-path" data-wn-id="">
              {s.app_id}
            </span>
          </div>
          <div class="wn-note">Nothing else is changed: no registry entry. Clicks on a notification that has moved to the notification centre won’t open the card (that needs a registry entry, which Kaava doesn’t write).</div>
          <div class="wn-row">
            <span class="hint" data-wn-status="">
              {s.ours ? 'The shortcut is there.' : s.exists ? 'A file of that name is there that Kaava didn’t make: left as it is.' : 'No shortcut yet: Windows won’t show Kaava’s notifications until it is made.'}
            </span>
          </div>
          {known.message && (
            <div class="wn-note wn-alert" role="alert" data-wn-message="">
              {known.message}
            </div>
          )}
          <div class="wn-row">
            {!s.ours && (
              <button type="button" class="btn" data-wn-create="" disabled={s.exists} onClick={() => actions.osNotifyShortcut?.(true)}>
                Create
              </button>
            )}
            {s.ours && (
              <button type="button" class="btn btn-quiet" data-wn-remove="" onClick={() => actions.osNotifyShortcut?.(false)}>
                Remove shortcut
              </button>
            )}
          </div>
        </>
      )}
    </Popover>
  );
}
