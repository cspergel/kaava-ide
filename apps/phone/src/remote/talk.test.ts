import { expect, it } from 'vitest';
import { bits, callMore, callWords, item, sumWords, type Call, type Item } from './talk';

const did = (id: string, tool: string, what?: string, about?: string): Item => ({ kind: 'did', id, tool, what, about });
const call = (tool: string, what = '', about = ''): Call => ({ id: 'x', tool, what, about, state: 'done' });

it('puts what was done between two things said in one block, with how each call ended', () => {
  const b = bits([{ kind: 'you', text: 'Fix it', at: 5 }, did('a', 'Bash', 'npm test'), { kind: 'ended', id: 'a', state: 'failed' }, did('b', 'Edit', 'C:\\w\\app.ts'), { kind: 'said', text: 'Fixed.' }, did('c', 'Bash', 'npm test')]);
  expect(b.map((x) => (x.kind === 'did' ? x.calls.map((c) => `${c.id} ${c.state}`) : `${x.kind} ${x.text} ${x.at}`))).toEqual(['you Fix it 5', ['a failed', 'b done'], 'said Fixed. null', ['c open']]);
});

it('says a call in words, and keeps the whole command one tap away', () => {
  expect([call('Bash', 'npm test\nexit', 'Run the tests'), call('exec_command', 'git log\nexit'), call('Edit', 'C:\\w\\src\\app.ts'), call('Write', '/w/new.md'), call('apply_patch', 'src/a.rs\nb.md'), call('Grep', 'foo.*'), call('Agent', 'long prompt', 'Check it'), call('mcp__chrome__read_page')].map(callWords)).toEqual(['Run the tests', 'git log', 'Edited app.ts', 'Wrote new.md', 'Edited a.rs, b.md', 'Searched for foo.*', 'Agent: Check it', 'read page']);
  expect(callMore(call('Bash', 'npm test', 'Run the tests'))).toBe('npm test');
  expect(callMore(call('Bash', 'npm test'))).toBe('');
  expect(callMore(call('Bash', 'npm test\nrm -r b'))).toBe('npm test\nrm -r b');
});

it('sums up many calls', () => {
  expect(sumWords([call('Bash', 'a'), call('PowerShell', 'b'), call('Edit', 'x/app.ts'), call('Edit', 'x/app.ts'), call('Read', 'a'), call('Read', 'b')])).toBe('Ran 2 commands, edited app.ts, read 2 files');
  expect(sumWords([call('Bash', 'a', 'Build it')])).toBe('Build it');
  expect(sumWords([call('Foo'), call('Bash', 'x')])).toBe('Ran a command, used a tool');
});

it('takes nothing without its shape', () => {
  expect([null, 3, {}, { kind: 'you' }, { kind: 'did', id: 'a' }, { kind: 'ended' }, { kind: 'new', text: 'x' }].map(item)).toEqual([null, null, null, null, null, null, null]);
  expect(item({ kind: 'ended', id: 'a', state: 'later' })).toEqual({ kind: 'ended', id: 'a', state: 'done' });
});

it('keeps a note between two steps, apart from the answers', () => {
  const b = bits([did('a', 'Bash', 'x'), item({ kind: 'noted', text: 'Next, the tests.', at: 7 })!, did('b', 'Bash', 'y')]);
  expect(b.map((x) => (x.kind === 'did' ? x.calls.map((c) => c.state) : [x.kind, x.text, x.at]))).toEqual([['done'], ['noted', 'Next, the tests.', 7], ['open']]);
});
