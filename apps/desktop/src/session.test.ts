import { describe, expect, it } from 'vitest';
import type { SessionInfo } from './protocol';
import { SessionView, type TermSink } from './session';

/** Records what the session does to its terminal; `parse()` plays xterm.js finishing its writes. */
class FakeTerm implements TermSink {
  log: string[] = [];
  /** What xterm.js did, in the order it parsed the writes: resets, resizes, output. */
  parsed: string[] = [];
  private pending: { empty: boolean; label?: string; done?: () => void }[] = [];
  /** Like xterm.js right after user input: the write is parsed (and called back) inside `write`. */
  parsesSynchronously = false;
  /** What xterm.js does while it parses a write, such as answering a query (onData). */
  whileParsing: () => void = () => {};
  reset(): void {
    this.log.push('reset');
    const write = { empty: true, label: 'reset' }; // main.ts writes FULL_RESET
    if (this.parsesSynchronously) this.run(write);
    else this.pending.push(write);
  }
  resize(cols: number, rows: number): void {
    this.parsed.push(`resize ${cols}x${rows}`);
  }
  write(data: Uint8Array | string, done?: () => void): void {
    const label = data.length === 0 ? undefined : typeof data === 'string' ? `text ${data}` : `bytes ${new TextDecoder().decode(data)}`;
    if (label) this.log.push(label);
    const write = { empty: data.length === 0, label, done };
    if (this.parsesSynchronously) this.run(write);
    else this.pending.push(write);
  }
  /** Parses every write queued so far, in order. */
  parse(): void {
    for (const write of this.pending.splice(0)) this.run(write);
  }
  private run({ empty, label, done }: { empty: boolean; label?: string; done?: () => void }): void {
    if (label) this.parsed.push(label);
    if (!empty) this.whileParsing(); // an empty write is only a marker: nothing to parse
    done?.();
  }
}

const info = (alive = true): SessionInfo => ({ session_id: 7, title: 'S07 · Shell', program: 'shell', alive, exit_code: null });
const bytes = (s: string) => new TextEncoder().encode(s);
const DA1_REPLY = '\x1b[?1;2c';

function setup() {
  const term = new FakeTerm();
  const sent: string[] = [];
  const view = new SessionView(info(), term, (d) => sent.push(d));
  return { term, sent, view };
}

