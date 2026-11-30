// @vitest-environment jsdom
// Run plan… (the walkthrough, ui/Walkthrough.tsx): the four steps' defaults and navigation, plan
// discovery (the contract's plan_found, and none found), Start opening the lead's tab and sending
// the brief exactly once and only once the tab is ready, the trust-question wait, Claude ending or
// missing, the supervisor's trust hold (`trust_folder`) on the brief, the Watch view (agents, the
// Chief of Staff panel: the dock's; Answer sends, "Approve/Answer sends", 2026-11-30; the phone
// line), and the "Plan running" chip that reopens it. Kaava answers none of Claude's dialogs:
// before Ready, nothing is sent, and a brief is never sent twice.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/plan_find_msgs.json';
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
  runsLink.questions.value = runsLink.cos.value = runsLink.team.value = null;
  profilesLink.send = null;
  connectRuns(null, []);
});

const title = (): Promise<HTMLElement> => vi.waitFor(() => document.querySelector<HTMLElement>('#wk-title') ?? Promise.reject(new Error('no walkthrough yet')), { timeout: 5000, interval: 5 });
const titled = async (t: string): Promise<HTMLElement> => vi.waitFor(async () => expect((await title()).textContent).toBe(t), { timeout: 5000, interval: 5 }).then(title);
const sheet = (): HTMLElement => document.querySelector<HTMLElement>('section.walk')!;
const button = (name: string | RegExp): HTMLButtonElement => byRole(sheet(), 'button', name)[0] as HTMLButtonElement;
const checked = (): string => sheet().querySelector('input[type="radio"]:checked')!.closest('label')!.textContent!;
const composes = (): Array<Record<string, unknown>> => sent.filter((m) => m.type === 'compose');

/** Run plan… from the project row, through the four steps with their defaults, to Start ▶. */
async function toStart(): Promise<void> {
  document.querySelector<HTMLButtonElement>('#sidebar [data-run-plan], [data-run-plan]')!.click();
  await titled('Which project?');
  button('Next').click();
  await titled('Which plan?');
  expect(walkLink.take!(found('plan_found'))).toBe(true);
  await vi.waitFor(() => expect(button('Next').disabled).toBe(false));
  button('Next').click();
  await titled('Who does the work?');
  button('Next').click();
  await titled('How much should it ask you?');
}

/** The lead's tab appears in the folder (the supervisor's `spawned`), with its first signals. */
function leadAppears(id = 7): void {
  const key = w.key('App');
  w.store.sessions.value = [...w.store.sessions.peek(), { id, title: `S0${id} · Claude`, program: 'claude', folder: APP, project: key, alive: true, exitCode: null, orphan: false, saveScreen: true, chip: 2 }];
  w.feed({ type: 'spawned', session: id, project: key, program: 'claude', title: `S0${id} · Claude` });
}
const idle = (id: number) => ({ type: 'signals' as const, session: id, signals: { title: '✳ Claude Code', cursorHidden: false } });

