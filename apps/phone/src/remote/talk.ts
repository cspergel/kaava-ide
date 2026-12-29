// An agent's conversation as the chat shows it (docs/design/phone-remote/DESIGN.md, "Chat"), pure: the
// PC's items in, blocks out. What an agent did between two things it said is one block: a line that
// sums it up, its calls inside.

/** What one call printed and changed. A change's lines start with `+`, `-` or a space; `@@` stands for a gap. */
export interface Step {
  output: string;
  cut: boolean;
  changes: Array<{ path: string; diff: string; cut: boolean }>;
}
export function step(v: unknown): Step | null {
  if (typeof v !== 'object' || v === null) return null;
  const o = v as Record<string, unknown>;
  const changes = (Array.isArray(o.changes) ? o.changes : []).flatMap((c: Record<string, unknown> | null) => (typeof c?.path === 'string' && typeof c.diff === 'string' ? [{ path: c.path, diff: c.diff, cut: c.cut === true }] : []));
  return { output: typeof o.output === 'string' ? o.output : '', cut: o.cut === true, changes };
}

export type Item =
  | { kind: 'you'; text: string; pics?: number; at?: number }
  | { kind: 'said' | 'noted'; text: string; at?: number }
  | { kind: 'did'; id: string; tool: string; what?: string; about?: string; at?: number }
  | { kind: 'ended'; id: string; state: 'done' | 'failed' };
export interface Call {
  id: string;
  tool: string;
  what: string;
  about: string;
  state: 'open' | 'done' | 'failed';
}
interface Words {
  text: string;
  at: number | null;
}
export type Bit = ({ kind: 'you'; pics: number } & Words) | ({ kind: 'said' } & Words) | ({ kind: 'noted' } & Words) | { kind: 'did'; calls: Call[]; /** When the first began. */ at: number | null };

