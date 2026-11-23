// One tab's view of one supervisor session: which output to show, when to start over, and which
// terminal replies to send. Pure (no DOM): main.ts connects it to an xterm.js Terminal and the
// socket. The protocol rules it follows are listed in protocol.ts.
import type { SessionInfo } from './protocol';

/** The parts of an xterm.js `Terminal` a session writes to. */
export interface TermSink {
  /** Start over: a full reset, ordered after everything already written. */
  reset(): void;
  /** Queue output; `done` runs once xterm.js has parsed it (its `write` callback). */
  write(data: Uint8Array | string, done?: () => void): void;
}

export class SessionView {
  info: SessionInfo;
  /** Whether the server streams this session's output to us (between `attached` and detach). */
  private attached = false;
  /** The next output frame is the replay of the session's scrollback. */
  private replayNext = false;
  /** Replays written to the terminal and not yet parsed by it. */
  private replaying = 0;
  /**
   * Whether the session's past output may already have been answered by a terminal. False only
   * until the first attachment of a session this client spawned: its replay is output no terminal
   * has seen, so queries in it (ConPTY's opening DA1, say) still need their answers.
   */
  private seenBefore: boolean;
  /** Whether the session is in win32-input-mode (ConPTY's `ESC[?9001h`). Survives resets. */
  win32 = true;

  /**
   * @param spawnedHere the session comes from this client's own `spawn` (not from `list`).
   * @param sendInput sends input to the session (an `input` message).
   */
  constructor(info: SessionInfo, private readonly term: TermSink, private readonly sendInput: (data: string) => void, spawnedHere: boolean) {
    this.info = info;
    this.seenBefore = !spawnedHere;
  }

  get isAttached(): boolean {
    return this.attached;
  }

  /**
   * `attached`: the reply to our attach, or an unsolicited resync. Either way the terminal starts
   * over and the next output frame is the whole scrollback (unless it is empty, when no replay
   * frame is sent and the next frame is live output).
   */
  onAttached(info: SessionInfo): void {
    this.info = info;
    this.attached = true;
    this.term.reset();
    this.replayNext = this.seenBefore;
    this.seenBefore = true;
  }

  /** An output frame for this session. Returns false if it was dropped (not attached). */
  onOutput(data: Uint8Array): boolean {
    if (!this.attached) return false;
    if (!this.replayNext) {
      this.term.write(data);
      return true;
    }
    this.replayNext = false;
    this.replaying += 1; // before writing: xterm.js may parse it, and call back, synchronously
    this.term.write(data, () => {
      this.replaying -= 1;
    });
    return true;
  }

  /** `exited`. Returns false if it was dropped (not attached). It follows the replay. */
  onExited(exitCode: number | null): boolean {
    if (!this.attached) return false;
    this.info = { ...this.info, alive: false, exit_code: exitCode };
    const code = exitCode === null ? '' : ` with code ${exitCode}`;
    this.term.write(`\r\n\x1b[2m[process exited${code}]\x1b[0m\r\n`);
    return true;
  }

  /** We stopped receiving this session's output (we sent `detach`, or the connection closed). */
  onDetached(): void {
    this.attached = false;
    this.replayNext = false;
  }

  /**
   * Data from the terminal (`Terminal.onData`). `fromUser` is true when it was produced by a user
   * action (a key, paste, mouse or focus event) rather than by parsing output. While a replay is
   * being parsed, everything else is a reply to a query in old output (DA, DSR, OSC 10/11): the
   * app asked it long ago, so it is dropped rather than typed into the live session.
   */
  onData(data: string, fromUser: boolean): boolean {
    if (!this.info.alive) return false; // an exited session takes no input ("session N has exited")
    if (this.replaying > 0 && !fromUser) return false;
    this.sendInput(data);
    return true;
  }

  /** `CSI ? Pm h` / `CSI ? Pm l` seen in this session's output (ConPTY sets and clears 9001). */
  onPrivateMode(params: readonly (number | number[])[], set: boolean): void {
    if (params.includes(9001)) this.win32 = set;
  }
}
