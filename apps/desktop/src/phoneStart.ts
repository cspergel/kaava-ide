// Start from phone's link (the phone companion plan, "Decided 2026-11-27: start from phone"): all the
// main bundle keeps of it. Customize → Phone is its own lazy chunk (ui/Phone.tsx), which shows and
// sends the one setting; the starts themselves are the supervisor's (crates/kaava-supervisor/src/phone_start.rs).
import { signal, type Signal } from '@preact/signals';

/** In `welcome.features`: the supervisor takes starts from the phone while the setting is on. */
export const FEATURE_PHONE_START = 'phone_start';
/** "Allow starting sessions from my phone": `on` or `off` (absent: off). The desktop's alone. */
export const PHONE_START_SETTING = 'phone_start';

export const phoneStartLink: {
  /** The supervisor lists FEATURE_PHONE_START (set at each welcome). */
  on: boolean;
  /** The setting, as the last `state` said (and as this window last set it). */
  allowed: Signal<boolean>;
  /** Sends a `set_setting` (set by main.ts). */
  send: ((key: string, value: string) => void) | null;
} = { on: false, allowed: signal(false), send: null };
