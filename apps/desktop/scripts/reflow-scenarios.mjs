// xterm.js 6.0.0's resize, as the specification of the supervisor engine's (patch P7 in
// vendor/alacritty_terminal; docs/plans/2026-11-23-headless-vt.md, Task 6, gate G9).
//
// A scenario is an initial size and steps: `{ write: <base64> }`, `{ file: 'vt/<name>.bin' }` (a
// recorded stream under crates/kaava-supervisor/fixtures/), or `{ resize: [cols, rows] }`. It is
// run in a reference xterm.js (scripts/xterm-dump.mjs: the options Kaava's terminals use), and after
// every step the canonical dump is recorded as expectations: the number of buffer lines, then for
// the newest lines (as many as the engine can hold) a hash of each line's cells (SHA-256 of the
// dump's cell text, 8 hex) and its `isWrapped`, then the rest of the state (cursor, saved cursor,
// region, modes, buffer, title). crates/kaava-supervisor/tests/reflow_fixtures.rs replays each
// scenario into the engine and compares, bottom-aligned.
//
//   node scripts/reflow-scenarios.mjs generate            (re)writes fixtures/reflow/<name>.json for
//                                                         the scenarios defined below
//   node scripts/reflow-scenarios.mjs record <file.json>  re-records one scenario's expectations
//                                                         (a fuzz-found one, after an xterm.js change)
//   node scripts/reflow-scenarios.mjs show <file.json> <step>   prints the reference's dump there
//   node scripts/reflow-scenarios.mjs serve               one JSON request per stdin line, one JSON
//                                                         reply per stdout line (tests/reflow_fuzz.rs):
//       {"scenario": {...}}                       -> {"dumps": [<canonical dump after each step>],
//                                                     "broken": <the first step after which
//                                                     xterm.js's buffer is inconsistent, or null>}
//       {"record": {...}}                         -> {"scenario": <it, with its expectations>}
//       {"snapshot": <base64>, "cols": C, "rows": R} -> {"dump": <dump of a fresh terminal given
//                                                        FULL_RESET and the snapshot at C x R>}
//     A request that throws, or takes over 20 s, gets {"error": ...}.
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';
import { canonical, feed, makeTerminal, write } from './xterm-dump.mjs';

/** crates/kaava-supervisor/fixtures/ */
export const FIXTURES = new URL('../../../crates/kaava-supervisor/fixtures/', import.meta.url);
/** The newest lines an expectation keeps: more than the engine ever holds (its hot history is at
 * most 2 000 rows, plus 32 before they move to the cold history, plus the screen). */
export const KEPT_LINES = 2_048;
/** src/session.ts FULL_RESET: what a tab is given before a snapshot. */
export const FULL_RESET = '\x1bc\x1b[?25h';

const b64 = (s) => Buffer.from(s, 'utf8').toString('base64');
export const hash = (s) => createHash('sha256').update(s, 'utf8').digest('hex').slice(0, 8);

/** Runs a scenario; returns the canonical dump after every step, and the first step after which
 * xterm.js's buffer is inconsistent (`lines.length !== ybase + rows`), if one is: an alternate
 * buffer holding history (its `maxLength` is not shrunk while it is empty) that grows past its
 * `maxLength` on a resize drops lines `ybase` still counts. The viewport then covers lines that do
 * not exist (a print into one throws), which no grid can hold. */
export async function runChecked(scenario) {
  const t = makeTerminal(scenario.cols, scenario.rows);
  const dumps = [];
  let broken = null;
  for (const step of scenario.steps) {
    if (step.resize) t.resize(step.resize[0], step.resize[1]);
    else if (step.file) await feed(t, readFileSync(new URL(step.file, FIXTURES)));
    else await write(t, Buffer.from(step.write, 'base64'));
    dumps.push(canonical(t));
    const b = t._core._bufferService.buffer;
    if (broken === null && b.lines.length !== b.ybase + t.rows) broken = dumps.length - 1;
  }
  t.dispose();
  return { dumps, broken };
}

/** Runs a scenario; returns the canonical dump after every step. */
export async function run(scenario) {
  return (await runChecked(scenario)).dumps;
}

