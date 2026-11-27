// The channel glue (phone.ts): what the phone asks for, in which order, and only what the PC lists.
import { describe, expect, it } from 'vitest';
import { FakeTransport, welcomePhone } from './fake';
import { STATE } from './devBridge';
import { createPhone } from './phone';
import { utc } from './testing';

describe('the phone on a new channel', () => {
  it('says hello, then asks for the desktop chips, and only once they came for the list and the watches', () => {
    const p = createPhone({ clock: utc });
    const t = new FakeTransport();
    p.attach(t);
    expect(t.since()).toEqual(['hello_phone']);
    t.deliver(welcomePhone(['signals', 'review', 'collisions', 'usage', 'peek']));
    expect(t.since(1)).toEqual(['load_state']);
    t.deliver(STATE);
    expect(t.since(2)).toEqual(['list', 'watch_signals', 'watch_reviews', 'watch_collisions', 'watch_usage']);
  });

  it('watches only what the PC lists, and a failed load_state still brings the list', () => {
    const p = createPhone({ clock: utc });
    const t = new FakeTransport();
    p.attach(t);
    t.deliver(welcomePhone(['signals']));
    t.deliver({ type: 'error', message: 'the PC refused this' });
    expect(t.since(2)).toEqual(['list', 'watch_signals']);
  });

  it('sends nothing but hello before the welcome, and nothing after the channel drops', () => {
    const p = createPhone({ clock: utc });
    const t = new FakeTransport();
    p.attach(t);
    t.deliver(STATE); // not asked for yet: no list
    p.showReview(2);
    p.startPeek(2);
    expect(t.since()).toEqual(['hello_phone']);
    t.drop();
    expect(() => p.startPeek(3)).not.toThrow();
  });

  it('a version the PC refuses: nothing asked', () => {
    const p = createPhone({ clock: utc });
    const t = new FakeTransport();
    p.attach(t);
    t.deliver(welcomePhone(['signals'], 2));
    expect(t.since()).toEqual(['hello_phone']);
    expect(p.view.value.link.kind).toBe('version');
  });
});
