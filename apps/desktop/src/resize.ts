// When a terminal's size reaches its PTY. xterm.js refits live while the window is dragged (cheap:
// a reflow of its own buffer), but each PTY resize makes ConPTY and the app (Claude) redraw the
// whole screen, so it is sent once the size has settled: a trailing debounce.

export const RESIZE_DEBOUNCE_MS = 75;
/** Before anything has been measured (no terminal is laid out yet). */
export const DEFAULT_SIZE = { cols: 120, rows: 32 } as const;

export interface Timers {
  set(fn: () => void, ms: number): number;
  clear(id: number): void;
}

const browserTimers: Timers = {
  set: (fn, ms) => window.setTimeout(fn, ms),
  clear: (id) => window.clearTimeout(id),
};

/** One session's PTY size. */
export class ResizeSender {
  private timer: number | null = null;
  /** The size last sent, so a drag that ends where it started sends nothing. */
  private sent: string | null = null;

  constructor(
    private readonly send: (cols: number, rows: number) => void,
    private readonly timers: Timers = browserTimers,
  ) {}

  /** The terminal now has this size (xterm.js `onResize`): send it once it stops changing. */
  request(cols: number, rows: number): void {
    this.cancel();
    this.timer = this.timers.set(() => {
      this.timer = null;
      if (this.sent === `${cols}x${rows}`) return;
      this.sendNow(cols, rows);
    }, RESIZE_DEBOUNCE_MS);
  }

  /** Sends this size now, whatever was sent before (after `attached`), dropping a pending one. */
  sendNow(cols: number, rows: number): void {
    this.cancel();
    this.sent = `${cols}x${rows}`;
    this.send(cols, rows);
  }

  /**
   * The PTY must be at this size before what is sent next (a `resume`, whose snapshot is taken at
   * the session's size): sent now, unless it is the size last sent or marked; a pending one is
   * dropped.
   */
  sync(cols: number, rows: number): void {
    if (this.sent === `${cols}x${rows}`) this.cancel();
    else this.sendNow(cols, rows);
  }

  /**
   * The PTY is at this size already (a snapshot was taken at it): nothing pending is sent, and a
   * later request for this size sends nothing.
   */
  markSent(cols: number, rows: number): void {
    this.cancel();
    this.sent = `${cols}x${rows}`;
  }

  /** Drops a pending resize. */
  cancel(): void {
    if (this.timer !== null) this.timers.clear(this.timer);
    this.timer = null;
  }
}

/**
 * The size to spawn a session at: the size its terminal will be fitted to (measured before the
 * tab exists, see main.ts), so the app's first frame is drawn at the right width, or
 * `DEFAULT_SIZE` when nothing could be measured.
 */
export function spawnSize(fitted: { cols: number; rows: number } | undefined): { cols: number; rows: number } {
  const ok = (n: number) => Number.isInteger(n) && n > 0;
  return fitted && ok(fitted.cols) && ok(fitted.rows) ? { cols: fitted.cols, rows: fitted.rows } : { ...DEFAULT_SIZE };
}