describe('SessionView output', () => {
  it('drops output and exits for a session it is not attached to (nor paused)', () => {
    const { term, view } = setup();
    expect(view.onOutput(bytes('early'))).toBe(false);
    expect(view.onExited(0)).toBe(false);
    expect(term.log).toEqual([]);
  });

  it('on attached resets the terminal, then writes the replay and the live output after it', () => {
    const { term, view } = setup();
    view.onAttached(info());
    expect(view.onOutput(bytes('old screen'))).toBe(true);
    view.onOutput(bytes('live'));
    expect(term.log).toEqual(['reset', 'bytes old screen', 'bytes live']);
  });

  it('starts over on every attached, including an unsolicited resync of an attached session', () => {
    const { term, view } = setup();
    view.onAttached(info());
    view.onOutput(bytes('replay 1'));
    view.onOutput(bytes('live 1'));
    view.onAttached(info()); // the server resyncs a client that fell 8 MiB behind
    view.onOutput(bytes('replay 2'));
    expect(term.log).toEqual(['reset', 'bytes replay 1', 'bytes live 1', 'reset', 'bytes replay 2']);
  });

  it('drops output once detached, and takes it again after a new attached', () => {
    const { term, view } = setup();
    view.onAttached(info());
    view.onDetached();
    expect(view.onOutput(bytes('after detach'))).toBe(false);
    expect(view.isAttached).toBe(false);
    view.onAttached(info());
    view.onOutput(bytes('replay'));
    expect(term.log).toEqual(['reset', 'reset', 'bytes replay']);
  });

  it('writes the exit after the replay of a dead session and records its code', () => {
    const { term, view } = setup();
    view.onAttached(info(false));
    view.onOutput(bytes('last words'));
    expect(view.onExited(3)).toBe(true);
    expect(term.log).toEqual(['reset', 'bytes last words', 'text \r\n\x1b[2m[process exited with code 3]\x1b[0m\r\n']);
    expect(view.info.alive).toBe(false);
    expect(view.info.exit_code).toBe(3);
  });

  it('shows an exit once, however often it is told (a pause of an ended session told it again)', () => {
    const { term, view } = setup();
    view.onAttached(info());
    expect(view.onExited(3)).toBe(true);
    expect(view.onExited(3)).toBe(false);
    view.pause();
    expect(view.onExited(3)).toBe(false);
    expect(term.log).toEqual(['reset', 'text \r\n\x1b[2m[process exited with code 3]\x1b[0m\r\n']);
  });

  it('shows the exit again after a reset, on the replayed screen', () => {
    const { term, view } = setup();
    view.onAttached(info());
    view.onExited(3);
    view.onAttached(info(false)); // a full replay of the ended session
    view.onOutput(bytes('last words'));
    expect(view.onExited(3)).toBe(true);
    expect(term.log.filter((l) => l.includes('process exited'))).toHaveLength(2);
    expect(term.log.slice(-3)).toEqual(['reset', 'bytes last words', 'text \r\n\x1b[2m[process exited with code 3]\x1b[0m\r\n']);
  });

  it('writes an exit without a code when there is none', () => {
    const { term, view } = setup();
    view.onAttached(info());
    view.onExited(null);
    expect(term.log.at(-1)).toBe('text \r\n\x1b[2m[process exited]\x1b[0m\r\n');
  });

  it('takes the session info from attached', () => {
    const { view } = setup();
    view.onAttached({ session_id: 7, title: 'S07 · Renamed', program: 'shell', alive: false, exit_code: 1 });
    expect(view.info.title).toBe('S07 · Renamed');
    expect(view.info.exit_code).toBe(1);
  });
});

describe('SessionView: when a replay is being parsed (isReplaying, for replyguard.ts)', () => {
  it('from when xterm.js reaches the replay until it has parsed it', () => {
    const { term, view } = setup();
    view.onAttached(info());
    view.onOutput(bytes('replay'));
    expect(view.isReplaying, 'queued, not yet reached').toBe(false);
    const seen: boolean[] = [];
    term.whileParsing = () => seen.push(view.isReplaying);
    term.parse(); // the start marker, then the replay
    expect(seen).toEqual([true]);
    expect(view.isReplaying).toBe(false);
  });

  it('output queued ahead of a resync is not part of its replay', () => {
    const { term, view } = setup();
    view.onAttached(info());
    view.onOutput(bytes('replay 1'));
    term.parse();
    view.onOutput(bytes('live, still queued'));
    view.onAttached(info()); // resync
    view.onOutput(bytes('replay 2'));
    const seen: boolean[] = [];
    term.whileParsing = () => seen.push(view.isReplaying);
    term.parse(); // live, then the start marker, then replay 2
    expect(seen).toEqual([false, true]);
  });

  it('also when xterm.js parses inside write (right after user input)', () => {
    const { term, view } = setup();
    term.parsesSynchronously = true;
    const seen: boolean[] = [];
    term.whileParsing = () => seen.push(view.isReplaying);
    view.onAttached(info());
    view.onOutput(bytes('replay'));
    view.onOutput(bytes('live'));
    expect(seen).toEqual([true, false]);
    expect(view.isReplaying).toBe(false);
  });

  it('only the frame after attached is a replay, even an empty one', () => {
    const { term, view } = setup();
    view.onAttached(info());
    view.onOutput(bytes('')); // the server's header-only replay of an empty scrollback
    view.onOutput(bytes('live'));
    const seen: boolean[] = [];
    term.whileParsing = () => seen.push(view.isReplaying);
    term.parse();
    expect(seen).toEqual([false]);
    view.onOutput(bytes('more live'));
    term.parse();
    expect(seen).toEqual([false, false]);
  });

  it('for every replay, the first of a session included (the supervisor answered what reached no client)', () => {
    const { term, view } = setup();
    const seen: boolean[] = [];
    term.whileParsing = () => seen.push(view.isReplaying);
    view.onAttached(info());
    view.onOutput(bytes('\x1b[?u\x1b[c')); // Claude Code's opening queries, asked before the attach
    term.parse();
    expect(seen).toEqual([true]);
  });
});

