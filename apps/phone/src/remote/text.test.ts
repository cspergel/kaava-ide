import { describe, expect, it } from 'vitest';
import { inline, joinRows, markdown, plain, readMenu, rowText, type Row } from './text';

const row = (text: string, o: { dim?: boolean; wrapped?: boolean } = {}): Row => {
  const col = Math.max(0, text.search(/\S/));
  return { runs: text.trim() ? [{ col, cells: text.length - col, style: [null, null, o.dim ? 2 : 0], text: text.slice(col) }] : [], wrapped: o.wrapped ?? false };
};
const rows = (t: string): Row[] => t.replace(/^\n/, '').split('\n').map((l) => row(l));

const CLAUDE = `
● I will add the schema library.

────────────────────────────────────────────────
 Bash command

   npm install zod@4 --save-exact
   Add the schema library both sides will share

 Do you want to proceed?
 ❯ 1. Yes
   2. Yes, and don't ask again for npm install commands in
      C:\\work\\shop
   3. No, and tell Claude what to do differently (esc)
`;
const CODEX = `
• Ran cargo test
  └ 214 passed

  Would you like to run the following command?

  $ cargo publish --dry-run

› 1. Yes, proceed (y)
  2. No, and tell Codex what to do differently (esc)

  Press enter to confirm or esc to cancel
`;

describe('a question on the screen', () => {
  it("is the program's own words and its numbered choices, for Claude and Codex alike", () => {
    const a = readMenu(rows(CLAUDE))!;
    expect(a.body).toBe('Bash command\n\n  npm install zod@4 --save-exact\n  Add the schema library both sides will share\n\nDo you want to proceed?');
    expect(a.choices.map((c) => c.text)).toEqual(['Yes', "Yes, and don't ask again for npm install commands in C:\\work\\shop", 'No, and tell Claude what to do differently (esc)']);
    expect(a.at).toBe(0);
    const b = readMenu(rows(CODEX))!;
    expect(b.body).toBe('Would you like to run the following command?\n\n$ cargo publish --dry-run');
    expect(b.choices.map((c) => c.text)).toEqual(['Yes, proceed (y)', 'No, and tell Codex what to do differently (esc)']);
  });

  it('keeps dimmed words under a choice apart, and follows the mark', () => {
    const r = [row('Which one?'), row('  1. Fast'), row('     Less checking', { dim: true }), row('❯ 2. Careful')];
    const m = readMenu(r)!;
    expect([m.choices[0].text, m.choices[0].sub, m.at]).toEqual(['Fast', 'Less checking', 1]);
  });

  it.each([
    ['no mark', '  1. Yes\n  2. No'],
    ['two marks', '❯ 1. Yes\n❯ 2. No'],
    ['one choice', '❯ 1. Yes'],
    ['a gap in the numbers', '❯ 1. Yes\n  3. No'],
    ['another column', '❯ 1. Yes\n      2. No'],
    ['a list in an answer, long before the end', `❯ 1. First\n  2. Second\n${'then text\n'.repeat(8)}> `],
    ['choices with no number', '❯ Yes\n  No'],
    ['ticks: a tap would only tick one', '❯ 1. [ ] Lint\n  2. [x] Tests\n  3. Submit'],
    ['ticks, drawn', '❯ 1. ☐ Lint\n  2. ☑ Tests'],
    ['an empty screen', '\n\n'],
  ])('is nothing when it is not certain: %s', (_, t) => {
    expect(readMenu(rows(t))).toBeNull();
  });
});

describe('rows as text', () => {
  it("is the PC's own text of a row, wide characters by their cells", () => {
    expect(rowText({ runs: [{ col: 0, cells: 3, style: [null, null, 0], text: '日e' }, { col: 6, cells: 2, style: [null, null, 1], text: 'ab ' }], wrapped: false })).toBe('日e   ab');
    expect(rowText(row(''))).toBe('');
  });

  it('joins what was wrapped and nothing else', () => {
    expect(joinRows([row('C:\\work\\sh', { wrapped: true }), row('op\\src')])).toBe('C:\\work\\shop\\src');
    expect(joinRows(rows('The client checks each field by\nhand, and the server trusts it.\n\nNext.'), 32)).toBe('The client checks each field by hand, and the server trusts it.\n\nNext.');
    expect(joinRows(rows('let a = 1;\nlet b = 2;'), 40)).toBe('let a = 1;\nlet b = 2;');
    expect(joinRows(rows('- one is long enough to wrap\n- two'), 28)).toBe('- one is long enough to wrap\n- two');
  });
});

describe('an answer', () => {
  it('has headings, lists, code and paragraphs', () => {
    const b = markdown('I ran it.\nTwice.\n\n## What fails\n\n- `cart.test.ts`: 6 of 40\n- the other\n  one\n\n1. first\n2. second\n\n```ts\nconst a = 1;\n\nb();\n```\n| a | b |\n|---|---|\n| 1 | 2 |\n---\nDone.');
    expect(b.map((x) => x.kind)).toEqual(['p', 'heading', 'ul', 'ol', 'pre', 'pre', 'p']);
    expect(b[0]).toEqual({ kind: 'p', inline: [{ kind: 'text', text: 'I ran it. Twice.' }] });
    expect(b[2]).toEqual({ kind: 'ul', items: [[{ kind: 'code', text: 'cart.test.ts' }, { kind: 'text', text: ': 6 of 40' }], [{ kind: 'text', text: 'the other' }, { kind: 'text', text: ' one' }]] });
    expect(b[4]).toEqual({ kind: 'pre', text: 'const a = 1;\n\nb();' });
    expect(b[5]).toEqual({ kind: 'pre', text: '| a | b |\n| 1 | 2 |' });
  });

  it('makes links of web addresses only', () => {
    expect(inline('See https://a.dev/x. Or [docs](https://b.dev) or [no](javascript:alert(1)).')).toEqual([
      { kind: 'text', text: 'See ' },
      { kind: 'link', text: 'https://a.dev/x', url: 'https://a.dev/x' },
      { kind: 'text', text: '. Or ' },
      { kind: 'link', text: 'docs', url: 'https://b.dev' },
      { kind: 'text', text: ' or [no](javascript:alert(1)).' },
    ]);
  });

  it("undoes the iPhone's smart punctuation", () => {
    expect(plain('echo “a” --b — ‘c’ … –')).toBe('echo "a" --b -- \'c\' ... -');
  });
});
