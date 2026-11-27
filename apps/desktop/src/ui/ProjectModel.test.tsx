// @vitest-environment jsdom
// A project's Model and effort (the adapters plan, "Decided 2026-11-27"), with the supervisor's
// own fixture (crates/kaava-ipc/fixtures/project_model_msgs.json): the sheet says it applies to new
// tabs; a pinned effort is environment only and asks for no file change; a default effort asks for
// a preview, shows its exact diff and git's word, and only Approve sends the write, with the
// preview's token; Don't change it sends nothing; a malformed message is not taken; the rows only
// with a supervisor that has the feature.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/project_model_msgs.json';
import { mount } from '../testing/render';
import { world, type World } from '../testing/status-world';
import { modelLink, profilesLink } from '../profiles';
import { Overlays } from './mount';
import { gitWords, known, take, writeWords } from './ProjectModel';

const fx = (side: 'client' | 'server', name: string): Record<string, unknown> => fixtures[side].find((e) => e.name === name)!.json as Record<string, unknown>;
const SHOP = 'C:\\Work\\Shop';

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  modelLink.on = false;
  profilesLink.send = null;
  known.list.value = [];
  known.models.value = [];
  known.writes.value = [];
  known.preview.value = null;
  known.written.value = null;
  known.refused.value = null;
});

async function setup(): Promise<{ w: World; root: HTMLElement; send: ReturnType<typeof vi.fn>; sent: () => Record<string, unknown>[] }> {
  const w = world({ App: [1] });
  const send = vi.fn();
  modelLink.on = true;
  profilesLink.send = send;
  const m = mount(<Overlays store={w.store} actions={w.actions} />);
  unmounts.push(m.unmount);
  w.store.overlay.value = { kind: 'projectModel', anchor: { left: 0, top: 0, right: 10, bottom: 10 }, folder: SHOP };
  await vi.waitFor(() => m.root.querySelector('.pmodel') ?? Promise.reject(new Error('not yet')), { timeout: 5000, interval: 5 });
  take(JSON.stringify(fx('server', 'project_models')));
  await vi.waitFor(() => (m.root.querySelector('select')?.options.length ?? 0) > 2 || Promise.reject(new Error('no models yet')), { timeout: 2000 });
  return { w, root: m.root, send, sent: () => send.mock.calls.map((c) => c[0] as Record<string, unknown>) };
}

const button = (root: HTMLElement, text: string): HTMLButtonElement => [...root.querySelectorAll('button')].find((b) => b.textContent?.trim() === text) as HTMLButtonElement;
const choose = (el: HTMLSelectElement | HTMLInputElement, value: string, ev = 'change'): void => {
  el.value = value;
  el.dispatchEvent(new Event(ev, { bubbles: true }));
};
const selects = (root: HTMLElement): HTMLSelectElement[] => [...root.querySelectorAll('select')];
const radios = (root: HTMLElement): HTMLInputElement[] => [...root.querySelectorAll<HTMLInputElement>('input[type="radio"]')];

describe('the messages', () => {
  it('takes every fixture whole and refuses what does not check', () => {
    for (const n of ['project_models', 'project_model_refused', 'claude_setting_preview', 'claude_setting_preview_new', 'claude_setting_written']) expect(take(JSON.stringify(fx('server', n))), n).toBe(true);
    expect(known.list.value.map((p) => p.project)).toEqual([SHOP, 'C:\\Work\\Blog']);
    // Another key, a diff line that isn't one, a git word nobody knows, a write without its time.
    const p = fx('server', 'claude_setting_preview') as { preview: Record<string, unknown> };
    expect(take(JSON.stringify({ ...p, preview: { ...p.preview, key: 'model' } }))).toBe(false);
    expect(take(JSON.stringify({ ...p, preview: { ...p.preview, diff: [{ op: '*', text: 'x' }] } }))).toBe(false);
    expect(take(JSON.stringify({ ...p, preview: { ...p.preview, git: 'maybe' } }))).toBe(false);
    expect(take(JSON.stringify({ type: 'claude_setting_written', write: { id: 1, project: 'x', file: 'y', key: 'effortLevel' } }))).toBe(false);
    expect(take(JSON.stringify({ ...fx('server', 'project_models'), list: [{ model: 'opus' }] }))).toBe(false);
    expect(take('{"type":"spawned"}')).toBe(false);
    expect(take('not json')).toBe(false);
  });

  it('says what git means for the file, and a write in words', () => {
    expect(gitWords('not_ignored')).toMatch(/could be committed.*doesn’t change \.gitignore/);
    expect(gitWords('ignored')).toBeNull();
    expect(gitWords('no_repo')).toBeNull();
    expect(writeWords({ key: 'effortLevel', before: '"low"', after: '"high"' })).toBe('effortLevel: "low" → "high"');
    expect(writeWords({ key: 'effortLevel', after: '"high"' })).toBe('effortLevel: not set → "high"');
    expect(writeWords({ key: 'effortLevel', before: '"high"' })).toBe('effortLevel: "high" → removed');
  });
});