describe('the four steps', () => {
  it('start at the current project, then the newest plan, the suggested team with Opus, and Goal; Back and Next move, focus goes to each title', async () => {
    document.querySelector<HTMLButtonElement>('[data-run-plan]')!.click();
    expect(walkLink.open.value).toEqual({ folder: APP, step: 0 });
    const t = await titled('Which project?');
    expect(document.activeElement, 'focus on the step title').toBe(t);
    expect(sheet().textContent).toContain('Step 1 of 4');
    expect(sheet().getAttribute('aria-labelledby')).toBe('wk-title');
    expect(checked()).toContain('App');
    button('Next').click();
    await titled('Which plan?');
    expect(sent).toContainEqual({ type: 'plan_find', path: APP });
    expect(sheet().textContent).toContain('Looking for plans');
    expect(button('Next').disabled, 'no plan chosen yet').toBe(true);
    walkLink.take!(found('plan_found'));
    await vi.waitFor(() => expect(checked()).toContain('Offline reading · docs/plans/2026-11-29-offline.md'));
    expect(sheet().textContent).toContain('Readers keep articles for the train.');
    button('Next').click();
    await titled('Who does the work?');
    expect(sheet().textContent).toContain('Step 3 of 4');
    expect(checked()).toContain('Recommended for this project: 3 leads (backend, UI, tests) + architect · Recommended');
    expect(sheet().querySelector<HTMLSelectElement>('select[aria-label="Architect"]')!.value).toBe('opus');
    expect([...sheet().querySelectorAll('.wk-opt b')].map((b) => b.textContent!.split(':')[0].replace(' · Recommended', ''))).toEqual(['Recommended for this project', 'Smart', 'Pick it myself', 'Solo']);
    button('Back').click();
    await titled('Which plan?');
    button('Next').click();
    await titled('Who does the work?');
    button('Next').click();
    await titled('How much should it ask you?');
    expect(checked()).toContain('Goal');
    expect(checked()).toContain('stops only for real blockers');
    expect(sheet().querySelector('[aria-label="Summary"]')!.textContent).toContain('Project: App');
    expect(sheet().querySelector('[aria-label="Summary"]')!.textContent).toContain('Asks: Goal');
    expect(button('Start ▶')).toBeTruthy();
    // Solo hides the architect.
    button('Back').click();
    await titled('Who does the work?');
    sheet().querySelectorAll<HTMLInputElement>('input[name="wk-team"]')[3].click();
    await vi.waitFor(() => expect(sheet().querySelector('select[aria-label="Architect"]')).toBeNull());
    sheet().dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(walkLink.open.value).toBeNull();
    expect(composes()).toEqual([]);
  });

  it('none found: says so, and offers pick a file or type the goal (never a dead end)', async () => {
    document.querySelector<HTMLButtonElement>('[data-run-plan]')!.click();
    await titled('Which project?');
    button('Next').click();
    await titled('Which plan?');
    walkLink.take!(found('plan_found_none'));
    await vi.waitFor(() => expect(sheet().textContent).toContain('No plan files found in App'));
    expect(checked()).toContain('Type the goal');
    expect(checked() + sheet().textContent).toContain('Pick a file…');
    expect(button('Next').disabled).toBe(true);
    const goal = sheet().querySelector<HTMLTextAreaElement>('textarea[aria-label="Goal"]')!;
    goal.value = 'add offline reading';
    goal.dispatchEvent(new Event('input', { bubbles: true }));
    await vi.waitFor(() => expect(button('Next').disabled).toBe(false));
    button('Next').click();
    await titled('Who does the work?');
    expect(checked(), 'a typed goal in an unknown folder: Solo').toContain('Solo: one Claude');
  });
});

