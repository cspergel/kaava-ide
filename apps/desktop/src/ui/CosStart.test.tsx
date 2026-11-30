// @vitest-environment jsdom
// The Chief of Staff sheet and its questions panel (docs/plans/2026-11-28-chief-of-staff-teams.md,
// §2.1, §2.2, §2.3b; CS-B1, CS-B4, CS-B5, CS1): every prompt only fills the composer and nothing is
// sent until the user's Enter, except a round's Answer and Confirm, which send on the click (the
// user's decision, 2026-11-30: "Approve/Answer sends"); the folder is a setting; a new lead is exactly
// `claude --worktree kaava-s<NN>-cos-<slug>` on the click; each round is read when the lead's turn ends;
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
import { cosDrafts } from './CosStart';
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
  cosDrafts.clear();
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

  it('starts a new lead as exactly claude --worktree kaava-s<NN>-cos-<slug>, on the click; the folder is a setting', async () => {
    const { w, s, compose } = await open();
    input(q(s, 'input[aria-label="Goal"]'), GOAL);
    input(q(s, 'input[aria-label="Folder"]'), 'notes\\cos\\');
    choose(q(s, 'select[aria-label="Lead"]'), '0');
    choose(q(s, 'select[aria-label="Leeway"]'), 'plan');
    // The supervisor names it kaava-s<NN>-<the words as a slug, 30 at most> (worktree.rs): the words are cos-<slug>.
    expect(s.textContent).toContain('Starts claude --worktree kaava-s‹NN›-cos-add-offline-reading-with-r on this click');
    expect(sent).toEqual([]);
    byRole(s, 'button', 'Fill the composer')[0].click();
    expect(sent).toEqual([
      { type: 'set_cos_folder', project: 'C:\\Work\\App', folder: 'notes/cos', leeway: 'plan' },
      { type: 'spawn_isolated', cwd: 'C:\\Work\\App', name: 'cos-add-offline-reading-with-resume', cols: 120, rows: 32 },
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

  // Answer and Confirm send (the user's decision, 2026-11-30: "Approve/Answer sends"). They were
  // fill-only (CS1), and in the first greenfield run the answer sat in a composer that was not shown,
  // so nothing reached the lead. Every other prompt here still only fills (the tests above).
  it("reads each round when the lead's turn ends; Answer and Confirm send it to the lead, once, held while it works", async () => {
    const { w, s, compose } = await open();
    input(q(s, 'input[aria-label="Goal"]'), GOAL);
    byRole(s, 'button', 'Fill the composer')[0].click();
    expect(compose, 'the interview prompt is only filled').toEqual([]);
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
    const composerBefore = w.store.composer.text.value;
    const answer = byRole(s, 'button', 'Answer')[0] as HTMLButtonElement;
    answer.click();
    // Exactly the card's answer, to the lead's one tab, through Send's own `compose` with `hold`.
    expect(compose).toEqual([{ type: 'compose', id: expect.stringMatching(/^cos-/), to: [1], text: '1. yes\n2. no: start from the top', hold: true }]);
    expect(w.store.composer.text.value, 'the composer is not touched').toBe(composerBefore);
    await vi.waitFor(() => expect(answer.disabled, 'sending: a second click is refused').toBe(true));
    answer.click();
    expect(compose).toHaveLength(1);
    const id = compose[0].id as string;
    w.store.composer.receipt({ type: 'receipt', id, session_id: 1, state: 'held', reason: 'working' });
    await vi.waitFor(() => expect(q(s, 'section[aria-label="Questions"] [data-answer]').textContent).toBe('Round 2: waiting: the lead is working · sends when its turn ends'));
    w.store.composer.receipt({ type: 'receipt', id, session_id: 1, state: 'delivered' });
    await vi.waitFor(() => expect(q(s, 'section[aria-label="Questions"] [data-answer]').textContent).toBe('Round 2: sent to S01'));
    expect(answer.disabled).toBe(true);
    // A broken block: the panel says so; the tab works as usual.
    take(JSON.stringify(server('questions_reply_error')));
    expect(s.textContent).toContain("No questions block in S01's last reply (line 1: EOF while parsing an object at line 1 column 13); answer in the tab.");
    take(JSON.stringify(server('questions_reply_done')));
    expect(s.textContent).toContain('Disk cache, keyed by URL; resume by offset.');
    const confirm = byRole(s, 'button', 'Confirm')[0] as HTMLButtonElement;
    confirm.click();
    expect(compose.slice(1)).toEqual([{ type: 'compose', id: expect.stringMatching(/^cos-/), to: [1], text: confirmText('docs/cos/add-offline-reading-with-resume'), hold: true }]);
    await vi.waitFor(() => expect(confirm.disabled).toBe(true));
    confirm.click();
    expect(compose).toHaveLength(2);
    expect(sent.map((m) => m.type)).toEqual(['questions_reply']);
  });

  it("a round's Answer that can't go fails, says why, and may go again", async () => {
    const { w, s, compose } = await open();
    input(q(s, 'input[aria-label="Goal"]'), GOAL);
    byRole(s, 'button', 'Fill the composer')[0].click();
    take(JSON.stringify(server('questions_reply')));
    w.store.composer.connect(null, []);
    const answer = byRole(s, 'button', 'Answer')[0] as HTMLButtonElement;
    answer.click();
    await vi.waitFor(() => expect(q(s, 'section[aria-label="Questions"] [data-answer]').textContent).toBe("Round 2: failed: the supervisor can't take messages"));
    expect(answer.disabled, 'a failed answer may go again').toBe(false);
    w.store.composer.connect((m) => compose.push(m as never), ['compose']);
    answer.click();
    expect(compose).toEqual([{ type: 'compose', id: expect.stringMatching(/^cos-/), to: [1], text: '1. yes\n2. yes', hold: true }]);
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

  // The user's ask (2026-11-28, run 3's item 11): a small goal gets a quiet hint; its fill sends nothing.
  const planOf = (tasks: Array<{ id: string; area: string; state?: string }>): PlanMsg => {
    const p = server('plan_v2') as unknown as PlanMsg & { plan: Record<string, unknown> };
    return { ...p, plan: { ...p.plan, tasks: tasks.map((t) => ({ phase: 'S1', name: t.id, state: t.state ?? 'not_started', size: 'S', after: [], ...t })) } } as PlanMsg;
  };
  const started = async () => {
    const o = await open();
    input(q(o.s, 'input[aria-label="Goal"]'), 'offline reading');
    byRole(o.s, 'button', 'Fill the composer')[0].click();
    return o;
  };
  it('hints a /goal for a small goal: 2 tickets in one area shows it; 3, or 2 in two areas, does not', async () => {
    const { w, s } = await started();
    const hint = (): Element | null => s.querySelector('[data-small]');
    const set = async (p: PlanMsg, words: string): Promise<void> => {
      w.store.plans.byProject.value = new Map([[w.key('App'), p]]);
      await vi.waitFor(() => expect(s.textContent).toContain(words));
    };
    await set(planOf([{ id: 'T01', area: 'ui' }, { id: 'T02', area: 'ui' }]), 'Graph: 2 tickets');
    expect(hint()?.textContent).toContain('This looks small: a single tab with /goal <finish condition> may be cheaper.');
    await set(planOf([{ id: 'T01', area: 'ui' }, { id: 'T02', area: 'ui' }, { id: 'T03', area: 'ui' }]), 'Graph: 3 tickets');
    expect(hint(), '3 tickets').toBeNull();
    await set(planOf([{ id: 'T01', area: 'ui' }, { id: 'T02', area: 'api' }]), 'Graph: 2 tickets');
    expect(hint(), '2 tickets in two areas').toBeNull();
    // Dismissed for this goal; and Never for this project is kept in this browser.
    await set(planOf([{ id: 'T01', area: 'ui' }]), 'Graph: 1 tickets');
    byRole(s, 'button', 'Use Chief of Staff anyway')[0].click();
    await vi.waitFor(() => expect(hint()).toBeNull());
    expect(byRole(s, 'button', 'Shape the team')).toHaveLength(1);
  });

  it("fills a /goal prompt for a plain Claude tab and sends nothing; Never for this project is remembered", async () => {
    localStorage.removeItem('kaava.cos.smallNever');
    const { w, s, compose } = await started();
    w.store.plans.byProject.value = new Map([[w.key('App'), planOf([{ id: 'T01', area: 'ui' }, { id: 'T02', area: 'ui' }])]]);
    await vi.waitFor(() => expect(s.querySelector('[data-small]')).not.toBeNull());
    const before = sent.length;
    w.store.plans.openMission();
    byRole(s, 'button', 'Fill a /goal prompt')[0].click();
    // E2E run 4: the filled composer opened under Mission Control's sheet: both sheets close.
    expect(w.store.plans.open.value, 'Mission Control closed').toBeNull();
    expect(runsLink.cos.value, 'the Chief of Staff sheet closed').toBeNull();
    expect(w.store.composer.text.value).toBe('/goal the tests pass');
    expect(w.store.composer.caret.value, 'the finish condition selected, to edit').toEqual([6, 20]);
    expect(w.store.composer.awaitingTab.value, 'a plain Claude tab, on this click').toBe(true);
    expect(w.actions.spawn).toHaveBeenCalledWith('claude', false, 'C:\\Work\\App');
    expect(compose, 'nothing typed or sent').toEqual([]);
    expect(sent.slice(before).filter((m) => m.type !== 'questions_reply' && m.type !== 'unwatch_cos' && m.type !== 'watch_cos')).toEqual([]);
    runsLink.cos.value = { project: w.key('App'), folder: 'C:\\Work\\App' };
    const again = await vi.waitFor(() => document.querySelector<HTMLElement>('section[aria-label^="Chief of Staff"] [data-small]')?.closest<HTMLElement>('section') ?? Promise.reject(new Error('no sheet yet')), { timeout: 5000, interval: 5 });
    byRole(again, 'button', 'Never for this project')[0].click();
    await vi.waitFor(() => expect(again.querySelector('[data-small]')).toBeNull());
    expect(JSON.parse(localStorage.getItem('kaava.cos.smallNever')!)).toEqual([w.key('App')]);
    localStorage.removeItem('kaava.cos.smallNever');
  });

  // E2E run 3: "Back to the team" was disabled once every ticket was merged.
  it('keeps Back to the team once every ticket is merged: the team read-only, nothing pending', async () => {
    const { w, s } = await started();
    w.store.plans.byProject.value = new Map([[w.key('App'), server('plan_v2') as unknown as PlanMsg]]);
    await vi.waitFor(() => expect((byRole(s, 'button', 'Shape the team')[0] as HTMLButtonElement).disabled).toBe(false));
    byRole(s, 'button', 'Shape the team')[0].click();
    const shaped = runsLink.team.value!.shaped!;
    runsLink.team.value!.keep!(shaped);
    runsLink.team.value = null;
    w.store.plans.byProject.value = new Map([[w.key('App'), planOf([{ id: 'T01', area: 'ui', state: 'done' }, { id: 'T02', area: 'ui', state: 'done' }])]]);
    runsLink.cos.value = { project: w.key('App'), folder: 'C:\\Work\\App' };
    const again = await vi.waitFor(() => document.querySelector<HTMLElement>('section[aria-label^="Chief of Staff"]') ?? Promise.reject(new Error('no sheet yet')), { timeout: 5000, interval: 5 });
    const back = byRole(again, 'button', 'Back to the team')[0] as HTMLButtonElement;
    expect(back.disabled).toBe(false);
    expect(again.textContent).toContain('No open tickets: nothing pending');
    back.click();
    expect(runsLink.team.value).toMatchObject({ shaped, done: true });
    expect(runsLink.team.value!.keep, 'read-only: no edit comes back').toBeUndefined();
    const tb = await vi.waitFor(() => document.querySelector<HTMLElement>('section.team[aria-label^="Team Builder"]') ?? Promise.reject(new Error('no Team Builder yet')), { timeout: 5000, interval: 5 });
    expect(q(tb, 'ol.tb-tree').hasAttribute('inert')).toBe(true);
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

// The E2E run of 2026-11-28 (the plan's "E2E fixes"): what it found in the sheet.
describe('the Chief of Staff sheet, after the E2E run', () => {
  const sheet = () => vi.waitFor(() => document.querySelector<HTMLElement>('section[aria-label^="Chief of Staff"]') ?? Promise.reject(new Error('no sheet yet')), { timeout: 5000, interval: 5 });

  it('keeps its state when closed: it reopens at its step, and fills the interview again only after Start over (B4)', async () => {
    const { w, s } = await open();
    input(q(s, 'input[aria-label="Goal"]'), GOAL);
    byRole(s, 'button', 'Fill the composer')[0].click();
    byRole(s, 'button', 'Close Chief of Staff')[0].click();
    w.store.composer.text.value = '';
    runsLink.cos.value = { project: w.key('App'), folder: 'C:\\Work\\App' };
    let again = await sheet();
    expect(byRole(again, 'button', 'Fill the composer'), 'no second fill: the interview goes on').toEqual([]);
    expect(again.textContent).toContain("Waiting for S01's first round");
    expect(w.store.composer.text.value, 'nothing filled on reopening').toBe('');
    // Its round is read again once (a read: no block was kept in this window), never right after a fill.
    await vi.waitFor(() => expect(sent.filter((m) => m.type === 'questions_reply')).toMatchObject([{ session_id: 1 }]));
    // The team shaped and edited in Team Builder comes back as edited.
    w.store.plans.byProject.value = new Map([[w.key('App'), server('plan_v2') as unknown as PlanMsg]]);
    await vi.waitFor(() => expect((byRole(again, 'button', 'Shape the team')[0] as HTMLButtonElement).disabled).toBe(false));
    byRole(again, 'button', 'Shape the team')[0].click();
    const t = runsLink.team.value!;
    t.keep!({ ...t.shaped!, name: 'Edited team' });
    runsLink.team.value = null;
    runsLink.cos.value = { project: w.key('App'), folder: 'C:\\Work\\App' };
    again = await sheet();
    byRole(again, 'button', 'Back to the team')[0].click();
    expect(runsLink.team.value!.shaped!.name).toBe('Edited team');
    runsLink.team.value = null;
    // Start over: the start step again, the lead link let go.
    runsLink.cos.value = { project: w.key('App'), folder: 'C:\\Work\\App' };
    again = await sheet();
    byRole(again, 'button', 'Start over')[0].click();
    await vi.waitFor(() => expect(byRole(again, 'button', 'Fill the composer').length).toBe(1));
    expect(w.store.cos.leads(w.key('App'))).toEqual([]);
  });

  it('says so when a new lead ended at once (an untrusted folder), offers a plain tab and Try again, and stops addressing it (B1)', async () => {
    const { w, s, compose } = await open();
    input(q(s, 'input[aria-label="Goal"]'), GOAL);
    byRole(s, 'button', 'Fill the composer')[0].click();
    expect(w.store.composer.to.value).toEqual([1]);
    w.store.sessions.value = w.store.sessions.value.map((f) => (f.id === 1 ? { ...f, alive: false, exitCode: 1 } : f));
    const alert = await vi.waitFor(() => s.querySelector<HTMLElement>('section[aria-label="The lead ended"]') ?? Promise.reject(new Error('no message yet')));
    expect(alert.textContent).toContain('S01 ended (exit 1) before the interview. Claude needs you to trust this folder first');
    expect(alert.textContent).toContain('Kaava never accepts it for you');
    expect(w.store.composer.to.value, 'the composer is no longer addressed to the dead tab').toEqual([]);
    byRole(alert, 'button', 'Open a plain Claude tab here')[0].click();
    expect(w.actions.spawn).toHaveBeenCalledWith('claude', false, 'C:\\Work\\App');
    byRole(alert, 'button', 'Try again')[0].click();
    await vi.waitFor(() => expect(q<HTMLInputElement>(s, 'input[aria-label="Goal"]').value).toBe(GOAL));
    expect(compose, 'nothing typed').toEqual([]);
  });

  // The user's report (2026-11-30): New project's first prompt went nowhere while the new folder's
  // tab showed Claude Code's trust question.
  it('says the sent interview prompt waits on the trust question, with Show that tab, until it is sent; cancelled if Claude exits there', async () => {
    const { w, s, compose } = await open();
    input(q(s, 'input[aria-label="Goal"]'), GOAL);
    byRole(s, 'button', 'Fill the composer')[0].click();
    expect(w.store.composer.submit(), "the user's Enter").toBe(true);
    expect(compose).toHaveLength(1);
    const id = compose[0].id as string;
    expect(s.querySelector('[data-trust]'), 'no note before the supervisor says it waits').toBeNull();
    w.store.composer.receipt({ type: 'receipt', id, session_id: 1, state: 'held', reason: 'trust_folder' });
    const note = await vi.waitFor(() => s.querySelector<HTMLElement>('[data-trust]') ?? Promise.reject(new Error('no note yet')));
    expect(note.textContent).toContain('Waiting: trust this folder in the Claude tab first');
    expect(note.textContent).toContain('Kaava never answers it for you');
    byRole(note, 'button', 'Show that tab')[0].click();
    expect(w.actions.activate).toHaveBeenCalledWith(1);
    // Answered: the supervisor typed it at the prompt. The note goes; nothing more was sent.
    w.store.composer.receipt({ type: 'receipt', id, session_id: 1, state: 'sent' });
    await vi.waitFor(() => expect(s.querySelector('[data-trust]')).toBeNull());
    expect(compose).toHaveLength(1);
    // Another run: Claude exits at the question; the sheet says the prompt was cancelled.
    w.store.composer.receipt({ type: 'receipt', id, session_id: 1, state: 'cancelled', reason: 'trust_folder' });
    w.store.sessions.value = w.store.sessions.value.map((f) => (f.id === 1 ? { ...f, alive: false, exitCode: 1 } : f));
    const alert = await vi.waitFor(() => s.querySelector<HTMLElement>('section[aria-label="The lead ended"]') ?? Promise.reject(new Error('no message yet')));
    expect(alert.textContent).toContain('The interview prompt was cancelled: nothing was sent.');
    expect(compose).toHaveLength(1);
  });

  // E2E run 2 (2026-11-28): after Resume the lead link was lost, the sheet said the trust error,
  // and the picker offered only "New Claude tab".
  it("offers every Claude tab of the project and its worktrees: a resumed one, a claude typed in a shell, a working one", async () => {
    const { w, s } = await open();
    const base = w.store.sessions.peek()[0];
    const wt = 'C:\\Work\\App\\.claude\\worktrees\\kaava-s01-cos-g';
    w.store.sessions.value = [
      { ...base, id: 1, before: true }, // a Resume reused this tab
      { ...base, id: 3, chip: 3, folder: wt, project: 'c:\\work\\app\\.claude\\worktrees\\kaava-s01-cos-g' },
      { ...base, id: 4, chip: 4, program: 'shell' },
      { ...base, id: 5, chip: 5, program: 'shell' },
      { ...base, id: 6, chip: 6, folder: 'C:\\Work\\Other', project: 'c:\\work\\other' },
      { ...base, id: 7, chip: 7, folder: 'C:\\Work\\App-old', project: 'c:\\work\\app-old' },
    ];
    w.feed({ type: 'spawned', session: 4, project: w.key('App'), program: 'shell' }, { type: 'signals', session: 4, signals: { title: '✳ Claude Code', cursorHidden: false } });
    w.feed({ type: 'spawned', session: 5, project: w.key('App'), program: 'shell' }, { type: 'signals', session: 5, signals: { title: 'Windows PowerShell', cursorHidden: false } });
    w.feed({ type: 'spawned', session: 3, project: w.key('App'), program: 'claude' }, working(3));
    const opts = [...q<HTMLSelectElement>(s, 'select[aria-label="Lead"]').options].map((o) => [o.value, o.textContent]);
    expect(opts.map(([v]) => v)).toEqual(['1', '4', '3', '0']);
    expect(opts[2][1]).toMatch(/\(working\)$/);
  });

  it('says the trust error only for a lead that ended before its first round; after one, offers its Resume', async () => {
    const { w, s } = await open();
    input(q(s, 'input[aria-label="Goal"]'), GOAL);
    byRole(s, 'button', 'Fill the composer')[0].click();
    take(JSON.stringify(server('questions_reply')));
    w.store.sessions.value = w.store.sessions.value.map((f) => (f.id === 1 ? { ...f, alive: false, exitCode: 0 } : f));
    const alert = await vi.waitFor(() => s.querySelector<HTMLElement>('section[aria-label="The lead ended"]') ?? Promise.reject(new Error('no message yet')));
    expect(alert.textContent).not.toContain('trust');
    expect(alert.textContent).toContain('Resume its conversation to go on');
    byRole(alert, 'button', 'Resume the lead')[0].click();
    expect(w.actions.resume).toHaveBeenCalledWith(1, false);
    // The Resume came: the link follows it to the new tab, and the sheet is the lead's again.
    w.store.cos.resumed(1, 9, 'k-new');
    w.store.sessions.value = [...w.store.sessions.value, { ...w.store.sessions.value[0], id: 9, key: 'k-new', alive: true, exitCode: null, chip: 9 }];
    await vi.waitFor(() => expect(s.querySelector('section[aria-label="The lead ended"]')).toBeNull());
    const link = w.store.cos.leads(w.key('App')).find((l) => l.lead === 'kaava-lead');
    expect(link?.session_id).toBe(9);
    expect(link?.loaded, "the sheet's own relink keeps the Resume's mark (Team Builder's Load the team reads it)").toBeTypeOf('number');
  });

  it('shows its own steps without a Studio run, and opens below the Build Map header (B12, B11)', async () => {
    const { w, s } = await open();
    expect(s.classList.contains('cos-sheet')).toBe(true);
    // Its stylesheet (adopted with the sheet) puts it below the Build Map's header row.
    expect(readFileSync('src/ui/team.css', 'utf8')).toContain('.studio.cos-sheet { top: 136px;');
    input(q(s, 'input[aria-label="Goal"]'), GOAL);
    byRole(s, 'button', 'Fill the composer')[0].click();
    const steps = () => q(s, '[aria-label="Steps"]').textContent;
    expect(steps()).toBe('Interview … · Team approved … · Build …');
    take(JSON.stringify(server('questions_reply_done')));
    byRole(s, 'button', 'Confirm')[0].click();
    expect(steps()).toBe('Interview ✓ · Team approved … · Build …');
    runsLink.files.value = { type: 'agent_files', project: 'C:\\Work\\App', files: [], writes: [{ id: 4, files: [], at: Date.now() + 1, undoable: true }] };
    await vi.waitFor(() => expect(steps()).toBe('Interview ✓ · Team approved ✓ · Build …'));
    w.store.cos.started(w.key('App'), Date.now());
    runsLink.files.value = { ...runsLink.files.value };
    await vi.waitFor(() => expect(steps()).toMatch(/^Interview ✓ · Team approved ✓ · Build prompt filled \d{1,2}:\d\d( [AP]M)?$/));
  });

  it('keeps the lead by its session key: after a restart renumbers the tabs it is still that tab (B6)', async () => {
    const { w, s } = await open();
    w.store.sessions.value = w.store.sessions.value.map((f) => ({ ...f, key: `key-${f.id}` }));
    input(q(s, 'input[aria-label="Goal"]'), GOAL);
    byRole(s, 'button', 'Fill the composer')[0].click();
    await vi.waitFor(() => expect(w.store.cos.leads(w.key('App'))[0]).toMatchObject({ session_id: 1, key: 'key-1' }));
    // The supervisor restarted: the lead's session is id 2 now, and id 1 is another tab.
    w.store.sessions.value = w.store.sessions.value.map((f) => ({ ...f, key: f.id === 1 ? 'key-other' : 'key-1' }));
    await vi.waitFor(() => expect(s.textContent).toContain("Waiting for S02's first round"));
    expect(w.store.cos.leads(w.key('App'))[0]).toMatchObject({ session_id: 2, key: 'key-1' });
  });
});

/** CS1, by source: nothing in the Chief of Staff's chunks types or sends a message to a tab. */
describe('the Chief of Staff never types', () => {
  it.each([['ui/CosStart.tsx'], ['ui/Questions.tsx'], ['state/cosPrompts.ts'], ['state/teamShape.ts']])('%s has no send to a tab', (f: string) => {
    const src = readFileSync(`src/${f}`, 'utf8');
    for (const bad of ["'compose'", "'input'", 'send_input', 'type_checked', '.submit(', 'sendNow(', "'/model", "'/effort"]) expect(src, `${f}: ${bad}`).not.toContain(bad);
  });
});
