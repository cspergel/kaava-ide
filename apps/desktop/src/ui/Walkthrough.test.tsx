// @vitest-environment jsdom
// The two doors (ui/Walkthrough.tsx; the user's ask 2026-11-30: "2 entryways with customization
// after"): Start shows both doors first; door 2 (a project row's Run…) reaches Go with the defaults
// (Smart, architect Opus, leeway Goal) in one line and no question; Customize… changes them; Map
// it, Resume and Use this plan… each brief the lead autonomously; Go opens the lead's tab and sends
// the brief exactly once and only once the tab is ready (the trust-question wait, the supervisor's
// trust hold, Claude ending or missing); the Watch view shows the lead's tile, its subagents' tiles
// with their Spy rows, the Chief of Staff panel (Answer sends, one question at a time; Change how
// it runs… after the start), and the "Plan running" chip reopens it. Kaava answers none of Claude's
// dialogs: before Ready nothing is sent, and a brief is never sent twice.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/plan_find_msgs.json';
import { newProjectLink } from '../newProject';
import { profilesLink } from '../profiles';
import { connectRuns, runsLink } from '../runs';
import { walkLink, type CosPanelProps } from '../walkthrough';
import { CosPanel } from './WalkWatch';
import { byRole, mount } from '../testing/render';
import { waiting, working, world, type World } from '../testing/status-world';
import { Overlays } from './mount';
import { Sidebar } from './Sidebar';
import { found as foundPlans, runs as walkRuns } from './Walkthrough';

const APP = 'C:\\Work\\App';
const found = (name: string, path = APP): string => JSON.stringify({ ...(fixtures.server.find((e) => e.name === name)!.json as object), path });

let sent: Array<Record<string, unknown>>;
let runs: Array<Record<string, unknown>>;
let unmounts: Array<() => void>;
let w: World;
beforeEach(() => {
  sent = [];
  runs = [];
  unmounts = [];
  profilesLink.send = (m) => void sent.push(m);
  walkLink.on = true;
  connectRuns((m) => runs.push(m), ['playbooks', 'cos']);
  w = world({ App: [1] });
  // The brief goes as the composer's own `compose` (its `deliver`), on the one socket.
  w.store.composer.connect((m) => void sent.push(m as unknown as Record<string, unknown>), ['compose']);
  unmounts.push(mount(<Overlays store={w.store} actions={w.actions} />).unmount, mount(<Sidebar store={w.store} actions={w.actions} />).unmount);
});
afterEach(async () => {
  await vi.dynamicImportSettled();
  unmounts.forEach((u) => u());
  for (const r of walkRuns.values()) r.stop?.();
  walkRuns.clear();
  foundPlans.clear();
  walkLink.open.value = null;
  walkLink.running.value = new Set();
  walkLink.cosPanel = CosPanel;
  walkLink.on = false;
  newProjectLink.on = false;
  runsLink.questions.value = runsLink.cos.value = runsLink.team.value = null;
  profilesLink.send = null;
  connectRuns(null, []);
});

const title = (): Promise<HTMLElement> => vi.waitFor(() => document.querySelector<HTMLElement>('#wk-title') ?? Promise.reject(new Error('no sheet yet')), { timeout: 5000, interval: 5 });
const titled = async (t: string): Promise<HTMLElement> => vi.waitFor(async () => expect((await title()).textContent).toBe(t), { timeout: 5000, interval: 5 }).then(title);
const sheet = (): HTMLElement => document.querySelector<HTMLElement>('section.walk')!;
const button = (name: string | RegExp): HTMLButtonElement => byRole(sheet(), 'button', name)[0] as HTMLButtonElement;
const checked = (group: string): string => sheet().querySelector(`input[name="${group}"]:checked`)!.closest('label')!.textContent!;
const radio = (group: string, label: string): HTMLInputElement => [...sheet().querySelectorAll<HTMLInputElement>(`input[name="${group}"]`)].find((i) => i.closest('label')!.textContent!.startsWith(label))!;
const defaults = (): string => sheet().querySelector('[data-defaults]')!.textContent!;
const composes = (): Array<Record<string, unknown>> => sent.filter((m) => m.type === 'compose');

/** Door 2 from the project row: Run… on App, its plans found. */
async function toGo(): Promise<void> {
  document.querySelector<HTMLButtonElement>('#sidebar [data-run-plan], [data-run-plan]')!.click();
  await titled('Run an existing project');
  expect(walkLink.take!(found('plan_found'))).toBe(true);
}