describe('the sheet', () => {
  it('asks for its project, says it applies to new tabs, lists Opus first, and warns where something wins', async () => {
    const { root, sent } = await setup();
    expect(sent()[0]).toEqual(fx('client', 'project_models_for'));
    expect(root.querySelector('[data-applies]')!.textContent).toContain('Applies to new Claude tabs in this project. Running tabs keep their model and effort.');
    const [model, effort] = selects(root);
    expect([...model.options].map((o) => o.value)).toEqual(['', 'opus', 'claude-opus-5-5', '*']);
    expect(effort.value).toBe("high");
    expect(model.value).toBe('opus');
    expect(root.textContent).toContain('This project’s launch profile sets ANTHROPIC_MODEL');
    expect(root.textContent).toContain('Your Claude settings set CLAUDE_CODE_EFFORT_LEVEL in their env block, which wins over this.');
    expect(root.textContent).toContain('This project’s Claude settings set effortLevel medium.');
    // The effort the user picked (high, pinned) is said to be fixed.
    expect(root.querySelector('[data-fixed]')).not.toBeNull();
    expect(root.querySelector('[data-write="1"]')!.textContent).toContain('effortLevel: not set → "high"');
  });

  it('a pinned effort is the environment only: no file is asked about', async () => {
    const { root, sent } = await setup();
    const [model, effort] = selects(root);
    choose(model, 'claude-opus-5-5');
    choose(effort, 'max');
    await vi.waitFor(() => expect(selects(root)[1].value).toBe('max'), { timeout: 2000 });
    // Said next to the picker: the environment's effort can't be changed in the tab.
    expect(root.querySelector('[data-fixed]')!.textContent).toBe('Fixed for new tabs; /effort in the tab won’t override it.');
    button(root, 'Save').click();
    expect(sent().slice(1)).toEqual([{ type: 'project_model_set', project: SHOP, model: 'claude-opus-5-5', effort: 'max' }]);
  });

  it("a default effort shows the exact change, and only Approve writes it, with the preview's token", async () => {
    const { root, sent } = await setup();
    radios(root)[1].click();
    await vi.waitFor(() => expect([...selects(root)[1].options].map((o) => o.value)).toEqual(['', 'low', 'medium', 'high', 'xhigh']), { timeout: 2000 });
    choose(selects(root)[1], 'high');
    await vi.waitFor(() => expect(selects(root)[1].value).toBe('high'), { timeout: 2000 });
    expect(root.querySelector('[data-fixed]'), 'a default /effort can change is not fixed').toBeNull();
    button(root, 'Save').click();
    // The model stays in the environment; the effort leaves it and is asked about as a file change.
    expect(sent().slice(1)).toEqual([{ type: 'project_model_set', project: SHOP, model: 'opus' }, fx('client', 'claude_setting_preview')]);
    expect(sent().some((m) => m.type === 'claude_setting_write')).toBe(false);
    take(JSON.stringify(fx('server', 'claude_setting_preview')));
    const diff = await vi.waitFor(() => root.querySelector('[data-diff]') ?? Promise.reject(new Error('no diff')), { timeout: 2000 });
    expect(diff.textContent).toBe('    "permissions": { "allow": [] },\n-   "effortLevel": "low"\n+   "effortLevel": "high"\n');
    expect(root.textContent).toContain('C:\\Work\\Shop\\.claude\\settings.local.json');
    expect(root.querySelector('[data-git="not_ignored"]')!.textContent).toContain('could be committed');
    expect(root.textContent).toContain('Never your global Claude settings.');
    // Still nothing written until the user approves.
    expect(sent().some((m) => m.type === 'claude_setting_write')).toBe(false);
    button(root, 'Approve and write').click();
    expect(sent().filter((m) => m.type === 'claude_setting_write')).toEqual([fx('client', 'claude_setting_write')]);
    take(JSON.stringify(fx('server', 'claude_setting_written')));
    await vi.waitFor(() => expect(root.querySelector('[data-written]')!.textContent).toBe('Written: effortLevel: "low" → "high".'), { timeout: 2000 });
  });

  it("Don't change it sends nothing, and an empty change can't be approved", async () => {
    const { root, sent } = await setup();
    take(JSON.stringify(fx('server', 'claude_setting_preview_new')));
    take(JSON.stringify({ type: 'claude_setting_preview', preview: { ...(fx('server', 'claude_setting_preview') as { preview: object }).preview, diff: [] } }));
    await vi.waitFor(() => expect(button(root, 'Approve and write')).toBeTruthy(), { timeout: 2000 });
    expect(button(root, 'Approve and write').disabled).toBe(true);
    expect(root.textContent).toContain('Nothing would change.');
    button(root, 'Don’t change it').click();
    await vi.waitFor(() => expect(root.querySelector('[data-applies]')).not.toBeNull(), { timeout: 2000 });
    expect(sent().some((m) => m.type === 'claude_setting_write')).toBe(false);
  });

  it('shows a refusal as the supervisor words it', async () => {
    const { root } = await setup();
    take(JSON.stringify(fx('server', 'project_model_refused')));
    await vi.waitFor(() => expect(root.querySelector('[role="alert"]')!.textContent).toContain("isn't valid JSON (line 3, column 1): Kaava leaves it as it is"), { timeout: 2000 });
  });
});

describe('Customize', () => {
  it('offers Model and effort only with a supervisor that has it, for the current project', () => {
    const w = world({ App: [1] });
    const m = mount(<Overlays store={w.store} actions={w.actions} />);
    unmounts.push(m.unmount);
    w.store.overlay.value = { kind: 'customize', anchor: { left: 0, top: 0, right: 10, bottom: 10 } };
    expect(m.root.querySelector('[data-opens="project-model"]')).toBeNull();
    w.store.overlay.value = null;
    modelLink.on = true;
    w.store.overlay.value = { kind: 'customize', anchor: { left: 0, top: 0, right: 10, bottom: 10 } };
    const row = m.root.querySelector<HTMLButtonElement>('[data-opens="project-model"]');
    expect(row?.textContent).toContain('Model and effort…');
    row!.click();
    expect(w.store.overlay.value).toMatchObject({ kind: 'projectModel' });
  });
});
