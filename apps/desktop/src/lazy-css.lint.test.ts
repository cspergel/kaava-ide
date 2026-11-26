// A lazily loaded chunk (a dynamic `import('./X')`) never imports a stylesheet the plain way: the
// app's build drops that CSS (vite.config.ts makes Vite's preload helper, which loads it, a plain
// call), so the chunk would show unstyled in the built app while `vite` dev and the tests look
// fine. Its CSS comes as text (`./x.css?inline`) through ui/adopt-css.ts instead.
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const src = path.dirname(fileURLToPath(import.meta.url));

/** The app's own sources: not tests, not src/testing (its fake socket imports main.ts lazily). */
function sources(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) return e.name === 'testing' ? [] : sources(p);
    return /\.tsx?$/.test(e.name) && !/\.test\.tsx?$/.test(e.name) && !e.name.endsWith('.d.ts') ? [p] : [];
  });
}

function resolve(from: string, spec: string): string | undefined {
  const base = path.resolve(path.dirname(from), spec);
  return [`${base}.ts`, `${base}.tsx`, path.join(base, 'index.ts')].find((p) => existsSync(p));
}

/** Every module some source loads with a dynamic `import('./…')` (type-only `typeof import` excluded). */
function lazyModules(files: string[], read: (f: string) => string): string[] {
  const out = new Set<string>();
  for (const f of files) {
    for (const m of read(f).matchAll(/(?<!typeof\s)\bimport\(\s*['"](\.[^'"]+)['"]\s*\)/g)) {
      const r = resolve(f, m[1]);
      if (r) out.add(r);
    }
  }
  return [...out].sort();
}

/** A module's plain stylesheet imports (`import './x.css'` or `import x from './x.css'`, not `?inline`). */
function plainCssImports(code: string): string[] {
  return [...code.matchAll(/^\s*import\s+(?:[\w{}\s,*]+\s+from\s+)?['"]([^'"]+\.css)['"]/gm)].map((m) => m[1]);
}

describe('the rule', () => {
  it('sees a plain CSS import, not an inline one', () => {
    expect(plainCssImports("import './spy.css';\nimport x from './y.css';")).toEqual(['./spy.css', './y.css']);
    expect(plainCssImports("import css from './tour.css?inline';")).toEqual([]);
  });
  it('finds dynamic imports, not type-only ones', () => {
    const files = sources(src);
    const lazy = lazyModules(files, (f) => readFileSync(f, 'utf8')).map((p) => path.relative(src, p).replace(/\\/g, '/'));
    expect(lazy).toContain('ui/SpyDetail.tsx');
    expect(lazy).toContain('ui/RepoDetail.tsx');
    expect(lazy).toContain('tour/Tour.tsx');
  });
});

describe('the app', () => {
  it('no lazily loaded chunk imports a stylesheet the plain way (the built app would drop it)', () => {
    const files = sources(src);
    const bad = lazyModules(files, (f) => readFileSync(f, 'utf8')).flatMap((m) =>
      plainCssImports(readFileSync(m, 'utf8')).map((c) => `${path.relative(src, m).replace(/\\/g, '/')}: ${c}`),
    );
    expect(bad).toEqual([]);
  });
});
