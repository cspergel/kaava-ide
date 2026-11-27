// The Build Map's timeline strip (the controller plan, M2.6; MC18; DESIGN §7d), in the Build Map's
// chunk: the plan's history on real time under the board. The session strip's way of folding its
// glyphs into slots (state/timeline.ts `slots`, `stepped`), with the Build Map's own kinds.
//
// - A slider: ←/→ step one event, Home/End go to the ends, a drag picks the event nearest the
//   pointer; Esc (or Live) returns to now. The board shows the version at or before the cursor.
// - **Cost:** drawn on the board's own renders (an event, a move of the cursor); no timer, no
//   animation; at most SLOTS_MAX glyphs, so it never grows with the history.
import type { JSX } from 'preact';
import { useRef } from 'preact/hooks';
import { nearestAt, P_GLYPH, P_RANK, SLOTS_MAX, type PEvent, type PKind } from '../state/planTimeline';
import { slots, stepped } from '../state/timeline';

const WORD: Record<PKind, string> = { version: 'Plan version', done: 'Task done', commit: 'Commit', check: 'Check', review: 'Review approved' };

/** Renders of the strip (tests: it renders only with the board). */
export const planTimelineCounters = { strip: 0 };

export interface StripProps {
  events: readonly PEvent[];
  /** The event chosen, or null: Live. */
  cursor: number | null;
  onMove: (i: number | null) => void;
  /** A line under the strip: what was left out, where the history comes from. */
  note?: string;
}

export function PlanTimeline({ events, cursor, onMove, note }: StripProps): JSX.Element {
  planTimelineCounters.strip++;
  const strip = useRef<HTMLDivElement>(null);
  const first = events[0], end = events[events.length - 1];
  const span = first && end ? end.at - first.at : 0;
  const pos = (at: number): number => (span > 0 ? (at - first.at) / span : 0);
  const atX = (e: PointerEvent): number => {
    const r = strip.current!.getBoundingClientRect();
    const x = r.width > 0 ? (e.clientX - r.left) / r.width : 0;
    return nearestAt(events, first.at + Math.max(0, Math.min(1, x)) * span);
  };
  const move = (i: number | null): void => {
    if (i !== cursor && (i === null || i >= 0)) onMove(i);
  };
  const here = cursor === null ? undefined : events[cursor];
  return (
    <div class="bm-tl">
      <h3>
        Timeline
        {cursor !== null && (
          <button type="button" class="btn btn-ghost" onClick={() => move(null)}>
            Live
          </button>
        )}
      </h3>
      {events.length === 0 ? (
        <p class="note">Nothing on the timeline yet</p>
      ) : (
        <div
          ref={strip}
          class="bm-tl-strip"
          role="slider"
          tabIndex={0}
          aria-label="Build timeline"
          aria-valuemin={0}
          aria-valuemax={events.length - 1}
          aria-valuenow={cursor ?? undefined}
          aria-valuetext={here ? here.label : 'Live'}
          onKeyDown={(e) => {
            if (e.key === 'Escape' && cursor !== null) {
              // Live first; a second Esc closes the board.
              e.preventDefault();
              e.stopPropagation();
              move(null);
              return;
            }
            const to = stepped(e.key, cursor, events.length);
            if (to === null) return;
            e.preventDefault();
            e.stopPropagation();
            move(to);
          }}
          onPointerDown={(e) => {
            strip.current?.setPointerCapture?.(e.pointerId);
            move(atX(e));
          }}
          onPointerMove={(e) => {
            if (e.buttons & 1) move(atX(e));
          }}
        >
          {slots(events, SLOTS_MAX, P_RANK).map((s, i) => (
            <span key={i} class={`bm-tl-g ${s.kind}`} style={{ left: `${(s.x * 100).toFixed(2)}%` }} title={s.n > 1 ? `${WORD[s.kind]} and ${s.n - 1} more` : WORD[s.kind]}>
              {P_GLYPH[s.kind]}
            </span>
          ))}
          {here && <span class="bm-tl-cursor" style={{ left: `${(pos(here.at) * 100).toFixed(2)}%` }} />}
        </div>
      )}
      {note && <p class="bm-sub">{note}</p>}
    </div>
  );
}