/** A dump as expectations: `total` lines, the newest `KEPT_LINES` + rows as hashes and flags. */
export function expectation(dump) {
  const all = dump.trimEnd().split('\n');
  const lines = all.filter((l) => l.startsWith('line '));
  const rows = Number(all[0].split(' ')[2]);
  const kept = lines.slice(-(KEPT_LINES + rows));
  return {
    total: lines.length,
    wrapped: kept.map((l) => l[5]).join(''),
    lines: kept.map((l) => hash(l.slice(7))).join(' '),
    state: all.filter((l) => !l.startsWith('line ')),
  };
}

/** The dump of a fresh terminal given FULL_RESET and `snapshot` at `cols` x `rows`. */
export async function drawSnapshot(snapshot, cols, rows) {
  const t = makeTerminal(cols, rows);
  await write(t, FULL_RESET);
  await write(t, snapshot);
  const dump = canonical(t);
  t.dispose();
  return dump;
}

export async function record(scenario) {
  const dumps = await run(scenario);
  return { ...scenario, expect: dumps.map(expectation) };
}

// ---------------------------------------------------------------------------------------------
// The scenarios. Each targeted one is named for the behaviour it pins.

const csi = (s) => `\x1b[${s}`;
const w = (s) => ({ write: b64(s) });
const r = (cols, rows) => ({ resize: [cols, rows] });
const lines = (n, f) => Array.from({ length: n }, (_, i) => f(i) + '\r\n').join('');
const RECORDED_SIZES = [r(80, 30), r(100, 24), r(60, 20), r(140, 40), r(200, 50), r(120, 30)];
const FLIPS = [r(2, 30), r(200, 30), r(2, 30), r(200, 30), r(120, 30)];

function widthSweep(from, to) {
  const out = [];
  for (let c = from; c !== to; c += from < to ? 1 : -1) out.push(c);
  out.push(to);
  return out;
}

