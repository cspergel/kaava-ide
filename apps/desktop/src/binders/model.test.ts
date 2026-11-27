// The desktop's binder model (the binders plan, Task 5), pure: keys, membership, the one-time move
// of a layout, the rows' chevrons and nested lines.
import { describe, expect, it } from 'vitest';
import type { LayoutRecord, SplitRecord } from '../state/persist';
import { BinderModel, addDirLines, binderKey, binderLines, idOfKey, inside, layoutEntries, readBinderLayouts, rootIndex, rootName, saveLayouts, type BinderLayout } from './model';
import type { BinderRecord, MembershipEntry } from './proto';

const SHOP: BinderRecord = { id: 'shop', name: 'Shop', explicit: true, open: true, position: 0, roots: [{ path: 'C:\\Work\\Shop\\api' }, { path: 'C:\\Work\\Shop\\web' }] };
const NOTES: BinderRecord = { id: 'notes', explicit: false, open: true, position: 1, roots: [{ path: 'C:\\Work\\Notes' }] };
const OLD: BinderRecord = { id: 'old', name: 'Old', explicit: true, open: false, roots: [{ path: 'D:\\Old' }], last_opened_at: 5 };
const OLDER: BinderRecord = { id: 'older', explicit: true, open: false, roots: [{ path: 'D:\\Older' }], last_opened_at: 2 };
const split = (panes: string[]): SplitRecord => ({ arrangement: 'side', panes, typing: 0, locked: [false, false] });
const entry = (session_id: number, binder_id: string, via: MembershipEntry['via'] = 'root', worktree?: MembershipEntry['worktree']): MembershipEntry => ({ session_id, binder_id, via, ...(worktree ? { worktree } : {}) });

describe('keys', () => {
  it("an implicit binder is its primary folder's project, as without binders; an explicit one is `binder:<id>`", () => {
    expect(binderKey(NOTES)).toBe('c:\\work\\notes');
    expect(binderKey(SHOP)).toBe('binder:shop');
    expect(idOfKey('binder:shop')).toBe('shop');
    expect(idOfKey('c:\\work\\notes')).toBeNull();
  });

  it('a folder is inside a root by its key (case and separators alike), not by a shared prefix', () => {
    expect(inside('c:/work/shop/API/src', 'C:\\Work\\Shop\\api')).toBe(true);
    expect(inside('C:\\Work\\Shop\\api', 'C:\\Work\\Shop\\api\\')).toBe(true);
    expect(inside('C:\\Work\\Shop\\api2', 'C:\\Work\\Shop\\api')).toBe(false);
    expect(inside('D:\\x', 'D:\\')).toBe(true);
    expect(inside(undefined, 'C:\\')).toBe(false);
  });

  it('the innermost root wins', () => {
    expect(rootIndex(['C:\\Mono', 'C:\\Mono\\pkg\\ui'], 'C:\\Mono\\pkg\\ui\\src')).toBe(1);
    expect(rootIndex(['C:\\Mono\\pkg\\ui', 'C:\\Mono'], 'C:\\Mono\\pkg\\ui\\src')).toBe(0);
    expect(rootIndex(['C:\\Mono'], 'C:\\Elsewhere')).toBe(-1);
  });
});

