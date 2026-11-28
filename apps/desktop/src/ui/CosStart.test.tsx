// @vitest-environment jsdom
// The Chief of Staff sheet and its questions panel (docs/plans/2026-11-28-chief-of-staff-teams.md,
// §2.1, §2.2, §2.3b; CS-B1, CS-B4, CS-B5, CS1): every prompt only fills the composer and nothing is
// sent until the user's Enter; the folder is a setting; a new lead is exactly
// `claude --worktree kaava-cos-<slug>` on the click; each round is read when the lead's turn ends;
// Shape the team opens Team Builder with the team shaped from the plan. The supervisor's messages
// are the contract's fixture.
import { readFileSync } from 'node:fs';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/cos_msgs.json';
import runFixtures from '../../../../crates/kaava-ipc/fixtures/playbooks_msgs.json';
import { connectRuns, runsLink } from '../runs';
import type { PlanMsg } from '../plan';
import '../state/composeLogic';
import { confirmText, interviewPrompt } from '../state/cosPrompts';
import { take } from '../state/runs';
import { byRole, mount } from '../testing/render';
import { working, world } from '../testing/status-world';
import { Overlays } from './mount';

const server = (name: string): Record<string, unknown> => fixtures.server.find((e) => e.name === name)!.json as Record<string, unknown>;
const idle = (session: number) => ({ type: 'signals' as const, session, signals: { title: '✳ Claude Code', cursorHidden: false } });
const GOAL = 'Add offline reading with resume';

