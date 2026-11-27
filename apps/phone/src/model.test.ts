import { describe, expect, it } from 'vitest';
import parity from '../../../crates/kaava-ipc/fixtures/trigger_parity.json';
import { parseInMsg, type InMsg } from './bridge';
import { COLLISION, SESSIONS, STATE, USAGE, idle, waiting, working } from './devBridge';
import { welcomePhone } from './fake';
import { linkWords, PhoneModel } from './model';
import { StatusModel, Projects } from './shared';

const utc = (at: number): string => new Date(at).toISOString().slice(11, 16);
const T0 = Date.UTC(2026, 10, 27, 14, 0);

function feed(m: PhoneModel, ...msgs: object[]): void {
  let at = T0;
  for (const x of msgs) {
    const parsed = parseInMsg(JSON.stringify(x));
    if (!parsed) throw new Error(`unparsed: ${JSON.stringify(x)}`);
    m.take(parsed as InMsg, (at += 1000));
  }
}

const live = (): PhoneModel => {
  const m = new PhoneModel(utc);
  feed(m, welcomePhone(), STATE, { type: 'sessions', sessions: SESSIONS });
  return m;
};

describe('the phone workspace', () => {
  it("numbers each tab with the desktop's chip: the saved layout's first, then the lowest free in its project", () => {
    const m = new PhoneModel(utc);
    const keep = { ...STATE, layout: { ...STATE.layout, chips: { [SESSIONS[0].key!]: 3, [SESSIONS[2].key!]: 1 } } };
    feed(m, welcomePhone(), keep, { type: 'sessions', sessions: SESSIONS });
    const v = m.view();
    expect([1, 2, 3, 4, 5].map((id) => v.sessions.get(id)!.tab)).toEqual(['S03', 'S01', 'S02', 'S01', 'S02']);
    // A tab opened later takes the lowest number free in its project.
    feed(m, { type: 'spawned', session: { session_id: 9, title: 'S09 · Claude Code', program: 'claude', alive: true, exit_code: null, cwd: 'c:/work/app/' } });
    expect(m.view().sessions.get(9)!.tab).toBe('S04');
  });

  it('a saved chip already taken in the project falls back to the lowest free one', () => {
    const m = new PhoneModel(utc);
    const clash = { ...STATE, layout: { ...STATE.layout, chips: { [SESSIONS[0].key!]: 2, [SESSIONS[1].key!]: 2 } } };
    feed(m, welcomePhone(), clash, { type: 'sessions', sessions: SESSIONS.slice(0, 2) });
    expect([1, 2].map((id) => m.view().sessions.get(id)!.tab)).toEqual(['S02', 'S01']);
  });

  it('groups Needs you, Failed, Done, Working, then the rest, in project then chip order, with the PC words', () => {
    const m = live();
    feed(m, working(1), waiting(3), working(2), idle(2), working(4), { type: 'signals', session_id: 5, title: 'pwsh' }, { type: 'exited', session_id: 4, exit_code: 1 });
    const v = m.view();
    const names = (k: keyof typeof v.groups): string[] => v.groups[k].map((s) => `${s.projectName} · ${s.tab} ${s.word}`);
    expect(names('needsYou')).toEqual(['App · S03 Needs you']);
    expect(names('failed')).toEqual(['Site · S01 Failed']);
    expect(names('done')).toEqual(['App · S02 Done']);
    expect(names('working')).toEqual(['App · S01 Working']);
    expect(names('rest')).toEqual(['Site · S02 Idle']);
    expect(v.pill).toBe('1 needs you · 1 failed · 1 done · 1 working');
    expect(v.projects.map((p) => `${p.name}: ${p.counts}`)).toEqual(['App: 1 needs you · 1 done · 1 working', 'Site: 1 failed']);
    expect(v.sessions.get(3)!.title).toBe('Fixing the lint errors');
    expect(v.sessions.get(3)!.at).toBe(T0 + 2000);
  });

  it('an exit Kaava caused (`killed`) is Ended, as on the PC, whatever its code; one of its own still fails', () => {
    const m = live();
    feed(m, working(1), working(4), { type: 'exited', session_id: 1, exit_code: 3221225786, killed: true }, { type: 'exited', session_id: 4, exit_code: 1, killed: false });
    const v = m.view();
    expect(v.sessions.get(1)!.word).toBe('Ended');
    expect(v.groups.failed.map((s) => s.id)).toEqual([4]);
    expect(v.pill).not.toMatch(/2 failed/);
    // A `killed` that is not a boolean is not the supervisor's message.
    expect(parseInMsg(JSON.stringify({ type: 'exited', session_id: 2, exit_code: 1, killed: 'yes' }))).toBeNull();
  });

  it("is the desktop's status model, word for word, over the trigger feed's recorded cases", () => {
    // The same events through a bare StatusModel (the PC's window not focused, as here) and through
    // the phone: the same state and word after every event.
    const MARK: Record<string, object> = { working: { title: '◐ x', cursor_hidden: false }, idle: { title: '✳ x', cursor_hidden: false }, needsYou: { title: '✳ x', cursor_hidden: true } };
    for (const c of parity.cases) {
      const m = new PhoneModel(utc);
      const pc = new StatusModel();
      const projects = new Projects();
      const key = projects.add('C:\\Work\\App');
      pc.apply({ type: 'windowFocus', focused: false, at: 0 });
      pc.apply({ type: 'spawned', at: 0, session: 1, project: key, program: 'claude', title: 'S01 · Claude Code' });
      feed(m, welcomePhone(), { type: 'sessions', sessions: [SESSIONS[0]] });
      for (const e of c.events as Array<{ at: number; phase?: string; exit?: number; kill?: boolean }>) {
        if (e.kill) continue; // a kill is the PC's own act: the phone only sees its exit, with the PC's word for it
        const msg = e.phase ? { type: 'signals', session_id: 1, ...MARK[e.phase] } : { type: 'exited', session_id: 1, exit_code: e.exit };
        m.take(parseInMsg(JSON.stringify(msg))!, e.at);
        if (e.phase) pc.apply({ type: 'signals', at: e.at, session: 1, signals: { cursorHidden: (MARK[e.phase] as { cursor_hidden: boolean }).cursor_hidden, bell: false, title: (MARK[e.phase] as { title: string }).title } });
        else pc.apply({ type: 'exited', at: e.at, session: 1, code: e.exit ?? null });
        const want = pc.publish(() => 'App').sessions.get(1)!;
        const got = m.view().sessions.get(1)!;
        expect([c.name, e.at, got.state, got.word, got.label]).toEqual([c.name, e.at, want.state, want.word, want.label]);
      }
    }
  });

  it('a restored session ended when Kaava closed says so, and is never Failed', () => {
    const m = new PhoneModel(utc);
    const lost = (id: number, key: string) => ({ ...SESSIONS[0], session_id: id, key, alive: false, restored: { screen: 'saved', lost: true } });
    const other = '9f9e9d9c-9b9a-4998-9796-959493929190';
    feed(m, welcomePhone(), { ...STATE, tabs: [{ position: 0, session_key: SESSIONS[0].key }] }, { type: 'sessions', sessions: [lost(1, SESSIONS[0].key!), lost(2, other)] });
    expect(m.view().sessions.get(1)!.word).toBe('Ended when Kaava closed');
    // The supervisor's own title numbers it its own way: no title shown, the PC's label kept.
    expect(m.view().sessions.get(1)!.title).toBeNull();
    expect(m.view().sessions.get(1)!.label).toBe('S01 · Claude Code: Ended when Kaava closed');
    // One no saved tab names is not shown, as the PC removes it (restore.ts).
    expect(m.view().sessions.has(2)).toBe(false);
  });

  it('forgets a session the next list leaves out', () => {
    const m = live();
    feed(m, { type: 'sessions', sessions: SESSIONS.slice(1) });
    expect(m.view().sessions.has(1)).toBe(false);
    expect(m.view().sessions.size).toBe(4);
  });

  it("names the collisions as the PC's queue does, and the session's banner in the radar's words", () => {
    const m = live();
    feed(m, COLLISION);
    const v = m.view();
    expect(v.collisions.map((c) => c.text)).toEqual([`App: S02 and S03, ${(COLLISION.files as unknown[]).length + (COLLISION.more as number)} files`]);
    expect(v.sessions.get(2)!.colliding).toBe(true);
    expect(v.sessions.get(1)!.colliding).toBe(false);
    const b = m.bannerOf(2)!;
    expect(b.title).toBe('Possible collision.');
    expect(b.lines[0]).toMatch(/^S03 is also editing progress\.ts/);
    feed(m, { type: 'collision_cleared', id: COLLISION.id, reason: 'clean' });
    expect(m.view().collisions).toEqual([]);
    expect(m.bannerOf(2)).toBeNull();
  });

  it("shows the quota in the forecaster's own words, and drops a usage it can't check", () => {
    const m = live();
    expect(m.view().quota).toBeNull();
    feed(m, USAGE);
    const q = m.view().quota!;
    expect(q.source).toBe('claude_code');
    expect(q.label).toContain('from Claude Code');
    const m2 = live();
    feed(m2, { type: 'usage', usage: { ...(USAGE.usage as object), share_unit: 'furlongs' } });
    expect(m2.view().quota).toBeNull();
  });

  it('marks a session reviewed from its mark, and a new turn since takes it back', () => {
    const m = live();
    feed(m, { type: 'review_mark', session_id: 2, reviewed_at: T0 });
    expect(m.view().sessions.get(2)!.reviewed).toBe(true);
    feed(m, { type: 'review_mark', session_id: 2, reviewed_at: T0, unreviewed_since: T0 + 1 });
    expect(m.view().sessions.get(2)!.reviewed).toBe(false);
  });

  it('keeps a review or a Peek frame only for the one the phone has open', () => {
    const m = live();
    feed(m, { type: 'review', session_id: 2, review: {} }, { type: 'peek', session_id: 2, screen: { cols: 1, rows: 1, styles: [], lines: [[]] } });
    expect(m.review).toBeNull();
    expect(m.peekFrame).toBeNull();
    m.reviewOpen = 2;
    m.peekOpen = 2;
    feed(m, { type: 'review', session_id: 2, review: {} }, { type: 'peek', session_id: 2, screen: { cols: 1, rows: 1, styles: [], lines: [[]] } });
    expect(m.review?.session).toBe(2);
    expect(m.peekFrame?.session).toBe(2);
  });
});

