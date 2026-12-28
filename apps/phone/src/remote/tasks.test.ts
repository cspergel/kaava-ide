import { describe, expect, it } from 'vitest';
import { alsoWords, byFile, cardWords, cleanTask, inOrder, MAX_TASK, notATask, seen, stageMark, stageMore, summary, tasks } from './tasks';

describe("the PC's tasks", () => {
  it('takes what it knows and drops what has no number', () => {
    const [a, b, ...rest] = tasks([{ id: 4, session_id: 9, lead: 1, title: 'Add tests', agent: 'codex', stage: 'ready', files: 2, added: 5, removed: 1, same: [{ title: 'Rename it', files: ['src/a.rs', 3] }] }, { id: 5, title: '', agent: 'gemini', stage: 'something new', files: -1 }, { title: 'no number' }, null]);
    expect(a).toEqual({ id: 4, tab: 9, lead: 1, title: 'Add tests', agent: 'codex', stage: 'ready', why: null, files: 2, added: 5, removed: 1, mark: null, same: [{ title: 'Rename it', files: ['src/a.rs'] }] });
    expect(b).toMatchObject({ id: 5, tab: null, lead: null, title: 'Task', agent: null, stage: 'unknown', files: 0 });
    expect(rest).toEqual([]);
    expect(tasks('nonsense')).toEqual([]);
    expect([alsoWords(a), alsoWords(b)]).toEqual(['“Rename it” also changed a.rs. Whichever is brought in second may not fit.', '']);
    const four = { ...a, same: [{ title: 'X', files: ['a', 'b', 'c', 'd'] }, { title: 'Y', files: ['a', 'b'] }, { title: 'Z', files: [] }] };
    expect(alsoWords(four)).toBe('“X” also changed a, b and 2 more. “Y” also changed a and b. “Z” also changed some of the same files. Whichever is brought in second may not fit.');
  });

  it('says on its card who has it and how far it is', () => {
    const say = (stage: string, files = 0, agent = 'codex'): string => cardWords(tasks([{ id: 1, stage, files, agent }])[0]);
    expect([say('ready', 3), say('ready', 1, 'claude'), say('needs_you'), say('working'), say('failed')]).toEqual(['Codex finished · 3 files', 'Claude finished · 1 file', 'Codex needs you', 'Codex is working on it, in its own copy', 'Codex failed']);
    expect([say('conflict', 2), say('making', 0, 'other')]).toEqual(["Codex · couldn't be brought in · 2 files", 'Its agent is getting its own copy']);
  });

  it('puts what waits for the user first and says it in a line', () => {
    const all = tasks((['working', 'ready', 'needs_you', 'brought_in', 'failed', 'ready'] as const).map((stage, id) => ({ id, title: `${id}`, stage })));
    expect(inOrder(all).map((t) => t.id)).toEqual([2, 4, 1, 5, 0, 3]);
    expect(summary(all)).toBe('1 needs you · 1 failed · 2 ready · 1 working · 1 finished');
    expect(stageMark(all[2])).toBe('need');
    const [idle] = tasks([{ id: 1, stage: 'not_begun' }]);
    expect([summary([idle]), stageMark(idle)]).toEqual(['1 not started', 'idle']);
    expect(stageMore(idle)).toContain('Open its chat');
    expect(tasks([{ id: 1, stage: 'failed', why: "The PC's disk is full" }, { id: 2, stage: 'failed' }]).map(stageMore)).toEqual(["The PC's disk is full.", '']);
  });
});

describe('what a task changed', () => {
  const diff = ['diff --git a/src/a.rs b/src/a.rs', 'index 1..2 100644', '--- a/src/a.rs', '+++ b/src/a.rs', '@@ -1,2 +1,2 @@ fn x', ' one', '-two', '+TWO', '@@ -9 +9 @@', '--- a line of dashes', '+++ and of pluses', '\\ No newline at end of file', 'diff --git a/gone.txt b/gone.txt', 'deleted file mode 100644', '--- a/gone.txt', '+++ /dev/null', '@@ -1 +0,0 @@', '-bye', 'diff --git "a/caf\\303\\251.txt" "b/caf\\303\\251.txt"', '--- /dev/null', '+++ "b/caf\\303\\251.txt"', '@@ -0,0 +1 @@', '+hi', 'diff --git a/logo.png b/logo.png', 'Binary files a/logo.png and b/logo.png differ', ''].join('\n');

  it('keeps each file its own lines, even ones that look like a header', () => {
    expect([...byFile(diff)]).toEqual([
      ['src/a.rs', [' one', '-two', '+TWO', '@@', '--- a line of dashes', '+++ and of pluses']],
      ['gone.txt', ['-bye']],
      ['café.txt', ['+hi']],
    ]);
    expect(byFile('').size).toBe(0);
  });

  it('says which files, and why there is nothing to show', () => {
    const s = seen({ changes: { tree: '', files: [{ path: 'src/a.rs', added: 2, removed: 2, kind: 'changed' }, { path: 'logo.png', kind: 'new' }, { path: 'big.txt', added: 9, removed: 0, kind: 'odd' }], more: 3, added: 11, removed: 2, diff, diff_cut: true } });
    expect(s.files.map((f) => [f.path, f.kind, f.added, f.diff?.length ?? null])).toEqual([['src/a.rs', 'changed', 2, 6], ['logo.png', 'new', null, null], ['big.txt', 'changed', 9, null]]);
    expect([s.more, s.cut, s.why, s.gone]).toEqual([3, true, null, false]);
    expect(seen({ why: 'Its copy is gone from the PC', gone: true })).toMatchObject({ files: [], why: 'Its copy is gone from the PC', gone: true });
    expect(seen({}).why).toBe("The PC couldn't read it");
  });
});

describe('the words of a new one', () => {
  it("follows the PC's own rule", () => {
    expect([notATask('Add tests'), notATask('x'.repeat(MAX_TASK))]).toEqual([null, null]);
    expect(notATask(' --yolo')).toContain('dash');
    expect(notATask('x'.repeat(MAX_TASK + 1))).toContain('long');
    expect(cleanTask(' a\u0007b\u001b[2J\n\tc\u0085 ')).toBe('ab[2J\n\tc');
  });
});
