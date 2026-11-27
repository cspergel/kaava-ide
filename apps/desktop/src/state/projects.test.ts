import { describe, expect, it } from 'vitest';
import { NO_FOLDER, Projects, folderKey, folderName, loadRecent, pushRecent, RECENT_MAX } from './projects';

describe('a project is a folder, compared as Windows compares paths', () => {
  it('drive-letter case, slashes and a trailing separator make no difference', () => {
    expect(folderKey('C:\\Work\\App\\')).toBe(folderKey('c:/work/app'));
    expect(folderKey('C:\\Work\\App')).toBe(folderKey('C:\\WORK\\APP'));
    expect(folderKey('C:\\Work\\App')).not.toBe(folderKey('C:\\Work\\Apps'));
  });

  it('keeps a UNC path a UNC path, and a drive root a root', () => {
    expect(folderKey('\\\\server\\share\\x')).toBe('\\\\server\\share\\x');
    expect(folderKey('//server/share/x/')).toBe('\\\\server\\share\\x');
    expect(folderKey('\\\\server\\share\\x')).not.toBe(folderKey('\\server\\share\\x'));
    expect(folderKey('C:\\')).toBe('c:\\');
    expect(folderKey('c:')).toBe('c:\\');
  });

  it('a session with no folder (an older supervisor) is in the one project with no folder', () => {
    expect(folderKey(undefined)).toBe(NO_FOLDER);
    expect(folderKey('')).toBe(NO_FOLDER);
    expect(folderKey('   ')).toBe(NO_FOLDER);
  });

  it("is named after the folder's last segment", () => {
    expect(folderName('C:\\Work\\DippMe\\')).toBe('DippMe');
    expect(folderName('\\\\server\\share\\x')).toBe('x');
    expect(folderName('C:\\')).toBe('C:\\');
  });
});

describe('Projects: the folders sessions run in, in the order first seen', () => {
  it('two sessions in one folder, written differently, are one project', () => {
    const p = new Projects();
    const a = p.add('C:\\Work\\App\\');
    const b = p.add('c:/work/app');
    expect(a).toBe(b);
    expect(p.list([a]).map((x) => x.name)).toEqual(['App']);
  });

  it('two projects that share a name each get their parent folder in it; one alone does not', () => {
    const p = new Projects();
    const a = p.add('C:\\Work\\app');
    const b = p.add('D:\\Home\\app');
    const c = p.add('D:\\Home\\other');
    expect(p.list([a, b, c]).map((x) => x.name)).toEqual(['Work\\app', 'Home\\app', 'other']);
    expect(p.list([a, c]).map((x) => x.name), 'the other app is not shown').toEqual(['app', 'other']);
  });

  it('the order is stable: a project whose sessions all closed comes back in its place', () => {
    const p = new Projects();
    const a = p.add('C:\\a');
    const b = p.add('C:\\b');
    const c = p.add('C:\\c');
    expect(p.list([a, c]).map((x) => x.key)).toEqual([a, c]);
    expect(p.add('c:/b/'), 'reopened').toBe(b);
    expect(p.list([c, b, a]).map((x) => x.key)).toEqual([a, b, c]);
  });

  it('keeps the folder as first written, and "Sessions" for no folder', () => {
    const p = new Projects();
    const a = p.add('C:\\Work\\App\\');
    const none = p.add(undefined);
    expect(p.get(a)?.folder).toBe('C:\\Work\\App');
    expect(p.get(none)).toMatchObject({ folder: null, name: 'Sessions' });
  });

  it("remembers each project's last shown session", () => {
    const p = new Projects();
    const a = p.add('C:\\a');
    expect(p.lastShown(a)).toBeNull();
    p.setShown(a, 4);
    p.setShown(a, 7);
    expect(p.lastShown(a)).toBe(7);
  });
});

describe('the recent folders (kaava.projects.recent)', () => {
  const memory = (initial?: string) => {
    const store = new Map<string, string>(initial === undefined ? [] : [['kaava.projects.recent', initial]]);
    return { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v), store };
  };

  it('most recent first, one entry per folder, at most 10', () => {
    const s = memory();
    for (let i = 0; i < 12; i++) pushRecent(s, `C:\\p${i}`);
    expect(JSON.parse(s.store.get('kaava.projects.recent')!), 'what is stored is capped').toHaveLength(RECENT_MAX);
    pushRecent(s, 'c:/p5/');
    const got = loadRecent(s);
    expect(got).toHaveLength(RECENT_MAX);
    expect(RECENT_MAX).toBe(10);
    expect(got[0]).toBe('c:/p5/');
    expect(got.slice(1, 4)).toEqual(['C:\\p11', 'C:\\p10', 'C:\\p9']);
    expect(got.filter((f) => folderKey(f) === folderKey('C:\\p5'))).toHaveLength(1);
    expect(got).not.toContain('C:\\p0');
  });

  it('survives a storage that throws, and garbage in it', () => {
    const throwing = {
      getItem: (): string | null => {
        throw new Error('denied');
      },
      setItem: (): void => {
        throw new Error('denied');
      },
    };
    expect(loadRecent(throwing)).toEqual([]);
    expect(() => pushRecent(throwing, 'C:\\a')).not.toThrow();
    expect(loadRecent(memory('not json'))).toEqual([]);
    expect(loadRecent(memory('{"a":1}'))).toEqual([]);
    expect(loadRecent(memory('["C:\\\\a", 5, null, "", "D:\\\\b"]'))).toEqual(['C:\\a', 'D:\\b']);
  });

  it('never stores an empty folder', () => {
    const s = memory();
    pushRecent(s, '  ');
    expect(loadRecent(s)).toEqual([]);
  });
});

describe('a project binder (the binders plan, PB1): its primary folder, and its own name', () => {
  it("a binder's project is named as the user named it, else after its primary folder; it keeps its place", () => {
    const p = new Projects();
    const a = p.add('C:\\Work\\Notes');
    p.bind('binder:shop', 'C:\\Work\\Shop\\api', 'Shop');
    p.bind(a, 'C:\\Work\\Notes');
    expect(p.list([a, 'binder:shop'])).toEqual([
      { key: a, folder: 'C:\\Work\\Notes', name: 'Notes' },
      { key: 'binder:shop', folder: 'C:\\Work\\Shop\\api', name: 'Shop' },
    ]);
    expect(p.get('binder:shop')).toEqual({ key: 'binder:shop', folder: 'C:\\Work\\Shop\\api', name: 'Shop' });
  });

  it('a name the user gave is never told apart by its parent folder; a folder name still is', () => {
    const p = new Projects();
    p.bind('binder:x', 'C:\\Work\\api', 'api');
    const b = p.add('D:\\Other\\api');
    expect(p.list(['binder:x', b]).map((i) => i.name)).toEqual(['api', 'Other\\api']);
  });

  it('a name taken away again gives the folder its name back', () => {
    const p = new Projects();
    p.bind('binder:x', 'C:\\Work\\api', 'Shop');
    p.bind('binder:x', 'C:\\Work\\api');
    expect(p.get('binder:x')?.name).toBe('api');
  });
});
