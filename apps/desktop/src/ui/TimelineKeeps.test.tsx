// @vitest-environment jsdom
// Customize → Saved screens' timelines line (the review cards plan, §2.5 and RV10), with the
// supervisor's own fixture (crates/kaava-ipc/fixtures/timeline_keeps_msgs.json): the size and the
// days; the shown project's switches, sent and taken back; nothing without a supervisor that keeps
// timelines, or a project folder; a message that doesn't check, or for another folder, changes
// nothing.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/timeline_keeps_msgs.json';
import { mount } from '../testing/render';
import { world, type World } from '../testing/status-world';
import { keepsLink, timelineLink, type TimelineKeepsMsg } from '../timeline';
import { Overlays } from './mount';
import { checkKeeps, keepsWords, sizeWords } from './TimelineKeeps';

const fx = (side: 'client' | 'server', name: string): Record<string, unknown> => fixtures[side].find((e) => e.name === name)!.json;

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  timelineLink.on = false;
  timelineLink.send = () => {};
});

function setup(on = true): { w: World; root: HTMLElement; send: ReturnType<typeof vi.fn> } {
  const w = world({ App: [1], Other: [2] });
  w.store.restoreMode.value = 'tabs_and_screens';
  const send = vi.fn();
  timelineLink.on = on;
  timelineLink.send = send;
  const m = mount(<Overlays store={w.store} actions={w.actions} />);
  unmounts.push(m.unmount);
  w.store.overlay.value = { kind: 'customize', anchor: { left: 0, top: 0, right: 10, bottom: 10 } };
  return { w, root: m.root, send };
}

const line = (root: HTMLElement): HTMLElement | null => root.querySelector<HTMLElement>('[data-timelines]');
const shownLine = (root: HTMLElement): Promise<HTMLElement> => vi.waitFor(() => line(root) ?? Promise.reject(new Error('no line yet')), { timeout: 5000, interval: 5 });
const reply = (m: Record<string, unknown>): void => keepsLink.sink!(m as unknown as TimelineKeepsMsg);

describe('the words', () => {
  it('says a size as Windows does, with its boundaries', () => {
    expect([0, 1, 1023, 1024, 1024 * 1024 - 1, 1024 * 1024, 3_250_585, 1024 ** 3 - 1, 1024 ** 3, 5 * 1024 ** 3].map(sizeWords)).toEqual([
      'none yet', '1 KB', '1 KB', '1 KB', '1024 KB', '1.0 MB', '3.1 MB', '1024.0 MB', '1.0 GB', '5.0 GB',
    ]);
    expect(keepsWords({ path: 'p', agents: true, shells: false, bytes: 3_250_585, days: 7 })).toBe('Timelines: kept 7 days, 3.1 MB');
    expect(keepsWords({ path: 'p', agents: true, shells: false, bytes: 0, days: 1 })).toBe('Timelines: kept 1 day, none yet');
  });

  it('checks the message whole: the fixture passes, nothing guessed', () => {
    expect(checkKeeps(fx('server', 'timeline_keeps') as unknown as TimelineKeepsMsg)).toEqual({ path: 'C:\\Work\\App', agents: true, shells: false, bytes: 3250585, days: 7 });
    const good = fx('server', 'timeline_keeps');
    for (const bad of [{ agents: 'yes' }, { shells: undefined }, { bytes: -1 }, { bytes: 1.5 }, { bytes: '3 MB' }, { days: 366 }, { days: -1 }]) {
      expect(checkKeeps({ ...good, ...bad } as unknown as TimelineKeepsMsg), JSON.stringify(bad)).toBeNull();
    }
    expect(checkKeeps({ ...good, days: 365 } as unknown as TimelineKeepsMsg)?.days).toBe(365);
  });
});

describe('Customize → Saved screens: Timelines', () => {
  it('asks for the shown project, says the size and days, and sets its switches as the fixture says', async () => {
    const { root, send } = setup();
    const l = await shownLine(root);
    expect(send.mock.calls).toEqual([[fx('client', 'timeline_keeps')]]);
    expect(l.textContent).toBe('Timelines: …');
    expect(root.querySelector('[data-keeps]')).toBeNull();
    reply(fx('server', 'timeline_keeps'));
    await vi.waitFor(() => (line(root)!.textContent === 'Timelines: kept 7 days, 3.1 MB' ? true : Promise.reject(new Error(line(root)!.textContent!))), { timeout: 5000, interval: 5 });
    const agents = root.querySelector<HTMLButtonElement>('[data-keeps="agents"]')!;
    const shells = root.querySelector<HTMLButtonElement>('[data-keeps="shells"]')!;
    expect([agents.getAttribute('aria-checked'), shells.getAttribute('aria-checked')]).toEqual(['true', 'false']);
    expect(root.textContent).toContain('Keep timelines in App');
    // Agent tabs off and shell tabs on, one switch at a time, as the supervisor says back.
    agents.click();
    expect(send.mock.calls.at(-1)).toEqual([{ type: 'set_timeline_keeps', path: 'C:\\Work\\App', agents: false, shells: false }]);
    reply({ ...fx('server', 'timeline_keeps'), agents: false });
    await vi.waitFor(() => (agents.getAttribute('aria-checked') === 'false' ? true : Promise.reject(new Error('still on'))), { timeout: 5000, interval: 5 });
    shells.click();
    expect(send.mock.calls.at(-1)).toEqual([fx('client', 'set_timeline_keeps')]);
    reply(fx('server', 'timeline_keeps_set'));
    await vi.waitFor(() => (line(root)!.textContent === 'Timelines: kept 3 days, none yet' ? true : Promise.reject(new Error(line(root)!.textContent!))), { timeout: 5000, interval: 5 });
    expect(shells.getAttribute('aria-checked')).toBe('true');
  });

  it('takes no message for another folder, or one that does not check; asks again for the project shown next', async () => {
    const { w, root, send } = setup();
    await shownLine(root);
    reply({ ...fx('server', 'timeline_keeps'), path: 'C:\\Work\\Other' });
    reply({ ...fx('server', 'timeline_keeps'), bytes: -5 });
    await new Promise((r) => setTimeout(r, 20));
    expect(line(root)!.textContent).toBe('Timelines: …');
    w.store.current.value = w.key('Other');
    await vi.waitFor(() => (send.mock.calls.length === 2 ? true : Promise.reject(new Error('not asked'))), { timeout: 5000, interval: 5 });
    expect(send.mock.calls[1]).toEqual([{ type: 'timeline_keeps', path: 'C:\\Work\\Other' }]);
  });

  it('is not there without a supervisor that keeps timelines, and lets go of its sink when Customize closes', async () => {
    const off = setup(false);
    await new Promise((r) => setTimeout(r, 50));
    expect(line(off.root)).toBeNull();
    expect(off.send).not.toHaveBeenCalled();
    for (const u of unmounts) u();
    unmounts = [];
    const on = setup();
    await shownLine(on.root);
    expect(keepsLink.sink).not.toBeNull();
    on.w.store.overlay.value = null;
    await vi.waitFor(() => (keepsLink.sink === null ? true : Promise.reject(new Error('sink kept'))), { timeout: 5000, interval: 5 });
  });
});
