import { describe, expect, it } from 'vitest';
import recorded from './recorded.json';
import { choiceWords, gist, inline, joinRows, markdown, plain, readMenu, rowText, type Row, type Run } from './text';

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

it("a choice is said without the key that takes it at the PC, and with everything else", () => {
  expect(['Yes, proceed (y)', 'No, and tell it more (esc)', 'Yes, all edits (this session)', '(y)'].map(choiceWords)).toEqual(['Yes, proceed', 'No, and tell it more', 'Yes, all edits (this session)', '(y)']);
});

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

  // Claude Code 2.1.330's own screens at 120 x 30 (kaava-supervisor's fixtures/claude-signals, cut where its
  // README says, through the supervisor's engine): not what someone thought they look like.
  const real = (name: keyof typeof recorded): Row[] =>
    (recorded[name] as unknown as [number, number, string, Run['style']][][]).map((r) => ({ wrapped: false, runs: r.map(([col, cells, text, style]) => ({ col, cells, text, style })) }));

  it('reads a real permission: the whole command, no drawn lines, each choice', () => {
    const m = readMenu(real('shell'))!;
    expect(m.body).toBe('PowerShell command\nPing localhost 15 times\n\nping -n 15 127.0.0.1\n\nThis command requires approval\n\nDo you want to proceed?');
    expect(m.choices.map((c) => [c.text, c.sub])).toEqual([['Yes', ''], ['Yes, and don’t ask again for: ping -n 15 127.0.0.1', ''], ['No', '']]);
    expect(m.at).toBe(0);
  });

  it('reads a real file to write, from its name down', () => {
    const m = readMenu(real('write'))!;
    expect(m.body).toBe('Create file\nhello.txt\n\n 1 hi\n\nDo you want to create hello.txt?');
    expect(m.choices.map((c) => c.text)).toEqual(['Yes', 'Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session (shift+tab)', 'No']);
  });

  it('sets apart what is asked about, and nothing else, keeping every word', () => {
    const code = (m: ReturnType<typeof readMenu>): string[] => m!.parts.filter((p) => p.code).map((p) => p.text);
    expect(code(readMenu(real('shell')))).toEqual(['ping -n 15 127.0.0.1']);
    expect(code(readMenu(real('write')))).toEqual(['1 hi']);
    expect(code(readMenu(real('choice')))).toEqual([]);
    expect(code(readMenu(rows(CODEX)))).toEqual(['$ cargo publish --dry-run']);
    expect(code(readMenu(rows(CLAUDE)))).toEqual(['npm install zod@4 --save-exact\nAdd the schema library both sides will share']);
    for (const m of [readMenu(real('shell'))!, readMenu(real('write'))!, readMenu(real('choice'))!, readMenu(rows(CODEX))!, readMenu(rows(CLAUDE))!])
      expect(m.parts.map((p) => p.text).join(' ').split(/\s+/)).toEqual(m.body.trim().split(/\s+/));
    // A command of several paragraphs between its two lines stays one box.
    const two = readMenu(rows(' Bash command\n╌╌╌╌╌╌╌╌╌╌\n cat a\n\n rm -r b\n╌╌╌╌╌╌╌╌╌╌\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No'));
    expect(code(two)).toEqual(['cat a\n\nrm -r b']);
  });

  it("starts an answer's line at its first words, past headings and code", () => {
    expect(gist('# Title\n\n```\nx\n```\n- **Fixed** the `form`\n- more')).toBe('Fixed the form');
    expect(gist('')).toBe('');
    expect(gist('a'.repeat(300))).toHaveLength(160);
  });

  it('reads a real question with words under its choices', () => {
    const m = readMenu(real('choice'))!;
    expect(m.body).toBe(' [ ] Color\n\nRed or blue?');
    expect(m.choices.map((c) => [c.text, c.sub])).toEqual([['Red', 'Pick red.'], ['Blue', 'Pick blue.'], ['Type something.', ''], ['Chat about this', '']]);
  });

  it('gives no buttons for real choices without numbers (trusting a folder): the keys instead', () => {
    expect(readMenu(real('trust'))).toBeNull();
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
    expect(b.map((x) => x.kind)).toEqual(['p', 'heading', 'ul', 'ol', 'pre', 'table', 'p']);
    expect(b[0]).toEqual({ kind: 'p', inline: [{ kind: 'text', text: 'I ran it. Twice.' }] });
    expect(b[2]).toEqual({ kind: 'ul', items: [[{ kind: 'code', text: 'cart.test.ts' }, { kind: 'text', text: ': 6 of 40' }], [{ kind: 'text', text: 'the other' }, { kind: 'text', text: ' one' }]] });
    expect(b[4]).toEqual({ kind: 'pre', text: 'const a = 1;\n\nb();' });
    const t = (text: string): object[] => [{ kind: 'text', text }];
    expect(b[5]).toEqual({ kind: 'table', head: [t('a'), t('b')], rows: [[t('1'), t('2')]] });
  });

  it('has tables whose cells may hold a border, and leaves what is no table alone', () => {
    const [t] = markdown('| Command | Does |\n|:--|--:|\n| `a | b` | x \\| y |\n| short |');
    expect(t).toEqual({ kind: 'table', head: [[{ kind: 'text', text: 'Command' }], [{ kind: 'text', text: 'Does' }]], rows: [[[{ kind: 'code', text: 'a | b' }], [{ kind: 'text', text: 'x | y' }]], [[{ kind: 'text', text: 'short' }], []]] });
    expect(markdown('| no | rule |\n| 1 | 2 |')).toEqual([{ kind: 'pre', text: '| no | rule |\n| 1 | 2 |' }]);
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
