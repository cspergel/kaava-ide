// @vitest-environment jsdom
// Shell profiles (FEATURE_SHELL_COMMAND; crates/kaava-ipc/src/shell.rs), with the supervisor's own
// fixture (crates/kaava-ipc/fixtures/shell_msgs.json): a shell spawn's command is a program and a
// list of arguments, each sent as typed (spaces, quotes, trailing backslashes); never sent to a
// supervisor without the feature, never with a Claude tab; the sheet asks for suggestions only
// with the feature, starts one on a click, and saves a profile's command as a list.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/shell_msgs.json';
import { mount } from '../testing/render';
import { world, type World } from '../testing/status-world';
import { profilesLink, shellSpawn } from '../profiles';
import { FEATURE_SHELL_COMMAND, msg } from '../protocol';
import { Overlays } from './mount';
import { commandWords, fromSuggestion, known, shellToSave, take } from './Profiles';

const fx = (side: 'client' | 'server', name: string): Record<string, unknown> => fixtures[side].find((e) => e.name === name)!.json as Record<string, unknown>;

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  profilesLink.on = false;
  profilesLink.shell = false;
  profilesLink.send = null;
  known.profiles.value = [];
  known.suggestions.value = [];
});

async function setup(shell: boolean): Promise<{ w: World; root: HTMLElement; send: ReturnType<typeof vi.fn> }> {
  const w = world({ App: [1] });
  const send = vi.fn();
  profilesLink.on = true;
  profilesLink.shell = shell;
  profilesLink.send = send;
  const m = mount(<Overlays store={w.store} actions={w.actions} />);
  unmounts.push(m.unmount);
  w.store.overlay.value = { kind: 'profiles', anchor: { left: 0, top: 0, right: 10, bottom: 10 } };
  await vi.waitFor(() => m.root.querySelector('.profiles') ?? Promise.reject(new Error('not yet')), { timeout: 5000, interval: 5 });
  return { w, root: m.root, send };
}

const button = (el: Element, text: string): HTMLButtonElement => [...el.querySelectorAll('button')].find((b) => b.textContent?.trim() === text) as HTMLButtonElement;
const type = (el: HTMLInputElement | HTMLTextAreaElement, value: string): void => {
  el.value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
};

describe('the wire', () => {
  it("a shell spawn's command is the fixture's: a program and a list, each argument as given", () => {
    const tricky = ['/k', 'echo "hi there"', 'C:\\Program Files\\'];
    expect(msg.spawn('shell', 'C:\\Work\\Shop', 120, 30, '9e8d7c6b-5a4f-4e3d-8c2b-1a0f9e8d7c6b', { exe: 'cmd.exe', args: tricky })).toEqual(fx('client', 'spawn_command'));
    expect(msg.spawn('shell', null, 80, 24, undefined, { exe: 'wsl', args: [] })).toEqual(fx('client', 'spawn_command_bare'));
    // Never on a Claude tab; and without one, exactly the spawn an older client sends.
    expect(msg.spawn('claude', null, 80, 24, undefined, { exe: 'cmd.exe', args: [] })).toEqual({ type: 'spawn', program: 'claude', cwd: null, cols: 80, rows: 24 });
    expect(msg.spawn('shell', null, 80, 24)).toEqual({ type: 'spawn', program: 'shell', cwd: null, cols: 80, rows: 24 });
  });

  it('the feature gate: no command to a supervisor without it, nor unconnected, nor for Claude', () => {
    const c = { exe: 'cmd.exe', args: ['/c', 'echo a b'] };
    expect(FEATURE_SHELL_COMMAND).toBe('shell_command');
    expect(shellSpawn(['profiles'], true, 'shell', c)).toBeNull();
    expect(shellSpawn([FEATURE_SHELL_COMMAND], false, 'shell', c)).toBeNull();
    expect(shellSpawn([FEATURE_SHELL_COMMAND], true, 'claude', c)).toBeNull();
    expect(shellSpawn([FEATURE_SHELL_COMMAND], true, 'shell', { exe: '  ', args: [] })).toBeNull();
    const sent = shellSpawn([FEATURE_SHELL_COMMAND], true, 'shell', c)!;
    expect(sent).toEqual(c);
    expect(sent.args).not.toBe(c.args);
  });

  it('takes the suggestions whole and refuses a string for a command', () => {
    expect(take(JSON.stringify(fx('server', 'shell_suggestions')))).toBe(true);
    expect(known.suggestions.value.map((s) => s.name)).toEqual(['Ubuntu', 'Command Prompt', 'Git Bash']);
    expect(take(JSON.stringify({ type: 'shell_suggestions', list: [{ name: 'x', source: 'detected', command: 'cmd.exe /c' }] }))).toBe(false);
    expect(known.suggestions.value).toHaveLength(3);
    // A profile's shell part is read with it, and a malformed one refuses the list.
    const save = fx('client', 'profile_save_shell').profile as Record<string, unknown>;
    expect(take(JSON.stringify({ type: 'profiles', profiles: [{ ...save, id: 'b1' }], project_defaults: [], secrets: [] }))).toBe(true);
    expect(known.profiles.value[0].shell?.command.args).toEqual(['--login', '-i']);
    expect(take(JSON.stringify({ type: 'profiles', profiles: [{ ...save, id: 'b1', shell: { command: { exe: 'x', args: 'y' } } }], project_defaults: [], secrets: [] }))).toBe(false);
  });

  it('says a command in words, and saves its arguments one per line, as typed', () => {
    expect(commandWords({ exe: 'ssh.exe', args: ['-p', '2222', 'dev@build box', '', 'say "hi"'] })).toBe('ssh.exe -p 2222 "dev@build box" "" "say \\"hi\\""');
    expect(shellToSave({ command: { exe: ' wsl ', args: ['-d', '', 'Ubuntu 24.04', ' spaced '] }, cwd: ' ', icon: '🐧' })).toEqual({ command: { exe: 'wsl', args: ['-d', 'Ubuntu 24.04', ' spaced '] }, icon: '🐧' });
    expect(shellToSave({ command: { exe: '', args: ['x'] } })).toBeUndefined();
    const s = (fx('server', 'shell_suggestions').list as Array<Record<string, unknown>>)[1];
    expect(fromSuggestion(s as never)).toEqual({ id: '', name: 'Command Prompt', agent: 'shell', set: [], unset: [], shell: { command: { exe: 'C:\\Windows\\System32\\cmd.exe', args: [] }, cwd: 'C:\\Users\\u', icon: '>_', color: '#0C0C0C' } });
  });
});

