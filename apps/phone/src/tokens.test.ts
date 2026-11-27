// The phone's styles use the design tokens only (docs/design/tokens.css, every token, both
// themes): each `--k-*` it names exists in the dark theme and, for a colour, in the light theme
// too, so data-theme="auto" follows the phone's light or dark with nothing missing.
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

const css = readFileSync(new URL('./styles.css', import.meta.url), 'utf8');
const tokens = readFileSync(new URL('../../../docs/design/tokens.css', import.meta.url), 'utf8');
const html = readFileSync(new URL('../index.html', import.meta.url), 'utf8');

/** The names a block of tokens.css defines. */
function defined(selectorStart: string): Set<string> {
  const at = tokens.indexOf(selectorStart);
  if (at < 0) throw new Error(`no block ${selectorStart}`);
  const open = tokens.indexOf('{', at + selectorStart.length - 1);
  const body = tokens.slice(open + 1, tokens.indexOf('}', open));
  return new Set([...body.matchAll(/(--k-[a-z0-9-]+)\s*:/g)].map((m) => m[1]));
}

describe("the phone's tokens", () => {
  const used = new Set([...css.matchAll(/var\((--k-[a-z0-9-]+)/g)].map((m) => m[1]));
  const shared = defined(':root {');
  const dark = defined(':root, :root[data-theme="light"] .k-dark');
  const light = defined(':root[data-theme="light"], .k-light');
  const auto = defined('@media (prefers-color-scheme: light) {\n  :root[data-theme="auto"] {');

  it('names only tokens that exist', () => {
    expect(used.size).toBeGreaterThan(20);
    expect([...used].filter((n) => !shared.has(n) && !dark.has(n))).toEqual([]);
  });

  it('every themed one has its light value too, and auto follows the OS', () => {
    expect(auto.has('--k-bg-canvas') && light.has('--k-bg-canvas') && !shared.has('--k-bg-canvas')).toBe(true);
    expect([...used].filter((n) => dark.has(n) && !light.has(n))).toEqual([]);
    expect([...used].filter((n) => dark.has(n) && !auto.has(n))).toEqual([]);
    expect(html).toContain('<html lang="en" data-theme="auto">');
  });

  it('a made-up token is caught', () => {
    expect(shared.has('--k-not-a-token') || dark.has('--k-not-a-token')).toBe(false);
  });

  it('has no colour of its own: every colour is a token', () => {
    expect(css.match(/#[0-9a-f]{3,8}\b|rgba?\(/gi)).toBeNull();
  });
});
