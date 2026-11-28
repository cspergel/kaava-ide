// @vitest-environment jsdom
// A project's Model and effort (the adapters plan, "Decided 2026-11-27": per-project model and
// effort, and "… easy to change"), with the supervisor's own fixture
// (crates/kaava-ipc/fixtures/project_model_msgs.json):
// - the chip says the project's model and effort on its sidebar row and a Claude tab's strip (not
//   a shell's), from main's own reader before the chunk loads, and a click opens the picker;
// - the picker applies to new tabs; a model and a Fixed effort are the environment at once, no
//   file; Unset is neither; Adjustable shows the exact change right under the picker and only
//   Approve sends the write, with the preview's token; Cancel sends nothing;
// - Undo last change is a preview and Approve too, with its own token;
// - a malformed message is not taken; the rows only with a supervisor that has the feature.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/project_model_msgs.json';
import { mount } from '../testing/render';
import { world, type World } from '../testing/status-world';
import { chipLabel, modelLink, profilesLink, setLabels, takeLabels } from '../profiles';
import { Overlays } from './mount';
import { Sidebar } from './Sidebar';
import { TerminalStrip } from './TerminalStrip';
import { gitWords, known, take, writeWords } from './ProjectModel';

const fx = (side: 'client' | 'server', name: string): Record<string, unknown> => fixtures[side].find((e) => e.name === name)!.json as Record<string, unknown>;
const SHOP = 'C:\\Work\\Shop';
const mainReader = takeLabels;

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  modelLink.on = false;
  profilesLink.send = null;
  setLabels([]);
  known.list.value = [];
  known.models.value = [];
  known.writes.value = [];
  known.preview.value = null;
  known.written.value = null;
  known.refused.value = null;
});

