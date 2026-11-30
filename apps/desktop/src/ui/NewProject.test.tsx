// @vitest-environment jsdom
// New project… (docs/plans/2026-11-29-new-project.md): the sheet sends one `project_create` (the
// contract's shape, crates/kaava-ipc/fixtures/new_project_msgs.json) and nothing else; on the reply
// it starts a Claude tab in the folder exactly as the + menu does, and once that tab is there the
// Chief of Staff sheet opens with the plans attached as the goal's brief: a draft only. Nothing is
// filled into the composer and nothing is sent until the user's own click and Enter (NP5).
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/new_project_msgs.json';
import runFixtures from '../../../../crates/kaava-ipc/fixtures/playbooks_msgs.json';
import { newProjectLink } from '../newProject';
import { profilesLink } from '../profiles';
import { connectRuns, runsLink } from '../runs';
import '../state/composeLogic';
import { interviewPrompt } from '../state/cosPrompts';
import { createMsg, kindOf, nameProblem, parentOf, parseReply, screenOf } from '../state/newProject';
import { take } from '../state/runs';
import { byRole, mount } from '../testing/render';
import { world } from '../testing/status-world';
import { cosDrafts } from './CosStart';
import { Overlays } from './mount';

const client = (name: string): Record<string, unknown> => fixtures.client.find((e) => e.name === name)!.json as Record<string, unknown>;
const server = (name: string): Record<string, unknown> => fixtures.server.find((e) => e.name === name)!.json as Record<string, unknown>;

let sent: Array<Record<string, unknown>>;
let runs: Array<Record<string, unknown>>;
let unmount: (() => void) | null = null;
beforeEach(async () => {
  sent = [];
  runs = [];
  profilesLink.send = (m) => void sent.push(m);
  newProjectLink.on = true;
  connectRuns((m) => runs.push(m), ['playbooks', 'cos']);
  await vi.dynamicImportSettled();
  take(JSON.stringify(runFixtures.server.find((e) => e.name === 'playbooks')!.json));
  runs = [];
});
afterEach(() => {
  unmount?.();
  unmount = null;
  cosDrafts.clear();
  runsLink.cos.value = null;
  profilesLink.send = null;
  newProjectLink.on = false;
  connectRuns(null, []);
});

const input = (el: Element, value: string): void => {
  (el as HTMLInputElement).value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
};
const q = <T extends Element = HTMLElement>(s: Element, sel: string): T => s.querySelector<T>(sel) ?? (() => { throw new Error(`no ${sel}`); })();

async function open() {
  const w = world({ Work: [1] });
  w.store.recent.value = ['C:\\Work\\Older', 'D:\\Else\\Thing'];
  const compose: Array<Record<string, unknown>> = [];
  w.store.composer.connect((m) => compose.push(m as never), ['compose']);
  unmount = mount(<Overlays store={w.store} actions={w.actions} />).unmount;
  w.store.overlay.value = { kind: 'newProject', anchor: null };
  const s = await vi.waitFor(() => document.querySelector<HTMLElement>('section[aria-label="New project"]') ?? Promise.reject(new Error('no sheet yet')), { timeout: 5000, interval: 5 });
  return { w, s, compose };
}

describe('the New project model', () => {
  it('checks a name as the supervisor does (kaava_ipc::new_project::name_problem)', () => {
    for (const ok of ['my-app', 'Shop 2', 'a.b', '.config', 'café', 'COM10', 'console', 'x'.repeat(64), 'CONIN']) expect(nameProblem(ok), ok).toBeNull();
    for (const bad of ['', 'x'.repeat(65), 'a/b', 'a\\b', 'a:b', 'what?', 'star*', 'pipe|', '<x>', 'q"', 'tab\tname', '.', '..', 'app.', 'app ', ' app', 'CON', 'con', 'Nul.txt', 'NUL .txt', 'aux', 'COM1', 'com0', 'LPT9.log', 'COM¹', 'lpt³', 'CONOUT$']) {
      expect(nameProblem(bad), JSON.stringify(bad)).not.toBeNull();
    }
    expect([kindOf('plan.MD'), kindOf('brief.pdf'), kindOf('home.png'), kindOf('themes.html'), kindOf('tool.exe')]).toEqual(['plan', 'plan', 'mockup', 'mockup', null]);
    expect([parentOf('C:\\Work\\App'), parentOf('C:\\App\\'), parentOf('C:/Work/App'), parentOf(undefined), parentOf('App')]).toEqual(['C:\\Work', 'C:\\', 'C:\\Work', '', '']);
    expect(screenOf('Themes v2.PNG')).toBe('themes-v2');
  });

  it('builds the contract’s message and reads its replies', () => {
    const png = (client('project_create').files as Array<{ from: { bytes?: string } }>)[1].from.bytes!;
    expect(createMsg('C:\\Work', 'new-app', true, [
      { name: 'plan.md', kind: 'plan', from: { path: 'C:\\Drop\\plan.md' } },
      { name: 'home.png', kind: 'mockup', from: { bytes: png } },
    ])).toEqual(client('project_create'));
    expect(createMsg('D:\\Projects', 'Shop 2', false, [])).toEqual(client('project_create_plain'));
    for (const e of fixtures.server) expect(parseReply(e.json as Record<string, unknown>), e.name).not.toBeNull();
    expect(parseReply({ type: 'project_created', path: 1, git: true })).toBeNull();
    expect(parseReply({ type: 'project_create_refused' })).toBeNull();
  });
});

