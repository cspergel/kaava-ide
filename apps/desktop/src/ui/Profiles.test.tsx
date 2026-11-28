// @vitest-environment jsdom
// Customize → Profiles (the adapters plan, Task B4), with the supervisor's own fixture
// (crates/kaava-ipc/fixtures/profiles_msgs.json): a key field never shows a value (it says "key
// set · <date>"), a key is sent once and its field cleared at once; the diff preview; a template
// becomes a draft with its keys still to set; a profile's New tab starts with it; the row only
// with a supervisor that keeps profiles; a malformed message is not taken.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/profiles_msgs.json';
import { mount } from '../testing/render';
import { world, type World } from '../testing/status-world';
import { profilesLink } from '../profiles';
import { Overlays } from './mount';
import { diffWords, fromTemplate, keyWords, known, take, type Template } from './Profiles';

const fx = (side: 'client' | 'server', name: string): Record<string, unknown> => fixtures[side].find((e) => e.name === name)!.json as Record<string, unknown>;
const KEY = 'sk-test-NEVER-SHOWN-0123456789';

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  profilesLink.on = false;
  profilesLink.send = null;
  known.profiles.value = [];
  known.templates.value = [];
  known.secrets.value = [];
});

async function setup(): Promise<{ w: World; root: HTMLElement; send: ReturnType<typeof vi.fn> }> {
  const w = world({ App: [1] });
  const send = vi.fn();
  profilesLink.on = true;
  profilesLink.send = send;
  const m = mount(<Overlays store={w.store} actions={w.actions} />);
  unmounts.push(m.unmount);
  w.store.overlay.value = { kind: 'profiles', anchor: { left: 0, top: 0, right: 10, bottom: 10 } };
  await vi.waitFor(() => m.root.querySelector('.profiles') ?? Promise.reject(new Error('not yet')), { timeout: 5000, interval: 5 });
  return { w, root: m.root, send };
}

const button = (root: HTMLElement, text: string): HTMLButtonElement => [...root.querySelectorAll('button')].find((b) => b.textContent?.trim() === text) as HTMLButtonElement;

describe('the words', () => {
  it('says what a profile adds and removes, keys marked, and nothing for none', () => {
    expect(diffWords({ set: [{ name: 'ANTHROPIC_BASE_URL', value: 'https://x' }, { name: 'ANTHROPIC_AUTH_TOKEN', secret_id: 3 }], unset: ['ANTHROPIC_API_KEY'] })).toBe(
      'adds ANTHROPIC_BASE_URL, ANTHROPIC_AUTH_TOKEN (key); removes ANTHROPIC_API_KEY',
    );
    // A key not yet set is still a key.
    expect(diffWords({ set: [{ name: 'K' }], unset: [] })).toBe('adds K (key)');
    expect(diffWords({ set: [], unset: [] })).toBe('adds nothing');
    expect(diffWords({ set: [], unset: ['A'] })).toBe('removes A');
  });

  it('a key field says whether it is set and when, never what', () => {
    expect(keyWords(undefined)).toBe('no key yet');
    expect(keyWords({ id: 3, name: 'k', set_at: Date.UTC(2026, 10, 26, 12) })).toMatch(/^key set · .*26/);
  });

  it('takes the fixture whole and refuses what does not check', () => {
    expect(take(JSON.stringify(fx('server', 'profiles')))).toBe(true);
    expect(known.profiles.value.map((p) => p.name)).toEqual(['DeepSeek', 'Bedrock']);
    expect(known.secrets.value.map((s) => s.id)).toEqual([3, 4]);
    expect(take(JSON.stringify(fx('server', 'profile_templates')))).toBe(true);
    expect(known.templates.value[0].id).toBe('claude-deepseek');
    expect(take(JSON.stringify({ ...fx('server', 'profiles'), secrets: [{ id: 'x' }] }))).toBe(false);
    expect(take(JSON.stringify({ type: 'profiles', profiles: [{ id: 1 }], secrets: [], project_defaults: [] }))).toBe(false);
    expect(take('{"type":"spawned"}')).toBe(false);
    expect(take('not json')).toBe(false);
    // A refused message changed nothing.
    expect(known.profiles.value).toHaveLength(2);
  });

  it('a template becomes a draft with its documented values and its keys still to set', () => {
    take(JSON.stringify(fx('server', 'profile_templates')));
    const d = fromTemplate(known.templates.value[0] as Template);
    expect(d).toEqual({
      id: '',
      name: 'DeepSeek',
      agent: 'claude',
      set: [{ name: 'ANTHROPIC_BASE_URL', value: 'https://api.deepseek.com/anthropic' }, { name: 'ANTHROPIC_AUTH_TOKEN' }, { name: 'ANTHROPIC_MODEL', value: 'deepseek-v4-pro' }],
      unset: ['ANTHROPIC_API_KEY'],
    });
  });
});

