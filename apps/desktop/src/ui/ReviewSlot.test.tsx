// @vitest-environment jsdom
// The review card's chunk fetched ahead (gate V6, the review cards plan): once a card first offers
// its review ("Review ›"), the chunk is loaded in idle time, so the first card's click waits for
// the supervisor's review only. Once, whatever the renders; nothing with no card to offer.
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { SessionFacts } from '../state/store';
import { mount } from '../testing/render';

afterEach(() => {
  vi.unstubAllGlobals();
});

const facts = { id: 2, program: 'claude', alive: true } as SessionFacts;

describe('the review card chunk, fetched ahead (V6)', () => {
  it('loads once in idle time when a card first offers its review, and not before', async () => {
    vi.resetModules();
    const idle: Array<() => void> = [];
    vi.stubGlobal('requestIdleCallback', (cb: () => void) => idle.push(cb));
    const slot = await import('./ReviewSlot');
    const none = mount(<slot.ReviewMarkWords on facts={facts} can={false} mark={undefined} />);
    expect(idle.length, 'no card offers a review: nothing fetched').toBe(0);
    none.unmount();
    for (let i = 0; i < 3; i++) mount(<slot.ReviewMarkWords on facts={facts} can mark={undefined} />).unmount();
    expect(idle.length, 'once, however many renders').toBe(1);
    expect(slot.cardLoaded()).toBe(false);
    idle[0]();
    await vi.waitFor(() => (slot.cardLoaded() ? true : Promise.reject(new Error('not loaded'))), { timeout: 5000, interval: 5 });
    mount(<slot.ReviewMarkWords on facts={facts} can mark={undefined} />).unmount();
    expect(idle.length, 'loaded: never again').toBe(1);
  });
});
