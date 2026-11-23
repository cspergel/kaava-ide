// xterm.js 6's unicode11 widths as ranges: the supervisor's engine uses exactly these (a different
// width shifts the rest of the row in a snapshot). The table is
// crates/kaava-supervisor/fixtures/unicode11-widths.txt, turned into Rust by that crate's build.rs.
//   node scripts/dump-widths.mjs           rewrites the fixture
//   node scripts/dump-widths.mjs --stdout  prints it (src/widths.test.ts compares the two)
import { writeFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';
import headless from '@xterm/headless';
import { Unicode11Addon } from '@xterm/addon-unicode11';

const { Terminal } = headless;
export const FIXTURE = new URL('../../../crates/kaava-supervisor/fixtures/unicode11-widths.txt', import.meta.url);

/** The fixture's text: `start end width` (hex, inclusive) for every run of equal widths. */
export function widthTable() {
  const t = new Terminal({ allowProposedApi: true });
  t.loadAddon(new Unicode11Addon());
  t.unicode.activeVersion = '11';
  const w = (cp) => t._core.unicodeService.wcwidth(cp);
  let out = '# xterm.js 6.0.0 + addon-unicode11 0.9.0 wcwidth (apps/desktop/scripts/dump-widths.mjs)\n';
  for (let cp = 0, start = 0; cp <= 0x110000; cp++) {
    if (cp === 0x110000 || w(cp) !== w(start)) {
      out += `${start.toString(16)} ${(cp - 1).toString(16)} ${w(start)}\n`;
      start = cp;
    }
  }
  t.dispose();
  return out;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  if (process.argv.includes('--stdout')) process.stdout.write(widthTable());
  else writeFileSync(FIXTURE, widthTable());
}