describe('the sheet', () => {
  it('asks for the profiles and templates when it opens, and lists them with Your environment', async () => {
    const { root, send } = await setup();
    expect(send.mock.calls.map((c) => (c[0] as { type: string }).type)).toEqual(['profiles', 'profile_templates']);
    take(JSON.stringify(fx('server', 'profiles')));
    take(JSON.stringify(fx('server', 'profile_templates')));
    await vi.waitFor(() => expect(root.querySelector('[data-profile="DeepSeek"]')).not.toBeNull(), { timeout: 2000 });
    expect(root.textContent).toContain('Your environment');
    const ds = root.querySelector('[data-profile="DeepSeek"]')!;
    expect(ds.textContent).toContain('adds ANTHROPIC_BASE_URL, ANTHROPIC_AUTH_TOKEN (key); removes ANTHROPIC_API_KEY');
    expect(ds.textContent).toContain('used by 2 tabs');
    expect(ds.textContent).toContain('Your Claude settings set ANTHROPIC_BASE_URL, which wins over this profile.');
    expect(root.querySelector('[data-template="codex-deepseek"]')!.textContent).toContain('waits for Codex CLI');
  });

  it('a key is sent once, its field cleared at once, and only "key set" shown after: never the value', async () => {
    const { root, send } = await setup();
    take(JSON.stringify(fx('server', 'profile_templates')));
    await vi.waitFor(() => expect(root.querySelector('[data-template="claude-deepseek"]')).not.toBeNull(), { timeout: 2000 });
    (root.querySelector('[data-template="claude-deepseek"]') as HTMLButtonElement).click();
    const field = await vi.waitFor(() => root.querySelector<HTMLInputElement>('input[type="password"]') ?? Promise.reject(new Error('no key field')), { timeout: 2000 });
    expect(root.querySelector('[data-diff]')!.textContent).toBe('adds ANTHROPIC_BASE_URL, ANTHROPIC_AUTH_TOKEN (key), ANTHROPIC_MODEL; removes ANTHROPIC_API_KEY');
    field.value = KEY;
    field.dispatchEvent(new Event('input', { bubbles: true }));
    await vi.waitFor(() => expect(button(root, 'Set key').disabled).toBe(false), { timeout: 2000 });
    button(root, 'Set key').click();
    await vi.waitFor(() => expect(root.querySelector<HTMLInputElement>('input[type="password"]')!.value).toBe(''), { timeout: 2000 });
    const sets = send.mock.calls.map((c) => c[0] as Record<string, unknown>).filter((m) => m.type === 'secret_set');
    expect(sets).toEqual([{ type: 'secret_set', name: 'DeepSeek · ANTHROPIC_AUTH_TOKEN', value: KEY }]);
    // The supervisor answers with the key's info only; the field says it is set.
    take(JSON.stringify({ type: 'secret_saved', secret: { id: 7, name: 'DeepSeek · ANTHROPIC_AUTH_TOKEN', set_at: Date.UTC(2026, 10, 26, 12) } }));
    take(JSON.stringify({ type: 'profiles', profiles: [], project_defaults: [], secrets: [{ id: 7, name: 'DeepSeek · ANTHROPIC_AUTH_TOKEN', set_at: Date.UTC(2026, 10, 26, 12) }] }));
    await vi.waitFor(() => expect(root.querySelector('[data-key-state]')!.textContent).toMatch(/^key set · /), { timeout: 2000 });
    expect(root.innerHTML).not.toContain(KEY);
    expect(button(root, 'Set again')).toBeTruthy();
    // Saved: the key by its id, never by value.
    button(root, 'Save').click();
    const saved = send.mock.calls.map((c) => c[0] as Record<string, unknown>).find((m) => m.type === 'profile_save') as { profile: { set: Array<Record<string, unknown>> } };
    expect(saved.profile.set.find((v) => v.name === 'ANTHROPIC_AUTH_TOKEN')).toEqual({ name: 'ANTHROPIC_AUTH_TOKEN', secret_id: 7 });
    expect(JSON.stringify(saved)).not.toContain(KEY);
  });

  it("a profile's New tab starts with it; a shell with a key asks once first", async () => {
    const { w, root } = await setup();
    const spawn = vi.spyOn(w.actions, 'spawn');
    take(JSON.stringify(fx('server', 'profiles')));
    await vi.waitFor(() => expect(root.querySelector('[data-profile="DeepSeek"]')).not.toBeNull(), { timeout: 2000 });
    (root.querySelector('[data-profile="DeepSeek"]')!.querySelector('button') as HTMLButtonElement).click();
    expect(spawn).toHaveBeenCalledWith('claude', false, undefined, '5d0e3c1b-2a4f-4e6d-9b8c-7a6f5e4d3c2b');
  });

  it('a shell with a key asks in the sheet (never window.confirm), starts on OK alone, and once', async () => {
    const blocking = vi.fn(() => {
      throw new Error('a blocking dialog');
    });
    vi.stubGlobal('confirm', blocking);
    localStorage.clear();
    try {
      const { w, root } = await setup();
      const spawn = vi.spyOn(w.actions, 'spawn');
      const shell = { id: 'sh-1', name: 'Keyed shell', agent: 'shell', set: [{ name: 'TOKEN', secret_id: 3 }], unset: [] };
      take(JSON.stringify({ ...fx('server', 'profiles'), profiles: [shell] }));
      const newTab = async (): Promise<void> => {
        await vi.waitFor(() => expect(root.querySelector('[data-profile="Keyed shell"]')).not.toBeNull(), { timeout: 2000 });
        (root.querySelector('[data-profile="Keyed shell"]')!.querySelector('button') as HTMLButtonElement).click();
      };
      const warning = (): HTMLElement | null => root.querySelector('[data-shell-warning]');
      await newTab();
      await vi.waitFor(() => expect(warning()).not.toBeNull(), { timeout: 2000 });
      expect(warning()!.textContent!.trim()).toBe('This shell and everything it runs can read the profile’s key. Start it?');
      expect(document.activeElement, 'its words have the focus, not a button').toBe(warning());
      expect(spawn).not.toHaveBeenCalled();
      // Esc is its Cancel: back to the list, nothing started.
      warning()!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
      await vi.waitFor(() => expect(warning()).toBeNull(), { timeout: 2000 });
      expect(spawn).not.toHaveBeenCalled();
      await newTab();
      await vi.waitFor(() => expect(warning()).not.toBeNull(), { timeout: 2000 });
      button(root, 'Cancel').click();
      await vi.waitFor(() => expect(warning()).toBeNull(), { timeout: 2000 });
      expect(spawn).not.toHaveBeenCalled();
      await newTab();
      await vi.waitFor(() => expect(warning()).not.toBeNull(), { timeout: 2000 });
      button(root, 'OK').click();
      expect(spawn).toHaveBeenCalledWith('shell', false, undefined, 'sh-1');
      // Asked once: the next one starts at once.
      w.store.overlay.value = { kind: 'profiles', anchor: { left: 0, top: 0, right: 10, bottom: 10 } };
      await newTab();
      expect(spawn).toHaveBeenCalledTimes(2);
      expect(blocking).not.toHaveBeenCalled();
    } finally {
      vi.unstubAllGlobals();
      localStorage.clear();
    }
  });
});