/** The lead's tab appears in the folder (the supervisor's `spawned`), with its first signals. */
function leadAppears(id = 7): void {
  const key = w.key('App');
  w.store.sessions.value = [...w.store.sessions.peek(), { id, title: `S0${id} · Claude`, program: 'claude', folder: APP, project: key, alive: true, exitCode: null, orphan: false, saveScreen: true, chip: 2 }];
  w.feed({ type: 'spawned', session: id, project: key, program: 'claude', title: `S0${id} · Claude` });
}
const idle = (id: number) => ({ type: 'signals' as const, session: id, signals: { title: '✳ Claude Code', cursorHidden: false } });

describe('the two doors', () => {
  it('the doors screen offers New project and Existing project; New project opens its sheet', async () => {
    newProjectLink.on = true;
    walkLink.open.value = { folder: APP, view: 'doors' };
    await titled('What are we building?');
    expect([...sheet().querySelectorAll('[data-door] b')].map((b) => b.textContent)).toEqual(['New project', 'Existing project']);
    sheet().querySelector<HTMLButtonElement>('[data-door="existing"]')!.click();
    await titled('Run an existing project');
    button('Back').click();
    await titled('What are we building?');
    sheet().querySelector<HTMLButtonElement>('[data-door="new"]')!.click();
    expect(walkLink.open.value).toBeNull();
    expect(w.store.overlay.value).toEqual({ kind: 'newProject', anchor: null });
  });

  it('door 2 reaches Go at once with Smart, Opus and Goal in one line, and no question; Map it for a project without a plan', async () => {
    document.querySelector<HTMLButtonElement>('[data-run-plan]')!.click();
    expect(walkLink.open.value).toEqual({ folder: APP, view: 'existing' });
    const t = await titled('Run an existing project');
    expect(document.activeElement, 'focus on the title').toBe(t);
    expect(checked('wk-project')).toContain('App');
    expect(sent).toContainEqual({ type: 'plan_find', path: APP });
    expect(checked('wk-how')).toContain('Map it');
    expect([...sheet().querySelectorAll('input[name="wk-how"]')].map((i) => i.closest('label')!.querySelector('b')!.textContent)).toEqual(['Map it', 'Resume', 'Use this plan…']);
    expect(defaults()).toBe('Smart mode · architect Opus · leeway Goal');
    expect(sheet().querySelector('input[name="wk-team"]'), 'the options stay shut until Customize…').toBeNull();
    expect(button('Go ▶').disabled).toBe(false);
    sheet().dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(walkLink.open.value).toBeNull();
    expect(composes()).toEqual([]);
  });

  it('Customize… changes the defaults, and the brief and the leeway setting follow', async () => {
    await toGo();
    sheet().querySelector<HTMLButtonElement>('[data-customize]')!.click();
    await vi.waitFor(() => expect(sheet().querySelector('input[name="wk-team"]')).not.toBeNull());
    expect(checked('wk-team')).toContain('Smart');
    expect(checked('wk-leeway')).toContain('Goal');
    expect(sheet().querySelector<HTMLSelectElement>('select[aria-label="Architect"]')!.value).toBe('opus');
    radio('wk-leeway', 'Plan').click();
    const arch = sheet().querySelector<HTMLSelectElement>('select[aria-label="Architect"]')!;
    arch.value = 'fable';
    arch.dispatchEvent(new Event('change', { bubbles: true }));
    await vi.waitFor(() => expect(defaults()).toBe('Smart mode · architect Fable · leeway Plan'));
    radio('wk-team', 'Solo').click();
    await vi.waitFor(() => expect(sheet().querySelector('select[aria-label="Architect"]')).toBeNull());
    expect(defaults()).toBe('Solo · leeway Plan');
    radio('wk-team', 'Smart').click();
    await vi.waitFor(() => expect(defaults()).toBe('Smart mode · architect Fable · leeway Plan'));
    button('Go ▶').click();
    leadAppears(7);
    w.feed(idle(7));
    await vi.waitFor(() => expect(composes()).toHaveLength(1));
    expect(composes()[0].text).toContain('The architect runs on Fable');
    expect(composes()[0].text).toContain('Stop once, when the plan and the tickets are written, for my review');
    expect(runs).toContainEqual({ type: 'set_cos_folder', project: APP, folder: 'docs/cos', leeway: 'plan' });
  });

  it('Resume and Use this plan… brief their own first step', async () => {
    await toGo();
    radio('wk-how', 'Use this plan…').click();
    await vi.waitFor(() => expect(checked('wk-plan')).toContain('Offline reading · docs/plans/2026-11-29-offline.md'));
    radio('wk-how', 'Resume').click();
    await vi.waitFor(() => expect(sheet().querySelector('input[name="wk-plan"]')).toBeNull());
    button('Go ▶').click();
    leadAppears(7);
    w.feed(idle(7));
    await vi.waitFor(() => expect(composes()).toHaveLength(1));
    expect(composes()[0].text).toContain('First: Pick up where we left off.');
    expect(composes()[0].text).toContain("go on: don't stop for my review");
  });
});

