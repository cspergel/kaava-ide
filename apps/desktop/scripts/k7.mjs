// K7, the bundle gate (docs/plans/2026-11-24-kaava-look.md, reset per plan on 2026-11-25): builds
// the desktop's web bundle (`vite build`, into a temporary folder) and reads its sizes, gzip level 9
// as every lane measured them, in KB of 1 000 bytes.
//
//   pnpm k7          prints the sizes, and exits 1 if one is over its budget
//
// src/k7.test.ts runs the same build (about 2 s) and holds the same budgets, plus which modules
// stay out of the main bundle.
//
// - **Main JS** is `index-*.js` alone (what the lanes measured). Its static imports (Preact's
//   shared `jsxRuntime` chunk) load with it: printed as "first load", not budgeted apart.
// - **Main CSS** is `index-*.css`, unminified-gzip not counted: its size as built.
// - **Each lazy chunk** is measured alone (its own file, its `?inline` CSS included), against its
//   plan's cap, or 6 KB (the Spy plan's line for a lazy chunk) where its plan set none.
import { mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));

/** The budgets, in bytes (gzip level 9, except the CSS: its size as built). */
export const BUDGETS = {
  /** The bundle-trim lane's line (2026-11-26): 173.4 KB at 0b4b474, 187 before the trim. */
  /** Raised to 200 KB by the user (2026-11-29), at 186.98 KB. */
  mainJs: 200_000,
  /** K7's absolute CSS budget. */
  mainCss: 50_000,
  /** Each lazy chunk measured alone: its plan's cap. */
  chunks: {
    Collision: 5_000, // the radar plan, X10
    Usage: 6_000, // the forecaster plan, U12
    ReviewCard: 8_000, // the review cards plan, V12
    Timeline: 6_000, // V12
    BuildMap: 12_000, // the controller plan, C10
    Start: 3_000, // C10
    Studio: 12_000, // the controller plan, M2.5 ("Decided 2026-11-27": Describe, Presets, the tree)
    TeamBuilder: 10_000, // the controller plan, "Decided 2026-11-27 (the user): Team Builder and the Opus team preset"
    AgentFiles: 5_000, // Team Builder's per-agent models flow, its own chunk (the controller plan, "Decided 2026-11-28")
    // The Chief of Staff plan, CS11 (lane CS-C): the Graph view, the Log, and the Build Map's part
    // (leeway chip, Acknowledge and offer cards, Effect line: the plan's offers, kept out of lane
    // CS-B's `Cos` chunk), and the views' shared model (checkCos, the words; Rolldown names it after
    // its first module).
    BuildMapGraph: 5_000,
    GraphDetail: 1_500, // a picked ticket's detail, split from BuildMapGraph (the change-requests plan, CM-B0)
    // The change-requests plan, CM12: the Change or add… sheet, the history and the Build Map's change parts, the compare overlay.
    CosChange: 5_000,
    CosChanges: 3_000,
    MockupCompare: 5_000,
    CosLog: 3_000,
    CosBoard: 3_000,
    cosFill: 4_000,
    CosStart: 6_000, // the Chief of Staff plan's `Cos` chunk (the sheet, the questions panel), CS11
    teamShape: 3_000, // the Chief of Staff plan's shaper, CS11
    NewProject: 5_000, // the New project sheet and its model (docs/plans/2026-11-29-new-project.md, NP6)
    Walkthrough: 8_000, // Run plan…, the walkthrough: its four steps, the Start and its model (docs/plans/2026-11-30-run-plan-walkthrough.md)
    WalkWatch: 4_000, // its Watch view, loaded once a run is watched
    AcpUi: 14_000, // the ACP tab, its CSS included (the ACP plan, AA1)
  },
  /** A lazy chunk whose plan set no cap of its own (the Spy plan's line). */
  chunk: 6_000,
};

/** The name Vite gives a chunk's file (`Usage-DPB8FYuv.js`: `Usage`). */
const nameOf = (file) => path.basename(file).replace(/-[\w-]{8}\.(js|css)$/, '');
/** A module's id as the repo names it (`src/ui/Rail.tsx`, `node_modules/preact/…`). */
const idOf = (id) => {
  const rel = path.relative(root, id.replace(/\?.*$/, '')).split(path.sep).join('/');
  return rel.startsWith('..') || path.isAbsolute(rel) ? id : rel;
};