describe('the main protocol', () => {
  it("reads a profiled tab's profile, a profile_gone refusal, and a spawn with a profile", async () => {
    const { parseServerMsg, msg } = await import('../protocol');
    const spawned = parseServerMsg(JSON.stringify(fx('server', 'spawned_profiled')));
    expect(spawned && spawned.type === 'spawned' && spawned.session.profile).toEqual({ id: '5d0e3c1b-2a4f-4e6d-9b8c-7a6f5e4d3c2b', name: 'DeepSeek' });
    expect(parseServerMsg(JSON.stringify({ ...fx('server', 'spawned_profiled'), session: { ...(fx('server', 'spawned_profiled').session as object), profile: { id: 3 } } }))).toBeNull();
    expect(parseServerMsg(JSON.stringify(fx('server', 'resume_refused_profile_gone')))).not.toBeNull();
    expect(msg.spawn('claude', 'C:\\Work\\Shop', 120, 30, '5d0e3c1b-2a4f-4e6d-9b8c-7a6f5e4d3c2b')).toEqual(fx('client', 'spawn_profiled'));
    expect(msg.spawn('shell', null, 80, 24)).toEqual({ type: 'spawn', program: 'shell', cwd: null, cols: 80, rows: 24 });
  });
});

describe('Customize', () => {
  it('offers Profiles only with a supervisor that keeps them', () => {
    const w = world({ App: [1] });
    const m = mount(<Overlays store={w.store} actions={w.actions} />);
    unmounts.push(m.unmount);
    w.store.overlay.value = { kind: 'customize', anchor: { left: 0, top: 0, right: 10, bottom: 10 } };
    expect(m.root.querySelector('[data-opens="profiles"]')).toBeNull();
  });
});
