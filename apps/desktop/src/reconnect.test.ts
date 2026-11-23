import { describe, expect, it } from 'vitest';
import { ConnectionPolicy } from './reconnect';

const ENDED = 'The supervisor has stopped, and its sessions with it. + Claude or + Shell starts a new one.';

describe('ConnectionPolicy: an endpoint that does not welcome us is stale', () => {
  it('retries after 2.5 s when the socket closes before welcome', () => {
    const p = new ConnectionPolicy();
    p.connecting('launch');
    expect(p.closed()).toEqual({ do: 'retry', via: 'launch', afterMs: 2500, status: 'Supervisor endpoint was stale; reconnecting…' });
  });

  it('retries when an error arrives before welcome, and keeps the error in the status', () => {
    const p = new ConnectionPolicy();
    p.connecting('launch');
    expect(p.error('unauthorized')).toEqual({ do: 'retry', via: 'launch', afterMs: 2500, status: 'Supervisor endpoint was stale (unauthorized); reconnecting…' });
  });

  it('ignores the close that follows an error it already acted on, so the error stays visible', () => {
    const p = new ConnectionPolicy();
    p.connecting('launch');
    p.error('unauthorized');
    expect(p.closed()).toEqual({ do: 'ignore' });
  });

  it('gives up on the third stale attempt in a row', () => {
    const p = new ConnectionPolicy();
    p.connecting('launch');
    expect(p.closed().do).toBe('retry');
    p.connecting('launch');
    expect(p.error('unauthorized').do).toBe('retry');
    p.connecting('launch');
    expect(p.error('unauthorized')).toEqual({ do: 'give-up', status: 'Could not connect to the supervisor (unauthorized); restart Kaava to retry.' });
    expect(p.closed()).toEqual({ do: 'ignore' });
  });

  it('gives up without a reason when the last attempt just closed', () => {
    const p = new ConnectionPolicy();
    for (let i = 0; i < 2; i++) {
      p.connecting('launch');
      p.closed();
    }
    p.connecting('launch');
    expect(p.closed()).toEqual({ do: 'give-up', status: 'Could not connect to the supervisor; restart Kaava to retry.' });
  });

  it('a welcome resets the count of attempts', () => {
    const p = new ConnectionPolicy();
    p.connecting('launch');
    p.closed();
    p.connecting('launch');
    p.closed();
    p.connecting('launch');
    p.welcome('0.0.1', 'tok-1');
    p.closed(); // a disconnect, not staleness
    p.connecting('find');
    p.found('tok-1');
    expect(p.closed().do).toBe('retry');
    p.connecting('launch');
    expect(p.closed().do).toBe('retry');
  });

  it('gives up when the supervisor cannot be started', () => {
    const p = new ConnectionPolicy();
    p.connecting('launch');
    expect(p.launchFailed('supervisor exited with code 1 before it was ready')).toEqual({
      do: 'give-up',
      status: 'Supervisor failed to start: supervisor exited with code 1 before it was ready',
    });
  });
});

describe('ConnectionPolicy once welcomed', () => {
  it('reports the supervisor version on welcome', () => {
    const p = new ConnectionPolicy();
    expect(p.connecting('launch')).toBe('Starting supervisor…');
    expect(p.welcome('0.0.1', 'tok-1')).toEqual({ do: 'show', status: 'Connected · supervisor 0.0.1' });
  });

  it('shows errors without reconnecting', () => {
    const p = new ConnectionPolicy();
    p.connecting('launch');
    p.welcome('0.0.1', 'tok-1');
    expect(p.error('no session 3')).toEqual({ do: 'show', status: 'Error: no session 3' });
  });
});

describe('ConnectionPolicy: the connection drops after welcome', () => {
  function welcomed() {
    const p = new ConnectionPolicy();
    p.connecting('launch');
    p.welcome('0.0.1', 'tok-1');
    return p;
  }
  const DROPPED = 'Disconnected from the supervisor; reconnecting… Typing is not sent until it is back.';

  it('looks for the supervisor again (without starting one), and says typing is not sent meanwhile', () => {
    const p = welcomed();
    expect(p.closed()).toEqual({ do: 'find', afterMs: 250, status: DROPPED });
  });

  it('keeps the last error in the status (the server closed on a paste over 32 MiB, say)', () => {
    const p = welcomed();
    p.error('bad message: message too long');
    expect(p.closed()).toEqual({
      do: 'find',
      afterMs: 250,
      status: 'Disconnected from the supervisor (bad message: message too long); reconnecting… Typing is not sent until it is back.',
    });
  });

  it('reattaches when the same supervisor is still there', () => {
    const p = welcomed();
    p.closed();
    expect(p.connecting('find')).toBe('Reconnecting to the supervisor…');
    expect(p.found('tok-1')).toEqual({ do: 'connect' });
    expect(p.welcome('0.0.1', 'tok-1')).toEqual({ do: 'show', status: 'Reconnected · supervisor 0.0.1' });
  });

  it('declares the sessions ended when the supervisor is gone (stopped, or killed)', () => {
    const p = welcomed();
    p.closed();
    p.connecting('find');
    expect(p.found(null)).toEqual({ do: 'ended', status: ENDED });
  });

  it('declares them ended too when another supervisor serves now: its sessions are not ours', () => {
    const p = welcomed();
    p.closed();
    p.connecting('find');
    expect(p.found('tok-2')).toEqual({ do: 'ended', status: ENDED });
  });

  it('a reconnect that is refused retries by finding again, never by starting a supervisor', () => {
    const p = welcomed();
    p.closed();
    p.connecting('find');
    p.found('tok-1');
    expect(p.closed()).toEqual({ do: 'retry', via: 'find', afterMs: 2500, status: 'Supervisor endpoint was stale; reconnecting…' });
  });

  it('after the sessions ended, a new tab starts a supervisor again', () => {
    const p = welcomed();
    p.closed();
    p.connecting('find');
    p.found(null);
    expect(p.connecting('launch')).toBe('Starting supervisor…');
    expect(p.welcome('0.0.1', 'tok-9')).toEqual({ do: 'show', status: 'Connected · supervisor 0.0.1' });
  });

  it('every drop after a welcome reconnects: the count of attempts starts over', () => {
    const p = welcomed();
    for (let i = 0; i < 5; i++) {
      expect(p.closed().do).toBe('find');
      p.connecting('find');
      p.found('tok-1');
      p.welcome('0.0.1', 'tok-1');
    }
  });
});