describe('the sheet', () => {
  it('without the feature asks for no suggestions and shows no command fields', async () => {
    const { root, send } = await setup(false);
    expect(send.mock.calls.map((c) => (c[0] as { type: string }).type)).toEqual(['profiles', 'profile_templates']);
    take(JSON.stringify(fx('server', 'shell_suggestions')));
    button(root, 'Empty profile').click();
    await vi.waitFor(() => expect(root.querySelector('select')).not.toBeNull(), { timeout: 2000 });
    const select = root.querySelector('select')!;
    select.value = 'shell';
    select.dispatchEvent(new Event('change', { bubbles: true }));
    await new Promise((r) => setTimeout(r, 20));
    expect(root.querySelector('[data-shell]')).toBeNull();
  });

  it('lists the suggestions and starts one with its own command and folder on a click', async () => {
    const { w, root, send } = await setup(true);
    expect(send.mock.calls.map((c) => (c[0] as { type: string }).type)).toEqual(['profiles', 'profile_templates', 'shell_suggestions']);
    const spawn = vi.spyOn(w.actions, 'spawn');
    take(JSON.stringify(fx('server', 'shell_suggestions')));
    await vi.waitFor(() => expect(root.querySelector('[data-suggestion="Command Prompt"]')).not.toBeNull(), { timeout: 2000 });
    const row = root.querySelector('[data-suggestion="Command Prompt"]')!;
    expect(row.textContent).toContain('>_ Command Prompt');
    expect(row.textContent).toContain('Windows Terminal · C:\\Windows\\System32\\cmd.exe');
    button(row, 'New tab').click();
    expect(spawn).toHaveBeenCalledWith('shell', false, 'C:\\Users\\u', 'default', { exe: 'C:\\Windows\\System32\\cmd.exe', args: [] });
  });

  it("a shell profile's New tab sends its command; its editor saves the arguments as a list", async () => {
    const { w, root, send } = await setup(true);
    const spawn = vi.spyOn(w.actions, 'spawn');
    const save = fx('client', 'profile_save_shell').profile as Record<string, unknown>;
    take(JSON.stringify({ type: 'profiles', profiles: [{ ...save, id: 'b1' }], project_defaults: [], secrets: [] }));
    await vi.waitFor(() => expect(root.querySelector('[data-profile="Git Bash"]')).not.toBeNull(), { timeout: 2000 });
    const row = root.querySelector('[data-profile="Git Bash"]')!;
    expect(row.textContent).toContain('runs "C:\\Program Files\\Git\\bin\\bash.exe" --login -i');
    button(row, 'New tab').click();
    expect(spawn).toHaveBeenCalledWith('shell', false, 'C:\\Work', 'b1', { exe: 'C:\\Program Files\\Git\\bin\\bash.exe', args: ['--login', '-i'] });
    // Edit it: the arguments one per line, spaces, quotes and backslashes kept.
    w.store.overlay.value = { kind: 'profiles', anchor: { left: 0, top: 0, right: 10, bottom: 10 } };
    await vi.waitFor(() => expect(root.querySelector('[data-profile="Git Bash"]')).not.toBeNull(), { timeout: 2000 });
    button(root.querySelector('[data-profile="Git Bash"]')!, 'Edit').click();
    const args = await vi.waitFor(() => root.querySelector<HTMLTextAreaElement>('textarea[aria-label="Arguments, one per line"]') ?? Promise.reject(new Error('no field')), { timeout: 2000 });
    expect(args.value).toBe('--login\n-i');
    type(args, '-c\necho "a b" C:\\dir\\\n\n');
    await vi.waitFor(() => expect(root.querySelector('[data-command]')!.textContent).toContain('-c "echo \\"a b\\" C:\\dir\\"'), { timeout: 2000 });
    button(root, 'Save').click();
    const sent = send.mock.calls.map((c) => c[0] as Record<string, unknown>).find((m) => m.type === 'profile_save') as { profile: { shell: unknown } };
    expect(sent.profile.shell).toEqual({ command: { exe: 'C:\\Program Files\\Git\\bin\\bash.exe', args: ['-c', 'echo "a b" C:\\dir\\'] }, cwd: 'C:\\Work', icon: '🐚', color: '#F05133' });
  });
});
