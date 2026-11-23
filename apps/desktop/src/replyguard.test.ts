// @vitest-environment jsdom
// The reply guard against a real xterm.js Terminal (its own parser and its own query replies),
// wired to a SessionView exactly as main.ts wires them.
import { afterEach, describe, expect, it } from 'vitest';
import type { SessionInfo } from './protocol';
import { guardReplies } from './replyguard';
import { SessionView } from './session';
import { compose, insertText, openTerminal, parsed, type DomTerminal } from './testing/dom-terminal';

const info: SessionInfo = { session_id: 4, title: 'S04 · Shell', program: 'shell', alive: true, exit_code: null };
const bytes = (s: string) => new TextEncoder().encode(s);

/** Every query xterm.js 6 answers, each followed by a marker so the output order is visible. */
const QUERIES =
  '\x1b[c' + // DA1
  '\x1b[>c' + // DA2
  '\x1b[5n' + // DSR status
  '\x1b[6n' + // CPR
  '\x1b[?6n' + // DECXCPR
  '\x1b[?2004$p' + // DECRQM, private mode
  '\x1b[4$p' + // DECRQM, ANSI mode
  '\x1b[18t' + // window size in characters
  '\x1b]4;1;?\x07' + // indexed colour
  '\x1b]10;?\x07' + // foreground
  '\x1b]11;?\x07' + // background
  '\x1b]12;?\x07' + // cursor colour
  '\x1bP$qm\x1b\\'; // DECRQSS (SGR)

/** xterm.js's answers to QUERIES, in order, on a fresh 80×24 terminal with the default theme. */
const REPLIES = [
  '\x1b[?1;2c',
  '\x1b[>0;276;0c',
  '\x1b[0n',
  '\x1b[1;1R',
  '\x1b[?1;1R',
  '\x1b[?2004;2$y',
  '\x1b[4;2$y',
  '\x1b[8;24;80t',
  '\x1b]4;1;rgb:cccc/0000/0000\x1b\\',
  '\x1b]10;rgb:ffff/ffff/ffff\x1b\\',
  '\x1b]11;rgb:0000/0000/0000\x1b\\',
  '\x1b]12;rgb:ffff/ffff/ffff\x1b\\',
  '\x1bP1$r0m\x1b\\',
];

let open: DomTerminal | null = null;
afterEach(() => {
  open?.dispose();
  open = null;
});

function setup(kittySupported = true) {
  open = openTerminal({ cols: 80, rows: 24, windowOptions: { getWinSizeChars: true } });
  const { term, textarea } = open;
  const sent: string[] = [];
  const view = new SessionView(
    info,
    { reset: () => term.write('\x1bc'), write: (data, done) => term.write(data, done), resize: (c, r) => term.resize(c, r) },
    (d) => sent.push(d),
  );
  // As main.ts registers them: the kitty answer first, then the guard (asked first by xterm.js).
  term.parser.registerCsiHandler({ prefix: '?', final: 'u' }, (params) => view.onKittyQuery(params, kittySupported));
  guardReplies(term.parser, () => view.isReplaying);
  term.onData((d) => view.onData(d));
  return { term, textarea, sent, view };
}

