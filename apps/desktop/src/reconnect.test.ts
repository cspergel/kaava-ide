import { describe, expect, it } from 'vitest';
import { ConnectionPolicy } from './reconnect';

describe('ConnectionPolicy: an endpoint that does not welcome us is stale', () => {
  it('retries after 2.5 s when the socket closes before welcome', () => {
    const p = new ConnectionPolicy();
    p.connecting();
    expect(p.closed()).toEqual({ do: 'retry', afterMs: 2500, status: 'Supervisor endpoint was stale; reconnecting…' });
  });

  it('retries when an error arrives before welcome, and keeps the error in the status', () => {
    const p = new ConnectionPolicy();
    p.connecting();
    expect(p.error('unauthorized')).toEqual({ do: 'retry', afterMs: 2500, status: 'Supervisor endpoint was stale (unauthorized); reconnecting…' });
  });

  it('ignores the close that follows an error it already acted on, so the error stays visible', () => {
    const p = new ConnectionPolicy();
    p.connecting();
    p.error('unauthorized');
    expect(p.closed()).toEqual({ do: 'ignore' });
  });

  it('gives up on the third stale attempt in a row', () => {
    const p = new ConnectionPolicy();
    p.connecting();
    expect(p.closed().do).toBe('retry');
    p.connecting();
    expect(p.error('unauthorized').do).toBe('retry');
    p.connecting();
    expect(p.error('unauthorized')).toEqual({ do: 'give-up', status: 'Could not connect to the supervisor (unauthorized); restart Kaava to retry.' });
    expect(p.closed()).toEqual({ do: 'ignore' });
  });

  it('gives up without a reason when the last attempt just closed', () => {
    const p = new ConnectionPolicy();
    for (let i = 0; i < 2; i++) {
      p.connecting();
      p.closed();
    }
    p.connecting();
    expect(p.closed()).toEqual({ do: 'give-up', status: 'Could not connect to the supervisor; restart Kaava to retry.' });
  });

  it('a welcome resets the count of attempts', () => {
    const p = new ConnectionPolicy();
    p.connecting();
    p.closed();
    p.connecting();
    p.closed();
    p.connecting();
    p.welcome('0.0.1');
    p.closed(); // a disconnect, not staleness
    p.connecting();
    expect(p.closed().do).toBe('retry');
    p.connecting();
    expect(p.closed().do).toBe('retry');
  });

  it('gives up when the supervisor cannot be started', () => {
    const p = new ConnectionPolicy();
    p.connecting();
    expect(p.launchFailed('supervisor exited with code 1 before it was ready')).toEqual({
      do: 'give-up',
      status: 'Supervisor failed to start: supervisor exited with code 1 before it was ready',
    });
  });
});

describe('ConnectionPolicy once welcomed', () => {
  it('reports the supervisor version on welcome', () => {
    const p = new ConnectionPolicy();
    expect(p.connecting()).toBe('Starting supervisor…');
    expect(p.welcome('0.0.1')).toEqual({ do: 'show', status: 'Connected · supervisor 0.0.1' });
  });

  it('shows errors without reconnecting', () => {
    const p = new ConnectionPolicy();
    p.connecting();
    p.welcome('0.0.1');
    expect(p.error('no session 3')).toEqual({ do: 'show', status: 'Error: no session 3' });
  });

  it('a close is a disconnect, and keeps the last error visible', () => {
    const p = new ConnectionPolicy();
    p.connecting();
    p.welcome('0.0.1');
    p.error('supervisor is stopping');
    expect(p.closed()).toEqual({
      do: 'show',
      status: 'Disconnected from the supervisor (supervisor is stopping). Restart Kaava to reconnect.',
    });
  });

  it('a close without an earlier error says only that it disconnected', () => {
    const p = new ConnectionPolicy();
    p.connecting();
    p.welcome('0.0.1');
    expect(p.closed()).toEqual({ do: 'show', status: 'Disconnected from the supervisor. Restart Kaava to reconnect.' });
  });
});
