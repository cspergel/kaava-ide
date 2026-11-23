// One tab's view of one supervisor session: which output to show, when to start over, and which
// terminal replies to send. Pure (no DOM): main.ts connects it to an xterm.js Terminal and the
// socket. The protocol rules it follows are listed in protocol.ts.
import type { SessionInfo } from './protocol';

/**
 * What `TermSink.reset` writes: RIS (`ESC c`), a full reset that xterm.js applies in order with
 * the output already queued, then DECTCEM `ESC [ ? 25 h`, since xterm.js 6's RIS leaves a hidden
 * cursor hidden. The frame after it rebuilds the rest. From a supervisor that lists
 * FEATURE_SNAPSHOT that is a snapshot of the session's terminal (screen, history, the modes an
 * app set once at startup such as bracketed paste `?2004h`, a hidden cursor `?25l` or focus
 * reports `?1004h`, the cursor and the title), whatever has scrolled out of the supervisor's raw
 * output ring. From an older supervisor (or for a session whose snapshot failed) it is the raw
 * scrollback, which holds a mode only while it still holds the sequence that set it.
 */
export const FULL_RESET = '\x1bc\x1b[?25h';

/** The parts of an xterm.js `Terminal` a session writes to. */
export interface TermSink {
  /** Start over: a full reset, ordered after everything already written. */
  reset(): void;
  /** Queue output; `done` runs once xterm.js has parsed it (its `write` callback). */
  write(data: Uint8Array | string, done?: () => void): void;
  /** Resize the terminal now (xterm.js reflows what it holds). */
  resize(cols: number, rows: number): void;
}

/** The size a snapshot was taken at (`attached.cols` / `rows`). */
export interface Size {
  cols: number;
  rows: number;
}

export class SessionView {
  info: SessionInfo;
  /** Whether the server streams this session's output to us (between `attached` and detach). */
  private attached = false;
  /**
   * What this connection asked for: its live output (`attach` or `resume` sent), or `pause` sent
   * (a hidden tab: output while its session is light; else only `activity` and `exited`). `none`
   * until then and once the connection is gone. Only `pause()` and `stream()` change it (and a detach): an `attached` may
   * be the late reply to a `resume` sent before a later `pause`, a resync queued before the pause,
   * or the supervisor catching a hidden tab up by itself, and never says what was asked for.
   */
  private wanted: 'none' | 'live' | 'paused' = 'none';
  /** The next output frame is the replay of the session's scrollback. */
  private replayNext = false;
  /** That replay is a snapshot taken at this size. */
  private snapshotNext: Size | undefined;
  /** The terminal shows the session's exit (since its last reset). */
  private exitShown = false;
  /** Replays xterm.js has started parsing and not yet finished. */
  private replaying = 0;
  /** Whether the session is in win32-input-mode (ConPTY's `ESC[?9001h`). Survives resets. */
  win32 = true;
  /**
   * The app's kitty keyboard flags (0: the protocol is off), as the supervisor tracks them, as of
   * the output xterm.js has parsed so far: changes are applied in order with the output, from
   * xterm.js's write callbacks. Kept across `term.reset()` and set afresh by every `attached`.
   */
  kittyFlags = 0;

  /** @param sendInput sends input to the session (an `input` message). */
  constructor(info: SessionInfo, private readonly term: TermSink, private readonly sendInput: (data: string) => void) {
    this.info = info;
  }

  get isAttached(): boolean {
    return this.attached;
  }

  get isReplaying(): boolean {
    return this.replaying > 0;
  }

  /** `pause` was sent: the tab is hidden and its live output stops. */
  get isPaused(): boolean {
    return this.wanted === 'paused';
  }

  /** `attach` or `resume` was sent (or `attached` came): its live output is (about to be) sent. */
  get isStreaming(): boolean {
    return this.wanted === 'live';
  }

  /**
   * We sent `pause` (FEATURE_PAUSE): the tab is hidden. Whatever output still comes (all of it
   * while the session is light, what was on its way when the supervisor held it, and what follows
   * a catch-up it sends by itself) is written and its queries answered: the supervisor counts it
   * as this client's. While the tab is held, the supervisor sends only `activity` and `exited`.
   */
  pause(): void {
    this.wanted = 'paused';
    this.onCaughtUp = undefined; // a switch to it is over: nothing to time
  }

  /** We sent `attach` or `resume`: an `attached` follows. */
  stream(): void {
    this.wanted = 'live';
  }

  /**
   * `attached`: the reply to our attach, or an unsolicited resync. Either way the terminal starts
   * over and the next output frame is the whole scrollback (a header-only frame when it is
   * empty: the server always sends one). Every replay is old output whose queries were answered
   * when it was new (by the supervisor, if no client received it), so none is answered again.
   * `kittyFlags`: the flags as of the end of that replay. `catchUp` (after a `resume`): the
   * terminal is kept and the next frame is only the output it missed, appended (and guarded like a
   * replay: its queries were answered while the tab was paused). `size` (FEATURE_SNAPSHOT, never
   * with a catch-up): the frame is a snapshot taken at that size. The terminal is resized to it
   * after the reset and before the frame (in order with the writes, from a write callback), so it
   * is drawn as it was taken; once it is parsed, `onSnapshotDrawn` says so, and main.ts fits.
   */
  onAttached(info: SessionInfo, kittyFlags = 0, catchUp = false, size?: Size): void {
    this.info = info;
    this.attached = true;
    if (!catchUp) {
      this.term.reset();
      this.exitShown = false;
    }
    const snapshot = catchUp ? undefined : size;
    this.term.write('', () => {
      this.kittyFlags = kittyFlags;
      if (snapshot) this.term.resize(snapshot.cols, snapshot.rows);
    });
    this.replayNext = true;
    this.snapshotNext = snapshot;
  }

