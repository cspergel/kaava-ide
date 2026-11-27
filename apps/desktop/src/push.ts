// Push channels' link to the supervisor (the phone companion plan, Part 1): all the main bundle
// keeps of them. Customize → Phone and push is its own lazy chunk (ui/Push.tsx); until it loads no
// push message is sent or read, and the channels themselves live in the supervisor.
import type { ProfileMsg } from './profiles';

/** The supervisor lists FEATURE_PUSH ('push'), set at each welcome; the chunk's send and reader. */
export const pushLink: { on: boolean; send: ((m: ProfileMsg) => void) | null; take: ((raw: string) => boolean) | null } = { on: false, send: null, take: null };
