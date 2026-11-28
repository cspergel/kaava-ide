// The phone's link (the phone companion plan, "Decided 2026-11-27: start from phone", and Task 6's
// pairing): all the main bundle keeps of it. Customize → Phone is its own lazy chunk (ui/Phone.tsx),
// which shows and sends the settings, pairs a phone and lists the paired ones; the starts and the
// devices themselves are the supervisor's (phone_start.rs, phone_pair.rs).
import { signal, type Signal } from '@preact/signals';

/** In `welcome.features`: the supervisor takes starts from the phone while the setting is on. */
export const FEATURE_PHONE_START = 'phone_start';
/** In `welcome.features`: the pairing messages (Task 6). */
export const FEATURE_PHONE_PAIR = 'phone_pair';
/** "Allow starting sessions from my phone": `on` or `off` (absent: off). The desktop's alone. */
export const PHONE_START_SETTING = 'phone_start';
/** Phone, the companion's switch (`kaava-bridge` runs only while it is on). */
export const PHONE_SETTING = 'phone';

export const phoneStartLink: {
  /** The supervisor lists FEATURE_PHONE_START (set at each welcome). */
  on: boolean;
  /** The supervisor lists FEATURE_PHONE_PAIR. */
  pairOn: boolean;
  /** The supervisor lists `phone_serve` (the Tailscale check, Task 7). */
  serveOn: boolean;
  /** The supervisor lists `phone_push` (Web Push and Send test, Task 10). */
  pushOn: boolean;
  /** The setting, as the last `state` said (and as this window last set it). */
  allowed: Signal<boolean>;
  /** Phone on (the `phone` setting), as the last `state` said. */
  phoneOn: Signal<boolean>;
  /** Sends a `set_setting` (set by main.ts). */
  send: ((key: string, value: string) => void) | null;
  /** Sends a pairing message (set by main.ts). */
  raw: ((m: Record<string, unknown> & { type: string }) => void) | null;
  /** The chunk's reader of the pairing messages (main.ts's parser doesn't know them). */
  take: ((raw: string) => boolean) | null;
} = { on: false, pairOn: false, serveOn: false, pushOn: false, allowed: signal(false), phoneOn: signal(false), send: null, raw: null, take: null };