describe('SessionView input', () => {
  it('sends everything from the terminal while attached, replay or not', () => {
    const { term, sent, view } = setup();
    view.onAttached(info());
    view.onOutput(bytes('replay'));
    term.whileParsing = () => view.onData('typed during the replay');
    term.parse();
    expect(view.onData(DA1_REPLY)).toBe(true);
    expect(sent).toEqual(['typed during the replay', DA1_REPLY]);
  });

  it('drops input while not attached (before attached, and once the connection is down)', () => {
    const { sent, view } = setup();
    expect(view.onData('a')).toBe(false);
    view.onAttached(info());
    expect(view.onData('b')).toBe(true);
    view.onDetached();
    expect(view.onData('c')).toBe(false);
    expect(sent).toEqual(['b']);
  });
});

describe('SessionView input to an exited session', () => {
  it('sends nothing once the session has exited (the server would only answer with an error)', () => {
    const { sent, view } = setup();
    view.onAttached(info());
    view.onExited(0);
    expect(view.onData('x')).toBe(false);
    expect(sent).toEqual([]);
  });

  it('sends nothing to a session that was already dead when attached', () => {
    const { term, sent, view } = setup();
    view.onAttached(info(false));
    term.parse();
    expect(view.onData('x')).toBe(false);
    expect(sent).toEqual([]);
  });
});

describe('SessionView when its supervisor is gone', () => {
  it('says the session ended, and takes no more output or input', () => {
    const { term, sent, view } = setup();
    view.onAttached(info());
    view.onEnded();
    expect(term.log.at(-1)).toBe('text \r\n\x1b[2m[session ended: the supervisor is gone]\x1b[0m\r\n');
    expect(view.info.alive).toBe(false);
    expect(view.onOutput(bytes('late'))).toBe(false);
    expect(view.onData('x')).toBe(false);
    expect(sent).toEqual([]);
  });

  it('adds nothing to a session whose exit was already shown (a `stop` ends each session first)', () => {
    const { term, view } = setup();
    view.onAttached(info());
    view.onExited(0);
    const before = [...term.log];
    view.onEnded();
    expect(term.log).toEqual(before);
  });
});

describe('SessionView win32-input-mode', () => {
  it('starts in win32-input-mode and follows ConPTY setting and clearing it', () => {
    const { view } = setup();
    expect(view.win32).toBe(true);
    view.onPrivateMode([9001], false);
    expect(view.win32).toBe(false);
    view.onPrivateMode([1004, 9001], true);
    expect(view.win32).toBe(true);
  });

  it('ignores other private modes', () => {
    const { view } = setup();
    view.onPrivateMode([1004], false);
    view.onPrivateMode([[9001]], false); // a sub-parameter list is not mode 9001
    expect(view.win32).toBe(true);
  });

  it('keeps the mode across the reset of an attached', () => {
    const { view } = setup();
    view.onPrivateMode([9001], false);
    view.onAttached(info());
    expect(view.win32).toBe(false);
  });
});

