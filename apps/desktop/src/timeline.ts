// The timeline on the wire (FEATURE_TIMELINE; crates/kaava-ipc/src/timeline.rs; the review cards
// plan, §2.2 and §4), the main bundle's part, in a block of its own so the other lanes' protocol
// additions don't collide. Everything else of the timeline (the strip, the popover, the checks of
// what comes back) is the `Timeline` chunk's (ui/Timeline.tsx, state/timeline.ts), loaded by an
// open review card.
//
// - `timeline_open` → `timeline` (the session's frames and git points, oldest first), then a
//   `timeline_event` for each one stored while it stays open; `timeline_close` stops them.
// - `timeline_at` → `timeline_at`: the frame (Peek's screen) and the git point asked for.
//
// With no card open nothing of it runs: main.ts hands a message to the chunk's sink only while a
// timeline is shown, and drops it otherwise.
import type { SessionId } from './protocol';

/** In `welcome.features`: the supervisor understands the timeline messages. */
export const FEATURE_TIMELINE = 'timeline';

export type TimelineServerMsg =
  /** `events` (and the rest) are checked by the chunk (state/timeline.ts), not here. */
  | { type: 'timeline'; session_id: SessionId; events: unknown[]; earlier?: number }
  | { type: 'timeline_event'; session_id: SessionId; event: Record<string, unknown> }
  | { type: 'timeline_at'; session_id: SessionId; frame?: Record<string, unknown>; git?: Record<string, unknown> };

export type TimelineClientMsg =
  | { type: 'timeline_open'; session_id: SessionId }
  | { type: 'timeline_at'; session_id: SessionId; frame?: number; git?: number }
  | { type: 'timeline_close'; session_id: SessionId }
  | { type: 'timeline_keeps'; path: string }
  | { type: 'set_timeline_keeps'; path: string; agents: boolean; shells: boolean };

/**
 * Customize's line (`timeline_keeps`, `set_timeline_keeps`; RV10): folder `path`'s switches and
 * what every timeline takes. The envelope only here; ui/TimelineKeeps.tsx (its chunk) checks the rest.
 */
export type TimelineKeepsMsg = { type: 'timeline_keeps'; path: string; agents: unknown; shells: unknown; bytes: unknown; days: unknown };

/** The Customize chunk's sink while its line is shown (main.ts hands it `timeline_keeps`). */
export const keepsLink: { sink: ((m: TimelineKeepsMsg) => void) | null } = { sink: null };

export const timelineMsg = {
  open: (session_id: SessionId): TimelineClientMsg => ({ type: 'timeline_open', session_id }),
  at: (session_id: SessionId, frame?: number, git?: number): TimelineClientMsg => ({ type: 'timeline_at', session_id, ...(frame === undefined ? {} : { frame }), ...(git === undefined ? {} : { git }) }),
  close: (session_id: SessionId): TimelineClientMsg => ({ type: 'timeline_close', session_id }),
};

/**
 * What the chunk needs of main.ts: whether this connection's supervisor offers the timeline, how to
 * send, the terminals' theme (the frame is drawn in its colours) and the shown terminal's box while
 * it needs you (the popover never covers it). `sink` is the chunk's while a timeline is shown.
 */
export const timelineLink: {
  on: boolean;
  send: (m: TimelineClientMsg) => void;
  sink: ((m: TimelineServerMsg) => void) | null;
  theme: () => import('@xterm/xterm').ITheme;
  avoid: () => { left: number; top: number; right: number; bottom: number } | null;
} = { on: false, send: () => {}, sink: null, theme: () => ({}), avoid: () => null };

/** The envelope of a timeline message (protocol.ts): its session, and its body's shape only. */
export function timelineEnvelope(m: Record<string, unknown>): boolean {
  if (m.type === 'timeline_keeps') return typeof m.path === 'string';
  const id = Number.isInteger(m.session_id) && (m.session_id as number) >= 0 && (m.session_id as number) <= 0xffff_ffff;
  const obj = (v: unknown): boolean => typeof v === 'object' && v !== null && !Array.isArray(v);
  if (!id) return false;
  if (m.type === 'timeline') return Array.isArray(m.events);
  if (m.type === 'timeline_event') return obj(m.event);
  return (m.frame === undefined || obj(m.frame)) && (m.git === undefined || obj(m.git));
}