export function scenarios() {
  const list = [];
  const add = (name, about, cols, rows, steps) => list.push({ name, about, cols, rows, steps });

  add('content_below_cursor_shrink_grow', 'The research case: history, then the cursor moved up to row 10 with content below it.', 120, 30, [
    w(lines(45, (i) => `line ${i} ` + (i % 3 === 0 ? 'x'.repeat(150) : i % 3 === 1 ? 'wide 日本語テキスト '.repeat(3) : 'short'))),
    w(csi('10;1H')),
    ...RECORDED_SIZES,
    w('typed here'),
    r(70, 25),
    r(130, 35),
  ]);

  add('cursor_line_wrapped_is_not_reflowed', "A long shell input line holding the cursor: a shrink truncates it, a grow does not join it; once the cursor leaves it, it reflows.", 100, 20, [
    w('PS C:\\> ' + 'Get-ChildItem -Recurse '.repeat(12)),
    r(60, 20),
    r(140, 20),
    r(100, 20),
    w('\r\ndone\r\n'),
    r(60, 20),
    r(150, 20),
  ]);

  add('rows_shrink_pops_blank_lines_below_cursor_first', 'Rows shrinking remove the lines below the cursor (content or not) before scrolling.', 80, 30, [
    w(lines(8, (i) => `row ${i}`)),
    r(80, 20),
    r(80, 5),
    w(csi('1;1H') + 'top'),
    r(80, 3),
    r(80, 10),
    w(csi('8;1H') + 'low'),
    r(80, 4),
  ]);

  add('rows_grow_pulls_from_scrollback_only_when_nothing_is_below', 'Rows growing pull lines back from the history only while no line is below the cursor.', 80, 10, [
    w(lines(30, (i) => `history ${i}`)),
    r(80, 20),
    w(csi('3;1H')),
    r(80, 30),
    r(80, 15),
    w(csi('15;1H')),
    r(80, 25),
  ]);

  const cjk = '日本語漢字テストかなカナ表示';
  add('wide_char_at_the_new_wrap_point', 'Wide chars at every new wrap point, narrowing then widening one column at a time.', 40, 10, [
    w(lines(4, (k) => 'a'.repeat(k) + cjk + cjk.slice(0, 6)) + 'cursor below'),
    ...widthSweep(39, 12).map((c) => r(c, 10)),
    ...widthSweep(13, 60).map((c) => r(c, 10)),
  ]);

  add('wide_char_spacer_at_old_wrap_point_rejoins', 'A wide char that did not fit left a null cell at the row end; widening joins across it.', 11, 6, [
    w('abcdefghij日本\r\nx'),
    r(20, 6),
    r(11, 6),
    r(12, 6),
    r(7, 6),
    r(30, 6),
  ]);

  const marks = 'ae\u0301b\u0308\u0323c 日\u0301';
  add('combining_marks_across_a_wrap_point', 'Combining marks on narrow and wide chars on both sides of wrap points.', 30, 8, [
    w(marks.repeat(9) + '\r\n' + 'x'.repeat(29) + 'e\u0301\u0302z\r\n'),
    ...[29, 27, 25, 31, 33, 60, 17, 30].map((c) => r(c, 8)),
  ]);

  add('written_spaces_vs_erased_cells_at_line_ends', "A line's length is its last written cell: written spaces count, erased cells do not.", 20, 10, [
    w('0123456789abcdefghij' + 'end   \r\n'),
    w('0123456789          next\r\n'),
    w('ab' + csi('5C') + 'cd\r\n'),
    w('abcdefghijklmnopqrst' + 'uvw' + csi('2D') + csi('K') + '\r\n'),
    w('ABCDEFGHIJKLMNOPQRST' + 'UV' + csi('3D') + csi('K') + '\r\n'),
    ...[30, 10, 15, 40, 20].map((c) => r(c, 10)),
  ]);

  add('background_only_trailing_cells', 'Cells with only a background (an EL with a colour) are not content: a reflow drops them.', 20, 8, [
    w(csi('44m') + 'blue line text that wraps over' + csi('K') + csi('0m') + '\r\n'),
    w(csi('41m') + 'abc' + csi('K') + csi('0m') + '\r\n'),
    w(csi('42m') + csi('2K') + csi('0m') + '\r\n'),
    w(csi('45m') + 'x'.repeat(25) + csi('K') + csi('0m') + '\r\n'),
    ...[10, 30, 15, 20, 7].map((c) => r(c, 8)),
  ]);

  add('alt_screen_does_not_reflow_but_main_does', 'Resized while the alternate screen is up: the main screen reflows under it, the alternate one does not.', 60, 12, [
    w(lines(10, (i) => `main ${i} ` + (i % 2 ? 'long '.repeat(15) : 'short'))),
    w(csi('?1049h') + lines(5, (i) => `alt ${i} ` + 'z'.repeat(50)) + 'alt wide 日本'),
    r(40, 12),
    r(80, 10),
    r(30, 15),
    w('after'),
    r(70, 12),
    w(csi('?1049l')),
    r(50, 12),
    r(90, 12),
  ]);

  add('saved_cursor_follows_reflow', 'DECSC, then reflows above and below the saved row, then DECRC.', 40, 12, [
    w(lines(6, (i) => `${i} ` + 'saved '.repeat(16))),
    w(csi('8;5H') + '\x1b7' + csi('1;1H')),
    r(20, 12),
    w('\x1b8X'),
    r(80, 12),
    w('\x1b8Y'),
    r(30, 6),
    w('\x1b8Z'),
    r(45, 14),
    w('\x1b8W'),
  ]);

  add('pending_wrap_at_resize', 'A resize clears a pending wrap: the cursor goes to the last column (or stays, columns growing).', 20, 5, [
    w('x'.repeat(20)),
    r(20, 8),
    w('a\r\n' + 'y'.repeat(20)),
    r(25, 8),
    w('b' + 'z'.repeat(25)),
    r(10, 8),
    w('c'),
  ]);

  add('scroll_region_reset_by_resize', 'A resize resets the scroll region to the whole screen.', 30, 10, [
    w(lines(9, (i) => `${i} region test`) + 'nine'),
    w(csi('3;7r') + csi('7;1H') + '\n\nin region'),
    r(30, 12),
    w(csi('12;1H') + '\n\n\nafter'),
    r(25, 10),
    w(csi('2;4r') + csi('4;1H') + '\n'),
    r(40, 10),
  ]);

  const frame = (f, width) => csi('?2026h') + (f ? csi('6A') + '\r' : '') +
    lines(6, (i) => csi('2K') + `frame ${f} row ${i} ` + (i === 2 ? '─'.repeat(width + 5) : '│ status ✓')) + csi('?2026l');
  add('ink_redraw_region_then_resize', 'An Ink-like 6-row frame redrawn in place with CUU, resized between frames.', 60, 15, [
    w(lines(4, (i) => `header ${i}`) + frame(0, 60)),
    w(frame(1, 60)),
    r(40, 15),
    w(frame(2, 40)),
    r(80, 15),
    w(frame(3, 80)),
    r(50, 10),
  ]);

  add('minimum_size_clamp', "Sizes below xterm.js's minimum (2 x 1) are clamped; a resize to the same clamped size still runs.", 1, 1, [
    w('abc'),
    r(1, 1),
    w('de'),
    r(1, 1),
    w('f'),
    r(3, 2),
    r(0, 0),
    w('gh'),
  ]);

  for (const name of ['claude-like', 'flood-tail', 'torture']) {
    add(`recorded_${name}`, `The recorded ${name} session, through Task 6's resize sequence.`, 120, 30, [{ file: `vt/${name}.bin` }, ...RECORDED_SIZES]);
    add(`recorded_${name}_flips`, `The recorded ${name} session, flipped between 2 and 200 columns.`, 120, 30, [{ file: `vt/${name}.bin` }, ...FLIPS]);
  }
  // The one known difference (the plan's Risks, 5: histories over 10 000 lines). The flood fills
  // xterm.js's buffer, and its ring has wrapped (`CircularList._startIndex` > 0). Narrowing to 2
  // columns then grows the buffer past `maxLength`. `_reflowSmaller`'s batched insert writes past
  // index 0, and `lines.set(-k)` lands on the newest rows: xterm.js overwrites its own bottom rows
  // (the cursor's line included) with rows of its oldest lines. Those are lines the engine keeps
  // only as cold text, and the ring offset depends on the reference's whole history, so the
  // engine cannot reproduce it. It keeps its rows in order instead. The same full buffer makes
  // `savedY` grow by the rows added to every line, cold ones included, until it stops at the last
  // row. The test requires this step to differ and stops comparing there.
  list.find((s) => s.name === 'recorded_flood-tail_flips').known = {
    step: 1,
    why: "xterm.js's full, wrapped buffer overflows on narrowing and overwrites its own bottom rows; savedY counts rows added to cold lines",
  };
  return list;
}