describe('replies to queries in a replay', () => {
  it('xterm.js answers every query in QUERIES with REPLIES (the baseline the guard works against)', async () => {
    const { term, sent, view } = setup();
    view.onAttached(info);
    view.onOutput(bytes('')); // the (empty) replay
    view.onOutput(bytes(QUERIES)); // live output
    await parsed(term);
    expect(sent).toEqual(REPLIES);
  });

  it('a replay full of queries produces no reply at all', async () => {
    const { term, sent, view } = setup();
    view.onAttached(info);
    view.onOutput(bytes(`old output ${QUERIES} more old output`));
    await parsed(term);
    expect(sent).toEqual([]);
  });

  it('answers the same queries again in live output right after the replay', async () => {
    const { term, sent, view } = setup();
    view.onAttached(info);
    view.onOutput(bytes(QUERIES));
    view.onOutput(bytes('\x1b[c\x1b[6n\x1b]11;?\x07'));
    await parsed(term);
    expect(sent).toEqual(['\x1b[?1;2c', '\x1b[1;1R', '\x1b]11;rgb:0000/0000/0000\x1b\\']);
  });

  it('answers queries in live output that xterm.js still had queued when the resync came', async () => {
    const { term, sent, view } = setup();
    view.onAttached(info);
    view.onOutput(bytes('replay 1'));
    view.onOutput(bytes('\x1b[c')); // live, not yet parsed when the resync arrives
    view.onAttached(info);
    view.onOutput(bytes('\x1b[c')); // replay 2
    await parsed(term);
    expect(sent).toEqual(['\x1b[?1;2c']);
  });

  it('still applies what a replay sets: colours (OSC 11 without ?) and modes', async () => {
    const { term, sent, view } = setup();
    view.onAttached(info);
    view.onOutput(bytes('\x1b]11;rgb:12/34/56\x07\x1b[?2004h'));
    view.onOutput(bytes('\x1b]11;?\x07\x1b[?2004$p'));
    await parsed(term);
    expect(sent).toEqual(['\x1b]11;rgb:1212/3434/5656\x1b\\', '\x1b[?2004;1$y']);
  });

  it('still applies window operations that report nothing (the title stack, CSI 22/23 t)', async () => {
    const { term, view } = setup();
    term.options.windowOptions = { pushTitle: true, popTitle: true };
    const titles: string[] = [];
    term.onTitleChange((t) => titles.push(t));
    view.onAttached(info);
    view.onOutput(bytes('\x1b]2;one\x07\x1b[22t\x1b]2;two\x07\x1b[23t'));
    await parsed(term);
    expect(titles).toEqual(['one', 'two', 'one']);
  });

  it('answers no query in any replay, the first one of a session included', async () => {
    // The supervisor answers every query that reached no client (a new session's, before the
    // client attaches): answering its replay too would type the reply at the app's prompt.
    const { term, sent, view } = setup();
    view.onAttached(info, 5);
    view.onOutput(bytes('\x1b[c\x1b[?u'));
    await parsed(term);
    expect(sent).toEqual([]);
  });
});

describe('user input during a replay', () => {
  it('sends IME and dead-key compositions, insertText (emoji panel, voice typing) and keys', async () => {
    const { term, textarea, sent, view } = setup();
    const duringReplay: string[] = [];
    term.onData((d) => {
      if (view.isReplaying) duringReplay.push(d);
    });
    // The input is made from inside the parser, in the middle of the replay: `CSI 7777 z` is a
    // hook in it. xterm.js emits a composition's text from a timer, so the hook holds the parser
    // (an async handler pauses it) until that timer has fired.
    term.parser.registerCsiHandler({ final: 'z' }, async (params) => {
      if (params[0] !== 7777) return false;
      compose(textarea, 'é');
      insertText(textarea, '🚀');
      term.input('x');
      await new Promise((r) => setTimeout(r, 20));
      return true;
    });
    view.onAttached(info);
    view.onOutput(bytes('\x1b[c\x1b[7777z\x1b[6n'));
    await parsed(term);
    expect(view.isReplaying).toBe(false);
    expect(sent).toEqual(['🚀', 'x', 'é']);
    expect(duringReplay, 'the input was made during the replay').toEqual(sent);
  });
});

describe('kitty flag query (CSI ? u)', () => {
  it('is answered with the current flags, ahead of the DA1 reply that follows it, as Claude Code needs', async () => {
    const { term, sent, view } = setup();
    view.onAttached(info, 5);
    view.onOutput(bytes('')); // the (empty) replay
    view.onOutput(bytes('\x1b[?u\x1b[c'));
    await parsed(term);
    expect(sent).toEqual(['\x1b[?5u', '\x1b[?1;2c']);
  });

  it('gets the flags of its own point in the stream', async () => {
    const { term, sent, view } = setup();
    view.onAttached(info, 0);
    view.onOutput(bytes(''));
    view.onOutput(bytes('\x1b[?u\x1b[>1u'));
    view.onKitty(1); // the supervisor sends the change right after the output that made it
    view.onOutput(bytes('\x1b[?u'));
    await parsed(term);
    expect(sent).toEqual(['\x1b[?0u', '\x1b[?1u']);
    expect(view.kittyFlags).toBe(1);
  });

  it('is left unanswered by a client of an older supervisor (its console host swallows the protocol)', async () => {
    const { term, sent, view } = setup(false);
    view.onAttached(info);
    view.onOutput(bytes(''));
    view.onOutput(bytes('\x1b[?u\x1b[c'));
    await parsed(term);
    expect(sent).toEqual(['\x1b[?1;2c']);
  });

  it('is answered whatever its parameters, as Windows Terminal answers any CSI ? … u', async () => {
    const { term, sent, view } = setup();
    view.onAttached(info, 3);
    view.onOutput(bytes(''));
    view.onOutput(bytes('\x1b[?7u'));
    await parsed(term);
    expect(sent).toEqual(['\x1b[?3u']);
  });
});