/** What a picture leaves in a message's text: the agent's own mark for it, or its path on the PC. */
const PICTURE = /\[Image #\d+\]|"?[A-Za-z]:\\[^\n"]*?\\photos\\\d{8}-\d{6}-[0-9a-f]{8}\.jpg"?/g;
/** The user's words without them, and how many there were. */
export function pictured(text: string): { text: string; pics: number } {
  const pics = text.match(PICTURE)?.length ?? 0;
  return { text: pics === 0 ? text : text.replace(PICTURE, '').trim(), pics };
}

/** One of the PC's items, or null: nothing from outside is trusted to have its shape. */
export function item(v: unknown): Item | null {
  if (typeof v !== 'object' || v === null) return null;
  const o = v as Record<string, unknown>;
  const s = (k: string): string | undefined => (typeof o[k] === 'string' ? (o[k] as string) : undefined);
  const at = typeof o.at === 'number' ? o.at : undefined;
  if (o.kind === 'you' && s('text')) return { kind: 'you', ...pictured(s('text')!), at };
  if ((o.kind === 'said' || o.kind === 'noted') && s('text')) return { kind: o.kind, text: s('text')!, at };
  if (o.kind === 'did' && s('id') && s('tool')) return { kind: 'did', id: s('id')!, tool: s('tool')!, what: s('what'), about: s('about'), at };
  if (o.kind === 'ended' && s('id')) return { kind: 'ended', id: s('id')!, state: o.state === 'failed' ? 'failed' : 'done' };
  return null;
}

/**
 * Codex tells most of what it does twice: the script it wrote (a call), then each command and patch the
 * script really ran (`exec-…`, with how it ended). The second is shown in place of the first.
 */
function once(items: Item[]): Item[] {
  const real = (i: Item): boolean => i.kind === 'did' && i.id.startsWith('exec-');
  if (!items.some(real)) return items;
  const same = (a: string, b: string): boolean => a.split('\n').map(base).sort().join('\n') === b.split('\n').map(base).sort().join('\n');
  const ended = new Set(items.flatMap((i) => (i.kind === 'ended' ? [i.id] : [])));
  const taken = new Set<number>();
  return items.filter((i, n) => {
    if (i.kind !== 'did' || real(i)) return true;
    if (i.tool === 'exec' && !i.what) return !ended.has(i.id) && !items.slice(n).some(real);
    const at = items.findIndex((j, k) => k > n && !taken.has(k) && real(j) && j.kind === 'did' && j.tool === i.tool && (j.what === i.what || (i.tool === 'apply_patch' && same(j.what ?? '', i.what ?? ''))));
    if (at >= 0) taken.add(at);
    return at < 0;
  });
}

/** The blocks of each list last asked for: a chat's list is never added to, only replaced. */
const made = new WeakMap<Item[], Bit[]>();
/** The blocks, in order. A call with no end known is over once anything was said after it. Not to be changed. */
export function bits(all: Item[]): Bit[] {
  let out = made.get(all);
  if (!out) made.set(all, (out = blocks(all)));
  return out;
}
function blocks(all: Item[]): Bit[] {
  const items = once(all);
  const out: Bit[] = [];
  const ends = new Map<string, 'done' | 'failed'>();
  for (const i of items) if (i.kind === 'ended') ends.set(i.id, i.state);
  let last = -1;
  items.forEach((i, n) => (i.kind === 'you' || i.kind === 'said' || i.kind === 'noted') && (last = n));
  items.forEach((i, n) => {
    if (i.kind === 'ended') return;
    if (i.kind !== 'did') {
      out.push(i.kind === 'you' ? { kind: 'you', text: i.text, pics: i.pics ?? 0, at: i.at ?? null } : { kind: i.kind, text: i.text, at: i.at ?? null });
      return;
    }
    const call: Call = { id: i.id, tool: i.tool, what: i.what ?? '', about: i.about ?? '', state: ends.get(i.id) ?? (n < last ? 'done' : 'open') };
    const b = out[out.length - 1];
    if (b?.kind === 'did') b.calls.push(call);
    else out.push({ kind: 'did', calls: [call], at: i.at ?? null });
  });
  return out;
}

type Sort = 'run' | 'edit' | 'read' | 'search' | 'web' | 'agent' | 'other';
const SORTS: Record<string, Sort> = {
  Bash: 'run', PowerShell: 'run', exec_command: 'run', shell: 'run', shell_command: 'run', local_shell: 'run', exec: 'run', web__run: 'web',
  Edit: 'edit', Write: 'edit', MultiEdit: 'edit', NotebookEdit: 'edit', apply_patch: 'edit',
  Read: 'read', Grep: 'search', Glob: 'search', WebSearch: 'web', WebFetch: 'web', Agent: 'agent', Task: 'agent',
};
const sortOf = (c: Call): Sort => SORTS[c.tool] ?? 'other';
const files = (c: Call): string[] => c.what.split('\n').filter(Boolean);
const base = (p: string): string => p.split(/[\\/]/).filter(Boolean).pop() ?? p;
const first = (t: string): string => t.trim().split('\n')[0];

/** One call in a line: what was done, and to what. */
export function callWords(c: Call): string {
  const name = files(c).map(base).join(', ');
  switch (sortOf(c)) {
    case 'run':
      return c.about || first(c.what) || 'A command';
    case 'edit':
      return `${c.tool === 'Write' ? 'Wrote' : 'Edited'} ${name || 'a file'}`;
    case 'read':
      return `Read ${name || 'a file'}`;
    case 'search':
      return `Searched for ${first(c.what) || 'files'}`;
    case 'web':
      return `Looked up ${first(c.what) || 'something'}`;
    case 'agent':
      return `Agent: ${c.about || first(c.what)}`;
    default: {
      const mcp = /^mcp__(.+?)__(.+)$/.exec(c.tool);
      return `${mcp ? mcp[2] : c.tool}`.replace(/_/g, ' ') + (c.about ? `: ${c.about}` : '');
    }
  }
}
/** The command itself, or every file: what opening a call's line shows. Empty when its line says it all. */
export function callMore(c: Call): string {
  const words = callWords(c);
  return c.what && !words.endsWith(c.what.trim()) ? c.what : '';
}

const count = (n: number, one: string, many: string): string => (n === 1 ? one : `${n} ${many}`);
/** Many calls in a line: "Ran 3 commands, edited app.ts". */
export function sumWords(calls: Call[]): string {
  if (calls.length === 1) return callWords(calls[0]);
  const by = (s: Sort): Call[] => calls.filter((c) => sortOf(c) === s);
  const names = (s: Sort): string[] => [...new Set(by(s).flatMap(files).map(base))];
  const parts: string[] = [];
  const add = (n: number, words: string): void => void (n > 0 && parts.push(words));
  const some = (l: string[]): string => (l.length === 1 ? l[0] : `${l.length} files`);
  add(by('run').length, `ran ${count(by('run').length, 'a command', 'commands')}`);
  add(by('edit').length, `edited ${some(names('edit'))}`);
  add(by('read').length, `read ${some(names('read'))}`);
  add(by('search').length, `searched ${count(by('search').length, 'once', 'times')}`);
  add(by('web').length, `looked up ${count(by('web').length, 'a page', 'pages')}`);
  add(by('agent').length, `started ${count(by('agent').length, 'an agent', 'agents')}`);
  add(by('other').length, `used ${count(by('other').length, 'a tool', 'tools')}`);
  const t = parts.join(', ');
  return t.charAt(0).toUpperCase() + t.slice(1);
}
