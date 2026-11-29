// @vitest-environment jsdom
// Team Builder's per-agent models flow ("Decided 2026-11-28 (the user)"; ui/AgentFiles.tsx): opened
// from the sheet's Per-agent models…, it says what it does and which files before anything; opting in
// turns on a model and effort per subagent and sends nothing; Preview asks for the exact change;
// every file's lines are shown; Approve sends back the token and exactly the texts shown, nothing
// else; Undo is a preview too. The supervisor's messages are the shared fixture's.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/agent_files_msgs.json';
import runFixtures from '../../../../crates/kaava-ipc/fixtures/playbooks_msgs.json';
import { connectRuns, runsLink } from '../runs';
import '../state/composeLogic';
import { take } from '../state/runs';
import { byRole, mount } from '../testing/render';
import { world } from '../testing/status-world';
import { Overlays } from './mount';

const server = (name: string): Record<string, unknown> => fixtures.server.find((e) => e.name === name)!.json as Record<string, unknown>;
const FOLDER = 'C:\\Work\\Shop';

let sent: Array<Record<string, unknown>>;
let unmount: (() => void) | null = null;
beforeEach(async () => {
  sent = [];
  connectRuns((m) => sent.push(m), ['playbooks', 'agent_files']);
  await vi.dynamicImportSettled();
  take(JSON.stringify(runFixtures.server.find((e) => e.name === 'playbooks')!.json));
  sent = [];
});
afterEach(() => {
  unmount?.();
  unmount = null;
  connectRuns(null, []);
});

const q = <T extends Element = HTMLElement>(s: Element, sel: string): T => s.querySelector<T>(sel) ?? (() => { throw new Error(`no ${sel}`); })();
const choose = (el: Element, value: string): void => {
  (el as HTMLSelectElement).value = value;
  el.dispatchEvent(new Event('change', { bubbles: true }));
};

async function open() {
  const w = world({ Shop: [1] });
  const m = mount(<Overlays store={w.store} actions={w.actions} />);
  unmount = m.unmount;
  runsLink.team.value = { project: w.key('Shop'), folder: FOLDER, preset: 'opus' };
  const s = await vi.waitFor(() => document.querySelector<HTMLElement>('section.team') ?? Promise.reject(new Error('no sheet yet')), { timeout: 5000, interval: 5 });
  byRole(s, 'button', '+ subagent')[0].click();
  byRole(s, 'button', 'Per-agent models…')[0].click();
  const f = await vi.waitFor(() => s.querySelector<HTMLElement>('section[aria-label="Per-agent models"]') ?? Promise.reject(new Error('no flow yet')), { timeout: 5000, interval: 5 });
  return { s, f };
}

