import { describe, expect, it } from 'vitest';
import { loseContexts, releaseAllBut, releaseHidden, switchWebgl, type WebglOps } from './webgl';

/** Tabs by name; `log` records the calls in order. */
function fakeOps(holding: string[], loads = true) {
  const held = new Set(holding);
  const log: string[] = [];
  const ops: WebglOps<string> = {
    holds: (t) => held.has(t),
    load: (t) => {
      log.push(`load ${t}`);
      if (loads) held.add(t);
      return loads;
    },
    release: (t) => {
      log.push(`release ${t}`);
      held.delete(t);
    },
  };
  return { ops, log, held };
}

describe('switchWebgl: only the visible terminal holds a WebGL context', () => {
  it("loads the new tab's renderer before releasing the old one, so their shared glyph atlas is reused", () => {
    const { ops, log, held } = fakeOps(['a']);
    switchWebgl('b', ['a', 'b', 'c'], ops);
    expect(log).toEqual(['load b', 'release a']);
    expect([...held]).toEqual(['b']);
  });

  it('does not reload a tab that already holds one, and still releases any other', () => {
    const { ops, log } = fakeOps(['a', 'b']);
    switchWebgl('a', ['a', 'b'], ops);
    expect(log).toEqual(['release b']);
  });

  it('releases the others even when WebGL cannot be loaded (the DOM renderer takes over)', () => {
    const { ops, log, held } = fakeOps(['a'], false);
    switchWebgl('b', ['a', 'b'], ops);
    expect(log).toEqual(['load b', 'release a']);
    expect([...held]).toEqual([]);
  });

  it('30 quick switches never leave more than one context held', () => {
    const tabs = ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i'];
    const { ops, held } = fakeOps([]);
    let most = 0;
    const counting: WebglOps<string> = { ...ops, release: (t) => ops.release(t), load: (t) => { const ok = ops.load(t); most = Math.max(most, held.size); return ok; } };
    for (let i = 0; i < 30; i++) {
      switchWebgl(tabs[i % tabs.length], tabs, counting);
      expect(held.size).toBe(1);
    }
    expect(most).toBe(2); // for a moment: the new one is loaded before the old one goes
  });
});

describe('releaseHidden: a little after a switch, every tab but the one shown by then lets its context go', () => {
  it('spares the tab shown, whichever holds one', () => {
    const { ops, log, held } = fakeOps(['a', 'b', 'c']);
    releaseHidden('b', ['a', 'b', 'c'], ops);
    expect(log).toEqual(['release a', 'release c']);
    expect([...held]).toEqual(['b']);
  });

  it('releases them all when no tab is shown, and loads nothing', () => {
    const { ops, log } = fakeOps(['a']);
    releaseHidden(null, ['a', 'b'], ops);
    expect(log).toEqual(['release a']);
  });

  it('releaseAllBut: in a split both panes keep theirs, and the rest let go', () => {
    const { ops, log, held } = fakeOps(['a', 'b', 'c', 'd']);
    releaseAllBut(['b', 'd'], ['a', 'b', 'c', 'd'], ops);
    expect(log).toEqual(['release a', 'release c']);
    expect([...held]).toEqual(['b', 'd']);
  });
});

describe('loseContexts', () => {
  it("frees each WebGL canvas's context at once (WEBGL_lose_context), skipping 2D canvases", () => {
    const lost: string[] = [];
    const gl = (name: string) => ({ getExtension: (ext: string) => (ext === 'WEBGL_lose_context' ? { loseContext: () => lost.push(name) } : null) });
    const canvases = [
      { getContext: (kind: string) => (kind === 'webgl2' ? gl('glyphs') : null) },
      { getContext: () => null }, // the link layer's 2D canvas
    ];
    loseContexts(canvases);
    expect(lost).toEqual(['glyphs']);
  });
});