describe('Go', () => {
  it('opens the lead’s tab, waits at Claude’s trust question, sends the autonomous brief once; the Watch view shows the lead, its subagents and the panel', async () => {
    await toGo();
    expect(composes()).toEqual([]);
    button('Go ▶').click();
    expect(w.actions.spawn).toHaveBeenCalledWith('claude', false, APP);
    await titled('Starting Claude…');
    expect(walkLink.running.value.has('c:\\work\\app')).toBe(true);

    // Claude's first-run trust question (its cursor hidden): the sheet waits and says so.
    leadAppears(7);
    w.feed(waiting(7));
    await titled('Approve this folder in Claude');
    expect(sheet().textContent).toContain('Kaava never answers it for you');
    button('Show that tab').click();
    expect(w.actions.activate).toHaveBeenCalledWith(7);
    expect(composes(), 'nothing typed at the trust question').toEqual([]);

    // Ready at its prompt: the brief, once: Map it, then on into building, no interview.
    w.feed(idle(7));
    await vi.waitFor(() => expect(composes()).toHaveLength(1));
    const m = composes()[0];
    expect([m.to, m.hold]).toEqual([[7], true]);
    expect(m.text).toContain('You are the Chief of Staff for this goal: map App into its plan, then build what is left.');
    expect(m.text).toContain('First: Map this project as it stands');
    expect(m.text).toContain('Team: Smart.');
    expect(m.text).not.toMatch(/interview me|in rounds/);
    expect(m.text).toContain('Ask one question at a time');
    expect(runs).toContainEqual({ type: 'set_cos_folder', project: APP, folder: 'docs/cos', leeway: 'goal' });
    expect(w.store.cos.leads(w.key('App'))[0]).toMatchObject({ lead: 'kaava-lead', session_id: 7 });
    w.feed(working(7));
    w.feed(idle(7));
    w.feed(waiting(7));
    w.feed(idle(7));
    expect(composes(), 'never again').toHaveLength(1);
    // A turn's end reads its question.
    expect(runs.filter((r) => r.type === 'questions_reply')[0]).toMatchObject({ session_id: 7 });

    // The Watch view: the lead's tile first, then its subagents and teammates (their Spy rows), the panel.
    await titled('Watching App');
    w.store.children.value = new Map([[7, [{ id: 'a1', name: 'T01 schema', role: 'subagent' as const, state: 'working' as const, detail: 'Editing `src/db.ts`', depth: 1 }, { id: 'b1', name: 'ui-lead', role: 'teammate' as const, word: 'Working', depth: 1 }]]]);
    await vi.waitFor(() => expect(sheet().querySelectorAll('[aria-label="Agents"] li')).toHaveLength(4));
    const tiles = [...sheet().querySelectorAll<HTMLLIElement>('[aria-label="Agents"] li')];
    expect(tiles.map((li) => [li.dataset.kind, li.querySelector('b')!.textContent])).toEqual([
      ['Lead', 'S07 · Claude'],
      ['Subagent', 'T01 schema'],
      ['Teammate', 'ui-lead'],
      ['Tab', 'S01 · Claude'],
    ]);
    expect(tiles[1].querySelector('[data-spy]')!.textContent).toBe('Subagent · Working · Editing `src/db.ts`');
    tiles[1].querySelector('button')!.click();
    expect(w.actions.activate, "a subagent opens its lead's tab").toHaveBeenLastCalledWith(7);
    expect(sheet().querySelector('[aria-label="Build Map"]')!.textContent).toContain('The Build Map fills in once the lead writes the plan.');
    // The Chief of Staff's panel: the dock's own, wired as the Watch view loads (no placeholder).
    const hook = sheet().querySelector('[data-hook="cos-panel"]')!;
    expect(hook.querySelector('aside.cdock[aria-label="Chief of Staff"]')).not.toBeNull();
    expect(hook.textContent).not.toContain('Open Chief of Staff');
    // A blocker: one question, in plain words; Answer sends the recommended answer at once.
    runsLink.questions.value = { type: 'questions_reply', session_id: 7, block: { round: 1, questions: [{ n: 1, q: 'Blocked: may the team work in the ArcMinute repo?', recommended: 'yes, branch-only' }] } };
    await vi.waitFor(() => expect(sheet().querySelector('[aria-label="The lead"]')!.textContent).toContain('Blocked: may the team work in the ArcMinute repo? (recommended: yes, branch-only)'));
    button('Answer').click();
    expect(runsLink.cos.value, 'never the sheet').toBeNull();
    expect(composes()).toHaveLength(2);
    expect(composes()[1]).toMatchObject({ to: [7], text: '1. yes', hold: true });
    await vi.waitFor(() => expect(sheet().textContent).toContain('Your answer: sending…'));
    await vi.waitFor(() => expect((byRole(hook as HTMLElement, 'button', 'Answer')[0] as HTMLButtonElement).disabled).toBe(true));
    expect(composes()).toHaveLength(2);
    // Another panel, wired instead, takes its place.
    walkLink.cosPanel = ({ folder }: CosPanelProps) => <p data-lane-b="">{`panel for ${folder}`}</p>;
    w.feed(working(7));
    await vi.waitFor(() => expect(sheet().querySelector('[data-hook="cos-panel"] [data-lane-b]')!.textContent).toBe(`panel for ${APP}`));
  });

  it('Change how it runs… after the start: the leeway setting changes and the lead’s composer is filled (its next turn)', async () => {
    await toGo();
    button('Go ▶').click();
    leadAppears(7);
    w.feed(idle(7));
    await vi.waitFor(() => expect(composes()).toHaveLength(1));
    await titled('Watching App');
    const hook = await vi.waitFor(() => sheet().querySelector<HTMLElement>('[data-hook="cos-panel"] aside.cdock') ?? Promise.reject(new Error('no panel')));
    hook.querySelector<HTMLButtonElement>('[data-change-run]')!.click();
    const change = await vi.waitFor(() => hook.querySelector<HTMLElement>('[aria-label="Change how it runs"]') ?? Promise.reject(new Error('no change form')));
    [...change.querySelectorAll<HTMLInputElement>('input[name="wk-leeway"]')].find((i) => i.closest('label')!.textContent!.startsWith('Plan'))!.click();
    await vi.waitFor(() => expect(change.querySelector('[data-defaults]')!.textContent).toContain('leeway Plan'));
    runs = [];
    byRole(change, 'button', 'Apply')[0].click();
    expect(runs).toContainEqual({ type: 'set_cos_folder', project: APP, folder: 'docs/cos', leeway: 'plan' });
    expect(w.store.composer.text.value).toContain('Change of how you run, from your next turn: leeway is now Plan');
    expect(composes(), 'filled, not sent').toHaveLength(1);
  });

  it('says when Claude ended before it was ready (Retry starts it again), when it isn’t installed, and when the supervisor reconnects', async () => {
    await toGo();
    button('Go ▶').click();
    w.store.connection.value = 'Disconnected from the supervisor; reconnecting… Typing is not sent until it is back.';
    await vi.waitFor(() => expect(sheet().textContent).toContain("Reconnecting to Kaava's supervisor"));
    w.store.connection.value = 'Error: Claude Code CLI not found on PATH (set KAAVA_CLAUDE_PATH to claude.exe)';
    await titled("Claude isn't installed here");
    expect(sheet().textContent).toContain('KAAVA_CLAUDE_PATH');
    button('Retry').click();
    expect(w.actions.spawn).toHaveBeenCalledTimes(2);
    leadAppears(8);
    w.store.sessions.value = w.store.sessions.peek().map((f) => (f.id === 8 ? { ...f, alive: false, exitCode: 1 } : f));
    await titled('Claude stopped');
    expect(sheet().textContent).toContain('(exit 1)');
    expect(composes()).toEqual([]);
    button('Retry').click();
    expect(w.actions.spawn).toHaveBeenCalledTimes(3);
    await titled('Starting Claude…');
  });
});