let sent: Array<Record<string, unknown>>;
let unmount: (() => void) | null = null;
beforeEach(async () => {
  sent = [];
  connectRuns((m) => sent.push(m), ['playbooks', 'agent_files', 'cos']);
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
const input = (el: Element, value: string): void => {
  (el as HTMLInputElement).value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
};
const choose = (el: Element, value: string): void => {
  (el as HTMLSelectElement).value = value;
  el.dispatchEvent(new Event('change', { bubbles: true }));
};

async function open() {
  const w = world({ App: [1, 2] });
  const compose: Array<Record<string, unknown>> = [];
  w.store.composer.connect((m) => compose.push(m as never), ['compose']);
  unmount = mount(<Overlays store={w.store} actions={w.actions} />).unmount;
  runsLink.cos.value = { project: w.key('App'), folder: 'C:\\Work\\App' };
  const s = await vi.waitFor(() => document.querySelector<HTMLElement>('section[aria-label^="Chief of Staff"]') ?? Promise.reject(new Error('no sheet yet')), { timeout: 5000, interval: 5 });
  sent = sent.filter((m) => m.type !== 'plan_survey');
  return { w, s, compose };
}

describe('the Chief of Staff sheet', () => {
  it('fills the composer with the interview prompt for the lead, and sends nothing (CS1)', async () => {
    const { w, s, compose } = await open();
    const fill = byRole(s, 'button', 'Fill the composer')[0] as HTMLButtonElement;
    expect(fill.disabled, 'no goal yet').toBe(true);
    input(q(s, 'input[aria-label="Goal"]'), GOAL);
    expect(s.textContent).toContain('docs/cos/add-offline-reading-with-resume/');
    fill.click();
    expect([w.store.composer.text.value, w.store.composer.to.value, w.store.composer.open.value]).toEqual([interviewPrompt(GOAL), [1], true]);
    expect(compose, 'nothing typed').toEqual([]);
    expect(sent, 'the default folder and level: no setting written').toEqual([]);
  });

  it('starts a new lead as exactly claude --worktree kaava-cos-<slug>, on the click; the folder is a setting', async () => {
    const { w, s, compose } = await open();
    input(q(s, 'input[aria-label="Goal"]'), GOAL);
    input(q(s, 'input[aria-label="Folder"]'), 'notes\\cos\\');
    choose(q(s, 'select[aria-label="Lead"]'), '0');
    choose(q(s, 'select[aria-label="Leeway"]'), 'plan');
    expect(s.textContent).toContain('Starts claude --worktree kaava-cos-add-offline-reading-with-resume on this click');
    expect(sent).toEqual([]);
    byRole(s, 'button', 'Fill the composer')[0].click();
    expect(sent).toEqual([
      { type: 'set_cos_folder', project: 'C:\\Work\\App', folder: 'notes/cos', leeway: 'plan' },
      { type: 'spawn_isolated', cwd: 'C:\\Work\\App', name: 'kaava-cos-add-offline-reading-with-resume', cols: 120, rows: 32 },
    ]);
    expect([w.store.composer.text.value, w.store.composer.awaitingTab.value]).toEqual([interviewPrompt(GOAL, [], 'notes/cos'), true]);
    expect(w.store.composer.text.value).toContain('Read notes/cos/log/index.md first');
    expect(compose).toEqual([]);
  });

  it("starts from the project's saved folder and level (a first run at Ask), and tells the Build Map the lead's tab", async () => {
    const { w, s } = await open();
    const cosSent: Array<Record<string, unknown>> = [];
    w.store.cos.connect((m) => cosSent.push(m), ['cos']);
    expect(cosSent, 'the sheet watches the folder while open').toEqual([{ type: 'watch_cos', project: 'C:\\Work\\App' }]);
    const cos = server('cos') as { cos: Record<string, unknown> };
    // Its first run: a level saved, but no goal in the folder yet, so Ask; the folder as saved.
    w.store.cos.take({ type: 'cos', cos: { ...cos.cos, folder: 'notes/cos', goals: [] } } as never);
    await vi.waitFor(() => expect(q<HTMLInputElement>(s, 'input[aria-label="Folder"]').value).toBe('notes/cos'));
    expect(q<HTMLSelectElement>(s, 'select[aria-label="Leeway"]').value).toBe('ask');
    // A later run: the saved level (Plan, then go) and heartbeat.
    w.store.cos.take({ type: 'cos', cos: { ...cos.cos, folder: 'notes/cos' } } as never);
    await vi.waitFor(() => expect(q<HTMLSelectElement>(s, 'select[aria-label="Leeway"]').value).toBe('plan'));
    input(q(s, 'input[aria-label="Goal"]'), 'offline reading');
    byRole(s, 'button', 'Fill the composer')[0].click();
    expect(sent.filter((m) => m.type === 'set_cos_folder'), 'as saved: nothing to set').toEqual([]);
    expect(w.store.cos.leads(w.key('App'))).toMatchObject([{ lead: 'kaava-lead', session_id: 1 }]);
    // The watch again with the lead's tab (without the client-only time).
    await vi.waitFor(() => expect(cosSent.at(-1)).toEqual({ type: 'watch_cos', project: 'C:\\Work\\App', leads: [{ lead: 'kaava-lead', session_id: 1 }] }));
    w.store.plans.byProject.value = new Map([[w.key('App'), server('plan_v2') as unknown as PlanMsg]]);
    await vi.waitFor(() => expect((byRole(s, 'button', 'Shape the team')[0] as HTMLButtonElement).disabled).toBe(false));
    byRole(s, 'button', 'Shape the team')[0].click();
    expect(runsLink.team.value!.shaped).toMatchObject({ leeway: 'plan' });
    w.store.cos.connect(null, []);
  });

  it("reads each round when the lead's turn ends; Answer and Confirm only fill the composer", async () => {
    const { w, s, compose } = await open();
    input(q(s, 'input[aria-label="Goal"]'), GOAL);
    byRole(s, 'button', 'Fill the composer')[0].click();
    expect(s.textContent).toContain("Waiting for S01's first round");
    w.feed(working(1));
    expect(sent).toEqual([]);
    w.feed(idle(1));
    expect(sent).toMatchObject([{ type: 'questions_reply', session_id: 1 }]);
    // Another tab's round is not this lead's.
    take(JSON.stringify({ ...server('questions_reply'), session_id: 2 }));
    expect(s.textContent).not.toContain('Keep the cache on disk?');
    take(JSON.stringify(server('questions_reply')));
    expect(s.textContent).toContain('1. Keep the cache on disk?');
    expect(s.textContent).toContain("Recommended: Yes, under the app's data folder. (It must survive a restart.)");
    const yes = s.querySelectorAll<HTMLInputElement>('section[aria-label="Questions"] input[type="checkbox"]');
    expect([...yes].map((b) => b.checked), 'Yes is on by default').toEqual([true, true]);
    yes[1].click();
    input(q(s, 'input[aria-label="Answer 2"]'), 'start from the top');
    byRole(s, 'button', 'Answer')[0].click();
    expect([w.store.composer.text.value, w.store.composer.to.value]).toEqual(['1. yes\n2. no: start from the top', [1]]);
    // A broken block: the panel says so; the tab works as usual.
    take(JSON.stringify(server('questions_reply_error')));
    expect(s.textContent).toContain("No questions block in S01's last reply (line 1: EOF while parsing an object at line 1 column 13); answer in the tab.");
    take(JSON.stringify(server('questions_reply_done')));
    expect(s.textContent).toContain('Disk cache, keyed by URL; resume by offset.');
    byRole(s, 'button', 'Confirm')[0].click();
    expect(w.store.composer.text.value).toBe(confirmText('docs/cos/add-offline-reading-with-resume'));
    expect(compose, 'nothing typed, ever').toEqual([]);
    expect(sent.map((m) => m.type)).toEqual(['questions_reply']);
  });

  it('shapes the team from the plan into Team Builder, once the tickets are there', async () => {
    const { w, s } = await open();
    input(q(s, 'input[aria-label="Goal"]'), 'offline reading');
    byRole(s, 'button', 'Fill the composer')[0].click();
    const shape = byRole(s, 'button', 'Shape the team')[0] as HTMLButtonElement;
    expect(shape.disabled, 'no plan yet').toBe(true);
    w.store.plans.byProject.value = new Map([[w.key('App'), server('plan_v2') as unknown as PlanMsg]]);
    await vi.waitFor(() => expect(s.textContent).toContain('Graph: 5 tickets, widest ready frontier 2; a cycle: T05, T06; split first: T04'));
    byRole(s, 'button', 'Shape the team')[0].click();
    expect(runsLink.cos.value).toBeNull();
    const t = runsLink.team.value!;
    expect(t.lead).toBe(1);
    expect(t.shaped).toMatchObject({ name: 'Chief of Staff · offline-reading', agent_files: true, leeway: 'ask', cos: { folder: 'docs/cos/offline-reading' } });
    const tb = await vi.waitFor(() => document.querySelector<HTMLElement>('section.team[aria-label^="Team Builder"]') ?? Promise.reject(new Error('no Team Builder yet')), { timeout: 5000, interval: 5 });
    expect(tb.textContent).toContain('implementer · own worktree');
    expect(q<HTMLSelectElement>(tb, 'select[aria-label="The architect: model and effort"]').value).toBe('opus:high');
    expect([...q<HTMLSelectElement>(tb, 'select[aria-label="The architect: model and effort"]').options].map((o) => o.textContent), 'nothing below Opus at high').toEqual(['Opus · high', 'Opus · xhigh', 'Opus · max', 'Fable']);
  });

  it("sets the architect and the leeway in Team Builder through the agent-files preview, and fills the build prompt only", async () => {
    const { w, compose } = await open();
    runsLink.cos.value = null;
    const shaped = { name: 'Chief of Staff · g', lead: { label: 'Chief of Staff', subagents: ['Architect', 'Merger'], picks: [{ role: 'architect' as const }, { role: 'merger' as const }], tab: true }, teams: [], limits: { total: 4, parallel: 2 }, agent_files: true, leeway: 'ask' as const, architect: { model: 'opus' as const, effort: 'high' as const }, cos: { folder: 'docs/cos/g', integration: 'worktree-kaava-cos-g' } };
    runsLink.team.value = { project: w.key('App'), folder: 'C:\\Work\\App', shaped, lead: 2 };
    const tb = await vi.waitFor(() => document.querySelector<HTMLElement>('section.team[aria-label^="Team Builder"]') ?? Promise.reject(new Error('no Team Builder yet')), { timeout: 5000, interval: 5 });
    sent = [];
    choose(q(tb, 'select[aria-label="The architect: model and effort"]'), 'fable');
    expect(tb.querySelector('select[aria-label="Leeway"]')).not.toBeNull();
    expect(tb.textContent).toContain('Waits for your Acknowledge: replan, scope, reroute, budget, outside, phase');
    expect(tb.textContent, 'no /goal at Ask').not.toContain('Keep working until done');
    choose(q(tb, 'select[aria-label="Leeway"]'), 'plan');
    expect(sent, "the project's default level, a Kaava setting").toEqual([{ type: 'set_cos_folder', project: 'C:\\Work\\App', folder: 'docs/cos', leeway: 'plan' }]);
    expect(tb.textContent).toContain('Waits for your Acknowledge: scope, budget, outside');
    const loop = q<HTMLInputElement>(tb, 'label[title^="The build prompt starts with /goal"] input');
    expect(loop.checked, '/goal is off by default').toBe(false);
    // The briefs change only through the agent-files preview (its Approve, with Undo).
    byRole(tb, 'button', 'Per-agent models…')[0].click();
    const f = await vi.waitFor(() => tb.querySelector<HTMLElement>('section[aria-label="Per-agent models"]') ?? Promise.reject(new Error('no flow yet')), { timeout: 5000, interval: 5 });
    sent = [];
    byRole(f, 'button', 'Preview files')[0].click();
    expect(sent).toMatchObject([{ type: 'agent_files_preview', project: 'C:\\Work\\App', team: { architect: { model: 'fable' }, leeway: 'plan', cos: { folder: 'docs/cos/g' } } }]);
    sent = [];
    loop.click();
    byRole(tb, 'button', 'Fill the build prompt')[0].click();
    expect(w.store.composer.to.value).toEqual([2]);
    expect(w.store.composer.text.value.startsWith('/goal every ticket of phase 1 in docs/BUILD-PLAN.md is done')).toBe(true);
    expect(w.store.composer.text.value).toContain('Leeway is Plan, then go');
    expect(compose, 'nothing typed').toEqual([]);
    expect(sent).toEqual([]);
  });
});

/** CS1, by source: nothing in the Chief of Staff's chunks types or sends a message to a tab. */
describe('the Chief of Staff never types', () => {
  it.each([['ui/CosStart.tsx'], ['ui/Questions.tsx'], ['state/cosPrompts.ts'], ['state/teamShape.ts']])('%s has no send to a tab', (f: string) => {
    const src = readFileSync(`src/${f}`, 'utf8');
    for (const bad of ["'compose'", "'input'", 'send_input', 'type_checked', '.submit(', 'sendNow(', "'/model", "'/effort"]) expect(src, `${f}: ${bad}`).not.toContain(bad);
  });
});
