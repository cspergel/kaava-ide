import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { PlacementSaver, Placer, SAVE_DELAY_MS } from './placement';
import type { WindowPlacement } from './protocol';

const at = (x: number): WindowPlacement => ({ x, y: 0, width: 800, height: 600, dpi: 96, maximized: false });

describe('PlacementSaver', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('saves the latest placement once the moves have stopped for 500 ms, not each move', () => {
    const saved: WindowPlacement[] = [];
    const s = new PlacementSaver((p) => saved.push(p));
    for (let x = 0; x < 50; x++) {
      if (x > 0) vi.advanceTimersByTime(20);
      s.queue(at(x));
    }
    expect(saved).toEqual([]);
    vi.advanceTimersByTime(SAVE_DELAY_MS - 1);
    expect(saved, 'saved 1 ms early').toEqual([]);
    vi.advanceTimersByTime(1);
    expect(saved).toEqual([at(49)]);
    vi.advanceTimersByTime(10 * SAVE_DELAY_MS);
    expect(saved, 'saved twice').toEqual([at(49)]);
  });

  it('a move after the save is saved again', () => {
    const saved: WindowPlacement[] = [];
    const s = new PlacementSaver((p) => saved.push(p));
    s.queue(at(1));
    vi.advanceTimersByTime(SAVE_DELAY_MS);
    s.queue(at(2));
    vi.advanceTimersByTime(SAVE_DELAY_MS);
    expect(saved).toEqual([at(1), at(2)]);
    expect(SAVE_DELAY_MS).toBe(500);
  });
});

describe('Placer', () => {
  it('places the window once, with the first placement; a reconnect does not move it', () => {
    const placed: (WindowPlacement | null)[] = [];
    const p = new Placer((x) => placed.push(x));
    p.placeOnce(at(5));
    p.placeOnce(at(6));
    p.placeOnce(null);
    expect(placed).toEqual([at(5)]);
    const q = new Placer((x) => placed.push(x));
    q.placeOnce(null);
    expect(placed).toEqual([at(5), null]);
  });
});