describe('the trust hold', () => {
  // The trust-prompt hold (compose.rs `trust_folder`): Claude at its prompt, but its trust dialog
  // still on the screen. The supervisor holds the brief; the sheet says so as the composer does,
  // with Show that tab; it is typed by the supervisor once, never sent again by Kaava.
  it('says Approve this folder in Claude while the supervisor holds the brief at the trust dialog, with Show that tab; typed by the supervisor once, never sent again', async () => {
    await toGo();
    button('Go ▶').click();
    leadAppears(7);
    w.feed(idle(7));
    await vi.waitFor(() => expect(composes()).toHaveLength(1));
    const id = composes()[0].id as string;
    w.store.composer.receipt({ type: 'receipt', id, session_id: 7, state: 'held', reason: 'trust_folder' });
    await titled('Approve this folder in Claude');
    expect(sheet().textContent).toContain('Waiting: trust this folder in the Claude tab first');
    expect(sheet().textContent).toContain('Kaava never answers it for you');
    button('Show that tab').click();
    expect(w.actions.activate).toHaveBeenCalledWith(7);
    // The composer's receipt row says the same (its note, its Show that tab).
    expect(w.store.composer.sent.value?.receipts.get(7)).toEqual({ state: 'held', reason: 'trust_folder' });
    // Answered in the tab: the supervisor types it. Nothing more is sent, whatever the tab does.
    w.store.composer.receipt({ type: 'receipt', id, session_id: 7, state: 'sent' });
    await titled('Watching App');
    w.feed(working(7));
    w.feed(idle(7));
    expect(composes(), 'never again').toHaveLength(1);
  });

  it('Go again cancels a brief still held at the trust dialog; cancelled there (Claude exited), it says so and Retry starts afresh', async () => {
    await toGo();
    button('Go ▶').click();
    leadAppears(7);
    w.feed(idle(7));
    await vi.waitFor(() => expect(composes()).toHaveLength(1));
    const id = composes()[0].id as string;
    w.store.composer.receipt({ type: 'receipt', id, session_id: 7, state: 'held', reason: 'trust_folder' });
    await titled('Approve this folder in Claude');
    // Go again on the folder: the held brief is cancelled before the new lead gets its own.
    walkLink.open.value = { folder: APP, view: 'existing' };
    await titled('Run an existing project');
    button('Go ▶').click();
    expect(sent.filter((m) => m.type === 'cancel_held')).toEqual([{ type: 'cancel_held', id, session_id: 7 }]);
    // Claude exits at the trust question: the brief was cancelled, nothing sent; Retry.
    leadAppears(8);
    w.feed(idle(8));
    await vi.waitFor(() => expect(composes()).toHaveLength(2));
    const id2 = composes()[1].id as string;
    expect(composes()[1].to).toEqual([8]);
    w.store.composer.receipt({ type: 'receipt', id: id2, session_id: 8, state: 'held', reason: 'trust_folder' });
    w.store.composer.receipt({ type: 'receipt', id: id2, session_id: 8, state: 'cancelled', reason: 'trust_folder' });
    await titled('Claude stopped');
    expect(sheet().textContent).toContain('your brief was cancelled: nothing was sent');
    button('Retry').click();
    expect(w.actions.spawn).toHaveBeenCalledTimes(3);
    expect(sent.filter((m) => m.type === 'cancel_held'), 'a cancelled brief needs no cancel').toHaveLength(1);
    expect(composes()).toHaveLength(2);
  });
});

describe('the "Plan running" chip', () => {
  it('replaces Run… on the project row once a plan runs, and reopens the sheet where it is', async () => {
    await toGo();
    button('Go ▶').click();
    await titled('Starting Claude…');
    button('Close').click();
    expect(walkLink.open.value).toBeNull();
    const chip = await vi.waitFor(() => document.querySelector<HTMLButtonElement>('[data-plan-running]') ?? Promise.reject(new Error('no chip')));
    expect(document.querySelector('#sidebar [data-run-plan]')).toBeNull();
    expect(chip.getAttribute('aria-label')).toBe('App: plan running, show it');
    chip.click();
    await titled('Starting Claude…');
  });
});
