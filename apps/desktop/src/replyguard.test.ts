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

function setup(spawnedHere = false) {
  open = openTerminal({ cols: 80, rows: 24, windowOptions: { getWinSizeChars: true } });
  const { term, textarea } = open;
  const sent: string[] = [];
  const view = new SessionView(
    info,
    { reset: () => term.write('\x1bc'), write: (data, done) => term.write(data, done) },
    (d) => sent.push(d),
    spawnedHere,
  );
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

  it('answers the first replay of a session this client spawned (no terminal has answered it yet)', async () => {
    const { term, sent, view } = setup(true);
    view.onAttached(info);
    view.onOutput(bytes('\x1b[c'));
    await parsed(term);
    view.onAttached(info); // a later resync replays the same output: answered already
    view.onOutput(bytes('\x1b[c'));
    await parsed(term);
    expect(sent).toEqual(['\x1b[?1;2c']);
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