describe('Start', () => {
  it('opens the lead’s tab, waits at Claude’s trust question, and sends the brief exactly once, only once it is ready', async () => {
    await toStart();
    expect(composes()).toEqual([]);
    button('Start ▶').click();
    expect(w.actions.spawn).toHaveBeenCalledWith('claude', false, APP);
    await titled('Starting Claude…');
    expect(walkLink.running.value.has('c:\\work\\app')).toBe(true);

    // Claude's first-run trust question (its cursor hidden): the walkthrough waits and says so.
    leadAppears(7);
    w.feed(waiting(7));
    await titled('Approve this folder in Claude');
    expect(sheet().textContent).toContain('Kaava never answers it for you');
    button('Show that tab').click();
    expect(w.actions.activate).toHaveBeenCalledWith(7);
    expect(composes(), 'nothing typed at the trust question').toEqual([]);

    // Ready at its prompt: the brief, once.
    w.feed(idle(7));
    await vi.waitFor(() => expect(composes()).toHaveLength(1));
    const m = composes()[0];
    expect([m.to, m.hold]).toEqual([[7], true]);
    expect(m.text).toContain('You are the Chief of Staff for this goal: build App as docs/plans/2026-11-29-offline.md describes.');
    expect(m.text).toContain('Team: Kaava suggests 3 leads (backend, UI, tests) + architect');
    expect(m.text).toContain('How much to ask me: Goal-level.');
    expect(runs).toContainEqual({ type: 'set_cos_folder', project: APP, folder: 'docs/cos', leeway: 'goal' });
    expect(w.store.cos.leads(w.key('App'))[0]).toMatchObject({ lead: 'kaava-lead', session_id: 7 });
    w.feed(working(7));
    w.feed(idle(7));
    w.feed(waiting(7));
    w.feed(idle(7));
    expect(composes(), 'never again').toHaveLength(1);
    // A turn's end reads its questions.
    expect(runs.filter((r) => r.type === 'questions_reply')[0]).toMatchObject({ session_id: 7 });

    // The Watch view: the agents, the lead's line, the panel hook, the phone line.
    await titled('Watching App');
    await vi.waitFor(() => expect(sheet().querySelector('[aria-label="Agents"]')).not.toBeNull());
    const tiles = [...sheet().querySelectorAll<HTMLButtonElement>('[aria-label="Agents"] button')];
    expect(tiles.map((b) => b.getAttribute('aria-label'))).toEqual(['Open S01 · Claude', 'Open S07 · Claude']);
    tiles[0].click();
    expect(w.actions.activate).toHaveBeenLastCalledWith(1);
    expect(sheet().textContent).toContain('Your phone shows this too. Pair it in Phone if you haven');
    // The Chief of Staff's panel: the dock's own, wired as the Watch view loads (no placeholder).
    const hook = sheet().querySelector('[data-hook="cos-panel"]')!;
    expect(hook.querySelector('aside.cdock[aria-label="Chief of Staff"]')).not.toBeNull();
    expect(hook.textContent).not.toContain('Open Chief of Staff');
    // A question for you: Answer sends the recommended answers to the lead at once (held while it
    // works), never the sheet; the panel shows the same round under the same key.
    runsLink.questions.value = { type: 'questions_reply', session_id: 7, block: { round: 1, questions: [{ n: 1, q: 'Postgres?', recommended: 'yes' }] } };
    await vi.waitFor(() => expect(sheet().textContent).toContain('The lead asked 1 question: they need you.'));
    await vi.waitFor(() => expect(hook.querySelector('.cdock-qs .st-text')?.textContent).toBe('1. Postgres?'));
    button('Answer').click();
    expect(runsLink.cos.value, 'never the sheet').toBeNull();
    expect(composes()).toHaveLength(2);
    expect(composes()[1]).toMatchObject({ to: [7], text: '1. yes', hold: true });
    await vi.waitFor(() => expect(sheet().textContent).toContain('Your answers: sending…'));
    // Answered once, anywhere: the panel's own Answer for the round is off.
    await vi.waitFor(() => expect((byRole(hook as HTMLElement, 'button', 'Answer')[0] as HTMLButtonElement).disabled).toBe(true));
    expect(composes()).toHaveLength(2);
    // Another panel, wired instead, takes its place.
    walkLink.cosPanel = ({ folder }: CosPanelProps) => <p data-lane-b="">{`panel for ${folder}`}</p>;
    w.feed(working(7));
    await vi.waitFor(() => expect(sheet().querySelector('[data-hook="cos-panel"] [data-lane-b]')!.textContent).toBe(`panel for ${APP}`));
  });

  it('says when Claude ended before it was ready (Retry starts it again), when it isn’t installed, and when the supervisor reconnects', async () => {
    await toStart();
    button('Start ▶').click();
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
  // still on the screen. The supervisor holds the brief; the walkthrough says so as the composer
  // does, with Show that tab; it is typed by the supervisor once, never sent again by Kaava.
  it('says Approve this folder in Claude while the supervisor holds the brief at the trust dialog, with Show that tab; typed by the supervisor once, never sent again', async () => {
    await toStart();
    button('Start ▶').click();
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

  it('Start again cancels a brief still held at the trust dialog; cancelled there (Claude exited), it says so and Retry starts afresh', async () => {
    await toStart();
    button('Start ▶').click();
    leadAppears(7);
    w.feed(idle(7));
    await vi.waitFor(() => expect(composes()).toHaveLength(1));
    const id = composes()[0].id as string;
    w.store.composer.receipt({ type: 'receipt', id, session_id: 7, state: 'held', reason: 'trust_folder' });
    await titled('Approve this folder in Claude');
    // Start again on the folder: the held brief is cancelled before the new lead gets its own.
    walkLink.open.value = { folder: APP, step: 3 };
    await titled('How much should it ask you?');
    button('Start ▶').click();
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
  it('replaces Run plan… on the project row once a plan runs, and reopens the walkthrough where it is', async () => {
    await toStart();
    button('Start ▶').click();
    await titled('Starting Claude…');
    button('Close Run plan').click();
    expect(walkLink.open.value).toBeNull();
    const chip = await vi.waitFor(() => document.querySelector<HTMLButtonElement>('[data-plan-running]') ?? Promise.reject(new Error('no chip')));
    expect(document.querySelector('#sidebar [data-run-plan]')).toBeNull();
    expect(chip.getAttribute('aria-label')).toBe('App: plan running, show it');
    chip.click();
    await titled('Starting Claude…');
  });
});
