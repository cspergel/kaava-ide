// Customize → Phone (the phone companion plan, "Decided 2026-11-27: start from phone"): the one
// switch "Allow starting sessions from my phone", off by default, and what it allows, said plainly.
// A lazy chunk, loaded the first time it opens. The phone's bridge can't change it (the supervisor
// refuses `set_setting` from its role); only this window does.
import type { JSX } from 'preact';
import { Popover, type CloseReason } from './Popover';
import type { Actions, Rect, Store } from '../state/store';
import { PHONE_START_SETTING, phoneStartLink } from '../phoneStart';

/** Turns the setting on or off (sent to the supervisor, which tells a connected phone at once). */
export function setAllowed(on: boolean): void {
  phoneStartLink.allowed.value = on;
  phoneStartLink.send?.(PHONE_START_SETTING, on ? 'on' : 'off');
}

export function Phone({ anchor, onClose }: { store: Store; actions: Actions; anchor: Rect; onClose: (r: CloseReason) => void }): JSX.Element {
  const on = phoneStartLink.allowed.value;
  return (
    <Popover anchor={anchor} align="end" role="dialog" label="Phone" class="menu" trigger="customize" onClose={onClose}>
      <div class="menu-title">Phone</div>
      <button type="button" role="menuitemcheckbox" class="menu-row" aria-checked={on} data-phone-start="" onClick={() => setAllowed(!on)}>
        <span class="lbl">Allow starting sessions from my phone</span>
        <span class="hint">{on ? 'On' : 'Off'}</span>
        <span class="mark">{on ? '✓' : ''}</span>
      </button>
      <div class="menu-note" data-phone-start-note="">
        Off unless you turn it on. Then a paired phone can do two things, each confirmed on the phone: start <code>claude</code> in one of your
        projects (or <code>claude --worktree</code> with a name Kaava picks), and resume an ended Claude session with <code>claude --resume</code>.
        The phone sends no folder, command or argument. At most 3 starts per phone every 10 minutes; each is recorded, and its tab says
        “Started from phone”. The PC must be awake; this window needn’t be open.
      </div>
    </Popover>
  );
}