describe('SessionView kitty flags', () => {
  it('takes the flags of attached once xterm.js has parsed what came before it, and keeps them over reset', () => {
    const { term, view } = setup();
    view.onAttached(info(), 5);
    expect(view.kittyFlags).toBe(0); // the reset is still queued
    term.parse();
    expect(view.kittyFlags).toBe(5);
    expect(term.log).toEqual(['reset']);
  });

  it('applies each change in order with the output', () => {
    const { term, view } = setup();
    const at: number[] = [];
    view.onAttached(info(), 0);
    view.onOutput(bytes('replay'));
    term.parse();
    term.whileParsing = () => at.push(view.kittyFlags);
    view.onOutput(bytes('push 5'));
    expect(view.onKitty(5)).toBe(true);
    view.onOutput(bytes('pop'));
    view.onKitty(0);
    view.onOutput(bytes('after'));
    term.parse();
    expect(at).toEqual([0, 5, 0]);
  });

  it('lets a resync win over a change still queued from before it', () => {
    const { term, view } = setup();
    view.onAttached(info(), 0);
    term.parse();
    view.onKitty(5); // not parsed yet when the resync comes
    view.onAttached(info(), 1);
    term.parse();
    expect(view.kittyFlags).toBe(1);
  });

  it('drops a change for a session it is not attached to', () => {
    const { term, view } = setup();
    expect(view.onKitty(5)).toBe(false);
    term.parse();
    expect(view.kittyFlags).toBe(0);
  });

  it('answers CSI ? u with the current flags only when the supervisor tracks them', () => {
    const { term, sent, view } = setup();
    view.onAttached(info(), 29);
    term.parse();
    expect(view.onKittyQuery([0], false)).toBe(false);
    expect(view.onKittyQuery([0], true)).toBe(true);
    expect(sent).toEqual(['\x1b[?29u']);
  });

  it('answers CSI ? u whatever its parameters, as Windows Terminal does (`VTID("?u")`)', () => {
    const { term, sent, view } = setup();
    view.onAttached(info(), 5);
    term.parse();
    expect(view.onKittyQuery([2], true)).toBe(true);
    expect(view.onKittyQuery([1, 3], true)).toBe(true);
    expect(sent).toEqual(['\x1b[?5u', '\x1b[?5u']);
  });
});

describe('SessionView paused (a hidden tab, FEATURE_PAUSE)', () => {
  it('still parses what was on its way when it paused, and answers the queries in it', () => {
    const { term, sent, view } = setup();
    view.onAttached(info());
    view.onOutput(bytes('replay'));
    term.parse();
    view.pause();
    expect(view.isPaused).toBe(true);
    expect(view.onOutput(bytes('in flight'))).toBe(true);
    expect(view.onData(DA1_REPLY)).toBe(true);
    expect(term.log).toEqual(['reset', 'bytes replay', 'bytes in flight']);
    expect(sent).toEqual([DA1_REPLY]);
  });

  it('appends a catch-up without a reset, guards it like a replay, then takes its kitty flags', () => {
    const { term, view } = setup();
    view.onAttached(info(), 0);
    view.onOutput(bytes('replay'));
    term.parse();
    view.pause();
    view.stream();
    expect(view.isPaused).toBe(false);
    view.onAttached(info(), 5, true);
    view.onOutput(bytes('caught up'));
    view.onOutput(bytes('live'));
    const seen: boolean[] = [];
    term.whileParsing = () => seen.push(view.isReplaying);
    term.parse();
    expect(term.log).toEqual(['reset', 'bytes replay', 'bytes caught up', 'bytes live']);
    expect(seen).toEqual([true, false]);
    expect(view.kittyFlags).toBe(5);
  });

  it('starts over on a plain attached after a pause (the supervisor could not catch it up), and stays paused', () => {
    const { term, view } = setup();
    view.onAttached(info());
    view.pause();
    view.onAttached(info(), 0, false);
    expect(term.log).toEqual(['reset', 'reset']);
    expect(view.isPaused).toBe(true);
  });

  it('only pause() and stream() say what this connection asked for: a late attached never does', () => {
    // The reply to a resume sent before a later pause, or a resync queued before the pause, or the
    // supervisor catching a hidden tab up by itself: each comes while the tab is (again) paused.
    for (const catchUp of [true, false]) {
      const { view } = setup();
      view.onAttached(info());
      view.pause();
      view.stream();
      view.pause();
      view.onAttached(info(), 0, catchUp);
      expect([view.isPaused, view.isStreaming], `catch_up ${catchUp}`).toEqual([true, false]);
      view.stream();
      view.onAttached(info(), 0, catchUp);
      expect([view.isPaused, view.isStreaming], `catch_up ${catchUp}`).toEqual([false, true]);
    }
  });

  it('a pause disarms the wait for a catch-up (main.ts times a switch with it)', () => {
    const { term, view } = setup();
    const caught: number[] = [];
    view.onCaughtUp = (n) => caught.push(n);
    view.pause();
    view.onAttached(info(), 0, true);
    view.onOutput(bytes('late'));
    term.parse();
    expect(caught).toEqual([]);
  });

  it('is told of the exit while paused, also when it was paused without ever being attached (a tab restored hidden)', () => {
    const { term, view } = setup();
    view.pause();
    expect(view.onOutput(bytes('nothing comes'))).toBe(false);
    expect(view.onExited(4)).toBe(true);
    expect(view.info.alive).toBe(false);
    expect(term.log).toEqual(['text \r\n\x1b[2m[process exited with code 4]\x1b[0m\r\n']);
  });

  it('is no longer paused once the connection is gone', () => {
    const { view } = setup();
    view.pause();
    view.onDetached();
    expect(view.isPaused).toBe(false);
    expect(view.onExited(0)).toBe(false);
  });
});

