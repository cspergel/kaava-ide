import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

// The supervisor answers the queries in output no client sees with the replies xterm.js would
// send (crates/kaava-supervisor/src/vt.rs `reply`), held to this committed recording of xterm.js's
// own (`replies_match_xterm_js` in session.rs). After an xterm.js upgrade, rerun
// `node scripts/dump-replies.mjs`, then the Rust test.
const FIXTURE = fileURLToPath(new URL('../../../crates/kaava-supervisor/fixtures/xterm-replies.json', import.meta.url));
const SCRIPT = fileURLToPath(new URL('../scripts/dump-replies.mjs', import.meta.url));

describe('xterm.js reply fixture', () => {
  it('equals what the installed xterm.js answers', () => {
    const now = execFileSync(process.execPath, [SCRIPT, '--stdout'], { encoding: 'utf8' });
    const committed = readFileSync(FIXTURE, 'utf8');
    expect(JSON.parse(now).length).toBeGreaterThan(50);
    expect(committed).toBe(now);
  });

  it('records the replies that need the screen and the modes', () => {
    const cases: Array<{ name: string; replies: string }> = JSON.parse(readFileSync(FIXTURE, 'utf8'));
    const reply = (name: string) => cases.find((c) => c.name === name)?.replies;
    expect(reply('cpr_after_text')).toBe('\x1b[1;4R\x1b[1;7R');
    expect(reply('cpr_pending_wrap')).toBe('\x1b[1;11R'); // xterm.js's x is cols while a wrap is pending
    expect(reply('cpr_c1')).toBe('\x1b[1;3R\x1b[?1;3R\x1b[0n'); // the C1 CSI (U+009B) is a CSI
    expect(reply('decrqm_private_2026')).toBe('\x1b[?2026;2$y\x1b[?2026;1$y\x1b[?2026;2$y');
    expect(reply('decrqm_private_12')).toBe('\x1b[?12;1$y\x1b[?12;1$y\x1b[?12;2$y'); // cursorBlink starts on
  });

  // `?12` reports xterm.js's `cursorBlink` option, which Kaava's terminals start with on: the
  // fixture is recorded with it, and the supervisor answers as if it were.
  it("is recorded with the cursorBlink option Kaava's terminals have", () => {
    const main = readFileSync(fileURLToPath(new URL('./main.ts', import.meta.url)), 'utf8');
    const options = main.slice(main.indexOf('const TERMINAL_OPTIONS'), main.indexOf('};', main.indexOf('const TERMINAL_OPTIONS')));
    expect(options).toMatch(/cursorBlink: true/);
    expect(readFileSync(SCRIPT, 'utf8')).toMatch(/cursorBlink: true/);
  });
});