  /**
   * `kitty`: the flags changed at this point of the stream. Applied once xterm.js has parsed the
   * output before it, so a `CSI ? u` answered meanwhile gets the flags of its own point in the
   * stream. Returns false if it was dropped (not attached).
   */
  onKitty(flags: number): boolean {
    if (!this.attached) return false;
    this.term.write('', () => {
      this.kittyFlags = flags;
    });
    return true;
  }

  /**
   * The app asked for the kitty flags (`CSI ? u`, live output only: replyguard.ts swallows the
   * query in a replay). Answers `CSI ? flags u` through `onData`, so the reply goes out in order
   * with xterm.js's own replies (Claude Code sends `CSI ? u` then DA1, and takes kitty to be
   * supported only if this reply comes first). `supported`: the supervisor tracks the flags
   * (FEATURE_KITTY); an older one runs sessions under a console host that never passes the
   * protocol through, so the query is left unanswered, as that host leaves it. True if answered.
   */
  onKittyQuery(_params: readonly (number | number[])[], supported: boolean): boolean {
    // Windows Terminal answers every `CSI ? … u`, whatever its parameters (`VTID("?u")`).
    if (!supported) return false;
    return this.onData(`\x1b[?${this.kittyFlags}u`);
  }

  /** An output frame for this session. Returns false if it was dropped (not attached). */
  onOutput(data: Uint8Array): boolean {
    if (!this.attached) return false;
    if (!this.replayNext) {
      this.term.write(data);
      return true;
    }
    this.replayNext = false;
    const snapshot = this.snapshotNext;
    this.snapshotNext = undefined;
    // The replay counts from the moment xterm.js reaches it, not from when it arrives: output
    // xterm.js still has queued ahead of it (live output before a resync) is answered as usual.
    this.term.write('', () => {
      this.replaying += 1;
    });
    const bytes = data.length;
    this.term.write(data, () => {
      this.replaying -= 1;
      if (snapshot) this.onSnapshotDrawn?.(snapshot);
      this.onCaughtUp?.(bytes);
    });
    return true;
  }

  /**
   * Called once xterm.js has parsed a snapshot, drawn at the size it was taken at (`size`):
   * main.ts fits the terminal to its pane then (a hidden tab when it is shown).
   */
  onSnapshotDrawn?: (size: Size) => void;

  /** Called once xterm.js has parsed a replay or catch-up, with its length (main.ts times tab switches). */
  onCaughtUp?: (bytes: number) => void;

  /**
   * `exited`. Returns false if it was dropped (neither attached nor paused) or the terminal shows
   * the exit already (since its last reset: a replay of an ended session is followed by `exited`
   * again, and shows it again). It follows the replay; for a paused tab it comes on its own (the
   * replay comes with the next `resume`).
   */
  onExited(exitCode: number | null): boolean {
    if ((!this.attached && this.wanted !== 'paused') || this.exitShown) return false;
    this.exitShown = true;
    this.info = { ...this.info, alive: false, exit_code: exitCode };
    const code = exitCode === null ? '' : ` with code ${exitCode}`;
    this.term.write(`\r\n\x1b[2m[process exited${code}]\x1b[0m\r\n`);
    return true;
  }

  /**
   * The supervisor that ran this session is gone (it stopped, or was killed), so the session is
   * too, though no `exited` came for it. Shows that once, then takes no more output or input.
   */
  onEnded(): void {
    this.attached = false;
    this.wanted = 'none';
    this.replayNext = false;
    this.snapshotNext = undefined;
    if (!this.info.alive) return; // its `exited` was already shown
    this.info = { ...this.info, alive: false };
    this.term.write('\r\n\x1b[2m[session ended: the supervisor is gone]\x1b[0m\r\n');
  }

  /** We stopped receiving this session's output (we sent `detach`, or the connection closed). */
  onDetached(): void {
    this.attached = false;
    this.wanted = 'none';
    this.replayNext = false;
    this.snapshotNext = undefined;
  }

  /**
   * Data from the terminal (`Terminal.onData`): what the user typed, pasted or clicked, or
   * xterm.js answering a query in live output. All of it is sent: replies to queries in a replay
   * never get here (replyguard.ts swallows those queries in the parser). Returns false if it was
   * dropped: the session has exited (the server would answer "session N has exited"), or it is
   * not attached (the connection is down; see main.ts for how that is shown).
   */
  onData(data: string): boolean {
    if (!this.info.alive || !this.attached) return false;
    this.sendInput(data);
    return true;
  }

  /** `CSI ? Pm h` / `CSI ? Pm l` seen in this session's output (ConPTY sets and clears 9001). */
  onPrivateMode(params: readonly (number | number[])[], set: boolean): void {
    if (params.includes(9001)) this.win32 = set;
  }
}
