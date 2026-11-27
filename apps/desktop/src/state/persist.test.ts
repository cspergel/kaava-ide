import { describe, expect, it } from 'vitest';
import { migrate, parseLayout, type LayoutRecord, type LocalView } from './persist';

/** localStorage as a map, with what the move did applied by `apply`. */
class Local implements LocalView {
  constructor(readonly m = new Map<string, string>()) {}
  keys(): string[] {
    return [...this.m.keys()];
  }
  get(k: string): string | null {
    return this.m.get(k) ?? null;
  }
}

/** A supervisor that keeps what it is sent, as `set_setting` and `save_layout` would. */
class Supervisor {
  settings: Record<string, string> = {};
  layout: unknown = undefined;
  state() {
    return { settings: { ...this.settings }, layout: this.layout };
  }
}

const RECORD: LayoutRecord = { v: 1, preset: 'focus', split: { arrangement: 'side', panes: ['k1', 'k2'], typing: 1, locked: [true, false] }, shown: 'k2' };

describe('the one-time move out of localStorage', () => {
  /** An older build's localStorage. */
  const older = () =>
    new Local(
      new Map([
        ['kaava.projects.recent', JSON.stringify(['C:\\a', 'D:\\b'])],
        ['kaava.cwd', 'E:\\old'],
        ['kaava.layout', 'focus'],
        ['kaava.split.side', '{}'],
        ['kaava.theme', 'light'],
        ['kaava.ambient', 'off'],
        ['unrelated', 'x'],
      ]),
    );

  it('sends each key once, removes it only once the supervisor holds it, keeps the paint cache, and then does nothing', () => {
    const local = older();
    const sup = new Supervisor();
    // First state: the supervisor holds nothing yet. Everything is sent, nothing removed.
    const first = migrate(local, sup.state());
    expect(first.settings).toEqual([
      ['recent_folders', JSON.stringify(['C:\\a', 'D:\\b', 'E:\\old'])],
      ['theme', 'light'],
      ['ambient', 'off'],
    ]);
    expect(first.preset).toBe('focus');
    expect(first.remove, 'removed before the supervisor confirmed').toEqual([]);
    expect(first.paint).toEqual([]);
    // The writes land; the next state holds them.
    for (const [k, v] of first.settings) sup.settings[k] = v;
    sup.layout = { ...RECORD, preset: first.preset! };
    const second = migrate(local, sup.state());
    expect(second.settings, 'sent twice').toEqual([]);
    expect(second.remove.sort()).toEqual(['kaava.cwd', 'kaava.layout', 'kaava.projects.recent', 'kaava.split.side']);
    expect(second.remove, 'the paint cache was removed').not.toContain('kaava.theme');
    for (const k of second.remove) local.m.delete(k);
    // A third run: nothing to do.
    expect(migrate(local, sup.state())).toEqual({ settings: [], preset: null, remove: [], paint: [] });
    expect(local.keys().sort()).toEqual(['kaava.ambient', 'kaava.theme', 'unrelated']);
  });

  it('a write the supervisor never confirmed is sent again, and nothing is removed', () => {
    const local = older();
    const sup = new Supervisor();
    migrate(local, sup.state()); // its set_settings were lost
    const again = migrate(local, sup.state());
    expect(again.settings.map(([k]) => k)).toEqual(['recent_folders', 'theme', 'ambient']);
    expect(again.remove).toEqual([]);
  });

  it("the supervisor's theme is the truth: a different paint cache is written back, not sent", () => {
    const local = new Local(new Map([['kaava.theme', 'light']]));
    const m = migrate(local, { settings: { theme: 'dark' } });
    expect(m.settings).toEqual([]);
    expect(m.paint).toEqual([['kaava.theme', 'dark']]);
  });

  it('a fresh install has nothing to move', () => {
    expect(migrate(new Local(), { settings: {} })).toEqual({ settings: [], preset: null, remove: [], paint: [] });
  });

  it('a recent list that is not a list moves only the old folder box', () => {
    const local = new Local(new Map([['kaava.projects.recent', '{oops'], ['kaava.cwd', 'C:\\x']]));
    expect(migrate(local, { settings: {} }).settings).toEqual([['recent_folders', JSON.stringify(['C:\\x'])]]);
  });
});