describe('the model', () => {
  it("a session's project is its binder's, as the supervisor said; one it has not answered for has none", () => {
    const m = new BinderModel();
    m.setBinders([SHOP, NOTES]);
    m.setMembership([entry(1, 'shop'), entry(2, 'notes')], true);
    expect([m.keyOf(1), m.keyOf(2), m.keyOf(3)]).toEqual(['binder:shop', 'c:\\work\\notes', undefined]);
    // Later entries change only the sessions they name; a whole list (a new watch) replaces all.
    m.setMembership([entry(2, 'shop', 'tab')], false);
    expect([m.keyOf(1), m.keyOf(2)]).toEqual(['binder:shop', 'binder:shop']);
    m.setMembership([entry(3, 'notes')], true);
    expect([m.keyOf(1), m.keyOf(3)]).toEqual([undefined, 'c:\\work\\notes']);
  });

  it('a binder made explicit changes its key once (the one-time move); the next list changes nothing', () => {
    const m = new BinderModel();
    expect(m.setBinders([NOTES]), 'the first list: nothing was keyed before').toEqual([]);
    const named = { ...NOTES, explicit: true, name: 'Notes' };
    expect(m.setBinders([named])).toEqual([['c:\\work\\notes', 'binder:notes']]);
    expect(m.setBinders([named])).toEqual([]);
  });

  it('open ones by position, closed ones last opened first; a project key finds its binder', () => {
    const m = new BinderModel();
    m.setBinders([OLDER, NOTES, OLD, SHOP]);
    expect(m.open().map((b) => b.id)).toEqual(['shop', 'notes']);
    expect(m.closed().map((b) => b.id)).toEqual(['old', 'older']);
    expect([m.byKey('binder:shop')?.id, m.byKey('c:\\work\\notes')?.id, m.byKey('c:\\work\\shop\\api')]).toEqual(['shop', 'notes', undefined]);
  });

  it('the chevron: more than one folder, or a worktree with a tab in it; never a closed binder, never a plain one', () => {
    const m = new BinderModel();
    m.setBinders([SHOP, NOTES, { ...OLD, roots: [{ path: 'D:\\Old' }, { path: 'D:\\Old2' }] }]);
    m.setMembership([entry(1, 'notes'), entry(2, 'notes', 'worktree', { path: 'C:\\Work\\Notes\\.claude\\worktrees\\a' })], true);
    expect([...m.nested(new Set([1]))]).toEqual(['binder:shop']);
    expect([...m.nested(new Set([1, 2]))].sort()).toEqual(['binder:shop', 'c:\\work\\notes']);
  });
});

describe('the nested lines and the breadcrumb', () => {
  const members = new Map<number, MembershipEntry>([
    [1, entry(1, 'shop')],
    [2, entry(2, 'shop')],
    [3, entry(3, 'shop', 'worktree', { path: 'C:\\Work\\Shop\\api\\.claude\\worktrees\\kaava-s03', branch: 'worktree-kaava-s03' })],
    [4, entry(4, 'shop', 'worktree', { path: 'C:\\wt\\api-fix' })],
    [5, entry(5, 'notes')],
  ]);
  const tabs = [
    { id: 1, folder: 'C:\\Work\\Shop\\api\\src' },
    { id: 2, folder: 'C:\\Work\\Shop\\web' },
    { id: 3, folder: 'C:\\Work\\Shop\\api\\.claude\\worktrees\\kaava-s03' },
    { id: 4, folder: 'C:\\wt\\api-fix' },
    { id: 5, folder: 'C:\\Work\\Notes' },
  ];

  it("each root with its tabs, each worktree with a tab under its root (one outside every root under the primary); another binder's tabs left out", () => {
    expect(binderLines(SHOP, tabs, members)).toEqual([
      { path: 'C:\\Work\\Shop\\api', name: 'api', missing: false, tabs: [1], worktrees: [{ path: 'C:\\Work\\Shop\\api\\.claude\\worktrees\\kaava-s03', branch: 'worktree-kaava-s03', tabs: [3] }, { path: 'C:\\wt\\api-fix', tabs: [4] }] },
      { path: 'C:\\Work\\Shop\\web', name: 'web', missing: false, tabs: [2], worktrees: [] },
    ]);
  });

  it('the breadcrumb names a root only when it is not the primary', () => {
    expect(rootName(SHOP, members.get(2), 'C:\\Work\\Shop\\web')).toBe('web');
    expect(rootName(SHOP, members.get(1), 'C:\\Work\\Shop\\api\\src')).toBeNull();
    expect(rootName(SHOP, members.get(3), 'C:\\Work\\Shop\\api\\.claude\\worktrees\\kaava-s03')).toBeNull();
    expect(rootName(NOTES, members.get(5), 'C:\\Work\\Notes')).toBeNull();
    expect(rootName(undefined, undefined, 'C:\\x')).toBeNull();
  });
});

