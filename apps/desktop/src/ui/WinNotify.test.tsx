// @vitest-environment jsdom
// Customize → Turn on Windows notifications… (the review cards plan, Task 9), with the supervisor's
// own fixture (crates/kaava-ipc/fixtures/os_notify_msgs.json): the panel says exactly what Create
// makes (the file's whole path, its target, its id) and that no registry entry is written; Create
// is sent only on its click; Remove shortcut only for Kaava's own; a file Kaava didn't make is said
// and left; a refusal's words are shown. Nothing here writes anything (the clicks are mocked).
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/os_notify_msgs.json';
import { mount } from '../testing/render';
import { world, type World } from '../testing/status-world';
import { parseServerMsg, type OsShortcut } from '../protocol';
import { Overlays } from './mount';

type Os = { on: boolean; shortcut: OsShortcut; message?: string };
const fx = (name: string): Os => fixtures.server.find((e) => e.name === name)!.json as unknown as Os;

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
});

async function open(said: Os | null): Promise<{ w: World; root: HTMLElement }> {
  const w = world({ App: [1] });
  w.store.osNotifyOk.value = true;
  if (said) w.store.osShortcut.value = { shortcut: said.shortcut, message: said.message ?? null };
  const m = mount(<Overlays store={w.store} actions={w.actions} />);
  unmounts.push(m.unmount);
  w.store.overlay.value = { kind: 'winNotify', anchor: { left: 0, top: 0, right: 10, bottom: 10 } };
  await vi.waitFor(() => m.root.querySelector('.win-notify') ?? Promise.reject(new Error('not yet')), { timeout: 5000, interval: 5 });
  return { w, root: m.root };
}

describe('the Windows notifications panel', () => {
  it('says exactly what Create makes, and sends Create only on its click', async () => {
    const said = fx('os_notify_missing');
    const { w, root } = await open(said);
    expect(w.actions.osNotifyStatus).toHaveBeenCalledTimes(1); // asked again on open
    expect(root.querySelector('[data-wn-path]')!.textContent).toBe('C:\\Users\\someone\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\Kaava.lnk');
    expect(root.querySelector('[data-wn-target]')!.textContent).toBe(said.shortcut.target);
    expect(root.querySelector('[data-wn-id]')!.textContent).toBe('ai.kaava.desktop');
    const text = root.querySelector('.win-notify')!.textContent!;
    expect(text).toContain('no registry entry');
    expect(text).toContain('moved to the notification centre won’t open the card');
    expect(root.querySelector('[data-wn-status]')!.textContent).toContain('Windows won’t show Kaava’s notifications until it is made');
    expect(root.querySelector('[data-wn-remove]')).toBeNull();
    expect(w.actions.osNotifyShortcut).not.toHaveBeenCalled();
    root.querySelector<HTMLButtonElement>('[data-wn-create]')!.click();
    expect(w.actions.osNotifyShortcut).toHaveBeenCalledExactlyOnceWith(true);
  });

  it('offers Remove shortcut only for the shortcut Kaava made, and the test copy has its own', async () => {
    const { w, root } = await open(fx('os_notify_made'));
    expect(root.querySelector('[data-wn-path]')!.textContent).toMatch(/\\Kaava \(test\)\.lnk$/);
    expect(root.querySelector('[data-wn-create]')).toBeNull();
    root.querySelector<HTMLButtonElement>('[data-wn-remove]')!.click();
    expect(w.actions.osNotifyShortcut).toHaveBeenCalledExactlyOnceWith(false);
  });

  it('leaves a file Kaava did not make, and shows why a change was refused', async () => {
    const { root } = await open(fx('os_notify_refused'));
    expect(root.querySelector('[data-wn-status]')!.textContent).toContain('didn’t make: left as it is');
    expect(root.querySelector('[data-wn-remove]')).toBeNull();
    expect(root.querySelector<HTMLButtonElement>('[data-wn-create]')!.disabled).toBe(true);
    expect(root.querySelector('[data-wn-message]')!.textContent).toContain('isn\'t the shortcut Kaava made');
  });

  it('waits for the supervisor before saying anything about the shortcut', async () => {
    const { root } = await open(null);
    expect(root.querySelector('[data-wn-path]')).toBeNull();
    expect(root.querySelector('[data-wn-create]')).toBeNull();
  });

  it('takes the fixture’s messages and refuses malformed ones', () => {
    for (const e of fixtures.server) expect(parseServerMsg(JSON.stringify(e.json)), e.name).not.toBeNull();
    expect(parseServerMsg(JSON.stringify({ type: 'os_notify', on: true }))).toBeNull();
    expect(parseServerMsg(JSON.stringify({ type: 'os_notify', on: 'yes', shortcut: fx('os_notify_made').shortcut }))).toBeNull();
    expect(parseServerMsg(JSON.stringify({ type: 'os_notify', on: true, shortcut: { ...fx('os_notify_made').shortcut, ours: 1 } }))).toBeNull();
    expect(parseServerMsg(JSON.stringify({ type: 'notify_open', session_id: -1 }))).toBeNull();
    expect(parseServerMsg(JSON.stringify({ type: 'notify_open' }))).toBeNull();
  });
});