describe('SessionView snapshots (FEATURE_SNAPSHOT)', () => {
  it('a snapshot is drawn at its size: resized after the reset, before the frame', () => {
    const { term, view } = setup();
    view.onAttached(info(), 0, false, { cols: 50, rows: 10 });
    view.onOutput(bytes('snapshot'));
    expect(term.parsed).toEqual([]);
    term.parse();
    expect(term.parsed).toEqual(['reset', 'resize 50x10', 'bytes snapshot']);
  });

  it('says once that the snapshot is drawn, with its size, only after it is parsed', () => {
    const { term, view } = setup();
    const drawn: string[] = [];
    view.onSnapshotDrawn = (size) => drawn.push(`${size.cols}x${size.rows} after ${term.parsed.join(', ')}`);
    view.onAttached(info(), 0, false, { cols: 50, rows: 10 });
    view.onOutput(bytes('snapshot'));
    expect(drawn).toEqual([]);
    term.parse();
    view.onOutput(bytes('live'));
    term.parse();
    expect(drawn).toEqual(['50x10 after reset, resize 50x10, bytes snapshot']);
  });

  it('a catch-up never resizes, and neither does a replay without a size (an older supervisor)', () => {
    const { term, view } = setup();
    const drawn: unknown[] = [];
    view.onSnapshotDrawn = (size) => drawn.push(size);
    view.onAttached(info(), 0, true, { cols: 50, rows: 10 }); // never sent so; ignored if it were
    view.onOutput(bytes('missed'));
    view.onAttached(info());
    view.onOutput(bytes('raw replay'));
    term.parse();
    expect(term.parsed).toEqual(['bytes missed', 'reset', 'bytes raw replay']);
    expect(drawn).toEqual([]);
  });

  it('a snapshot still to come is forgotten once detached', () => {
    const { term, view } = setup();
    const drawn: unknown[] = [];
    view.onSnapshotDrawn = (size) => drawn.push(size);
    view.onAttached(info(), 0, false, { cols: 50, rows: 10 });
    view.onDetached();
    view.onAttached(info());
    view.onOutput(bytes('raw replay'));
    term.parse();
    expect(drawn).toEqual([]);
  });
});