describe('the channel, said out loud (CP7)', () => {
  it('PC asleep: the last word, then the close; the workspace stays as it was, as of its last message', () => {
    const m = live();
    feed(m, working(1));
    const before = m.view();
    m.take({ type: 'pc', state: 'asleep', at: Date.UTC(2026, 10, 27, 14, 2) }, T0 + 9000);
    m.closed(T0 + 60_000);
    const v = m.view();
    expect(linkWords(v.link, utc)).toBe('PC asleep since 14:02');
    expect(v.sessions.get(1)!.word).toBe('Working'); // never turned Failed, as the desktop does when its own supervisor goes
    expect([...v.sessions.values()].map((s) => s.word)).toEqual([...before.sessions.values()].map((s) => s.word));
    expect(utc(v.lastAt!)).toBe('14:00');
  });

  it('no last word: PC unreachable since the close', () => {
    const m = live();
    m.closed(Date.UTC(2026, 10, 27, 14, 7));
    expect(linkWords(m.view().link, utc)).toBe('PC unreachable since 14:07');
  });

  it('a last word from an earlier channel does not carry into the next one', () => {
    const m = live();
    m.take({ type: 'pc', state: 'asleep', at: T0 }, T0);
    m.closed(T0 + 1);
    feed(m, welcomePhone());
    m.closed(Date.UTC(2026, 10, 27, 15, 0));
    expect(linkWords(m.view().link, utc)).toBe('PC unreachable since 15:00');
  });

  it("the bridge's phone_refused: its one thing to do, kept after the channel closes", () => {
    const m = new PhoneModel(utc);
    feed(m, { type: 'phone_refused', reason: 'update_pc' });
    m.closed(T0);
    expect(linkWords(m.view().link, utc)).toBe('Update Kaava on the PC: this app is newer.');
  });

  it("keeps each session's state revision for Task 9's based_on, and the open review's to_at", () => {
    const m = live();
    expect(m.view().sessions.get(3)!.rev).toBeUndefined();
    feed(m, { type: 'rev', session_id: 3, rev: 8 });
    expect(m.view().sessions.get(3)!.rev).toBe(8);
    expect(m.reviewBasis()).toBeNull();
    m.reviewOpen = 2;
    feed(m, { type: 'review', session_id: 2, review: { window: { to_at: 1764166800000 } } });
    expect(m.reviewBasis()).toEqual({ session: 2, kind: 'review', rev: 1764166800000 });
    feed(m, { type: 'review', session_id: 2, review: { window: { to_at: -1 } } });
    expect(m.reviewBasis()).toBeNull();
  });

  it('another major version: one thing to do, and nothing more', () => {
    const m = new PhoneModel(utc);
    feed(m, welcomePhone(['signals'], 2));
    expect(m.view().link).toEqual({ kind: 'version', words: 'Reload the app: Kaava on the PC is newer.' });
    m.closed(T0);
    expect(m.view().link.kind).toBe('version');
  });
});
