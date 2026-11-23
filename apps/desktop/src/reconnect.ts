// When to reconnect to the supervisor, and what the status line says. Pure: main.ts carries out
// each step (and `retry` means: drop this socket, wait, call ensure_supervisor again).
//
// An endpoint can go stale between ensure_supervisor and the WebSocket handshake: a supervisor
// that has since stopped, another process on its old port, or a file the supervisor is about to
// restore. So a close, or an `error` (such as "unauthorized"), before `welcome` means "ask the
// launcher again", which relaunches the supervisor if needed. The wait outlasts the supervisor's
// 2 s endpoint-file check. A close after `welcome` is a disconnect, not staleness: it is shown
// (with the last error, if any) and not retried. Unless the supervisor was stopped, its sessions
// keep running and a relaunch reattaches them.

/** Connection attempts in a row without a welcome before giving up. */
export const MAX_ATTEMPTS = 3;
export const RETRY_DELAY_MS = 2500;

export type Step =
  | { do: 'retry'; afterMs: number; status: string }
  | { do: 'give-up'; status: string }
  | { do: 'show'; status: string }
  /** The current socket was already acted on (a stale endpoint), so its close changes nothing. */
  | { do: 'ignore' };

export class ConnectionPolicy {
  /** Attempts since the last welcome. */
  private attempts = 0;
  private welcomed = false;
  /** The current attempt was already found stale (retried or given up on). */
  private settled = false;
  private lastError: string | null = null;

  /** A new attempt starts (ensure_supervisor, then a socket). Returns the status to show. */
  connecting(): string {
    this.attempts += 1;
    this.welcomed = false;
    this.settled = false;
    this.lastError = null;
    return 'Starting supervisor…';
  }

  /** ensure_supervisor failed; it already waited for the supervisor, so there is no retry. */
  launchFailed(err: string): Step {
    return { do: 'give-up', status: `Supervisor failed to start: ${err}` };
  }

  welcome(version: string): Step {
    this.attempts = 0;
    this.welcomed = true;
    return { do: 'show', status: `Connected · supervisor ${version}` };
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
    const why = this.lastError === null ? '' : ` (${this.lastError})`;
    return { do: 'show', status: `Disconnected from the supervisor${why}. Restart Kaava to reconnect.` };
  }

  private stale(reason: string | null): Step {
    if (this.settled) return { do: 'ignore' };
    this.settled = true;
    const why = reason === null ? '' : ` (${reason})`;
    if (this.attempts >= MAX_ATTEMPTS) {
      return { do: 'give-up', status: `Could not connect to the supervisor${why}; restart Kaava to retry.` };
    }
    return { do: 'retry', afterMs: RETRY_DELAY_MS, status: `Supervisor endpoint was stale${why}; reconnecting…` };
  }
}
