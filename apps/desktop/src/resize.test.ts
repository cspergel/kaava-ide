import { describe, expect, it } from 'vitest';
import { RESIZE_DEBOUNCE_MS, ResizeSender, spawnSize, type Timers } from './resize';

/** A clock the test moves by hand. */
function fakeTimers() {
  let now = 0;
  let next = 1;
  const pending = new Map<number, { at: number; fn: () => void }>();
  const timers: Timers = {
    set: (fn, ms) => {
      const id = next++;
      pending.set(id, { at: now + ms, fn });
      return id;
    },
    clear: (id) => {
      pending.delete(id);
    },
  };
  const advance = (ms: number) => {
    now += ms;
    for (const [id, t] of [...pending].sort((a, b) => a[1].at - b[1].at)) {
      if (t.at <= now) {
        pending.delete(id);
        t.fn();
      }
    }
  };
  return { timers, advance };
}

function setup() {
  const sent: string[] = [];
  const clock = fakeTimers();
  const sender = new ResizeSender((cols, rows) => sent.push(`${cols}x${rows}`), clock.timers);
  return { sent, sender, advance: clock.advance };
}

describe('ResizeSender: the PTY is resized once the size settles', () => {
  it('waits 75 ms', () => {
    expect(RESIZE_DEBOUNCE_MS).toBe(75);
  });

  it('sends only the last size of a drag, 75 ms after it stops', () => {
    const { sent, sender, advance } = setup();
    for (const cols of [100, 101, 102, 103]) {
      sender.request(cols, 30);
      advance(16); // one frame of a drag
    }
    expect(sent).toEqual([]);
    advance(58); // 74 ms after the last request
    expect(sent).toEqual([]);
    advance(1);
    expect(sent).toEqual(['103x30']);
  });

  it('sends nothing when a drag ends where the PTY already is', () => {
    const { sent, sender, advance } = setup();
    sender.request(100, 30);
    advance(75);
    sender.request(90, 30);
    sender.request(100, 30);
    advance(75);
    expect(sent).toEqual(['100x30']);
  });

  it('sendNow sends at once and drops what was pending (attached: the PTY must match the terminal)', () => {
    const { sent, sender, advance } = setup();
    sender.request(90, 30);
    sender.sendNow(100, 30);
    advance(200);
    sender.sendNow(100, 30); // sent again: another client may have resized it meanwhile
    expect(sent).toEqual(['100x30', '100x30']);
  });

  it('markSent: the PTY is at a snapshot size already; nothing pending goes, nor a request for it', () => {
    const { sent, sender, advance } = setup();
    sender.request(90, 30); // a drag before the snapshot came
    sender.markSent(50, 10);
    advance(200);
    sender.request(50, 10); // the terminal is resized to the snapshot's size
    advance(200);
    expect(sent).toEqual([]);
    sender.request(90, 30); // then fitted
    advance(75);
    expect(sent).toEqual(['90x30']);
  });

  it('sync: before a resume, the size goes now unless it is the one last sent or marked; nothing pending is left', () => {
    const { sent, sender, advance } = setup();
    sender.sync(90, 30); // never sent: the PTY may be at any size
    expect(sent).toEqual(['90x30']);
    sender.request(80, 30); // a drag meanwhile, back where it was
    sender.sync(90, 30);
    advance(200);
    expect(sent).toEqual(['90x30']);
    sender.markSent(50, 10); // a snapshot's size
    sender.sync(50, 10);
    sender.sync(60, 10);
    expect(sent).toEqual(['90x30', '60x10']);
  });

  it('cancel drops a pending resize (the tab closed, or the session exited)', () => {
    const { sent, sender, advance } = setup();
    sender.request(90, 30);
    sender.cancel();
    advance(200);
    expect(sent).toEqual([]);
  });
});

describe('spawnSize: a new session starts at the size its terminal will have', () => {
  it('uses the fitted size', () => {
    expect(spawnSize({ cols: 173, rows: 41 })).toEqual({ cols: 173, rows: 41 });
  });

  it('falls back to 120x32 when nothing could be measured', () => {
    expect(spawnSize(undefined)).toEqual({ cols: 120, rows: 32 });
    expect(spawnSize({ cols: Number.NaN, rows: 41 })).toEqual({ cols: 120, rows: 32 });
    expect(spawnSize({ cols: 0, rows: 0 })).toEqual({ cols: 120, rows: 32 });
  });
});
