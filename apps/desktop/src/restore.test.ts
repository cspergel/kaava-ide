import { describe, expect, it } from 'vitest';
import type { SessionInfo } from './protocol';
import { planRestore } from './restore';

const s = (id: number, alive = true): SessionInfo => ({ session_id: id, title: `S0${id} · Shell`, program: 'shell', alive, exit_code: alive ? null : 0 });

describe('planRestore: what a `sessions` reply after a welcome does to the tabs', () => {
  it('first start with no sessions: spawns Claude', () => {
    expect(planRestore({ first: true, tabIds: [], sessions: [], pending: [] })).toEqual({ create: [], attach: [], orphan: [], spawn: ['claude'] });
  });

  it("first start: a tab for each of the supervisor's sessions, all attached, in its order", () => {
    expect(planRestore({ first: true, tabIds: [], sessions: [s(2), s(1, false)], pending: [] })).toEqual({
      create: [s(2), s(1, false)],
      attach: [2, 1],
      orphan: [],
      spawn: [],
    });
  });

  it('a reconnect reattaches the existing tabs and adds tabs for sessions started meanwhile', () => {
    expect(planRestore({ first: false, tabIds: [1, 2], sessions: [s(1), s(2), s(5)], pending: [] })).toEqual({
      create: [s(5)],
      attach: [1, 2, 5],
      orphan: [],
      spawn: [],
    });
  });

  it('a tab whose session is no longer listed is orphaned: shown as ended, never attached', () => {
    expect(planRestore({ first: false, tabIds: [1, 2], sessions: [s(2)], pending: [] })).toEqual({ create: [], attach: [2], orphan: [1], spawn: [] });
  });

  it('a reconnect with no sessions spawns nothing by itself', () => {
    expect(planRestore({ first: false, tabIds: [], sessions: [], pending: [] }).spawn).toEqual([]);
  });

  it('spawns what the user asked for while there was no supervisor, instead of the default Claude', () => {
    expect(planRestore({ first: true, tabIds: [], sessions: [], pending: ['shell'] }).spawn).toEqual(['shell']);
    expect(planRestore({ first: false, tabIds: [], sessions: [s(1)], pending: ['claude', 'shell'] }).spawn).toEqual(['claude', 'shell']);
  });
});