async function setup(): Promise<{ w: World; root: HTMLElement; send: ReturnType<typeof vi.fn>; sent: () => Record<string, unknown>[] }> {
  const w = world({ Shop: [1] });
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
const how = (root: HTMLElement, h: 'fixed' | 'adjustable' | 'unset'): HTMLButtonElement => root.querySelector<HTMLButtonElement>(`[data-how="${h}"]`)!;
const later = (sent: () => Record<string, unknown>[]): Record<string, unknown>[] => sent().slice(1); // after the first `project_models`

describe('the messages', () => {
  it('takes every fixture whole and refuses what does not check', () => {
    for (const n of ['project_models', 'project_model_refused', 'claude_setting_preview', 'claude_setting_preview_new', 'claude_setting_preview_undo', 'claude_setting_written']) expect(take(JSON.stringify(fx('server', n))), n).toBe(true);
    expect(known.list.value.map((p) => p.project)).toEqual([SHOP, 'C:\\Work\\Blog']);
    // Another key, a diff line that isn't one, a git word nobody knows, a write without its time.
    const p = fx('server', 'claude_setting_preview') as { preview: Record<string, unknown> };
    expect(take(JSON.stringify({ ...p, preview: { ...p.preview, key: 'model' } }))).toBe(false);
    expect(take(JSON.stringify({ ...p, preview: { ...p.preview, diff: [{ op: '*', text: 'x' }] } }))).toBe(false);
    expect(take(JSON.stringify({ ...p, preview: { ...p.preview, git: 'maybe' } }))).toBe(false);
    expect(take(JSON.stringify({ ...p, preview: { ...p.preview, undo: '1' } }))).toBe(false);
    expect(take(JSON.stringify({ ...p, preview: { ...p.preview, removes: 'yes' } }))).toBe(false);
    expect(take(JSON.stringify({ type: 'claude_setting_written', write: { id: 1, project: 'x', file: 'y', key: 'effortLevel' } }))).toBe(false);
    const w = fx('server', 'claude_setting_written') as { write: Record<string, unknown> };
    expect(take(JSON.stringify({ ...w, write: { ...w.write, undoable: 1 } }))).toBe(false);
    expect(take(JSON.stringify({ ...fx('server', 'project_models'), list: [{ model: 'opus' }] }))).toBe(false);
    expect(take('{"type":"spawned"}')).toBe(false);
    expect(take('not json')).toBe(false);
  });

  it('says what git means for the file, a write, and a chip in words', () => {
    expect(gitWords('not_ignored')).toMatch(/could be committed.*doesn’t change \.gitignore/);
    expect(gitWords('ignored')).toBeNull();
    expect(gitWords('no_repo')).toBeNull();
    expect(writeWords({ key: 'effortLevel', before: '"low"', after: '"high"' })).toBe('effortLevel: "low" → "high"');
    expect(writeWords({ key: 'effortLevel', after: '"high"' })).toBe('effortLevel: not set → "high"');
    expect(writeWords({ key: 'effortLevel', before: '"high"' })).toBe('effortLevel: "high" → removed');
    expect(chipLabel({ model: 'opus', effort: 'high' })).toBe('Opus · high');
    expect(chipLabel({ model: 'claude-opus-5-5', local_effort: 'low' })).toBe('Opus 5.5 · low');
    expect(chipLabel({ model: 'sonnet[1m]' })).toBe('Sonnet 1M');
    expect(chipLabel({ model: 'my-model' })).toBe('my-model');
    expect(chipLabel({ effort: 'max', local_effort: 'low' })).toBe('Default · max');
    expect(chipLabel({})).toBe('Default');
    expect(chipLabel(undefined)).toBe('Default');
  });
});

describe('the chip', () => {
  it("says each project's model and effort on its row and a Claude tab's strip, from main's reader, and opens the picker", async () => {
    const w = world({ Shop: [1] });
    modelLink.on = true;
    profilesLink.send = vi.fn();
    const side = mount(<Sidebar store={w.store} actions={w.actions} />);
    const strip = mount(<TerminalStrip store={w.store} actions={w.actions} />);
    unmounts.push(side.unmount, strip.unmount);
    const chips = (root: HTMLElement): string[] => [...root.querySelectorAll('[data-model-chip]')].map((c) => c.textContent ?? '');
    expect(chips(side.root), 'nothing heard yet').toEqual(['Default']);
    // Before the picker's chunk is loaded: main's own reader takes the list, for the chips only.
    expect(mainReader(JSON.stringify(fx('server', 'project_models')))).toBe(true);
    expect(mainReader('{"type":"project_models","list":[{"model":"opus"}]}')).toBe(false);
    await vi.waitFor(() => expect(chips(side.root)).toEqual(['Opus · high']), { timeout: 2000 });
    expect(chips(strip.root)).toEqual(['Opus · high']);
    side.root.querySelector<HTMLButtonElement>('[data-model-chip="row"]')!.click();
    expect(w.store.overlay.value).toMatchObject({ kind: 'projectModel', folder: SHOP });
    // A shell tab gets none; without the feature, nothing.
    w.store.sessions.value = w.store.sessions.peek().map((s) => ({ ...s, program: 'shell' }));
    await vi.waitFor(() => expect(chips(strip.root)).toEqual([]), { timeout: 2000 });
    modelLink.on = false;
    setLabels([]); // anything that renders the rows again
    await vi.waitFor(() => expect(chips(side.root)).toEqual([]), { timeout: 2000 });
  });
});

describe('the picker', () => {
  it('asks for its project, says it applies to new tabs, lists Opus first, and warns where something wins', async () => {
    const { root, sent } = await setup();
    expect(sent()[0]).toEqual(fx('client', 'project_models_for'));
    expect(root.querySelector('[data-applies]')!.textContent).toBe('Applies to new tabs in this project. Running tabs keep their model and effort.');
    const [model, effort] = selects(root);
    expect([...model.options].map((o) => o.value)).toEqual(['', 'opus', 'claude-opus-5-5', '*']);
    expect(effort.value).toBe('high');
    expect(model.value).toBe('opus');
    expect(root.textContent).toContain('This project’s launch profile sets ANTHROPIC_MODEL');
    expect(root.textContent).toContain('Your Claude settings set CLAUDE_CODE_EFFORT_LEVEL in their env block, which wins over this.');
    expect(root.textContent).toContain('This project’s Claude settings still set effortLevel medium.');
    // The effort the project fixes (high) is said to be fixed, beside its toggle.
    expect(how(root, 'fixed').getAttribute('aria-pressed')).toBe('true');
    expect(root.querySelector('[data-fixed]')!.textContent).toBe('Fixed for new tabs; /effort won’t override it.');
    expect(later(sent), 'opening sends nothing else').toEqual([]);
  });

  it('a model and a Fixed effort are the environment at once: no file is asked about', async () => {
    const { root, sent } = await setup();
    choose(selects(root)[0], 'claude-opus-5-5');
    await vi.waitFor(() => expect(selects(root)[0].value).toBe('claude-opus-5-5'), { timeout: 2000 });
    choose(selects(root)[1], 'max');
    await vi.waitFor(() => expect(selects(root)[1].value).toBe('max'), { timeout: 2000 });
    expect(later(sent)).toEqual([
      { type: 'project_model_set', project: SHOP, model: 'claude-opus-5-5', effort: 'high' },
      { type: 'project_model_set', project: SHOP, model: 'claude-opus-5-5', effort: 'max' },
    ]);
    expect(root.querySelector('[data-approve]')).toBeNull();
  });

  it('Unset is neither: the environment loses the effort and no file is asked about', async () => {
    const { root, sent } = await setup();
    how(root, 'unset').click();
    await vi.waitFor(() => expect(selects(root)[1].disabled).toBe(true), { timeout: 2000 });
    expect(later(sent)).toEqual([{ type: 'project_model_set', project: SHOP, model: 'opus' }]);
    expect(root.querySelector('[data-fixed]')).toBeNull();
    expect(sent().some((m) => m.type === 'claude_setting_preview')).toBe(false);
  });

  it("Adjustable shows the exact change right under the picker, and only Approve writes it, with the preview's token", async () => {
    const { root, sent } = await setup();
    how(root, 'adjustable').click();
    await vi.waitFor(() => expect([...selects(root)[1].options].map((o) => o.value)).toEqual(['', 'low', 'medium', 'high', 'xhigh']), { timeout: 2000 });
    expect(later(sent), 'nothing until an effort is picked').toEqual([]);
    expect(root.querySelector('[data-fixed]'), 'a default /effort can change is not fixed').toBeNull();
    expect(root.querySelector('[data-adjustable]')!.textContent).toContain('/effort can still change it');
    choose(selects(root)[1], 'high');
    expect(later(sent)).toEqual([fx('client', 'claude_setting_preview')]);
    take(JSON.stringify(fx('server', 'claude_setting_preview')));
    const diff = await vi.waitFor(() => root.querySelector('[data-diff]') ?? Promise.reject(new Error('no diff')), { timeout: 2000 });
    // Under the picker, in the same popover: the model and effort are still there.
    expect(selects(root)).toHaveLength(2);
    expect(diff.textContent).toBe('    "permissions": { "allow": [] },\n-   "effortLevel": "low"\n+   "effortLevel": "high"\n');
    expect(root.textContent).toContain('C:\\Work\\Shop\\.claude\\settings.local.json');
    expect(root.querySelector('[data-git="not_ignored"]')!.textContent).toContain('could be committed');
    expect(root.textContent).toContain('Never your global Claude settings.');
    expect(root.querySelectorAll('[data-approve] .btn-quiet')).toHaveLength(1);
    expect(sent().some((m) => m.type === 'claude_setting_write'), 'nothing written until Approve').toBe(false);
    button(root, 'Approve').click();
    expect(sent().filter((m) => m.type === 'claude_setting_write')).toEqual([fx('client', 'claude_setting_write')]);
    take(JSON.stringify(fx('server', 'claude_setting_written')));
    await vi.waitFor(() => expect(root.querySelector('[data-written]')!.textContent).toBe('Written: effortLevel: "low" → "high".'), { timeout: 2000 });
    // Written: the environment's fixed effort, which would win over it, is taken out.
    expect(sent().at(-1)).toEqual({ type: 'project_model_set', project: SHOP, model: 'opus' });
  });

  it("Cancel sends nothing, and an empty change can't be approved", async () => {
    const { root, sent } = await setup();
    take(JSON.stringify({ type: 'claude_setting_preview', preview: { ...(fx('server', 'claude_setting_preview') as { preview: object }).preview, diff: [] } }));
    await vi.waitFor(() => expect(button(root, 'Approve')).toBeTruthy(), { timeout: 2000 });
    expect(button(root, 'Approve').disabled).toBe(true);
    expect(root.textContent).toContain('Nothing would change.');
    button(root, 'Cancel').click();
    await vi.waitFor(() => expect(root.querySelector('[data-approve]')).toBeNull(), { timeout: 2000 });
    expect(later(sent)).toEqual([]);
    // Another project's preview is not shown here.
    take(JSON.stringify(fx('server', 'claude_setting_preview_new')));
    await new Promise((r) => setTimeout(r, 20));
    expect(root.querySelector('[data-approve]')).toBeNull();
  });

  it("Undo last change is a preview and Approve, with the undo's own token", async () => {
    const { root, sent } = await setup();
    const undo = root.querySelector<HTMLButtonElement>('[data-undo="1"]')!;
    expect(undo.textContent).toBe('Undo last change');
    expect(root.textContent).toContain('effortLevel: not set → "high"');
    undo.click();
    expect(later(sent)).toEqual([fx('client', 'claude_setting_undo')]);
    take(JSON.stringify(fx('server', 'claude_setting_preview_undo')));
    const diff = await vi.waitFor(() => root.querySelector('[data-diff]') ?? Promise.reject(new Error('no diff')), { timeout: 2000 });
    expect(diff.textContent).toBe('- {\n-   "effortLevel": "high"\n- }\n');
    expect(root.querySelector('[data-approve]')!.textContent).toContain('Undo: Kaava would delete the file it created, C:\\Work\\Shop\\.claude\\settings.local.json:');
    expect(root.querySelector('[data-undo]'), 'one change at a time').toBeNull();
    expect(sent().some((m) => m.type === 'claude_setting_write')).toBe(false);
    button(root, 'Approve').click();
    expect(sent().filter((m) => m.type === 'claude_setting_write')).toEqual([{ type: 'claude_setting_write', token: '5c4b3a29-1807-4f6e-9d5c-4b3a29180716' }]);
    take(JSON.stringify({ type: 'claude_setting_written', write: { id: 3, project: SHOP, file: 'C:\\Work\\Shop\\.claude\\settings.local.json', key: 'effortLevel', before: '"high"', at: 1, undoes: 1 } }));
    await vi.waitFor(() => expect(root.querySelector('[data-written]')!.textContent).toBe('Undone: effortLevel: "high" → removed.'), { timeout: 2000 });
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
