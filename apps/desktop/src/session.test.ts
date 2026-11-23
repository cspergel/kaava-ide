import { describe, expect, it } from 'vitest';
import type { SessionInfo } from './protocol';
import { SessionView, type TermSink } from './session';

/** Records what the session does to its terminal; `parse()` plays xterm.js finishing its writes. */
class FakeTerm implements TermSink {
  log: string[] = [];
  private pending: (() => void)[] = [];
  /** Like xterm.js right after user input: the write is parsed (and called back) inside `write`. */
  parsesSynchronously = false;
  /** What xterm.js does while it parses a write, such as answering a query (onData). */
  whileParsing: () => void = () => {};
  reset(): void {
    this.log.push('reset');
  }
  write(data: Uint8Array | string, done?: () => void): void {
    this.log.push(typeof data === 'string' ? `text ${data}` : `bytes ${new TextDecoder().decode(data)}`);
    if (this.parsesSynchronously) {
      this.whileParsing();
      done?.();
    } else if (done) {
      this.pending.push(done);
    }
  }
  parse(): void {
    for (const done of this.pending.splice(0)) {
      this.whileParsing();
      done();
    }
  }
}

const info = (alive = true): SessionInfo => ({ session_id: 7, title: 'S07 · Shell', program: 'shell', alive, exit_code: null });
const bytes = (s: string) => new TextEncoder().encode(s);
const DA1_REPLY = '\x1b[?1;2c';

function setup(spawnedHere = false) {
  const term = new FakeTerm();
  const sent: string[] = [];
  const view = new SessionView(info(), term, (d) => sent.push(d), spawnedHere);
  return { term, sent, view };
}

describe('SessionView output', () => {
  it('drops output and exits for a session it is not attached to', () => {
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

describe('SessionView terminal replies during a replay', () => {
  it('drops replies while the replay is parsed, and sends them again once it is', () => {
    const { term, sent, view } = setup();
    view.onAttached(info());
    view.onOutput(bytes('\x1b[c')); // an old DA1 query in the replay
    expect(view.onData(DA1_REPLY, false)).toBe(false);
    term.parse();
    expect(view.onData(DA1_REPLY, false)).toBe(true);
    expect(sent).toEqual([DA1_REPLY]);
  });

  it('only the replay frame counts: replies to live output after it are sent once the replay is parsed', () => {
    const { term, sent, view } = setup();
    view.onAttached(info());
    view.onOutput(bytes('replay'));
    view.onOutput(bytes('\x1b[6n'));
    term.parse();
    view.onData('\x1b[3;1R', false);
    expect(sent).toEqual(['\x1b[3;1R']);
  });

  it('always sends what the user types, even during a replay', () => {
    const { sent, view } = setup();
    view.onAttached(info());
    view.onOutput(bytes('replay'));
    expect(view.onData('x', true)).toBe(true);
    expect(sent).toEqual(['x']);
  });

  it('drops a reply xterm.js makes while parsing the replay, also when it parses inside write', () => {
    for (const parsesSynchronously of [false, true]) {
      const { term, sent, view } = setup();
      term.parsesSynchronously = parsesSynchronously;
      term.whileParsing = () => view.onData(DA1_REPLY, false);
      view.onAttached(info());
      view.onOutput(bytes('\x1b[c'));
      term.parse();
      term.whileParsing = () => {};
      view.onData('\x1b[0n', false);
      expect(sent, `parsesSynchronously ${parsesSynchronously}`).toEqual(['\x1b[0n']);
    }
  });

  it('suppresses again for the replay of a resync', () => {
    const { term, sent, view } = setup();
    view.onAttached(info());
    view.onOutput(bytes('replay 1'));
    term.parse();
    view.onAttached(info());
    view.onOutput(bytes('replay 2'));
    view.onData(DA1_REPLY, false);
    expect(sent).toEqual([]);
  });

  it('answers the first replay of a session it spawned itself (no terminal has seen that output)', () => {
    const { term, sent, view } = setup(true);
    view.onAttached(info());
    view.onOutput(bytes('\x1b[c\x1b[?1004h\x1b[?9001h')); // ConPTY's opening queries
    view.onData(DA1_REPLY, false);
    term.parse();
    view.onAttached(info()); // a later resync replays the same output: answered already
    view.onOutput(bytes('\x1b[c\x1b[?1004h\x1b[?9001h'));
    view.onData(DA1_REPLY, false);
    expect(sent).toEqual([DA1_REPLY]);
  });

  it('sends replies when no replay is being parsed', () => {
    const { term, sent, view } = setup();
    view.onData('a', false);
    view.onAttached(info());
    view.onData('b', false); // attached, replay not yet arrived
    view.onOutput(bytes('replay'));
    term.parse();
    view.onOutput(bytes('live'));
    view.onData('c', false);
    expect(sent).toEqual(['a', 'b', 'c']);
  });
});

describe('SessionView input to an exited session', () => {
  it('sends nothing once the session has exited (the server would only answer with an error)', () => {
    const { sent, view } = setup();
    view.onAttached(info());
    view.onExited(0);
    expect(view.onData('x', true)).toBe(false);
    expect(sent).toEqual([]);
  });

  it('sends nothing to a session that was already dead when attached', () => {
    const { term, sent, view } = setup();
    view.onAttached(info(false));
    term.parse();
    expect(view.onData('x', true)).toBe(false);
    expect(sent).toEqual([]);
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
