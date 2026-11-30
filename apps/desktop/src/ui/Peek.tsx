// Peek and the preview grid (the Spy plan, Task 6; DESIGN §6), loaded on first use (a chunk of
// their own, with peek.css and the renderer, PeekScreen.ts). Both draw the supervisor's picture of
// a session's screen (peek.ts), never a terminal of their own.
//
// - **Peek** (420 x 264): the terminal's chip, name, state word and Spy line; its screen, an
//   11.5 px mono dark island in the terminal palette's colours, its last rows when it is taller;
//   **Open** (Enter on the tab or card it came from) and "Live, 4 fps max". It takes no focus: the
//   terminal keeps the keyboard. Placed by `peekPlace`: never over the shown terminal while that
//   needs you (beside it, or not at all).
// - **The preview grid**: up to 3 tiles of the project's other live terminals, Needs you first, at
//   2 fps each, all drawn on one beat (`onBeat`: one page frame for the tiles, not one each); a
//   tile out of view (the row scrolled, the window too narrow) asks for nothing; so does every
//   tile while the window is minimized (PeekHub.setHidden). A tile's click opens its Peek above it.
import type { JSX } from 'preact';
import type { ReadonlySignal } from '@preact/signals';
import type { ITheme } from '@xterm/xterm';
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { PEEK_FPS, PEEK_H, PEEK_W, TILE_FPS, peekPlace, type PeekScreen, type PeekUi } from '../peek';
import { leadLine } from '../spy';
import type { Actions, Rect, SessionFacts, Store } from '../state/store';
import { Chip } from './Chip';
import { drawScreen, fitScale, paletteOf, screenRows, type ScreenPalette } from './PeekScreen';
import { rectOf } from './Popover';
import { adoptCss } from './adopt-css';
import css from './peek.css?inline';

// A lazy chunk: its CSS as text, added once (./adopt-css.ts; a plain CSS import is dropped from the build).
adoptCss('peek', css);

/** The mini screen's font size (DESIGN §12a: a picture, not UI text). */
export const SCREEN_PX = 11.5;

export interface PeekProps {
  store: Store;
  actions: Actions;
  ui: PeekUi;
  /** The terminals' theme now (Customize's Terminal colours). */
  theme: () => ITheme;
  /** The shown terminal's box while it needs you (a Peek never covers it), else null. */
  avoid: () => Rect | null;
}

let last: [ITheme, ScreenPalette] | null = null;
/** The palette of `theme`, made once per theme. */
function paletteFor(theme: ITheme): ScreenPalette {
  if (last?.[0] !== theme) last = [theme, paletteOf(theme)];
  return last[1];
}

/** A screen drawn into a box of `box`: scaled to fit (never up), its bottom rows kept. */
export function ScreenView({ screen, palette, box, label }: { screen: PeekScreen | undefined; palette: ScreenPalette; box: { width: number; height: number }; label: string }): JSX.Element {
  const ref = useRef<HTMLDivElement>(null);
  const fit = useRef('');
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !screen) return;
    drawScreen(el, screen, palette);
    // Its fit, written only when it changes: a frame with nothing new writes nothing (A8).
    const scale = String(fitScale(screen.cols, screen.rows, box, SCREEN_PX));
    if (fit.current !== scale) el.style.scale = fit.current = scale;
  }, [screen, palette, box.width, box.height]);
  return (
    <div class="pk-box" style={{ width: `${box.width}px`, height: `${box.height}px` }} role="img" aria-label={screen ? `${label}: ${screenRows(screen).map((r) => r.trimEnd()).filter(Boolean).slice(-3).join(' / ')}` : `${label}: waiting for its screen`}>
      <div ref={ref} class="pk-screen" />
    </div>
  );
}

/** The header both a Peek and a tile have: chip, name, state word, and the Peek's Spy line. */
function Head({ store, facts, spy }: { store: Store; facts: SessionFacts; spy: boolean }): JSX.Element {
  const view = store.status.value.sessions.get(facts.id);
  const line = spy ? leadLine(store.spy.value.get(facts.id), view?.state === 'needsYou') : null;
  return (
    <div class="pk-head">
      <Chip n={facts.chip} />
      <b class="title">{facts.title}</b>
      <span class={`word${view?.state === 'needsYou' ? ' needs' : ''}`}>{view?.word ?? (facts.alive ? 'Starting' : 'Ended')}</span>
      {line && <span class="spy">{line}</span>}
    </div>
  );
}

const PEEK_SCREEN = { width: PEEK_W - 2, height: PEEK_H - 76 };

export function PeekPopover({ store, actions, ui, theme, avoid }: PeekProps): JSX.Element | null {
  const o = ui.open.value;
  const facts = o ? store.sessions.value.find((s) => s.id === o.session) : undefined;
  const at = o && facts ? peekPlace(o.anchor, o.from, { width: innerWidth, height: innerHeight }, avoid()) : null;
  const id = at && o ? o.session : null;
  // Asked for only while it is on screen.
  useEffect(() => (id === null ? undefined : ui.hub.want(id, PEEK_FPS)), [id]);
  if (!o || !facts || !at) return null;
  const screen = ui.hub.frameOf(o.session).value;
  const open = (): void => {
    ui.close();
    actions.activate(o.session);
  };
  return (
    <div class="peek pk-pop k-dark" role="dialog" aria-label={`Peek: ${facts.title}`} data-peek={o.session} style={{ left: `${at.left}px`, top: `${at.top}px`, width: `${PEEK_W}px`, height: `${PEEK_H}px` }}>
      <Head store={store} facts={facts} spy />
      <ScreenView screen={screen} palette={paletteFor(theme())} box={PEEK_SCREEN} label={facts.title} />
      <div class="pk-foot">
        <button type="button" class="btn btn-quiet" onClick={open}>
          Open <kbd>Enter</kbd>
        </button>
        <span class="note">{facts.alive ? 'Live, 4 fps max' : 'Ended'}</span>
      </div>
    </div>
  );
}

