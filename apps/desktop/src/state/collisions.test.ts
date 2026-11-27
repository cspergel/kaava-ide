import { describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/radar_msgs.json';
import { parseServerMsg } from '../protocol';
import {
  COLLISION_GAP_MS,
  COLLISION_GATHER_MS,
  NO_COLLISIONS,
  applyCollision,
  collides,
  collisionFeed,
  collisionMsg,
  parseCollisionMsg,
  type Collision,
  type CollisionActions,
  type Collisions,
  type CollisionServerMsg,
} from './collisions';
import { bannerFor, offered, queueItems, railLineFor } from './collisionViews';
import { bannerWords, type Namer } from './collisionWords';

type Book = Extract<CollisionServerMsg, { type: 'collision' | 'collision_cleared' }>;
const server = (name: string): Book => fixtures.server.find((f) => f.name === name)!.json as unknown as Book;
const namer: Namer = { name: (id) => `S${String(id).padStart(2, '0')}`, time: (at) => `t${at}` };

/** A collision of `level` between `sessions` on `paths` (each edited by every session, at `at`). */
function coll(id: string, level: Collision['level'], sessions: number[], paths: string[], at = 1_000, more = 0): Book {
  return {
    type: 'collision', id, level, sessions, worktree: 'C:\\work\\App', more, since: at, dirty: true,
    files: paths.map((path) => ({ path, by: sessions.map((s, i) => ({ session_id: s, at: at + i })) })),
  };
}
const book = (...ms: Book[]): Collisions => ms.reduce(applyCollision, NO_COLLISIONS);

describe('the wire', () => {
  it('builds every client message as the fixtures have it', () => {
    const built: Record<string, unknown> = { watch_collisions: collisionMsg.watch(), collision_dismiss: collisionMsg.dismiss('both_edited-2-3-00c0ffee00c0ffee'), touched_files: collisionMsg.touchedFiles(3) };
    expect(Object.keys(built).sort()).toEqual(fixtures.client.map((f) => f.name).sort());
    for (const f of fixtures.client) expect(JSON.parse(JSON.stringify(built[f.name])), f.name).toEqual(f.json);
  });

  it('parses every server fixture whole, through the protocol', () => {
    for (const f of fixtures.server) expect(parseServerMsg(JSON.stringify(f.json)), f.name).toEqual(f.json);
  });

  it('refuses one half understood', () => {
    const good = server('collision_both_edited') as unknown as Record<string, unknown>;
    expect(parseCollisionMsg(good)).not.toBeNull();
    for (const bad of [
      { ...good, level: 'overlap' },
      { ...good, sessions: [] },
      { ...good, sessions: [-1, 2] },
      { ...good, more: 1.5 },
      { ...good, dirty: 'yes' },
      { ...good, files: [{ path: 'a', by: [{ session_id: 2 }] }] },
      { type: 'collision_cleared', id: 'x', reason: 'gone' },
      { type: 'touched_files', session_id: 3, files: [{ path: 'a', at: 1, edits: 1, also_by: ['2'] }] },
    ]) expect(parseCollisionMsg(bad as Record<string, unknown>), JSON.stringify(bad)).toBeNull();
  });
});

describe('the book', () => {
  it('keeps the same map when a message changes nothing, and drops a cleared one', () => {
    const a = book(server('collision_both_edited'));
    expect(a.size).toBe(1);
    expect(applyCollision(a, server('collision_both_edited'))).toBe(a);
    expect(applyCollision(a, { type: 'collision_cleared', id: 'nope', reason: 'clean' })).toBe(a);
    const b = applyCollision(a, { ...server('collision_both_edited'), more: 3 } as Book);
    expect(b).not.toBe(a);
    expect(b.get('both_edited-2-3-00c0ffee00c0ffee')!.more).toBe(3);
    expect(applyCollision(b, server('collision_cleared')).size).toBe(0);
  });

  it('compares a collision field by field, never as JSON (gate X1: about 19 messages a second of 7 KB each)', () => {
    const files = Array.from({ length: 20 }, (_, i) => `C:\\work\\App\\src\\file_${i}.ts`);
    let b = book(coll('a', 'both_edited', [2, 3], files, 1_000, 30));
    const json = vi.spyOn(JSON, 'stringify');
    // 30 edits (each a new time) and 30 messages that changed nothing.
    for (let i = 1; i <= 30; i++) {
      const next = applyCollision(b, coll('a', 'both_edited', [2, 3], files, 1_000 + i, 30));
      expect(next).not.toBe(b);
      expect(applyCollision(next, coll('a', 'both_edited', [2, 3], files, 1_000 + i, 30))).toBe(next);
      b = next;
    }
    expect(json).not.toHaveBeenCalled();
    json.mockRestore();
  });

  it('takes a collision whose any field changed as a new one', () => {
    type One = Extract<Book, { type: 'collision' }>;
    const base: One = { ...(coll('a', 'both_edited', [2, 3], ['C:\\x.rs', 'C:\\y.rs']) as One), other_worktree: 'C:\\wt' };
    const b = book(base);
    const by = (f: number, change: Partial<Collision['files'][0]['by'][0]>): One => ({ ...base, files: base.files.map((x, i) => (i === f ? { ...x, by: x.by.map((y, j) => (j === 1 ? { ...y, ...change } : y)) } : x)) });
    const changed: Record<string, One> = {
      level: { ...base, level: 'changed_under' },
      sessions: { ...base, sessions: [2, 4] },
      worktree: { ...base, worktree: 'C:\\other' },
      other_worktree: { ...base, other_worktree: undefined },
      more: { ...base, more: 1 },
      since: { ...base, since: 5 },
      dirty: { ...base, dirty: false },
      'a file less': { ...base, files: base.files.slice(1) },
      "a file's path": { ...base, files: [{ ...base.files[0], path: 'C:\\z.rs' }, base.files[1]] },
      'an edit less': { ...base, files: [{ ...base.files[0], by: base.files[0].by.slice(1) }, base.files[1]] },
      "an edit's session": by(1, { session_id: 4 }),
      "an edit's time": by(1, { at: 7 }),
      "an edit's subagent": by(1, { child: 'agent-1' }),
    };
    for (const [what, m] of Object.entries(changed)) expect(applyCollision(b, m), what).not.toBe(b);
    expect(applyCollision(b, { ...base })).toBe(b);
  });
});

describe('the feed (paced like the Spy: A1)', () => {
  function rig() {
    let now = 0;
    const armed: Array<{ fn: () => void; at: number; live: boolean }> = [];
    let store: Collisions = NO_COLLISIONS;
    const writes: Collisions[] = [];
    const feed = collisionFeed(() => store, (c) => { store = c; writes.push(c); }, {
      now: () => now,
      set: (fn, ms) => { const t = { fn, at: now + ms, live: true }; armed.push(t); return t; },
      clear: (t) => { (t as { live: boolean }).live = false; },
    });
    const advance = (ms: number): void => {
      now += ms;
      for (const t of armed) if (t.live && t.at <= now) { t.live = false; t.fn(); }
    };
    return { feed, writes, armed, advance, store: () => store };
  }

  it('arms nothing until a message comes (X2)', () => {
    const r = rig();
    r.advance(60_000);
    expect(r.armed.length).toBe(0);
    expect(r.writes.length).toBe(0);
  });

  it("writes one round's messages once, after the gathering window and not before", () => {
    const r = rig();
    r.feed(coll('a', 'both_edited', [2, 3], ['x']));
    r.feed(coll('b', 'changed_under', [2, 3], ['y']));
    r.advance(COLLISION_GATHER_MS - 1);
    expect(r.writes.length).toBe(0);
    r.advance(1);
    expect(r.writes.length).toBe(1);
    expect([...r.store().keys()]).toEqual(['a', 'b']);
  });

  it('writes at most once per gap, however many rounds come', () => {
    const r = rig();
    for (let i = 0; i < 40; i++) {
      r.feed(coll('a', 'both_edited', [2, 3], ['x'], 1_000 + i));
      r.advance(25);
    }
    r.advance(COLLISION_GAP_MS);
    // 1 s of rounds every 25 ms: the first after 50 ms, then one per 500 ms.
    expect(r.writes.length).toBeLessThanOrEqual(3);
    expect(r.writes.length).toBeGreaterThanOrEqual(2);
    expect(r.store().get('a')!.since).toBe(1_039);
  });

  it('writes nothing for a round that changed nothing', () => {
    const r = rig();
    r.feed(coll('a', 'both_edited', [2, 3], ['x']));
    r.advance(COLLISION_GATHER_MS);
    r.feed(coll('a', 'both_edited', [2, 3], ['x']));
    r.advance(COLLISION_GAP_MS);
    expect(r.writes.length).toBe(1);
  });
});

describe('the banner', () => {
  it('shows for both sides of an L1, from each one\'s side', () => {
    const b = book(server('collision_both_edited'));
    const two = bannerFor(b, 2)!;
    const three = bannerFor(b, 3)!;
    expect([two.other, three.other]).toEqual([3, 2]);
    expect(bannerFor(b, 4)).toBeNull();
    expect(bannerWords(three, namer).lines[0]).toBe('S02 is also editing progress.ts (and 2 more files) in C:\\work\\App.');
    expect(bannerWords(two, namer).lines[1]).toBe('Edited by both since it was last committed: S02 at t1764100920000, S03 at t1764101100000.');
  });

  it('merges an L1 and an L2 of one pair into one banner, worded by the L1, Not now dismissing both', () => {
    const b = book(coll('l2', 'changed_under', [2, 3], ['C:\\a\\x.rs', 'C:\\a\\y.rs']), coll('l1', 'both_edited', [2, 3], ['C:\\a\\x.rs']));
    const m = bannerFor(b, 2)!;
    expect(m.level).toBe('both_edited');
    expect(m.ids).toEqual(['l1', 'l2']);
    expect(m.files.map((f) => f.path)).toEqual(['C:\\a\\x.rs', 'C:\\a\\y.rs']);
    expect(m.alsoChangedUnder).toBe(true);
    expect(m.others).toBe(0);
    expect(bannerWords(m, namer).lines[1]).toContain('It also changed on disk in a way neither edit explains.');
  });

  it('keeps different pairs apart: the strongest shown, the rest counted', () => {
    const b = book(coll('l2-24', 'changed_under', [2, 4], ['C:\\a\\z.rs'], 9_000), coll('l1-23', 'both_edited', [2, 3], ['C:\\a\\x.rs'], 1_000));
    const m = bannerFor(b, 2)!;
    expect([m.ids, m.other, m.others]).toEqual([['l1-23'], 3, 1]);
    expect(bannerWords(m, namer).lines[1]).toContain('Also in 1 other collision.');
    expect(bannerFor(b, 4)!.level).toBe('changed_under');
  });

  it('is never shown for L3 or within one lead (X9), and the tab says nothing for them', () => {
    const b = book(server('collision_merge_overlap'), coll('w', 'within_lead', [1], ['C:\\a\\x.rs']));
    for (const s of [1, 2, 4]) {
      expect(bannerFor(b, s), `S${s}`).toBeNull();
      expect(collides(b, s)).toBe(false);
    }
    expect(collides(book(server('collision_both_edited')), 2)).toBe(true);
  });

  it('words each level with its evidence and its limit (X9)', () => {
    const l1 = bannerWords(bannerFor(book(coll('a', 'both_edited', [2, 3], ['C:\\a\\x.rs'])), 3)!, namer);
    expect(l1.title).toBe('Possible collision.');
    expect(l1.lines[2]).toBe("Kaava can't tell whether the edits conflict.");
    // L2: S02 edited it, S03 was working when it changed (the model lists the suspect last).
    const l2m = coll('b', 'changed_under', [2, 3], ['C:\\a\\progress.ts']);
    const l2 = bannerWords(bannerFor(book(l2m), 3)!, namer);
    expect(l2.lines[0]).toBe("progress.ts changed while S02 and S03 were working, and S02's edits don't explain it.");
    expect(l2.lines[1]).toBe("Something else changed it: maybe S03's command, a formatter, or you.");
    expect(l2.lines[2]).toBe("Kaava can't tell what wrote it.");
    const all = [l2.title, ...l2.lines, l2.tooltip].join('\n');
    expect(all).not.toMatch(/S0\d changed it/);
    expect(all).not.toMatch(/S0\d (wrote|overwrote)/);
    const out = bannerWords(bannerFor(book(server('collision_edited_outside')), 3)!, namer);
    expect(out.title).toBe('Edited the shared copy after it was isolated.');
    expect(out.lines[0]).toBe('S03 edited a.rs in C:\\work\\App, outside its own copy.');
    expect(out.lines[2]).toContain("can't tell whether the edits conflict");
  });

  it("keeps the pair it shows while it still collides as strongly, so a banner doesn't hop with every edit (gate X1)", () => {
    // Session 2 collides with 3, 4 and 5 in one pool: each edit makes another pair the latest.
    const pool = ['C:\\p\\a.ts', 'C:\\p\\b.ts', 'C:\\p\\c.ts'];
    let b = book(coll('23', 'both_edited', [2, 3], pool, 3_000), coll('24', 'both_edited', [2, 4], pool, 2_000), coll('25', 'both_edited', [2, 5], pool, 1_000));
    const first = bannerFor(b, 2)!;
    expect(first.other).toBe(3); // the latest, when it first shows
    const lines = new Set<string>();
    for (let i = 1; i <= 20; i++) {
      const other = 3 + (i % 3);
      // The pair edited now names its files in a new order (the latest first).
      b = applyCollision(b, coll(`2${other}`, 'both_edited', [2, other], i % 2 ? [...pool].reverse() : pool, 3_000 + i));
      const m = bannerFor(b, 2)!;
      lines.add(`${m.other} ${bannerWords(m, namer).lines[0]}`);
    }
    expect([...lines]).toEqual(['3 S03 is also editing a.ts (and 2 more files) in C:\\work\\App.']);
    // Its pair clears: the latest of the others. The kept pair weaker than another: the stronger one.
    b = applyCollision(b, { type: 'collision_cleared', id: '23', reason: 'clean' });
    expect(bannerFor(b, 2)!.other).toBe(5);
    b = applyCollision(b, coll('25', 'changed_under', [2, 5], pool, 9_000));
    expect(bannerFor(b, 2)!.other).toBe(4);
  });

  it('says "1 more file" and "2 more files" right', () => {
    const one = bannerFor(book(coll('a', 'both_edited', [2, 3], ['C:\\x.rs', 'C:\\y.rs'])), 2)!;
    expect(bannerWords(one, namer).lines[0]).toContain('(and 1 more file)');
    const none = bannerFor(book(coll('a', 'both_edited', [2, 3], ['C:\\x.rs'])), 2)!;
    expect(bannerWords(none, namer).lines[0]).not.toContain('more');
  });
});

describe('the rail line and the queue', () => {
  it('gives each side its line, and the lead its within-lead note', () => {
    const b = book(server('collision_both_edited'), coll('w', 'within_lead', [1], ['C:\\a\\x.rs', 'C:\\a\\y.rs']));
    expect(railLineFor(b, 3)).toEqual({ kind: 'with', level: 'both_edited', other: 2, files: 3, file: 'progress.ts' });
    expect(railLineFor(b, 2)).toEqual({ kind: 'with', level: 'both_edited', other: 3, files: 3, file: 'progress.ts' });
    expect(railLineFor(b, 1)).toEqual({ kind: 'within', level: 'within_lead', other: null, files: 2, file: 'x.rs' });
    expect(railLineFor(b, 4)).toBeNull();
    expect(railLineFor(book(server('collision_merge_overlap')), 2)).toBeNull();
  });

  it('lists L1 and CR8 once per pair, the latest first; L2 and L3 are not Needs you', () => {
    const b = book(
      coll('l1', 'both_edited', [3, 2], ['C:\\x.rs'], 1_000),
      coll('l1b', 'both_edited', [2, 3], ['C:\\y.rs'], 1_500),
      coll('l2', 'changed_under', [2, 4], ['C:\\z.rs'], 9_000),
      server('collision_merge_overlap'),
      coll('o', 'edited_outside', [5], ['C:\\w.rs'], 5_000),
    );
    const q = queueItems(b);
    expect(q.map((i) => [i.level, i.sessions, i.ids, i.files])).toEqual([
      ['edited_outside', [5], ['o'], 1],
      ['both_edited', [2, 3], ['l1', 'l1b'], 2],
    ]);
    expect(queueItems(NO_COLLISIONS)).toEqual([]);
  });
});

describe('the actions not built yet', () => {
  const base: CollisionActions = { dismiss: () => {}, open: () => {}, showBoth: () => {} };
  it('are hidden until both their feature and their action exist', () => {
    expect(offered([], base)).toEqual({ isolate: false, interrupt: false, hold: false });
    expect(offered(['isolate', 'interrupt'], base)).toEqual({ isolate: false, interrupt: false, hold: false });
    const all = { ...base, isolate: () => {}, interrupt: () => {}, hold: () => {} };
    expect(offered([], all)).toEqual({ isolate: false, interrupt: false, hold: false });
    expect(offered(['isolate'], all)).toEqual({ isolate: true, interrupt: false, hold: false });
    expect(offered(['interrupt'], all)).toEqual({ isolate: false, interrupt: true, hold: true });
  });
});