describe('the New project sheet', () => {
  it('starts with the most recent project’s parent, refuses a bad name, and sends nothing until Create', async () => {
    const { s } = await open();
    expect(q<HTMLInputElement>(s, 'input[aria-label="Parent folder"]').value).toBe('C:\\Work');
    expect(q<HTMLInputElement>(s, 'input[type="checkbox"]').checked, 'Create a git repository: checked').toBe(true);
    const create = byRole(s, 'button', 'Create')[0] as HTMLButtonElement;
    expect(create.disabled).toBe(true);
    input(q(s, 'input[aria-label="Name"]'), 'CON');
    expect(s.textContent).toContain('a name Windows keeps for a device');
    expect(create.disabled).toBe(true);
    input(q(s, 'input[aria-label="Name"]'), 'new-app');
    expect(s.textContent).toContain('C:\\Work\\new-app');
    expect(create.disabled).toBe(false);
    expect(sent).toEqual([]);
  });

  it('creates, then opens a Claude tab there and the Chief of Staff with the plans as the brief: a draft only, nothing filled or sent', async () => {
    const { w, s, compose } = await open();
    input(q(s, 'input[aria-label="Name"]'), 'new-app');
    // A picked plan (its bytes) and a mockup; an .exe is refused with why.
    const pick = q<HTMLInputElement>(s, 'input[type="file"]');
    // jsdom's File has no arrayBuffer(): each picked file as the WebView hands it over.
    const file = (name: string, bytes: number[]) => ({ name, size: bytes.length, arrayBuffer: async () => new Uint8Array(bytes).buffer });
    Object.defineProperty(pick, 'files', { configurable: true, value: [file('plan.md', [...'# Plan'].map((c) => c.charCodeAt(0))), file('home.png', [1, 2]), file('tool.exe', [120])] });
    pick.dispatchEvent(new Event('change', { bubbles: true }));
    await vi.waitFor(() => expect(s.textContent).toContain('home.png'));
    expect(s.textContent).toContain('tool.exe: only plans');
    byRole(s, 'button', 'Create')[0].click();
    expect(sent).toEqual([{ type: 'project_create', parent: 'C:\\Work', name: 'new-app', init_git: true, files: [
      { name: 'plan.md', kind: 'plan', from: { bytes: btoa('# Plan') } },
      { name: 'home.png', kind: 'mockup', screen: 'home', from: { bytes: btoa(String.fromCharCode(1, 2)) } },
    ] }]);
    expect(w.actions.spawn).not.toHaveBeenCalled();

    // The supervisor's answer (the contract's fixture).
    expect(newProjectLink.take?.(JSON.stringify(server('project_created')))).toBe(true);
    expect(w.actions.spawn).toHaveBeenCalledTimes(1);
    expect(w.actions.spawn).toHaveBeenCalledWith('claude', false, 'C:\\Work\\new-app');
    expect(w.store.overlay.value, 'the sheet closes').toBeNull();
    expect(runsLink.cos.value, 'the Chief of Staff waits for the tab').toBeNull();

    // The tab appears: the Chief of Staff opens on its project, the tab its lead, the brief attached.
    const key = w.store.model.add('C:\\Work\\new-app');
    w.store.sessions.value = [...w.store.sessions.peek(), { id: 7, title: 'S07 · Claude', program: 'claude', folder: 'C:\\Work\\new-app', project: key, alive: true, exitCode: null, orphan: false, saveScreen: true, chip: 1 }];
    await vi.waitFor(() => expect(runsLink.cos.value).toEqual({ project: key, folder: 'C:\\Work\\new-app' }));
    const brief = { plans: ['docs/plans/plan.md'], mockups: true };
    expect(cosDrafts.get(key)).toMatchObject({ goal: 'build new-app as its plans describe', pick: 7, lead: null, brief });
    const cos = await vi.waitFor(() => document.querySelector<HTMLElement>('section[aria-label^="Chief of Staff"]') ?? Promise.reject(new Error('no sheet yet')), { timeout: 5000, interval: 5 });
    expect(cos.textContent).toContain('Brief (from New project): docs/plans/plan.md, docs/cos/mockups/');
    // Fill-only: nothing in the composer, nothing typed, no message but the create.
    expect([w.store.composer.text.value, compose, sent.length]).toEqual(['', [], 1]);
    expect(runs.filter((m) => m.type !== 'plan_survey' && m.type !== 'watch_cos' && m.type !== 'cos_folder'), 'no spawn, no set_cos_folder, no compose').toEqual([]);

    // The user's own click fills the composer for the lead, with the brief; still nothing is sent.
    byRole(cos, 'button', 'Fill the composer')[0].click();
    expect(w.store.composer.text.value).toBe(interviewPrompt('build new-app as its plans describe', [], 'docs/cos', [], brief));
    expect(w.store.composer.text.value).toContain("The brief: this new project's plans are in docs/plans/plan.md. Read them first");
    expect(w.store.composer.text.value).toContain('The mockups are already in docs/cos/mockups/');
    expect(w.store.composer.to.value).toEqual([7]);
    expect(compose, 'nothing typed into the tab').toEqual([]);
    expect(sent.length).toBe(1);
  });

  it('says why a create was refused, and starts nothing', async () => {
    const { w, s } = await open();
    input(q(s, 'input[aria-label="Name"]'), 'new-app');
    byRole(s, 'button', 'Create')[0].click();
    newProjectLink.take?.(JSON.stringify(server('project_create_refused_git')));
    await vi.waitFor(() => expect(s.textContent).toContain('The repository couldn’t be made: the folder holds more than .git.'));
    expect(w.actions.spawn).not.toHaveBeenCalled();
    expect(w.store.overlay.value?.kind).toBe('newProject');
    expect(newProjectLink.take?.('{"type":"something_else"}'), 'not its message').toBe(false);
  });
});