/** The grid's tiles: the current project's other live terminals, Needs you first, then by chip; 3 at most. */
export function gridSessions(store: Store): SessionFacts[] {
  const current = store.current.value;
  const onScreen = new Set<number>([store.shown.value ?? -1, ...(store.split.value?.panes.map((p) => p.session) ?? [])]);
  const needs = (s: SessionFacts): number => (store.status.value.sessions.get(s.id)?.state === 'needsYou' ? 0 : 1);
  return store.sessions.value
    .filter((s) => s.project === current && !s.orphan && s.alive && !onScreen.has(s.id))
    .sort((a, b) => needs(a) - needs(b) || a.chip - b.chip)
    .slice(0, 3);
}

const TILE_SCREEN = { width: 300, height: 186 };

/** The grid's beat: every tile's period (1 / TILE_FPS), on one clock. */
export const BEAT_MS = 1000 / TILE_FPS;
const waiting = new Set<() => void>();
let beat: ReturnType<typeof setTimeout> | null = null;

/**
 * Draws on the grid's next beat (A8): each tile's frames come at the tile's own phase, so drawn
 * as they come 3 tiles at 2 fps were 6 frames of the page a second; drawn on one beat, they are
 * one, at most TILE_FPS a second. A timer is armed only while a tile has a frame waiting (none
 * while the grid is quiet or closed). The returned call takes `draw` back.
 */
export function onBeat(draw: () => void): () => void {
  waiting.add(draw);
  beat ??= setTimeout(() => {
    beat = null;
    const draws = [...waiting];
    waiting.clear();
    for (const d of draws) d();
  }, BEAT_MS - (Date.now() % BEAT_MS));
  return () => {
    waiting.delete(draw);
    if (waiting.size === 0 && beat !== null) {
      clearTimeout(beat);
      beat = null;
    }
  };
}

/** Whether the beat's timer is armed (tests: only while a frame waits). */
export const beatArmed = (): boolean => beat !== null;

/**
 * A tile's screen: its session's latest frame, drawn on the grid's beat (`onBeat`); its first
 * frame, and its last going (the grid closed, the window minimized), at once.
 */
function useBeatFrame(frame: ReadonlySignal<PeekScreen | undefined>): PeekScreen | undefined {
  const [shown, setShown] = useState(() => frame.peek());
  useEffect(() => {
    let now = shown;
    let cancel: (() => void) | null = null;
    const show = (v: PeekScreen | undefined): void => {
      now = v;
      setShown(v);
    };
    const stop = frame.subscribe((v) => {
      if (v === now) return;
      if (v === undefined || now === undefined) {
        cancel?.();
        cancel = null;
        show(v);
      } else {
        cancel ??= onBeat(() => {
          cancel = null;
          show(frame.peek());
        });
      }
    });
    return () => {
      stop();
      cancel?.();
    };
  }, [frame]);
  return shown;
}

function Tile({ store, ui, facts, palette }: { store: Store; ui: PeekUi; facts: SessionFacts; palette: ScreenPalette }): JSX.Element {
  const ref = useRef<HTMLButtonElement>(null);
  // In view unless an observer says otherwise (none: always in view).
  const [inView, setInView] = useState(true);
  useEffect(() => {
    const el = ref.current;
    if (!el || typeof IntersectionObserver === 'undefined') return;
    const io = new IntersectionObserver((es) => setInView(es.some((e) => e.isIntersecting)), { root: el.parentElement, threshold: 0.01 });
    io.observe(el);
    return () => io.disconnect();
  }, []);
  useEffect(() => (inView ? ui.hub.want(facts.id, TILE_FPS) : undefined), [inView, facts.id]);
  const screen = useBeatFrame(ui.hub.frameOf(facts.id));
  return (
    <button ref={ref} type="button" class="peek pk-tile k-dark" data-opens="peek" data-tile={facts.id} aria-label={`Peek ${facts.title}`} onClick={(e) => ui.show(facts.id, rectOf(e.currentTarget), 'tile', false)}>
      <Head store={store} facts={facts} spy={false} />
      <ScreenView screen={inView ? screen : undefined} palette={palette} box={TILE_SCREEN} label={facts.title} />
    </button>
  );
}

export function PreviewGrid({ store, ui, theme }: PeekProps): JSX.Element | null {
  if (!ui.gridOn(store.current.value)) return null;
  const tiles = gridSessions(store);
  const p = paletteFor(theme());
  return (
    <section class="pk-grid" aria-label="Live previews">
      {tiles.length === 0 ? <p class="note">No other live session in this project to preview.</p> : tiles.map((s) => <Tile key={s.id} store={store} ui={ui} facts={s} palette={p} />)}
    </section>
  );
}
