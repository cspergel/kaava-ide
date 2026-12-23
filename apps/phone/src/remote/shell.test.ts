import { describe, expect, it } from 'vitest';
import msgs from '../../../../crates/kaava-ipc/fixtures/server_msgs.json';
import { again, columns, endWords, lineText, lines, merge, promptLine, type Command } from './shell';

const pc = (msgs as Array<{ name: string; json: any }>).find((m) => m.name === 'shell_commands')!.json.shell;
const one = (o: Partial<Command>): Command => ({ ...merge(null, pc)!.commands[0], ...o });

describe("a shell's commands", () => {
  it('are read as the PC sends them', () => {
    const s = merge(null, pc)!;
    expect(s.commands.map((c) => [c.n, c.line, c.code, c.screen, c.cut])).toEqual([[2, 'npm test', 1, false, true], [3, null, null, true, false]]);
    expect(s.commands[0].rows[0].runs[0]).toEqual({ col: 0, cells: 8, style: [1, null, 0], text: '1 failed' });
    expect(merge(null, undefined)).toBeNull();
  });
  it('keep what did not change, forget what the PC forgot, and start over with another shell', () => {
    const s = merge(null, pc)!;
    const next = merge(s, { run: 'k1', rev: 20, first: 3, commands: [{ n: 3, at: 5, ended: 9, code: 0, cols: 120 }, { n: 4, at: 10, cols: 120 }] })!;
    expect(next.commands.map((c) => [c.n, c.version, c.ended])).toEqual([[3, 2, 9], [4, 1, null]]);
    expect(merge(next, { run: 'k1', rev: 20, first: 3 })!.commands[0]).toBe(next.commands[0]);
    expect(merge(next, { run: 'k2', rev: 1, first: 0 })!.commands).toEqual([]);
  });
  it('are whole lines again where the terminal wrapped them', () => {
    const run = (col: number, text: string): any => ({ col, cells: text.length, style: [null, null, 0], text });
    const l = lines([{ wrapped: true, runs: [run(0, 'abcd'), run(6, 'ef')] }, { wrapped: false, runs: [run(1, 'gh')] }, { wrapped: false, runs: [] }, { wrapped: false, runs: [run(2, 'x')] }], 8);
    expect(l.map(lineText)).toEqual(['abcd  ef gh', '', '  x']);
  });
  it('leave the prompt as it stands, whole where it was wrapped', () => {
    const row = (text: string, wrapped = false): any => ({ wrapped, runs: [{ col: 0, cells: text.length, style: [null, null, 0], text }] });
    const at = new Map([[9, row('out')], [10, row('PS> git comm', true)], [11, row('it')]]);
    expect(promptLine({ top: 9, cursor: [2, 2], lines: at })).toBe('PS> git commit');
    expect(promptLine({ top: 9, cursor: [2, 1], lines: at })).toBe('PS> git commit');
    expect(promptLine({ top: 9, cursor: null, lines: at })).toBe('');
  });
  it('tell a listing from words', () => {
    expect(columns(['Mode   Name', 'd----  src', '-a---  a.ts'])).toBe(true);
    expect(columns(['Compiling a', '   Compiling b', 'Done.  Bye.'])).toBe(false);
  });
  it('say how they went, and only what is worth saying', () => {
    expect(endWords(one({ at: 0, ended: 900, code: 0 }), 0)).toEqual({ state: 'ok', words: '' });
    expect(endWords(one({ at: 0, ended: 75_000, code: 0 }), 0)).toEqual({ state: 'ok', words: '1 min 15 s' });
    expect(endWords(one({ at: 0, ended: 500, code: 1 }), 0)).toEqual({ state: 'fail', words: 'Failed' });
    expect(endWords(one({ at: 0, ended: 3000, code: 101 }), 0)).toEqual({ state: 'fail', words: 'Failed · code 101 · 3 s' });
    expect(endWords(one({ at: 0, ended: 500, code: null }), 0).state).toBe('ok');
    expect(endWords(one({ at: 0, ended: null }), 4000)).toEqual({ state: 'run', words: 'Running · 4 s' });
  });
  it('offer a line again only when it is whole', () => {
    expect(again(one({ line: 'npm test' }))).toBe('npm test');
    expect(again(one({ line: 'x'.repeat(200) }))).toBeNull();
    expect(again(one({ line: null }))).toBeNull();
  });
});