describe('the layout record (PB10)', () => {
  const model = (...b: BinderRecord[]): BinderModel => {
    const m = new BinderModel();
    m.setBinders(b);
    return m;
  };

  it("on save, an explicit binder's layout goes under `binders`, an implicit one's stays under `projects`; the closed ones' are kept", () => {
    const record: LayoutRecord = { v: 1, preset: 'agents', split: null, shown: null, projects: { 'binder:shop': { preset: 'focus' }, 'c:\\work\\notes': { split: split(['a', 'b']) } } };
    saveLayouts(record, new Map<string, BinderLayout>([['shop', { shown: 'k1', expanded: true }], ['old', { preset: 'agents' }]]));
    expect(record.projects).toEqual({ 'c:\\work\\notes': { split: split(['a', 'b']) } });
    expect(record.binders).toEqual({ shop: { preset: 'focus', shown: 'k1', expanded: true }, old: { preset: 'agents' } });
  });

  it('with no binder entry, a record keeps no `binders`, and an older record reads as before', () => {
    const record: LayoutRecord = { v: 1, preset: 'agents', split: null, shown: null, projects: { 'c:\\a': { preset: 'focus' } } };
    saveLayouts(record, new Map());
    expect(record).toEqual({ v: 1, preset: 'agents', split: null, shown: null, projects: { 'c:\\a': { preset: 'focus' } } });
    expect(layoutEntries(record, model(NOTES), new Map())).toEqual([['c:\\a', { preset: 'focus' }]]);
  });

  it("an implicit binder's layout stays where it is: by its folder's key", () => {
    const record: LayoutRecord = { v: 1, preset: 'agents', split: null, shown: null, projects: { 'c:\\work\\notes': { preset: 'focus' } } };
    expect(layoutEntries(record, model(NOTES), new Map())).toEqual([['c:\\work\\notes', { preset: 'focus' }]]);
  });

  it("a binder made explicit since takes its folder's entry (the one-time move); once it has its own, the folder's never overwrites it", () => {
    const named = { ...NOTES, explicit: true };
    const before: LayoutRecord = { v: 1, preset: 'agents', split: null, shown: null, projects: { 'c:\\work\\notes': { preset: 'focus', split: split(['a', 'b']) } } };
    expect(layoutEntries(before, model(named), new Map())).toEqual([['binder:notes', { preset: 'focus', split: split(['a', 'b']) }]]);
    // An older build wrote the folder's entry again after the move: the binder's own wins.
    const after: LayoutRecord = { ...before, binders: { notes: { preset: 'agents' } } };
    expect(layoutEntries(after, model(named), new Map())).toEqual([['binder:notes', { preset: 'agents' }]]);
    // An entry with only its expanded row is not a layout: the folder's is still moved in.
    const expandedOnly: LayoutRecord = { ...before, binders: { notes: { expanded: true } } };
    expect(layoutEntries(expandedOnly, model(named), new Map())).toEqual([['binder:notes', { preset: 'focus', split: split(['a', 'b']), expanded: true }]]);
  });

  it("a closed binder's layout is kept aside, a forgotten one's dropped, an implicit one's `binders` entry gives only its expanded row", () => {
    const record: LayoutRecord = { v: 1, preset: 'agents', split: null, shown: null, binders: { old: { preset: 'focus', shown: 'k9' }, gone: { preset: 'focus' }, notes: { expanded: true, preset: 'focus' } } };
    const closed = new Map<string, BinderLayout>();
    expect(layoutEntries(record, model(OLD, NOTES), closed)).toEqual([['c:\\work\\notes', { expanded: true }]]);
    expect([...closed]).toEqual([['old', { preset: 'focus', shown: 'k9' }]]);
  });

  it('reads each binder entry that reads, and leaves out one that does not', () => {
    expect(readBinderLayouts({ a: { preset: 'focus', split: { arrangement: 'nine' } }, b: 'x', c: { expanded: 'yes' }, d: { shown: 'k', expanded: true } })).toEqual({ a: { preset: 'focus' }, d: { shown: 'k', expanded: true } });
    expect(readBinderLayouts(undefined)).toEqual({});
  });
});

describe("PB11's composer fill", () => {
  const SPACED: BinderRecord = { ...SHOP, roots: [...SHOP.roots, { path: 'C:\\My Work\\infra' }] };
  it("one /add-dir line per folder but the tab's own, the primary among them when the tab is elsewhere; a path with a space quoted", () => {
    expect(addDirLines(SPACED, 'C:\\Work\\Shop\\api\\src')).toBe('/add-dir C:\\Work\\Shop\\web\n/add-dir "C:\\My Work\\infra"');
    expect(addDirLines(SPACED, 'C:\\Work\\Shop\\web')).toBe('/add-dir C:\\Work\\Shop\\api\n/add-dir "C:\\My Work\\infra"');
  });
  it("a worktree's tab counts as its repository's folder; a binder of one folder gives none", () => {
    expect(addDirLines(SHOP, 'C:\\Work\\Shop\\api\\.claude\\worktrees\\x')).toBe('/add-dir C:\\Work\\Shop\\web');
    expect(addDirLines(NOTES, 'C:\\Work\\Notes')).toBe('');
  });
});
