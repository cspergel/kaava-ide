// The timeline strip and its frame popover (the review cards plan, Task 8, §2.2), a chunk of its own
// (`Timeline`), loaded by an open review card only while the supervisor offers FEATURE_TIMELINE.
//
// - **The strip**: one track of glyphs on real time across the session (● a prompt, ✓ a turn end,
//   ◎ a Needs you, ◇ a commit, ■ the exit, · a git point (a status change), | a working frame), at most SLOTS of them
//   (a slot shows its most telling event), so it never grows with the session. It is a slider:
//   ←/→ step one event, Home/End go to the ends, a drag picks the event nearest the pointer.
// - **The popover** beside the rail (Peek's size and dark island, placed by `peekPlace`, never over
//   the shown terminal while it needs you: then it is not shown): the frame nearest at or before
//   the cursor, drawn by Peek's renderer (`ScreenView`); the git point nearest at or before it.
//   Esc closes it (a second Esc collapses the card).
// - **Cost**: mounted, it sends `timeline_open` once, then one `timeline_at` per cursor move at
//   most one in flight (AtQueue), nothing while still. A live event redraws the strip once. No
//   timer, no animation. Unmounted (the card collapsed), it sends `timeline_close` and holds
//   nothing.
import { render, type JSX } from 'preact';
import type { ITheme } from '@xterm/xterm';
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { PEEK_H, PEEK_W, peekPlace } from '../peek';
import type { SessionFacts } from '../state/store';
import { AtQueue, Events, GLYPH, WORD, fileLine, gitLine, indexAtX, isFrameKind, parseAt, parseEvent, slots, stepped, type FrameAt, type GitAt, type TEvent } from '../state/timeline';
import { timelineLink, timelineMsg, type TimelineServerMsg } from '../timeline';
import { adoptCss } from './adopt-css';
import { clockTime } from './names';
import { ScreenView } from './Peek';
import { paletteOf, type ScreenPalette } from './PeekScreen';
import { rectOf } from './Popover';
import css from './timeline.css?inline';

// A lazy chunk: its CSS as text, added once (./adopt-css.ts; a plain CSS import is dropped from the build).
adoptCss('timeline', css);

/** The most glyphs the strip draws. */
export const SLOTS = 40;
/** The popover's screen box: Peek's, under a two-line head and a git line. */
const SCREEN = { width: PEEK_W - 2, height: PEEK_H - 96 };
/** Files the popover lists of a git point. */
const FILES_SHOWN = 3;

/** Renders of the strip (tests: a live event redraws it once). */
export const timelineCounters = { strip: 0 };

let last: [ITheme, ScreenPalette] | null = null;
function paletteFor(theme: ITheme): ScreenPalette {
  if (last?.[0] !== theme) last = [theme, paletteOf(theme)];
  return last[1];
}

interface Model {
  ev: Events;
  q: AtQueue;
  loaded: boolean;
  earlier: number;
}

