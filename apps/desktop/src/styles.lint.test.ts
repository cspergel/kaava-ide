// K11: the app's own CSS uses colours only through the generated tokens (src/design/tokens.css),
// and stays cheap to paint: no backdrop-filter, no animation that loops, keyframes that animate
// only opacity and transform (compositor-only), and every animation turned off under reduced motion.
import { readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const src = path.dirname(fileURLToPath(import.meta.url));

interface Rule {
  /** The at-rule preludes around it, outermost first (`@media (…)`, `@keyframes x`). */
  within: string[];
  selector: string;
  decls: Array<{ prop: string; value: string }>;
}

/** A small CSS reader: comments dropped, rules with their declarations and enclosing at-rules. */
function parseCss(css: string): Rule[] {
  const text = css.replace(/\/\*[\s\S]*?\*\//g, '');
  const rules: Rule[] = [];
  const stack: string[] = [];
  let buf = '';
  for (const ch of text) {
    if (ch === '{') {
      const prelude = buf.trim();
      buf = '';
      stack.push(prelude);
    } else if (ch === '}') {
      const prelude = stack.pop() ?? '';
      const body = buf.trim();
      buf = '';
      if (!prelude.startsWith('@') || body) {
        const decls = body
          .split(';')
          .map((d) => d.trim())
          .filter(Boolean)
          .map((d) => {
            const i = d.indexOf(':');
            return { prop: d.slice(0, i).trim().toLowerCase(), value: d.slice(i + 1).trim() };
          });
        if (!prelude.startsWith('@')) rules.push({ within: [...stack], selector: prelude.replace(/\s+/g, ' '), decls });
      }
    } else {
      buf += ch;
    }
  }
  return rules;
}

const isReduce = (at: string): boolean => /@media[^{]*prefers-reduced-motion\s*:\s*reduce/.test(at);
const selectors = (s: string): string[] => s.split(',').map((x) => x.trim().replace(/\s+/g, ' '));

/** Every rule the lint breaks, as `file: why`. */
function lintCss(css: string): string[] {
  const out: string[] = [];
  const rules = parseCss(css);
  const reducedOff = new Set<string>();
  for (const r of rules) {
    if (!r.within.some(isReduce)) continue;
    if (r.decls.some((d) => (d.prop === 'animation' || d.prop === 'animation-name') && /^none\b/.test(d.value))) for (const s of selectors(r.selector)) reducedOff.add(s);
  }
  for (const r of rules) {
    const keyframes = r.within.find((w) => /^@(-\w+-)?keyframes\b/.test(w));
    for (const { prop, value } of r.decls) {
      if (/#[0-9a-f]{3,8}\b/i.test(value)) out.push(`${r.selector}: colour literal in ${prop}: ${value}`);
      if (/\b(rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\(/i.test(value)) out.push(`${r.selector}: colour function in ${prop}: ${value}`);
      if (prop === 'backdrop-filter' || prop === '-webkit-backdrop-filter') out.push(`${r.selector}: backdrop-filter`);
      if (/\binfinite\b/i.test(value)) out.push(`${r.selector}: an animation that never ends (${prop}: ${value})`);
      if (keyframes && prop !== 'opacity' && prop !== 'transform') out.push(`${keyframes} ${r.selector}: animates ${prop} (only opacity and transform)`);
      if (!keyframes && (prop === 'animation' || prop === 'animation-name') && !/^none\b/.test(value) && !r.within.some(isReduce)) {
        const off = selectors(r.selector).every((s) => reducedOff.has(s) || reducedOff.has('*'));
        if (!off) out.push(`${r.selector}: ${prop} with no prefers-reduced-motion: reduce override`);
      }
    }
  }
  return out;
}

/** Every .css file under src/, the generated tokens aside (they hold the colour literals). */
function appCss(dir = src): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) return appCss(p);
    return e.name.endsWith('.css') && path.relative(src, p) !== path.join('design', 'tokens.css') ? [p] : [];
  });
}

describe('the lint', () => {
  it('finds colour literals and functions in values, not ids in selectors', () => {
    expect(lintCss('#tabs, #face { color: var(--k-text-primary); }')).toEqual([]);
    expect(lintCss('.a { color: #fff; }')).toHaveLength(1);
    expect(lintCss('.a { border: 1px solid #1f2a40aa; }')).toHaveLength(1);
    expect(lintCss('.a { background: rgba(0, 0, 0, 0.5); }')).toHaveLength(1);
    expect(lintCss('.a { color: hsl(10 20% 30%); }')).toHaveLength(1);
    expect(lintCss('/* #fff in a comment */ .a { color: var(--k-accent-base); }')).toEqual([]);
  });
  it('finds backdrop-filter and infinite animations', () => {
    expect(lintCss('.a { backdrop-filter: blur(4px); }')).toHaveLength(1);
    expect(lintCss('.a { animation-iteration-count: infinite; }')).toHaveLength(1);
  });
  it('keyframes may animate only opacity and transform', () => {
    expect(lintCss('@keyframes k { from { opacity: 0; transform: scale(0.9); } to { opacity: 1; } }')).toEqual([]);
    expect(lintCss('@keyframes k { from { width: 0; } to { width: 10px; } }')).toHaveLength(2);
  });
  it('an animation needs a reduced-motion override for its selector', () => {
    const anim = '.ring { animation: k 700ms 2; } @keyframes k { to { opacity: 0; } }';
    expect(lintCss(anim)).toEqual(['.ring: animation with no prefers-reduced-motion: reduce override']);
    expect(lintCss(`${anim} @media (prefers-reduced-motion: reduce) { .ring { animation: none; } }`)).toEqual([]);
    expect(lintCss(`${anim} @media (prefers-reduced-motion: reduce) { .other { animation: none; } }`)).toHaveLength(1);
    expect(lintCss(`${anim} @media (prefers-reduced-motion: reduce) { * { animation: none !important; } }`)).toEqual([]);
  });
});

describe('the app CSS', () => {
  const files = appCss();
  it('is found (styles.css at least), without the generated tokens', () => {
    expect(files.map((f) => path.relative(src, f))).toContain('styles.css');
    expect(files.some((f) => f.endsWith(path.join('design', 'tokens.css')))).toBe(false);
  });
  it('does not strike through or dim an exited tab: its state glyph and word say it (DESIGN §8 lists no such state)', () => {
    const found = files.flatMap((f) =>
      parseCss(readFileSync(f, 'utf8'))
        .filter((r) => /\.exited\b/.test(r.selector))
        .flatMap((r) => r.decls.filter((d) => d.prop.startsWith('text-decoration') || d.prop === 'opacity' || d.prop === 'filter').map((d) => `${path.relative(src, f)} ${r.selector}: ${d.prop}`)),
    );
    expect(found).toEqual([]);
  });
  // Gate A1: the card's Spy line changes about once a second. As one line of a fixed height, it
  // never changes the card's height; when it wrapped, every card under it moved and the whole rail
  // was laid out and repainted (its gradients and glyphs) on each Spy update.
  it("keeps the rail card's Spy line to one line of its own height", () => {
    const decls = files.flatMap((f) => parseCss(readFileSync(f, 'utf8'))).filter((r) => selectors(r.selector).includes('.rail .card .row3')).flatMap((r) => r.decls);
    const value = (prop: string): string | undefined => decls.filter((d) => d.prop === prop).at(-1)?.value;
    expect(value('white-space')).toBe('nowrap');
    expect(value('overflow')).toBe('hidden');
    expect(value('text-overflow')).toBe('ellipsis');
    expect(value('min-height')).toBe('1lh');
  });
  // Gate A1: every card's line and its agents' counts change about once a second. A terminal's
  // group scrolled out of the rail skips its layout, paint and raster (content-visibility), its size
  // kept as last drawn, and its card's shadow and glow kept past the containment's clip.
  it("skips a rail group scrolled out of view, keeping its size and its card's shadow", () => {
    const decls = files.flatMap((f) => parseCss(readFileSync(f, 'utf8'))).filter((r) => selectors(r.selector).includes('.rail .term-g')).flatMap((r) => r.decls);
    const value = (prop: string): string | undefined => decls.filter((d) => d.prop === prop).at(-1)?.value;
    expect(value('content-visibility')).toBe('auto');
    expect(value('contain-intrinsic-size')).toMatch(/^auto \d+px$/);
    expect(value('overflow-clip-margin')).toBe('20px');
  });
  for (const f of files) {
    it(`${path.relative(src, f)} passes the lint`, () => {
      expect(lintCss(readFileSync(f, 'utf8'))).toEqual([]);
    });
  }
});