/**
 * Builds the app into a temporary folder and measures it. `modules` lists each chunk's modules
 * (repo-relative ids) so a test can say what is, and is not, in the main bundle.
 */
export async function measure() {
  const { build } = await import('vite');
  const outDir = mkdtempSync(path.join(tmpdir(), 'kaava-k7-'));
  const modules = {};
  const statics = {};
  // As `vite build` runs it (under Vitest NODE_ENV is `test`, which keeps libraries' dev checks).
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
          name: 'kaava:k7',
          generateBundle(_options, bundle) {
            for (const chunk of Object.values(bundle)) {
              if (chunk.type !== 'chunk') continue;
              const name = nameOf(chunk.fileName);
              modules[name] = Object.keys(chunk.modules).map(idOf);
              statics[name] = chunk.imports.map(nameOf);
            }
          },
        },
      ],
    });
    const sizes = {};
    let mainCssText = '';
    for (const file of readdirSync(path.join(outDir, 'assets'))) {
      const bytes = readFileSync(path.join(outDir, 'assets', file));
      if (file.startsWith('index-') && file.endsWith('.css')) mainCssText = bytes.toString('utf8');
      sizes[file.endsWith('.css') ? `${nameOf(file)}.css` : nameOf(file)] = { raw: bytes.length, gzip: gzipSync(bytes, { level: 9 }).length };
    }
    const mainJs = sizes.index.gzip;
    const firstLoad = mainJs + statics.index.reduce((n, c) => n + sizes[c].gzip, 0);
    const chunks = Object.fromEntries(Object.entries(sizes).filter(([n]) => n !== 'index' && !n.endsWith('.css') && !statics.index.includes(n)));
    return { mainJs, mainJsRaw: sizes.index.raw, firstLoad, mainCss: sizes['index.css'].raw, mainCssText, chunks, sizes, modules, statics };
  } finally {
    if (env === undefined) delete process.env.NODE_ENV;
    else process.env.NODE_ENV = env;
    rmSync(outDir, { recursive: true, force: true });
  }
}

/** What is over its budget, in words (none: an empty list). */
export function overBudget(m) {
  const over = [];
  if (m.mainJs > BUDGETS.mainJs) over.push(`main JS ${kb(m.mainJs)} > ${kb(BUDGETS.mainJs)}`);
  if (m.mainCss > BUDGETS.mainCss) over.push(`main CSS ${kb(m.mainCss)} > ${kb(BUDGETS.mainCss)}`);
  for (const [name, s] of Object.entries(m.chunks)) {
    const cap = BUDGETS.chunks[name] ?? BUDGETS.chunk;
    if (s.gzip > cap) over.push(`${name} ${kb(s.gzip)} > ${kb(cap)}`);
  }
  return over;
}

export const kb = (n) => `${(n / 1000).toFixed(2)} KB`;

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const m = await measure();
  const rows = [
    ['main JS (index, gzip 9)', kb(m.mainJs), kb(BUDGETS.mainJs)],
    [`first load (index + ${m.statics.index.join(', ')})`, kb(m.firstLoad), ''],
    ['main CSS (index.css, as built)', kb(m.mainCss), kb(BUDGETS.mainCss)],
    ...Object.entries(m.chunks)
      .sort(([a], [b]) => a.localeCompare(b))
      .map(([n, s]) => [`  ${n} (gzip 9)`, kb(s.gzip), kb(BUDGETS.chunks[n] ?? BUDGETS.chunk)]),
  ];
  for (const [what, size, cap] of rows) console.log(`${what.padEnd(48)} ${size.padStart(10)} ${cap ? `/ ${cap}` : ''}`);
  const over = overBudget(m);
  if (over.length > 0) {
    console.error(`\nK7 FAIL: ${over.join('; ')}`);
    process.exit(1);
  }
  console.log('\nK7 PASS');
}