describe('the per-agent models flow', () => {
  it('is offered only when the supervisor lists agent_files', async () => {
    connectRuns((m) => sent.push(m), ['playbooks']);
    await vi.dynamicImportSettled();
    const w = world({ Shop: [1] });
    unmount = mount(<Overlays store={w.store} actions={w.actions} />).unmount;
    runsLink.team.value = { project: w.key('Shop'), folder: FOLDER, preset: 'opus' };
    const s = await vi.waitFor(() => document.querySelector<HTMLElement>('section.team') ?? Promise.reject(new Error('no sheet yet')), { timeout: 5000, interval: 5 });
    expect(byRole(s, 'button', 'Per-agent models…')).toEqual([]);
  });

  it('says what it does and which files first; opting in turns on the per-subagent pickers and writes nothing', async () => {
    const { s, f } = await open();
    expect(f.textContent).toContain(`${FOLDER}\\.claude\\agents\\kaava\\, with a .gitignore there so git leaves them out`);
    expect(f.textContent).toContain('Nothing is written until you have seen every file and approved it');
    expect(f.textContent).toContain("The lead's effort goes into the project's effortLevel instead of CLAUDE_CODE_EFFORT_LEVEL");
    expect(s.querySelector('select[aria-label="The lead: subagent 1 model"]'), 'no pickers before opting in').toBeNull();
    expect(sent, 'only the read of what is there').toEqual([{ type: 'agent_files', project: FOLDER }]);
    byRole(f, 'button', 'Use per-agent models')[0].click();
    choose(q(s, 'select[aria-label="The lead: subagent 1 model"]'), 'haiku');
    choose(q(s, 'select[aria-label="The lead: subagent 1 effort"]'), 'low');
    expect(s.textContent).toContain("High goes into the project's effortLevel when you approve the agent files.");
    expect(sent.map((m) => m.type), 'nothing written by opting in or picking').toEqual(['agent_files']);
  });

  it('previews the exact files, shows every line, and Approve sends back exactly the texts shown with the token', async () => {
    const { s } = await open();
    byRole(q(s, 'section[aria-label="Per-agent models"]'), 'button', 'Use per-agent models')[0].click();
    choose(q(s, 'select[aria-label="The lead: subagent 1 model"]'), 'haiku');
    const f = q(s, 'section[aria-label="Per-agent models"]');
    byRole(f, 'button', 'Preview files')[0].click();
    const ask = sent.at(-1)!;
    expect(ask).toMatchObject({ type: 'agent_files_preview', project: FOLDER, team: { agent_files: true, lead: { subagents: ['Subagent 1'], picks: [{ model: 'haiku' }] } } });
    expect('isolate' in ask, 'no shared working tree: no isolation').toBe(false);
    take(JSON.stringify(server('agent_files_preview')));
    const shown = q(s, 'section[aria-label="Per-agent models"]');
    expect(shown.textContent).toContain('kaava-researcher.md · new');
    expect(shown.textContent).toContain('kaava-old.md · removed');
    expect(q(shown, 'pre[aria-label="kaava-researcher.md: the change"]').textContent).toBe('+---\n+name: kaava-researcher\n+---\n');
    expect(q(shown, 'pre[aria-label="The settings change"]').textContent).toBe('+{\n');
    expect(shown.textContent).toContain('Already as shown: .gitignore');
    expect(sent.at(-1), 'a preview writes nothing').toBe(ask);
    byRole(shown, 'button', 'Approve')[0].click();
    const preview = (server('agent_files_preview').preview as { token: string; files: Array<{ file: string; text: string }> });
    expect(sent.at(-1)).toEqual({ type: 'agent_files_write', token: preview.token, files: preview.files.map((x) => ({ file: x.file, text: x.text })) });
    expect(sent.at(-1)).toEqual(client('agent_files_write'));
  });

  // The E2E run (2026-11-28): a Chief of Staff lead in its own worktree couldn't find the approved
  // files. Its team's preview names the lead, and shows the worktree's same files on the same Approve.
  it("names a Chief of Staff team's lead, shows its worktree's same files, and Approve sends those texts too", async () => {
    const w = world({ Shop: [1, 2] });
    unmount = mount(<Overlays store={w.store} actions={w.actions} />).unmount;
    const shaped = { name: 'Chief of Staff · g', lead: { label: 'Chief of Staff', subagents: ['Merger'], picks: [{ role: 'merger' as const }], tab: true }, teams: [], limits: { total: 4, parallel: 2 }, agent_files: true, leeway: 'ask' as const, cos: { folder: 'docs/cos/g' } };
    runsLink.team.value = { project: w.key('Shop'), folder: FOLDER, shaped, lead: 2 };
    const s = await vi.waitFor(() => document.querySelector<HTMLElement>('section.team') ?? Promise.reject(new Error('no sheet yet')), { timeout: 5000, interval: 5 });
    byRole(s, 'button', 'Per-agent models…')[0].click();
    const f = await vi.waitFor(() => s.querySelector<HTMLElement>('section[aria-label="Per-agent models"]') ?? Promise.reject(new Error('no flow yet')), { timeout: 5000, interval: 5 });
    byRole(f, 'button', 'Preview files')[0].click();
    expect(sent.at(-1)).toMatchObject({ type: 'agent_files_preview', project: FOLDER, lead: 2 });
    const base = server('agent_files_preview') as { type: string; preview: { token: string; files: Array<{ file: string; text: string }> } };
    const wt = `${FOLDER}\\.claude\\worktrees\\kaava-s02-cos-g\\.claude\\agents\\kaava`;
    take(JSON.stringify({ ...base, preview: { ...base.preview, mirror: { folder: wt, files: base.preview.files } } }));
    const shown = q(s, 'section[aria-label="Per-agent models"]');
    expect(shown.textContent).toContain(`And the same in the lead's own worktree, ${wt}`);
    expect(shown.textContent).toContain("kaava-researcher.md · new · the lead's worktree");
    byRole(shown, 'button', 'Approve')[0].click();
    const texts = base.preview.files.map((x) => ({ file: x.file, text: x.text }));
    expect(sent.at(-1)).toEqual({ type: 'agent_files_write', token: base.preview.token, files: texts, mirror_files: texts });
    // E2E run 4: the approved team is kept with no Save (the Spend view's budget and allowlist).
    expect(runsLink.approved.value).toMatchObject({ folder: FOLDER, spec: { name: 'Chief of Staff · g', lead: { label: 'Chief of Staff' } } });
    runsLink.approved.value = null;
  });

  it('after a write: Kaava\'s files and the settings outcome, and Undo is a preview of the last write undone', async () => {
    const { s } = await open();
    byRole(q(s, 'section[aria-label="Per-agent models"]'), 'button', 'Use per-agent models')[0].click();
    take(JSON.stringify(server('agent_files')));
    const f = q(s, 'section[aria-label="Per-agent models"]');
    expect(f.textContent).toContain("Kaava's files here now: .gitignore, kaava-researcher.md");
    expect(f.textContent).toContain('effortLevel is now high');
    byRole(f, 'button', 'Undo last change…')[0].click();
    expect(sent.at(-1)).toEqual({ type: 'agent_files_preview', project: FOLDER, undo: 4 });
    take(JSON.stringify(server('agent_files_refused')));
    expect(q(s, 'section[aria-label="Per-agent models"] [role="alert"]').textContent).toContain("is there and Kaava didn't write it");
  });

  it("Undo's preview shows the files and the lead's effortLevel line together, and Approve sends exactly the token and the texts shown", async () => {
    const { s } = await open();
    byRole(q(s, 'section[aria-label="Per-agent models"]'), 'button', 'Use per-agent models')[0].click();
    take(JSON.stringify(server('agent_files')));
    byRole(q(s, 'section[aria-label="Per-agent models"]'), 'button', 'Undo last change…')[0].click();
    expect(sent.at(-1)).toEqual(client('agent_files_undo'));
    take(JSON.stringify(server('agent_files_undo_preview')));
    const shown = q(s, 'section[aria-label="Per-agent models"]');
    expect(shown.textContent).toContain("every file back exactly as it was before Kaava's last change, and the lead's effortLevel with them,");
    expect(shown.textContent).toContain('kaava-researcher.md · removed');
    expect(shown.textContent).toContain("settings.local.json · the lead's effort, back as it was");
    expect(q(shown, 'pre[aria-label="The settings change"]').textContent).toBe('-  "effortLevel": "high"\n+  "effortLevel": "low"\n');
    const before = sent.length;
    byRole(shown, 'button', 'Approve')[0].click();
    const preview = server('agent_files_undo_preview').preview as { token: string; files: Array<{ file: string; text: string }> };
    expect(sent.slice(before), 'one message: the files token; the settings change rides on it').toEqual([{ type: 'agent_files_write', token: preview.token, files: [{ file: 'kaava-researcher.md', text: '' }] }]);
  });

  it('Stop using them offers to put the effortLevel back, as a preview of only that', async () => {
    const { s } = await open();
    byRole(q(s, 'section[aria-label="Per-agent models"]'), 'button', 'Use per-agent models')[0].click();
    take(JSON.stringify(server('agent_files')));
    byRole(q(s, 'section[aria-label="Per-agent models"]'), 'button', 'Stop using them')[0].click();
    const f = await vi.waitFor(() => (byRole(q(s, 'section[aria-label="Per-agent models"]'), 'button', 'Put effortLevel back…').length ? q(s, 'section[aria-label="Per-agent models"]') : Promise.reject(new Error('no offer yet'))), { timeout: 5000, interval: 5 });
    expect(f.textContent).toContain("The project's effortLevel still holds the lead's effort from the agent files.");
    const before = sent.length;
    byRole(f, 'button', 'Put effortLevel back…')[0].click();
    expect(sent.slice(before)).toEqual([client('agent_files_effort_back')]);
  });
});

const client = (name: string): unknown => fixtures.client.find((e) => e.name === name)!.json;
