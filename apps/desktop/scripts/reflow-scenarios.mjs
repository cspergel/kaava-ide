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
//       {"scenario": {...}, "then": <base64, optional>}
//                                                 -> {"dumps": [<canonical dump after each step>],
//                                                     "broken": <the first step after which
//                                                     xterm.js's buffer is inconsistent, or null>,
//                                                     "then": <the dump after `then` is written
//                                                     at the end>}
//       {"record": {...}}                         -> {"scenario": <it, with its expectations>}
//       {"snapshot": <base64>, "cols": C, "rows": R, "then": <base64, optional>}
//                                                 -> {"dump": <dump of a fresh terminal given
//                                                        FULL_RESET and the snapshot at C x R>,
//                                                     "then": <its dump after `then` is written>}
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
export async function runChecked(scenario, then) {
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
  let after = null;
  if (then) {
    await write(t, then);
    after = canonical(t);
  }
  t.dispose();
  return { dumps, broken, then: after };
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
export async function drawSnapshot(snapshot, cols, rows, then) {
  const t = makeTerminal(cols, rows);
  await write(t, FULL_RESET);
  await write(t, snapshot);
  const dump = canonical(t);
  if (then) await write(t, then);
  const after = then ? canonical(t) : null;
  t.dispose();
  return then ? { dump, then: after } : dump;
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

  add('decaln_fills_the_alternate_screens_whole_rows', "DECALN fills each row's whole length (an alternate screen narrowed keeps its cells past the width), with the pen, from the cursor homed.", 10, 4, [
    w(csi('?1049h') + 'abcdefghij' + 'klmnopqrst' + csi('3;1H') + 'é'.repeat(10)),
    r(6, 4),
    w(csi('1;32;44m') + '\x1b#8' + csi('0m')),
    r(10, 4),
    w('x'),
    w(csi('?1049l')),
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
  // Fixed-size differentials (no resize): the review of Tasks 1-5 found these divergences of the
  // parser from xterm.js (isWrapped, combining marks, C1 controls and OSC ends, modes); each is
  // pinned here. [name, stream, cols, rows].
  const ST = '\x1b\x5c';
  const parserCases = [
  ['wide_overwrite_keeps_wrapline', 'abcdefgh日X\x1b[1;9Hy\x1b[3;1H', 10, 4],
  ['combining_after_sgr', 'e\x1b[1ḿz', 10, 3],
  ['combining_at_col0', '\ŕa', 10, 3],
  ['combining_after_cuf', 'ab\x1b[2Ć', 10, 3],
  ['interior_bg_erase', '\x1b[44m\x1b[2K\x1b[0m\x1b[5Gx\r\n', 10, 3],
  ['el_after_pending_wrap', '0123456789\x1b[K', 10, 3],
  ['tab_cells', 'a\tb\r\n', 20, 3],
  ['title_with_c1_st', '\x1b]2;ab\u009cXYZ\x07hi', 10, 3],
  ['title_trailing_space', '\x1b]2;  title  \x07', 10, 3],
  ['cursor_blink_12l', '\x1b[?12l', 10, 3],
  ['cursor_blink_12h', '\x1b[?12h', 10, 3],
  ['decscusr_0', '\x1b[0 q', 10, 3],
  ['alt47', 'main\x1b[?47halt', 10, 3],
  ['alt1047', 'main\x1b[?1047halt', 10, 3],
  ['mouse_1005_then_1006_then_1005', '\x1b[?1006h\x1b[?1005h', 10, 3],
  ['mouse_1006_off', '\x1b[?1006h\x1b[?1000h\x1b[?1006l', 10, 3],
  ['sgr6_rapid_blink', '\x1b[6mx', 10, 3],
  ['sgr21', '\x1b[21mx\x1b[24my', 10, 3],
  ['sgr_overline', '\x1b[53mx\x1b[55my', 10, 3],
  ['sgr_ul_colon', '\x1b[4:0mx\x1b[4:2my\x1b[58:2::1:2:3mz', 10, 3],
  ['sgr_dim_bold_22', '\x1b[1;2mx\x1b[22my', 10, 3],
  ['sgr_reverse_hidden', '\x1b[7;8mx\x1b[27;28my', 10, 3],
  ['scroll_region_origin', '\x1b[2;4r\x1b[?6h\x1b[2;3Hx', 10, 5],
  ['saved_cursor', '\x1b[3;4H\x1b[31m\x1b7\x1b[0m\x1b[H', 10, 5],
  ['charset_line_drawing', '\x1b(0qqq\x1b(B', 10, 3],
  ['charset_so', '\x1b)0\x0eqq', 10, 3],
  ['charset_saved_g1', '\x1b)0\x0e\x1b7\x0f\x1b(B', 10, 3],
  ['app_cursor_keypad', '\x1b[?1h\x1b=', 10, 3],
  ['bracketed_focus', '\x1b[?2004h\x1b[?1004h', 10, 3],
  ['insert_lnm', '\x1b[4h\x1b[20h', 10, 3],
  ['nowrap', '\x1b[?7l0123456789abc', 10, 3],
  ['hidden_cursor', '\x1b[?25l', 10, 3],
  ['alt_with_history', 'a\r\nb\r\nc\r\nd\r\ne\r\nf\r\n\x1b[31m\x1b[?1049h\x1b[44malt\x1b[2;2H', 10, 3],
  ['pending_wrap_wide', '12345678日', 10, 3],
  ['pending_wrap_nowrap', '\x1b[?7l0123456789', 10, 3],
  ['leading_spacer', '123456789日x', 10, 3],
  ['decaln', '\x1b#8', 5, 3],
  ['rep', 'a\x1b[5b', 10, 3],
  ['ech_wrapline', '0123456789ab\x1b[1;10H\x1b[X', 10, 3],
  ['dch_wrapline', '0123456789ab\x1b[1;1H\x1b[P', 10, 3],
  ['ich_wrapline', '0123456789ab\x1b[1;1H\x1b[@', 10, 3],
  ['el2_wrapped', '0123456789ab\x1b[2;1H\x1b[2K', 10, 3],
  ['c1_csi_in_text', 'a\u009b31mb', 10, 3],
  ['c1_nel', 'a\u0085b', 10, 3],
  ['invalid_utf8', 'a\xffb', 10, 3],
  ['zwj_family', '\u{1F468}‍\u{1F469}x', 10, 3],
  ['vs16', '❤️x', 10, 3],
  ['vs16_after_sgr', '❤\x1b[0m️x', 10, 3],
  ['bg_trailing', '\x1b[41mab\x1b[K\x1b[0m\r\n', 10, 3],
  ['tab_stops_custom', '\x1b[3g\x1b[5G\x1bH\r\tx', 20, 3],
  ['erase_bg_then_wrap', '\x1b[42m0123456789\x1b[0mab', 10, 3],
  ['deccolm?', '\x1b[?3h', 10, 3],
  ['deccolm', '\x1b[?3h', 10, 3],
  ['reverse_wrap_45', '\x1b[?45h', 10, 3],
  ['ris_inside', 'abc\x1bcdef', 10, 3],
  ['csi_S_scroll_up', 'a\r\nb\r\nc\x1b[2S', 10, 3],
  ['csi_T_scroll_down', 'a\r\nb\r\nc\x1b[2T', 10, 3],
  ['decstr', '\x1b[?1h\x1b[!p', 10, 3],
  ['title_inject_ed2', 'line1\r\nline2\x1b]2;ok\u009c\u009b2J\x07', 10, 3],
  ['title_inject_mouse', '\x1b]2;ok\u009c\u009b?1000h\x07', 10, 3],
  ['link_inject_per_row', '\x1b]8;;http://x/\u009cZ' + ST + 'abcdefghijklmn\x1b]8;;' + ST, 10, 3],
  ['osc_can_terminated', '\x1b]2;cantitle\x18x', 10, 3],
  ['osc8_can', '\x1b]8;;http://y\x18ab', 10, 3],
  ['osc8_id', '\x1b]8;id=a;http://e/1' + ST + 'ab\x1b]8;;' + ST + 'c', 10, 3],
  ['osc8_id_alacritty', '\x1b]8;id=x_alacritty;http://e/1' + ST + 'ab\x1b]8;;' + ST + 'c', 10, 3],
  ['osc8_semicolon_uri', '\x1b]8;;http://e/a;b' + ST + 'ab\x1b]8;;' + ST + 'c', 10, 3],
  ['osc8_c1_uri', '\x1b]8;;http://e/\u009d52;c;SGk=' + ST + 'ab\x1b]8;;' + ST + 'c', 10, 3],
  ['osc8_params_colon', '\x1b]8;foo=1:id=k;http://e/1' + ST + 'ab\x1b]8;;' + ST, 10, 3],
  ['title_osc0', '\x1b]0;zero\x07', 10, 3],
  ['title_reset_empty', '\x1b]2;t\x07\x1b]2;\x07', 10, 3],
  ['title_utf8', '\x1b]2;日本 ✓\x07', 10, 3],
  ['saved_cursor_pending_wrap', '0123456789\x1b7\x1b[H', 10, 3],
  ['decsc_in_alt', 'm\x1b[?1049h\x1b[2;2H\x1b7\x1b[H', 10, 3],
  ['scroll_region_saved_origin', '\x1b[2;3r\x1b[?6h\x1b7\x1b[?6l', 10, 5],
  ['sgr_256_low', '\x1b[38;5;3mx\x1b[33my', 10, 3],
  ['bright_bg', '\x1b[101mx\x1b[0m', 10, 3],
  ['fg_bg_default_explicit', '\x1b[31;39mx', 10, 3],
  ['ul_color_no_ul', '\x1b[58;5;3mx\x1b[4my', 10, 3],
  ['link_wrapped_rows', '\x1b]8;id=q;http://z' + ST + '0123456789abc\x1b]8;;' + ST, 10, 3],
  ['pending_wrap_link', '\x1b]8;;http://z' + ST + '0123456789', 10, 3],
  ['pending_wrap_after_sgr', '0123456789\x1b[31m', 10, 3],
  ['pending_wrap_g0_drawing', '\x1b(0qqqqqqqqqq', 10, 3],
  ['wrap_into_erased_row_bg', '0123456789\x1b[44m\x1b[K\x1b[0m', 10, 3],
  ['wrap_then_bgrow', '\x1b[45m0123456789\x1b[0m\r\n', 10, 3],
  ['hidden_alt_cursor', '\x1b[?1049h\x1b[?25l', 10, 3],
  ['region_alt', '\x1b[?1049h\x1b[2;3r', 10, 5],
  ['lnm_crlf', '\x1b[20ha\nb', 10, 3],
  ['bs_at_pending_wrap', '0123456789\x08x', 10, 3],
  ['blink_cursor_then_decscusr', '\x1b[?12h\x1b[4 q', 10, 3],
  ['wide_spacer_wrapline_bg', '\x1b[44m12345678日\x1b[0mX\x1b[1;9Hy', 10, 3],
    ['origin_reset_homes', '\x1b[2;4r\x1b[?6h\x1b[2;2Hx\x1b[?6l', 10, 5],
    ['save_restore_1048', '\x1b[2;3H\x1b[?1048h\x1b[H\x1b[?1048lx', 10, 3],
    ['reverse_wrap_over_soft_wrap', '\x1b[?45h0123456789ab\x08\x08\x08x', 10, 3],
    ['decstr_resets_modes', '\x1b[?1h\x1b[?2004h\x1b[3 q\x1b[31m\x1b[2;3r\x1b[2;2H\x1b7\x1b[!px\x1b8y', 10, 5],
    ['inverted_region_ignored', '\x1b[6;7r\x1b[3;3Hx', 10, 5],
    ['lnm_line_feed', '\x1b[20habc\ndef\x1b[20l\nghi', 10, 4],
  ];
  for (const [name, stream, cols, rows] of parserCases) add(`parser_${name.replace(/\W/g, '_')}`, 'A fixed-size differential (the review of Tasks 1-5).', cols, rows, [w(stream)]);
  add('region_after_resize', 'A scroll region past the screen after a resize is clamped, never inverted.', 10, 10, [
    w('\x1b[5;10r\x1b[10;1Hbottom'),
    r(10, 6),
    w('\x1b[7;9rx\x1b[5;6ry\n\n\n'),
  ]);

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
      const then = req.then ? Buffer.from(req.then, 'base64') : undefined;
      const work = req.scenario
        ? runChecked(req.scenario, then)
        : req.record
          ? record(req.record).then((scenario) => ({ scenario }))
          : drawSnapshot(Buffer.from(req.snapshot, 'base64'), req.cols, req.rows, then).then((d) => (then ? d : { dump: d }));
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
