// What xterm.js 6.0.0 answers to terminal queries, recorded from @xterm/headless with the options
// Kaava's terminals use (main.ts `TERMINAL_OPTIONS`: `cursorBlink` on; scrollback, unicode11).
// The supervisor answers the queries in output no client sees from its own engine (vt.rs
// `reply`), and must send exactly what xterm.js would have: crates/kaava-supervisor's
// `replies_match_xterm_js` replays every case through a session and compares the bytes.
//   node scripts/dump-replies.mjs            writes crates/kaava-supervisor/fixtures/xterm-replies.json
//   node scripts/dump-replies.mjs --stdout   prints it (src/replies.test.ts compares the two)
//
// A case is a terminal size and steps: `{ write: string }` (UTF-8, so `\u009b` is the C1 CSI as
// a program writes it: C2 9B) or `{ resize: [cols, rows] }`; `replies` is everything xterm.js sent
// (`onData`), in order.
import { writeFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';
import headless from '@xterm/headless';
import { Unicode11Addon } from '@xterm/addon-unicode11';

const { Terminal } = headless;
const FIXTURE = new URL('../../../crates/kaava-supervisor/fixtures/xterm-replies.json', import.meta.url);

const w = (write) => ({ write });
const rqm = (p, ansi = false) => `\x1b[${ansi ? '' : '?'}${p}$p`;
const set = (p, on, ansi = false) => `\x1b[${ansi ? '' : '?'}${p}${on ? 'h' : 'l'}`;
/** The mode asked, set, asked, reset and asked. */
const cycle = (p, ansi = false) => rqm(p, ansi) + set(p, true, ansi) + rqm(p, ansi) + set(p, false, ansi) + rqm(p, ansi);

const PRIVATE = [1, 2, 3, 5, 6, 7, 8, 9, 12, 25, 45, 47, 66, 67, 1000, 1001, 1002, 1003, 1004, 1005, 1006, 1007, 1015, 1016, 1047, 1048, 1049, 2004, 2026, 9001];
const ANSI = [1, 2, 3, 4, 12, 20, 34];
const tenLines = Array.from({ length: 10 }, (_, i) => `line ${i}`).join('\r\n');

export function cases() {
  return [
    // CPR (DSR 6) and DECXCPR, from the cursor at that point in the stream.
    { name: 'cpr_after_text', cols: 80, rows: 24, steps: [w('abc\x1b[6ndef\x1b[6n')] },
    { name: 'cpr_pending_wrap', cols: 10, rows: 10, steps: [w('0123456789\x1b[6n')] },
    { name: 'cpr_pending_wrap_autowrap_off', cols: 10, rows: 10, steps: [w('\x1b[?7l0123456789ab\x1b[6n')] },
    { name: 'cpr_origin_mode_is_absolute', cols: 10, rows: 10, steps: [w('\x1b[3;8r\x1b[?6h\x1b[2;3H\x1b[6n\x1b[?6n')] },
    { name: 'cpr_private', cols: 80, rows: 24, steps: [w('\x1b[2;5H\x1b[?6n\x1b[?5n\x1b[?15n')] },
    { name: 'cpr_first_parameter_counts', cols: 80, rows: 24, steps: [w('\x1b[3;4H\x1b[6;1n\x1b[0;6n\x1b[n\x1b[2;2H\x1b[6:1n\x1b[>6n')] },
    { name: 'cpr_scrolled', cols: 20, rows: 5, steps: [w(`${tenLines}\x1b[6n`)] },
    { name: 'cpr_alt_screen', cols: 80, rows: 24, steps: [w('\x1b[5;5Hx\x1b[?1049h\x1b[6n\x1b[2;2H\x1b[6n\x1b[?1049l\x1b[6n')] },
    {
      name: 'cpr_after_resize',
      cols: 20,
      rows: 5,
      steps: [w(`${tenLines}\x1b[2;15HX`), { resize: [10, 5] }, w('\x1b[6n'), { resize: [30, 8] }, w('\x1b[6n')],
    },
    {
      name: 'cpr_after_resize_with_content_below_the_cursor',
      cols: 20,
      rows: 8,
      steps: [w(`${'w'.repeat(35)}\r\n${tenLines}\x1b[3;1H`), { resize: [12, 6] }, w('\x1b[6n'), { resize: [40, 10] }, w('\x1b[6n')],
    },
    { name: 'cpr_c1', cols: 80, rows: 24, steps: [w('ab\u009b6n\u009b?6n\u009b5n')] },
    // Strings: their text is no query; ESC and the C1 CSI end an OSC (xterm.js's parser).
    { name: 'cpr_inside_strings', cols: 80, rows: 24, steps: [w('\x1b]2;[6n\x07\x1bP[6n\x1b\\x\x1b]2;t\x1b[6n\x1b]2;u\u009b6n\x07')] },
    // DSR 5.
    { name: 'dsr_status', cols: 80, rows: 24, steps: [w('\x1b[5n\x1b[5;6n\x1b[?5n\x1b[0n')] },
    // DA1, as the supervisor has always answered it.
    { name: 'da1', cols: 80, rows: 24, steps: [w('\x1b[c\x1b[0c\x1b[1c\x1b[?1;2c\x1b[0;1c\x1b[0:1c')] },
    // DECRQM: every mode, asked before, while and after it is set.
    ...PRIVATE.map((p) => ({ name: `decrqm_private_${p}`, cols: 80, rows: 24, steps: [w(cycle(p))] })),
    ...ANSI.map((p) => ({ name: `decrqm_ansi_${p}`, cols: 80, rows: 24, steps: [w(cycle(p, true))] })),
    { name: 'decrqm_parameters', cols: 80, rows: 24, steps: [w('\x1b[?1h\x1b[?1;2$p\x1b[?$p\x1b[4h\x1b[4;7$p\x1b[$p\x1b[?65535$p\x1b[?99999999999$p\x1b[?1:2$p\x1b[;?1$p')] },
    { name: 'decrqm_c1', cols: 80, rows: 24, steps: [w('\x1b[?2004h\u009b?2004$p\u009b4$p')] },
    {
      name: 'decrqm_mouse_protocols_are_one',
      cols: 80,
      rows: 24,
      steps: [w(`${set(1003, true)}${set(1000, false)}${rqm(1003)}${rqm(1000)}${set(1002, true)}${set(1000, true)}${rqm(1002)}${rqm(1000)}${set(9, true)}${rqm(1000)}${rqm(9)}${set(1003, false)}${rqm(9)}`)],
    },
    {
      name: 'decrqm_mouse_encodings',
      cols: 80,
      rows: 24,
      steps: [w(`${set(1006, true)}${set(1016, true)}${rqm(1006)}${rqm(1016)}${set(1006, false)}${rqm(1016)}${set(1006, true)}${set(1016, false)}${rqm(1006)}${set(1005, true)}${rqm(1006)}`)],
    },
    {
      name: 'decrqm_after_ris',
      cols: 80,
      rows: 24,
      steps: [w(`${set(2004, true)}${set(1000, true)}${set(1006, true)}${set(2026, true)}${set(4, true, true)}${set(12, false)}${set(1049, true)}\x1bc${[2004, 1000, 1006, 2026, 12, 1049].map((p) => rqm(p)).join('')}${rqm(4, true)}`)],
    },
    // xterm.js 6's RIS leaves a hidden cursor hidden (session.ts `FULL_RESET` shows it again).
    { name: 'decrqm_after_ris_cursor_hidden', cols: 80, rows: 24, steps: [w(`${set(25, false)}\x1bc${rqm(25)}${set(25, true)}\x1bc${rqm(25)}`)] },
    {
      name: 'decrqm_after_decstr',
      cols: 80,
      rows: 24,
      steps: [w(`${set(25, false)}${set(6, true)}${set(4, true, true)}${set(2004, true)}${set(2026, true)}${set(7, false)}${set(1, true)}${set(66, true)}${set(1000, true)}\x1b[!p${[25, 6, 2004, 2026, 7, 1, 66, 1000].map((p) => rqm(p)).join('')}${rqm(4, true)}`)],
    },
    { name: 'decrqm_cursor_blink_and_decscusr', cols: 80, rows: 24, steps: [w(`\x1b[3 q${rqm(12)}\x1b[2 q${rqm(12)}${set(12, false)}\x1b[1 q${rqm(12)}\x1b[0 q${rqm(12)}`)] },
    { name: 'decrqm_alt_screens', cols: 80, rows: 24, steps: [w(`${set(47, true)}${rqm(1049)}${rqm(1047)}${set(47, false)}${set(1047, true)}${rqm(47)}${set(1047, false)}${rqm(47)}`)] },
    { name: 'decrqm_lnm_and_insert', cols: 80, rows: 24, steps: [w(`\x1b[20h\x1b[4h${rqm(20, true)}${rqm(4, true)}\x1b[20;4l${rqm(20, true)}${rqm(4, true)}`)] },
    { name: 'decrqm_multiple_modes_set_at_once', cols: 80, rows: 24, steps: [w(`\x1b[?1;2004;1004h${rqm(1)}${rqm(2004)}${rqm(1004)}\x1b[?2004;1l${rqm(1)}${rqm(2004)}`)] },
    { name: 'decrqm_sync_update', cols: 80, rows: 24, steps: [w(`${set(2026, true)}${rqm(2026)}text${set(2026, false)}${rqm(2026)}`)] },
  ];
}

/** Runs one case in a terminal as Kaava's; resolves to everything it sent. */
export async function replies(c) {
  const t = new Terminal({ cols: c.cols, rows: c.rows, scrollback: 10_000, cursorBlink: true, allowProposedApi: true });
  t.loadAddon(new Unicode11Addon());
  t.unicode.activeVersion = '11';
  let sent = '';
  t.onData((d) => (sent += d));
  for (const step of c.steps) {
    if (step.resize) t.resize(step.resize[0], step.resize[1]);
    else await new Promise((done) => t.write(step.write, done));
  }
  t.dispose();
  return sent;
}

export async function fixture() {
  const out = [];
  for (const c of cases()) out.push({ ...c, replies: await replies(c) });
  return JSON.stringify(out, null, 1) + '\n';
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const text = await fixture();
  if (process.argv.includes('--stdout')) process.stdout.write(text);
  else writeFileSync(FIXTURE, text);
}