describe('parseLayout', () => {
  it('reads a record back as it was saved', () => {
    expect(parseLayout(JSON.parse(JSON.stringify(RECORD)))).toEqual(RECORD);
    expect(parseLayout({ v: 1, preset: 'agents', split: null, shown: null })).toEqual({ v: 1, preset: 'agents', split: null, shown: null });
  });

  it('refuses anything else: another version, a bad preset, a split with one pane or one session twice', () => {
    const bad: unknown[] = [
      null,
      'focus',
      { ...RECORD, v: 2 },
      { ...RECORD, preset: 'grid' },
      { ...RECORD, shown: 5 },
      { ...RECORD, split: { ...RECORD.split, arrangement: 'diagonal' } },
      { ...RECORD, split: { ...RECORD.split, panes: ['k1'] } },
      { ...RECORD, split: { ...RECORD.split, panes: ['k1', 'k1'] } },
      { ...RECORD, split: { ...RECORD.split, typing: 2 } },
      { ...RECORD, split: { ...RECORD.split, locked: [true] } },
    ];
    for (const v of bad) expect(parseLayout(v), JSON.stringify(v)).toBeNull();
  });

  // The multi-pane layouts: three and four panes, and the terminals' numbers, in the same version.
  it('reads three- and four-pane splits and the chips back; an older two-pane record reads as it did', () => {
    const grid: LayoutRecord = { v: 1, preset: 'agents', split: { arrangement: 'grid', panes: ['k1', 'k2', 'k3', 'k4'], typing: 3, locked: [false, true, false, false] }, shown: 'k4', chips: { k1: 1, k2: 2, k3: 3, k4: 7 } };
    expect(parseLayout(JSON.parse(JSON.stringify(grid)))).toEqual(grid);
    const three: LayoutRecord = { v: 1, preset: 'focus', split: { arrangement: 'main3', panes: ['a', 'b', 'c'], typing: null, locked: [true, true, true] }, shown: 'a' };
    expect(parseLayout(three)).toEqual(three);
    expect(parseLayout({ ...three, split: { ...three.split!, arrangement: 'cols3' } })?.split?.arrangement).toBe('cols3');
    // What an older build saved: two panes, no chips.
    const old = JSON.parse(JSON.stringify(RECORD));
    expect(parseLayout(old)).toEqual(RECORD);
    expect('chips' in parseLayout(old)!).toBe(false);
  });

  it('refuses a split whose panes do not fit its arrangement, a typing pane past the last, or bad chips', () => {
    const s = { arrangement: 'grid', panes: ['k1', 'k2', 'k3', 'k4'], typing: 0, locked: [false, false, false, false] };
    const bad: unknown[] = [
      { ...RECORD, split: { ...s, panes: ['k1', 'k2', 'k3'] } },
      { ...RECORD, split: { ...s, arrangement: 'main3' } },
      { ...RECORD, split: { ...s, panes: ['k1', 'k2', 'k3', 'k1'] } },
      { ...RECORD, split: { ...s, typing: 4 } },
      { ...RECORD, split: { ...s, typing: 1.5 } },
      { ...RECORD, split: { ...s, locked: [false, false, false] } },
      { ...RECORD, split: { ...s, arrangement: 'toString' } },
      { ...RECORD, chips: { k1: 0 } },
      { ...RECORD, chips: { k1: '2' } },
      { ...RECORD, chips: [1, 2] },
    ];
    for (const v of bad) expect(parseLayout(v), JSON.stringify(v)).toBeNull();
  });

  // Project binders (the binders plan, PB10): their layouts come back as kept, for the binders'
  // chunk to read (binders/model.ts `readBinderLayouts`); an older record has none.
  it("keeps the binders' own layouts as they came, and none in an older record; a `binders` that is not an object is left out", () => {
    const binders = { shop: { preset: 'focus', shown: 'k1', expanded: true }, odd: 'kept as it came' };
    expect(parseLayout({ ...RECORD, binders })?.binders).toEqual(binders);
    expect('binders' in parseLayout(JSON.parse(JSON.stringify(RECORD)))!).toBe(false);
    expect('binders' in parseLayout({ ...RECORD, binders: ['x'] })!).toBe(false);
  });
});
