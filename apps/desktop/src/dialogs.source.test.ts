// No blocking dialog in the app: window.confirm, alert and prompt stop the page (and every call
// into the WebView, CDP's too) until answered. An E2E run saw the page hang on one after a
// supervisor restart, when Resume was clicked on a restored tab. Questions are asked in the page
// (main.ts's `ask`, ui/Ask.tsx). This reads every source under src (tests and src/testing aside),
// its comments and strings left out, and fails on any call or reference to one.
import { readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const src = path.dirname(fileURLToPath(import.meta.url));

function sources(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) return e.name === 'testing' ? [] : sources(p);
    return /\.(ts|tsx|js|mjs)$/.test(e.name) && !/\.test\.tsx?$/.test(e.name) && !e.name.endsWith('.d.ts') ? [p] : [];
  });
}

/** The code alone: comments and string literals (template literals whole) blanked out. */
export function codeOf(text: string): string {
  let out = '';
  let i = 0;
  while (i < text.length) {
    const c = text[i];
    const n = text[i + 1];
    if (c === '/' && n === '/') {
      while (i < text.length && text[i] !== '\n') i++;
    } else if (c === '/' && n === '*') {
      const end = text.indexOf('*/', i + 2);
      i = end < 0 ? text.length : end + 2;
      out += ' ';
    } else if (c === '"' || c === "'" || c === '`') {
      i++;
      while (i < text.length && text[i] !== c) i += text[i] === '\\' ? 2 : 1;
      i++;
      out += '""';
    } else {
      out += c;
      i++;
    }
  }
  return out;
}

const BLOCKING = [/(?<![\w$.])(?:confirm|alert|prompt)\s*\(/g, /\b(?:window|globalThis|self|top|parent)\s*(?:\.\s*|\[\s*""\s*\])?(?:confirm|alert|prompt)\b/g];

/** Each blocking dialog in `text`'s code: its line and words. */
export function blockingCalls(text: string): string[] {
  const code = codeOf(text);
  return BLOCKING.flatMap((re) => [...code.matchAll(re)].map((m) => `${code.slice(0, m.index).split('\n').length}: ${m[0]}`));
}

describe('the check', () => {
  it('finds a call, bare or on window, and a reference', () => {
    expect(blockingCalls('if (confirm("x")) go();')).toHaveLength(1);
    expect(blockingCalls('window.alert(`no`);')).toHaveLength(1);
    expect(blockingCalls('const name = window.prompt("a", "");')).toHaveLength(1);
    expect(blockingCalls('typeof globalThis.confirm === "function"')).toHaveLength(1);
    expect(blockingCalls('const ask = window\n  .confirm;')).toHaveLength(1);
  });
  it('leaves words in comments and strings, and other names, alone', () => {
    expect(blockingCalls('// never confirm() here\n/* window.alert(1) */\nconst s = "the build prompt (I approve)";')).toEqual([]);
    expect(blockingCalls('const t = `say alert(${x})`; confirmed("q", yes); store.prompt(1); onConfirm(2);')).toEqual([]);
  });
});

describe('the app', () => {
  it('calls no blocking dialog (window.confirm, alert, prompt) anywhere under src', () => {
    const found = sources(src).flatMap((f) => blockingCalls(readFileSync(f, 'utf8')).map((c) => `${path.relative(src, f).replace(/\\/g, '/')}:${c}`));
    expect(found).toEqual([]);
  });
});
