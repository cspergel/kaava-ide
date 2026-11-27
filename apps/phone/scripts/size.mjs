// PH11, the phone app's weight (the phone companion plan, §3): builds the app (`vite build`, into a
// temporary folder) and reads its sizes, gzip level 9, in KB of 1 000 bytes, as K7 does.
//
//   pnpm size        prints the sizes, and exits 1 if one is over its budget
//
// - **First screen**: index.html, the entry script with every chunk it imports statically, and the
//   CSS. The plan's gate is 120 KB; this app holds itself to 60 KB.
// - **Each lazy chunk** (the review, Peek) alone: 8 KB.
// src/size.test.ts runs the same build and holds the same budgets, plus what stays out of the first
// screen, and what is in the built files (no network but this origin).
import { mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));

export const BUDGETS = { firstScreen: 60_000, chunk: 8_000 };

const nameOf = (file) => path.basename(file).replace(/-[\w-]{8}\.(js|css)$/, '');
const idOf = (id) => path.relative(path.dirname(path.dirname(root)), id.replace(/\?.*$/, '')).split(path.sep).join('/');

/** Builds into a temporary folder; returns the sizes, each chunk's modules, and every built file's text. */
export async function measure() {
  const { build } = await import('vite');
  const outDir = mkdtempSync(path.join(tmpdir(), 'kaava-phone-size-'));
  const modules = {};
  const statics = {};
  const env = process.env.NODE_ENV;
  process.env.NODE_ENV = 'production';
  try {
    await build({
      root,
      mode: 'production',
      configFile: path.join(root, 'vite.config.ts'),
      logLevel: 'silent',
      build: { outDir, emptyOutDir: true },
      plugins: [
        {
          name: 'kaava-phone:size',
          generateBundle(_o, bundle) {
            for (const chunk of Object.values(bundle)) {
              if (chunk.type !== 'chunk') continue;
              modules[nameOf(chunk.fileName)] = Object.keys(chunk.modules).map(idOf);
              statics[nameOf(chunk.fileName)] = chunk.imports.map(nameOf);
            }
          },
        },
      ],
    });
    const files = {};
    const walk = (dir, rel = '') => {
      for (const f of readdirSync(dir, { withFileTypes: true })) {
        if (f.isDirectory()) walk(path.join(dir, f.name), `${rel}${f.name}/`);
        else files[`${rel}${f.name}`] = readFileSync(path.join(dir, f.name));
      }
    };
    walk(outDir);
    const gz = (b) => gzipSync(b, { level: 9 }).length;
    const sizes = {};
    for (const [f, b] of Object.entries(files)) if (f.startsWith('assets/')) sizes[f.endsWith('.css') ? `${nameOf(f)}.css` : nameOf(f)] = gz(b);
    const first = ['index', ...(statics.index ?? [])];
    const firstScreen = gz(files['index.html']) + first.reduce((n, c) => n + sizes[c], 0) + Object.entries(sizes).filter(([n]) => n.endsWith('.css')).reduce((n, [, s]) => n + s, 0);
    const chunks = Object.fromEntries(Object.entries(sizes).filter(([n]) => !n.endsWith('.css') && !first.includes(n)));
    const text = Object.fromEntries(Object.entries(files).filter(([f]) => /\.(js|css|html|webmanifest|svg)$/.test(f)).map(([f, b]) => [f, b.toString('utf8')]));
    return { firstScreen, chunks, sizes, modules, statics, text };
  } finally {
    if (env === undefined) delete process.env.NODE_ENV;
    else process.env.NODE_ENV = env;
    rmSync(outDir, { recursive: true, force: true });
  }
}

export function overBudget(m) {
  const over = [];
  if (m.firstScreen > BUDGETS.firstScreen) over.push(`first screen ${kb(m.firstScreen)} > ${kb(BUDGETS.firstScreen)}`);
  for (const [n, s] of Object.entries(m.chunks)) if (s > BUDGETS.chunk) over.push(`${n} ${kb(s)} > ${kb(BUDGETS.chunk)}`);
  return over;
}

export const kb = (n) => `${(n / 1000).toFixed(2)} KB`;

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const m = await measure();
  console.log(`${'first screen (html + entry + css, gzip 9)'.padEnd(48)} ${kb(m.firstScreen).padStart(10)} / ${kb(BUDGETS.firstScreen)}`);
  for (const [n, s] of Object.entries(m.chunks)) console.log(`${`  ${n} (gzip 9)`.padEnd(48)} ${kb(s).padStart(10)} / ${kb(BUDGETS.chunk)}`);
  const over = overBudget(m);
  if (over.length > 0) {
    console.error(`\nPH11 FAIL: ${over.join('; ')}`);
    process.exit(1);
  }
  console.log('\nPH11 PASS');
}