export function TimelineStrip({ facts }: { facts: SessionFacts }): JSX.Element {
  timelineCounters.strip++;
  const model = useRef<Model | null>(null);
  model.current ??= { ev: new Events(), q: new AtQueue((f, g) => timelineLink.send(timelineMsg.at(facts.id, f, g))), loaded: false, earlier: 0 };
  const m = model.current;
  const [, redraw] = useState(0);
  const [cursor, setCursor] = useState<number | null>(null);
  const strip = useRef<HTMLDivElement>(null);
  const layer = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const sink = (msg: TimelineServerMsg): void => {
      if (msg.session_id !== facts.id) return;
      if (msg.type === 'timeline') {
        for (const e of msg.events) {
          const p = parseEvent(e);
          if (p) m.ev.add(p);
        }
        m.loaded = true;
        m.earlier = typeof msg.earlier === 'number' ? msg.earlier : 0;
      } else if (msg.type === 'timeline_event') {
        const p = parseEvent(msg.event);
        if (!p || !m.ev.add(p)) return;
      } else {
        m.q.answered(parseAt(msg));
      }
      redraw((n) => n + 1);
    };
    timelineLink.sink = sink;
    timelineLink.send(timelineMsg.open(facts.id));
    return () => {
      if (timelineLink.sink === sink) timelineLink.sink = null;
      timelineLink.send(timelineMsg.close(facts.id));
      if (layer.current) {
        render(null, layer.current);
        layer.current.remove();
        layer.current = null;
      }
    };
  }, [facts.id]);

  const list = m.ev.list;
  const move = (i: number | null): void => {
    if (i === cursor || i === null || i < 0) return;
    setCursor(i);
    m.q.want(m.ev.before(i, true)?.ref, m.ev.before(i, false)?.ref);
  };
  const onKey = (e: KeyboardEvent): void => {
    if (e.key === 'Escape' && cursor !== null) {
      e.preventDefault();
      e.stopPropagation(); // the popover first; a second Esc collapses the card
      setCursor(null);
      return;
    }
    const to = stepped(e.key, cursor, list.length);
    if (to === null) return;
    e.preventDefault();
    move(to);
  };
  const xOf = (e: PointerEvent): number => {
    const r = strip.current!.getBoundingClientRect();
    return r.width > 0 ? (e.clientX - r.left) / r.width : 0;
  };

  // The popover, in a layer of its own over the window (the rail contains its paint).
  useLayoutEffect(() => {
    const here = cursor === null ? undefined : list[cursor];
    const card = strip.current?.closest('.review') ?? strip.current;
    const at = here && card ? peekPlace(rectOf(card), 'card', { width: innerWidth, height: innerHeight }, timelineLink.avoid()) : null;
    if (!here || !at) {
      if (layer.current) render(null, layer.current);
      return;
    }
    if (!layer.current) {
      layer.current = document.createElement('div');
      layer.current.className = 'tl-layer';
      document.body.append(layer.current);
    }
    const f = m.ev.before(cursor!, true), g = m.ev.before(cursor!, false);
    render(<Popover facts={facts} here={here} at={at} frame={f && m.q.frames.get(f.ref)} git={g && m.q.gits.get(g.ref)} hasFrame={f !== undefined} hasGit={g !== undefined} />, layer.current);
  });

  const here = cursor === null ? undefined : list[cursor];
  const first = list[0], end = list[list.length - 1];
  return (
    <div class="rv-sec tl" data-sec="timeline" tabIndex={-1}>
      <h4>
        Timeline
        {first && <span class="rv-sum">{first === end ? clockTime(first.at) : `${clockTime(first.at)} – ${clockTime(end.at)}`}</span>}
      </h4>
      {!m.loaded && list.length === 0 ? (
        <p class="note">Reading the timeline…</p>
      ) : list.length === 0 ? (
        <p class="note" title="Frames are kept for agent tabs whose screen is saved, 7 days">No timeline kept for this session yet</p>
      ) : (
        <div
          ref={strip}
          class="tl-strip"
          role="slider"
          tabIndex={0}
          aria-label="Timeline"
          aria-valuemin={0}
          aria-valuemax={list.length - 1}
          aria-valuenow={cursor ?? undefined}
          aria-valuetext={here ? `${WORD[here.kind]} ${clockTime(here.at)}` : 'Nothing chosen'}
          onKeyDown={onKey}
          onBlur={() => setCursor(null)}
          onPointerDown={(e) => {
            strip.current?.setPointerCapture?.(e.pointerId);
            move(indexAtX(m.ev, xOf(e)));
          }}
          onPointerMove={(e) => {
            if (e.buttons & 1) move(indexAtX(m.ev, xOf(e)));
          }}
        >
          {slots(list, SLOTS).map((s, i) => (
            <span key={i} class={`tl-g ${s.kind}`} style={{ left: `${(s.x * 100).toFixed(2)}%` }} title={s.n > 1 ? `${WORD[s.kind]} and ${s.n - 1} more` : WORD[s.kind]}>
              {GLYPH[s.kind]}
            </span>
          ))}
          {here && <span class="tl-cursor" style={{ left: `${(position(list, cursor!) * 100).toFixed(2)}%` }} />}
        </div>
      )}
      {m.earlier > 0 && <p class="rv-line">{m.earlier} earlier not shown</p>}
    </div>
  );
}

/** Where event `i` sits along the strip, 0 to 1. */
function position(list: readonly TEvent[], i: number): number {
  const from = list[0].at, span = list[list.length - 1].at - from;
  return span > 0 ? (list[i].at - from) / span : 0;
}

interface PopProps {
  facts: SessionFacts;
  here: TEvent;
  at: { left: number; top: number };
  /** undefined: asked for, not here yet; null: gone (expired, cleared, unreadable). */
  frame: FrameAt | null | undefined;
  git: GitAt | null | undefined;
  hasFrame: boolean;
  hasGit: boolean;
}

function Popover({ facts, here, at, frame, git, hasFrame, hasGit }: PopProps): JSX.Element {
  const files = git?.point.files ?? [];
  return (
    <div class="peek pk-pop tl-pop k-dark" role="dialog" aria-label={`Timeline of ${facts.title}`} data-timeline={facts.id} style={{ left: `${at.left}px`, top: `${at.top}px`, width: `${PEEK_W}px`, height: `${PEEK_H}px` }}>
      <div class="pk-head">
        <b class="title">{WORD[here.kind]}</b>
        <span class="word">{clockTime(here.at)}</span>
        {frame && !isFrameKind(here.kind) && <span class="spy">screen at {clockTime(frame.at)}</span>}
      </div>
      {!hasFrame ? (
        <p class="note tl-none">No screen kept before this point</p>
      ) : frame === null ? (
        <p class="note tl-none">This screen is no longer kept (expired, cleared, or unreadable)</p>
      ) : (
        <ScreenView screen={frame?.screen} palette={paletteFor(timelineLink.theme())} box={SCREEN} label={`${facts.title} at ${clockTime(frame?.at ?? here.at)}`} />
      )}
      <div class="tl-git">
        {!hasGit ? (
          <p class="note">No git point before this point</p>
        ) : git === undefined ? (
          <p class="note">Reading…</p>
        ) : git === null ? (
          <p class="note">This git point is no longer kept</p>
        ) : (
          <>
            <p class="tl-line" title={`Read at ${clockTime(git.at)}`}>{gitLine(git.point)}</p>
            {files.slice(0, FILES_SHOWN).map((f) => (
              <p key={f.path} class="tl-file">
                {fileLine(f)}
              </p>
            ))}
            {files.length + (git.point.more ?? 0) > FILES_SHOWN && <p class="tl-file note">+{files.length + (git.point.more ?? 0) - FILES_SHOWN} more</p>}
          </>
        )}
      </div>
    </div>
  );
}