// ---------------------------------------------------------------------------------------------

const scenarioFile = (name) => new URL(`reflow/${name}.json`, FIXTURES);
const save = (at, s) => writeFileSync(at, JSON.stringify(s, null, 1) + '\n');

async function serve() {
  // xterm.js can throw from a parse it runs on a timer (a write queued behind another): that
  // fails the request in flight instead of ending the server.
  let failCurrent = () => {};
  process.on('uncaughtException', (e) => failCurrent(e));
  const rl = createInterface({ input: process.stdin, crlfDelay: Infinity });
  for await (const line of rl) {
    if (!line.trim()) continue;
    const req = JSON.parse(line);
    let reply;
    let timer;
    const timeout = new Promise((_, fail) => {
      timer = setTimeout(() => fail(new Error('timed out')), 20_000);
      failCurrent = fail;
    });
    try {
      const work = req.scenario
        ? runChecked(req.scenario)
        : req.record
          ? record(req.record).then((scenario) => ({ scenario }))
          : drawSnapshot(Buffer.from(req.snapshot, 'base64'), req.cols, req.rows).then((dump) => ({ dump }));
      reply = await Promise.race([work, timeout]);
    } catch (e) {
      reply = { error: String(e && e.stack ? e.stack : e) };
    } finally {
      clearTimeout(timer);
    }
    process.stdout.write(JSON.stringify(reply) + '\n');
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [cmd, arg, step] = process.argv.slice(2);
  if (cmd === 'generate') {
    for (const s of scenarios()) {
      save(scenarioFile(s.name), await record(s));
      console.log(s.name);
    }
  } else if (cmd === 'record') {
    const s = JSON.parse(readFileSync(arg, 'utf8'));
    delete s.expect;
    save(arg, await record(s));
  } else if (cmd === 'show') {
    const dumps = await run(JSON.parse(readFileSync(arg, 'utf8')));
    process.stdout.write(dumps[Number(step)]);
  } else if (cmd === 'serve') {
    await serve();
  } else {
    console.error('usage: reflow-scenarios.mjs generate | record <file.json> | show <file.json> <step> | serve');
    process.exit(2);
  }
}
