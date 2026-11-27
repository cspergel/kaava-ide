// @vitest-environment jsdom
// Customize → Phone and push (the phone companion plan, Part 1), with the supervisor's own fixture
// (crates/kaava-ipc/fixtures/push_msgs.json): the row only with a supervisor that has push; the
// channels as told (topic shown, keys as "set", a webhook's host only, the preview's bytes, a
// failure's words); a key sent once and its field cleared at once; Send test only while on; a
// malformed message not taken. And the words (fixtures/push_words.json) are the Windows
// notification's, so the phone says what the PC says.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/push_msgs.json';
import words from '../../../../crates/kaava-ipc/fixtures/push_words.json';
import { mount } from '../testing/render';
import { world, type World } from '../testing/status-world';
import { pushLink } from '../push';
import { minimal } from '../osNotify';
import { folderName, NO_FOLDER_NAME } from '../state/projects';
import { Overlays } from './mount';
import { CustomizeMenu } from './Customize';
import { known, status, take, type Channel } from './Push';

const fx = (side: 'client' | 'server', name: string): Record<string, unknown> => fixtures[side].find((e) => e.name === name)!.json as Record<string, unknown>;
const KEY = 'tk-test-NEVER-SHOWN-0123456789';

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  pushLink.on = false;
  pushLink.send = null;
  known.channels.value = [];
  known.refused.value = null;
});

async function setup(): Promise<{ w: World; root: HTMLElement; send: ReturnType<typeof vi.fn> }> {
  const w = world({ App: [1] });
  const send = vi.fn();
  pushLink.on = true;
  pushLink.send = send;
  const m = mount(<Overlays store={w.store} actions={w.actions} />);
  unmounts.push(m.unmount);
  w.store.overlay.value = { kind: 'push', anchor: { left: 0, top: 0, right: 10, bottom: 10 } };
  await vi.waitFor(() => m.root.querySelector('.push') ?? Promise.reject(new Error('not yet')), { timeout: 5000, interval: 5 });
  return { w, root: m.root, send };
}

describe('the words', () => {
  it('are the Windows notification’s, case by case', () => {
    const desktop = words.words.filter((c) => c.desktop);
    expect(desktop.length).toBeGreaterThanOrEqual(4);
    for (const c of desktop) expect(minimal(c.project, c.chip!, c.kind as 'done' | 'needsYou').body).toBe(c.body);
    for (const f of words.folders) expect(f.folder === null || f.folder.trim() === '' ? NO_FOLDER_NAME : folderName(f.folder)).toBe(f.name);
  });
});

describe('the messages', () => {
  it('takes the fixture whole and refuses what does not check', () => {
    expect(take(JSON.stringify(fx('server', 'push_channels')))).toBe(true);
    expect(known.channels.value.map((c) => [c.kind, c.on, c.level])).toEqual([
      ['ntfy', true, 'minimal'],
      ['webhook', true, 'summary'],
    ]);
    expect(take(JSON.stringify(fx('server', 'push_refused')))).toBe(true);
    expect(known.refused.value).toBe("set the webhook's URL first");
    expect(take(JSON.stringify({ type: 'push_channels', channels: [{ kind: 'email', on: true, level: 'minimal', preview: '' }] }))).toBe(false);
    expect(take(JSON.stringify({ type: 'push_channels', channels: [{ kind: 'ntfy', on: true, level: 'loud', preview: '' }] }))).toBe(false);
    expect(take(JSON.stringify({ type: 'profiles' }))).toBe(false);
    expect(take('not json')).toBe(false);
  });

  it('says each status in words', () => {
    const c = (over: Partial<Channel>): Channel => ({ kind: 'ntfy', on: true, level: 'minimal', preview: '', ...over });
    expect(status(c({ on: false }))).toBe('Off');
    expect(status(c({}))).toBe('On · nothing sent yet');
    expect(status(c({ last: { state: 'sent', at: 0 } }))).toMatch(/^Sent at /);
    expect(status(c({ last: { state: 'failed', at: 0, detail: 'HTTP 500' } }))).toMatch(/^Failed at .*: HTTP 500\. Paused/);
  });
});

