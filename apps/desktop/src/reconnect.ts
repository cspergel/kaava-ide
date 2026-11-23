// When to reconnect to the supervisor, and what the status line says. Pure: main.ts carries out
// each step.
//
// An endpoint comes `via` one of two Tauri commands: `launch` (ensure_supervisor: find the live
// supervisor or start one) or `find` (find_supervisor: the live one or none, never starting one).
//
// An endpoint can go stale between the command and the WebSocket handshake: a supervisor that has
// since stopped, another process on its old port, or a file the supervisor is about to restore. So
// a close, or an `error` (such as "unauthorized"), before `welcome` means "ask again" (`retry`, by
// the same command), after a wait that outlasts the supervisor's 2 s endpoint-file check.
//
// A close after `welcome` is a dropped connection (the server closes one on a message over
// 32 MiB, say). The sessions may well be alive, so the client looks for the supervisor again
// (`find`): if the same one is there (same token), it reconnects and reattaches every tab; if it is
// gone, or another one serves now, its sessions ended with it (`ended`), and the next new tab
// starts a supervisor again. `find` never starts one: a supervisor that was stopped on purpose
// (`kaava-supervisor stop`, or a rebuild of its exe) stays stopped.
//
// Input while the connection is down is dropped, not buffered: the status line says so, and the
// panes are dimmed. Replaying keystrokes typed blind into a session (an Enter, a Ctrl+C) seconds
// later would be worse than losing them.

/** Connection attempts in a row without a welcome before giving up. */
export const MAX_ATTEMPTS = 3;
export const RETRY_DELAY_MS = 2500;
/** After a drop: long enough for a supervisor that is exiting to have closed its port. */
export const REFIND_DELAY_MS = 250;

export type Via = 'launch' | 'find';

export type Step =
  | { do: 'retry'; via: Via; afterMs: number; status: string }
  | { do: 'give-up'; status: string }
  | { do: 'show'; status: string }
  /** The connection dropped after a welcome: after `afterMs`, look for the supervisor again. */
  | { do: 'find'; afterMs: number; status: string }
  /** `find` found the supervisor that served us: open a socket to it. */
  | { do: 'connect' }
  /** The supervisor that served us is gone, and its sessions with it. */
  | { do: 'ended'; status: string }
  /** The current socket was already acted on (a stale endpoint), so its close changes nothing. */
  | { do: 'ignore' };

export const ENDED_STATUS = 'The supervisor has stopped, and its sessions with it. + Claude or + Shell starts a new one.';

export class ConnectionPolicy {
  /** Attempts since the last welcome. */
  private attempts = 0;
  private welcomed = false;
  /** The current attempt was already found stale (retried or given up on). */
  private settled = false;
  private lastError: string | null = null;
  private via: Via = 'launch';
  /** The token of the supervisor that last welcomed us: it names that supervisor's run. */
  private token: string | null = null;
  /** Whether a welcome would be a reconnect (the tabs are that supervisor's). */
  private reconnecting = false;

  /** A new attempt starts (`via`'s command, then a socket). Returns the status to show. */
  connecting(via: Via): string {
    this.attempts += 1;
    this.welcomed = false;
    this.settled = false;
    this.lastError = null;
    this.via = via;
    if (via === 'launch') this.reconnecting = false;
    return via === 'find' ? 'Reconnecting to the supervisor…' : 'Starting supervisor…';
  }

  /** ensure_supervisor failed; it already waited for the supervisor, so there is no retry. */
  launchFailed(err: string): Step {
    return { do: 'give-up', status: `Supervisor failed to start: ${err}` };
  }

  /** What find_supervisor returned: the live supervisor's token, or null for none. */
  found(token: string | null): Step {
    if (token !== null && token === this.token) return { do: 'connect' };
    this.reconnecting = false;
    this.token = null;
    return { do: 'ended', status: ENDED_STATUS };
  }

  welcome(version: string, token: string): Step {
    this.attempts = 0;
    this.welcomed = true;
    this.token = token;
    const again = this.reconnecting;
    this.reconnecting = false;
    return { do: 'show', status: `${again ? 'Reconnected' : 'Connected'} · supervisor ${version}` };
  }

  /** An `error` message from the server. */
  error(message: string): Step {
    if (!this.welcomed) return this.stale(message);
    this.lastError = message;
    return { do: 'show', status: `Error: ${message}` };
  }

  /** The socket closed. */
  closed(): Step {
    if (!this.welcomed) return this.stale(null);
    this.welcomed = false;
    this.settled = true; // a second close of this socket changes nothing
    this.reconnecting = true;
    const why = this.lastError === null ? '' : ` (${this.lastError})`;
    return { do: 'find', afterMs: REFIND_DELAY_MS, status: `Disconnected from the supervisor${why}; reconnecting… Typing is not sent until it is back.` };
  }

  private stale(reason: string | null): Step {
    if (this.settled) return { do: 'ignore' };
    this.settled = true;
    const why = reason === null ? '' : ` (${reason})`;
    if (this.attempts >= MAX_ATTEMPTS) {
      this.reconnecting = false;
      return { do: 'give-up', status: `Could not connect to the supervisor${why}; restart Kaava to retry.` };
    }
    return { do: 'retry', via: this.via, afterMs: RETRY_DELAY_MS, status: `Supervisor endpoint was stale${why}; reconnecting…` };
  }
}
