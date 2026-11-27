// The binders' messages against the shared fixtures (the plan's §4): each builder makes exactly
// the fixture's JSON, and the parser takes each server fixture whole and refuses what is not one.
import { describe, expect, it } from 'vitest';
import fixtures from './provisional_msgs.json';
import { MAX_BINDERS, MAX_ROOTS, bindersMsg, parseBindersMsg } from './proto';

const SHOP = '6f1c2a8e-5b4d-4c3a-9e2f-1a2b3c4d5e6f';
const NOTES = '0b7d9f1e-2c3a-4d5e-8f9a-0b1c2d3e4f5a';
const server = (name: string): Record<string, unknown> => structuredClone(fixtures.server.find((f) => f.name === name)!.json) as Record<string, unknown>;

describe('the builders', () => {
  it('make each client fixture exactly', () => {
    const built: Record<string, unknown> = {
      watch_binders: bindersMsg.watch(),
      save_binder_new: bindersMsg.save({ roots: ['C:\\Work\\Shop\\api', 'C:\\Work\\Shop\\web'] }),
      save_binder_named: bindersMsg.save({ id: SHOP, name: 'Shop', roots: ['C:\\Work\\Shop\\api', 'C:\\Work\\Shop\\web'], primary: 'C:\\Work\\Shop\\api' }),
      save_binder_move: bindersMsg.save({ id: SHOP, roots: ['C:\\Work\\Shop\\api', 'C:\\Work\\Notes'], move: true }),
      set_binder_open: bindersMsg.setOpen(SHOP, false),
      move_tab: bindersMsg.moveTab(3, NOTES),
      forget_binder: bindersMsg.forget(SHOP),
      watch_worktrees: bindersMsg.watchWorktrees(SHOP),
      unwatch_worktrees: bindersMsg.unwatchWorktrees(SHOP),
    };
    expect(Object.keys(built).sort()).toEqual(fixtures.client.map((f) => f.name).sort());
    for (const f of fixtures.client) expect(JSON.parse(JSON.stringify(built[f.name])), f.name).toEqual(f.json);
  });

  it('send `move` only when asked (a plain save never takes a folder from another project)', () => {
    expect(bindersMsg.save({ roots: ['C:\\a'], move: false })).toEqual({ type: 'save_binder', roots: ['C:\\a'] });
  });
});

describe('the parser', () => {
  it('takes every server fixture whole', () => {
    for (const f of fixtures.server) expect(parseBindersMsg(f.json), f.name).toEqual(f.json);
  });

  it('refuses what is not a binders message', () => {
    expect(parseBindersMsg(null)).toBeNull();
    expect(parseBindersMsg({ type: 'sessions', sessions: [] })).toBeNull();
    expect(parseBindersMsg({ type: 'binder_saved' })).toBeNull();
    expect(parseBindersMsg({ type: 'binder_saved', id: '' })).toBeNull();
  });

  it('holds the caps at their edge: 16 roots, 64 binders; one more is refused', () => {
    const one = (server('binders').binders as Array<Record<string, unknown>>)[1];
    const roots = (n: number) => Array.from({ length: n }, (_, i) => ({ path: `C:\\r${i}` }));
    const binders = (n: number, r = 1) => ({ type: 'binders', binders: Array.from({ length: n }, (_, i) => ({ ...one, id: `id-${i}`, roots: roots(r) })) });
    expect(MAX_ROOTS).toBe(16);
    expect(MAX_BINDERS).toBe(64);
    expect(parseBindersMsg(binders(1, 16))).not.toBeNull();
    expect(parseBindersMsg(binders(1, 17))).toBeNull();
    expect(parseBindersMsg(binders(1, 0)), 'a binder has a folder').toBeNull();
    expect(parseBindersMsg(binders(64))).not.toBeNull();
    expect(parseBindersMsg(binders(65))).toBeNull();
  });

  it('refuses a binders list with an id twice, a membership with an unknown way, a refusal with an unknown reason', () => {
    const b = server('binders');
    (b.binders as unknown[]).push((b.binders as unknown[])[0]);
    expect(parseBindersMsg(b)).toBeNull();
    const m = server('membership');
    (m.entries as Array<Record<string, unknown>>)[0].via = 'guess';
    expect(parseBindersMsg(m)).toBeNull();
    expect(parseBindersMsg({ ...server('binder_refused_taken'), reason: 'busy' })).toBeNull();
  });

  it("checks the scoped answer's sessions and tabs as protocol.ts does: a key that is not a UUID, a screen it does not know", () => {
    const s = server('binder_state');
    (s.sessions as Array<Record<string, unknown>>)[0].key = 'not-a-uuid';
    expect(parseBindersMsg(s)).toBeNull();
    const t = server('binder_state');
    ((t.sessions as Array<Record<string, unknown>>)[1].restored as Record<string, unknown>).screen = 'gone';
    expect(parseBindersMsg(t)).toBeNull();
    const u = server('binder_state');
    (u.tabs as Array<Record<string, unknown>>)[0].session_key = 'x';
    expect(parseBindersMsg(u)).toBeNull();
  });

  it('refuses a worktree whose flags are not booleans', () => {
    const w = server('worktrees');
    ((w.repos as Array<Record<string, unknown>>)[0].worktrees as Array<Record<string, unknown>>)[0].locked = 'yes';
    expect(parseBindersMsg(w)).toBeNull();
  });
});