describe('Customize → Phone and push', () => {
  it('is offered only by a supervisor that has push', () => {
    const w = world({ App: [1] });
    const rows = (): string[] => {
      const m = mount(<CustomizeMenu store={w.store} actions={w.actions} anchor={{ left: 0, top: 0, right: 1, bottom: 1 }} onClose={() => {}} />);
      const out = [...m.root.querySelectorAll('[data-opens="push"]')].map((b) => b.textContent ?? '');
      m.unmount();
      return out;
    };
    w.store.restoreMode.value = 'tabs';
    expect(rows()).toEqual([]);
    pushLink.on = true;
    expect(rows()).toEqual(['Phone and push…ntfy, webhook']);
  });

  it('asks for the channels, then shows them: topic, keys as set, a webhook’s host, the preview, a failure', async () => {
    const { root, send } = await setup();
    expect(send).toHaveBeenCalledWith({ type: 'push_channels' });
    take(JSON.stringify(fx('server', 'push_channels')));
    await vi.waitFor(() => root.querySelector('[data-topic]') ?? Promise.reject(new Error('not yet')), { timeout: 5000, interval: 5 });
    expect(root.querySelector('[data-topic]')!.textContent).toBe('kaava-0123456789abcdef0123456789abcdef');
    expect(root.querySelector('[data-preview="ntfy"]')!.textContent).toBe(fx('server', 'push_channels').channels instanceof Array ? (fx('server', 'push_channels').channels as Channel[])[0].preview : '');
    expect((root.querySelector('[data-key="ntfy-token"]') as HTMLInputElement).placeholder).toBe('set · type to replace');
    expect(root.textContent).toContain('URL · hooks.example.com');
    expect(root.querySelector('[data-status="webhook"]')!.textContent).toMatch(/^Failed at .*HTTP 500/);
    expect(root.querySelector('[data-switch="ntfy"]')!.getAttribute('aria-checked')).toBe('true');
  });

  it('sends a key once and clears its field at once; never shows it', async () => {
    const { root, send } = await setup();
    take(JSON.stringify(fx('server', 'push_channels_off')));
    const input = await vi.waitFor(() => (root.querySelector('[data-key="ntfy-token"]') as HTMLInputElement) ?? Promise.reject(new Error('not yet')), { timeout: 5000, interval: 5 });
    expect(input.type).toBe('password');
    input.value = KEY;
    input.dispatchEvent(new Event('input', { bubbles: true }));
    await vi.waitFor(() => ([...root.querySelectorAll('button')].find((b) => b.textContent === 'Set' && !b.disabled) ? undefined : Promise.reject(new Error('not yet'))), { timeout: 5000, interval: 5 });
    [...root.querySelectorAll('button')].find((b) => b.textContent === 'Set' && !b.disabled)!.click();
    expect(send.mock.calls.filter((c) => c[0].type === 'push_key')).toEqual([[{ type: 'push_key', kind: 'ntfy', slot: 'token', value: KEY }]]);
    await vi.waitFor(() => (input.value === '' ? undefined : Promise.reject(new Error('not cleared'))), { timeout: 5000, interval: 5 });
    expect(root.innerHTML).not.toContain(KEY);
  });

  it('switches one channel, picks its level, and tests only while on', async () => {
    const { root, send } = await setup();
    take(JSON.stringify(fx('server', 'push_channels_off')));
    const sw = await vi.waitFor(() => (root.querySelector('[data-switch="webhook"]') as HTMLButtonElement) ?? Promise.reject(new Error('not yet')), { timeout: 5000, interval: 5 });
    expect((root.querySelector('[data-test="ntfy"]') as HTMLButtonElement).disabled).toBe(true);
    sw.click();
    expect(send).toHaveBeenLastCalledWith({ type: 'push_save', channel: { kind: 'webhook', on: true, level: 'minimal' } });
    (root.querySelector('[data-level="ntfy-detailed"]') as HTMLButtonElement).click();
    expect(send).toHaveBeenLastCalledWith({ type: 'push_save', channel: { kind: 'ntfy', on: false, level: 'detailed' } });
    take(JSON.stringify(fx('server', 'push_channels')));
    await vi.waitFor(() => ((root.querySelector('[data-test="ntfy"]') as HTMLButtonElement).disabled ? Promise.reject(new Error('still off')) : undefined), { timeout: 5000, interval: 5 });
    (root.querySelector('[data-test="ntfy"]') as HTMLButtonElement).click();
    expect(send).toHaveBeenLastCalledWith({ type: 'push_test', kind: 'ntfy' });
    // Quiet hours as told (22:00 to 07:00), saved as minutes; emptied, cleared.
    expect((root.querySelector('[data-quiet-from="ntfy"]') as HTMLInputElement).value).toBe('22:00');
    expect((root.querySelector('[data-quiet-to="ntfy"]') as HTMLInputElement).value).toBe('07:00');
    (root.querySelector('[data-quiet-save="ntfy"]') as HTMLButtonElement).click();
    expect(send).toHaveBeenLastCalledWith({ type: 'push_save', channel: { kind: 'ntfy', on: true, level: 'minimal', quiet: [1320, 420] } });
    const from = root.querySelector('[data-quiet-from="ntfy"]') as HTMLInputElement;
    from.value = '22:45';
    from.dispatchEvent(new Event('input', { bubbles: true }));
    await vi.waitFor(() => {
      (root.querySelector('[data-quiet-save="ntfy"]') as HTMLButtonElement).click();
      expect(send).toHaveBeenLastCalledWith({ type: 'push_save', channel: { kind: 'ntfy', on: true, level: 'minimal', quiet: [1365, 420] } });
    }, { timeout: 5000, interval: 5 });
    from.value = '';
    from.dispatchEvent(new Event('input', { bubbles: true }));
    await vi.waitFor(() => {
      (root.querySelector('[data-quiet-save="ntfy"]') as HTMLButtonElement).click();
      expect(send).toHaveBeenLastCalledWith({ type: 'push_save', channel: { kind: 'ntfy', on: true, level: 'minimal', quiet: [0, 0] } });
    }, { timeout: 5000, interval: 5 });
    // Every message it sends is one of the supervisor's client fixtures' types.
    const types = new Set(fixtures.client.map((e) => e.json.type));
    for (const [m] of send.mock.calls) expect(types.has(m.type)).toBe(true);
  });
});
