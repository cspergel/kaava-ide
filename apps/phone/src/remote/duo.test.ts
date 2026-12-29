import { describe, expect, it } from 'vitest';
import { duoLine, duos, notADuo, type Duo } from './duo';
import { MAX_TASK } from './tasks';

const duo = (o: Partial<Duo> = {}): Duo => ({ run: 1, tabs: [1, 2], on: false, words: 'x', more: '', at: 5, ...o });

describe('what the PC tells of two agents on one thing', () => {
  it('is read as it is, and what is no run is left out', () => {
    expect(duos([{ run: 7, tabs: [1, 'a', 2], on: true, words: 'Claude builds' }, { run: 'x', words: 'y' }, null, { run: 8, words: '' }, { run: 9, words: 'Codex found no problem', at: 12 }])).toEqual([
      { run: 7, tabs: [1, 2], on: true, words: 'Claude builds', more: '', at: null },
      { run: 9, tabs: [], on: false, words: 'Codex found no problem', more: '', at: 12 },
    ]);
    expect([duos(undefined), duos({})]).toEqual([[], []]);
  });

  it("is one line in the PC's words, and never said to go on with its window closed", () => {
    expect(duoLine(duo({ words: '2 problems found, 1 fixed', more: 'Claude says why.' }), true)).toBe('2 problems found, 1 fixed. Claude says why.');
    expect(duoLine(duo({ words: "It did not begin. Codex can't be opened.", more: 'Try later.' }), true)).toBe("It did not begin. Codex can't be opened. Try later.");
    expect(duoLine(duo({ on: true, words: 'Claude builds' }), true)).toBe('Claude builds');
    expect(duoLine(duo({ on: true, words: 'Claude builds' }), false)).toBe("Claude builds. Kaava's window is closed on the PC, so it goes no further.");
    expect(duoLine(duo({ words: 'Codex found no problem' }), false)).toBe('Codex found no problem');
  });

  it('is asked for with no more than the PC takes', () => {
    expect([notADuo('x'.repeat(MAX_TASK)), notADuo('x'.repeat(MAX_TASK + 1))]).toEqual([null, 'That is too long to send at once.']);
  });
});
