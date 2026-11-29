// @vitest-environment jsdom
// The Build Map's Chief of Staff part (ui/CosBoard.tsx, ui/BuildMapGraph.tsx, ui/CosLog.tsx,
// ui/Offers.tsx) from a real store, with the shared fixtures (cos_msgs.json's `plan_v2` and `cos`):
// a v2 plan opens in Graph; the folder is watched only while the board is open (CS5); the five
// columns; the leads' lines; every button fills the composer and sends nothing (R2, CS1); the Log;
// the leeway chip, the Acknowledge card, one offer at a time, its dismissal, the Effect line; CS8's
// size and speed; no timer.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/cos_msgs.json';
import type { PlanMsg } from '../plan';
import { connectRuns, runsLink } from '../runs';
import type { CosMsg } from '../state/cos';
import { mount } from '../testing/render';
import { world, type World } from '../testing/status-world';
import { graphCounters } from './BuildMapGraph';
import { Overlays } from './mount';

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  vi.useRealTimers();
});

const PLAN = fixtures.server.find((e) => e.name === 'plan_v2')!.json as unknown as PlanMsg;
const COS = fixtures.server.find((e) => e.name === 'cos')!.json as unknown as CosMsg;

interface Setup {
  w: World;
  root: HTMLElement;
  send: ReturnType<typeof vi.fn>;
  compose: ReturnType<typeof vi.fn>;
}

function setup(features = ['plan', 'cos', 'compose']): Setup {
  // The event clock at the fixture's own time (its supervisor lead fresh, its desktop lead late).
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(COS.cos.at as number);
  const w = world({ App: [1, 2, 3] });
  const send = vi.fn();
  const compose = vi.fn();
  w.store.plans.connect(send, features);
  w.store.cos.connect(send, features);
  w.store.composer.connect(compose, features);
  w.store.plans.sync(w.store.projects.value);
  const m = mount(<Overlays store={w.store} actions={w.actions} />);
  unmounts.push(m.unmount);
  return { w, root: m.root, send, compose };
}

const until = <T,>(get: () => T | null | undefined | false, what: string): Promise<T> =>
  vi.waitFor(() => get() || Promise.reject(new Error(`no ${what} yet`)), { timeout: 5000, interval: 5 }) as Promise<T>;
const button = (root: HTMLElement, text: string): HTMLButtonElement | undefined => [...root.querySelectorAll('button')].find((b) => b.textContent === text);
const sent = (send: ReturnType<typeof vi.fn>, type: string): unknown[] => send.mock.calls.map((c) => c[0]).filter((m) => m.type === type);

async function open(s: Setup, plan: PlanMsg = PLAN): Promise<HTMLElement> {
  s.w.store.plans.take({ ...plan, path: 'C:\\Work\\App' });
  s.w.store.plans.openMap(s.w.key('App'));
  const graph = await until(() => s.root.querySelector<HTMLElement>('[data-graph]'), 'graph');
  s.w.store.cos.take(COS);
  return graph;
}

/** The board again after a fill closed it: the supervisor answers the new watch at once. */
async function reopen(s: Setup): Promise<void> {
  s.w.store.plans.openMap(s.w.key('App'));
  await until(() => s.root.querySelector('[data-graph]'), 'graph');
  s.w.store.cos.take(COS);
}

describe('the Graph view', () => {
  it('opens a v2 plan in Graph, watching the folder only while the board is open', async () => {
    const s = await (async () => setup())();
    expect(sent(s.send, 'watch_cos')).toEqual([]);
    const g = await open(s);
    expect(sent(s.send, 'watch_cos')).toEqual([{ type: 'watch_cos', project: 'C:\\Work\\App' }]);
    const cols = [...g.querySelectorAll<HTMLElement>('[data-col]')].map((c) => [c.dataset.col, [...c.querySelectorAll<HTMLElement>('[data-task]')].map((t) => t.dataset.task)]);
    expect(cols).toEqual([
      ['ready', ['T03']],
      ['running', ['T02']],
      ['blocked', ['T04', 'T05', 'T06']],
      ['review', []],
      ['merged', ['T01']],
    ]);
    expect(g.textContent).toContain('Cycle: T05 → T06 → T05 (never Ready)');
    expect(g.querySelector('[data-task="T02"]')!.textContent).toContain('Done? · the report says done, the plan says working');
    s.w.store.plans.close();
    await until(() => sent(s.send, 'unwatch_cos').length === 1, 'unwatch');
    expect(sent(s.send, 'unwatch_cos')).toEqual([{ type: 'unwatch_cos', project: 'C:\\Work\\App' }]);
  });

  it('turns to Phases and back', async () => {
    const s = setup();
    await open(s);
    s.root.querySelector<HTMLButtonElement>('[data-view="graph"]')!.click();
    await until(() => s.root.querySelector('.bm-board'), 'the phases board');
    expect(s.root.querySelector('[data-graph]')).toBeNull();
    s.root.querySelector<HTMLButtonElement>('[data-view="phases"]')!.click();
    await until(() => s.root.querySelector('[data-graph]'), 'graph again');
  });

  it("shows each lead's line, and Ask for a status fills the composer only", async () => {
    const s = setup();
    const g = await open(s);
    const leads = await until(() => (g.querySelectorAll('.cg-leads li').length >= 4 ? [...g.querySelectorAll<HTMLElement>('.cg-leads li')] : null), 'leads');
    // A lead with no file yet is "starting" for its first heartbeat (the grace), with nothing to ask.
    expect(leads.map((l) => l.dataset.state)).toEqual(['fresh', 'late', 'ended_no_final', 'starting', undefined]);
    expect(leads[3].textContent).toContain('starting · the first report is due by');
    expect(leads[3].querySelector('button')).toBeNull();
    expect(leads[1].textContent).toContain('report late (no line since');
    expect(leads[0].querySelector('button')).toBeNull(); // fresh: nothing to ask
    leads[1].querySelector('button')!.click();
    expect(s.w.store.composer.text.value).toBe('Ask kaava-desktop-lead to report status for its tickets in its report file: ');
    expect(s.w.store.composer.mode.value).toBe('ask');
    expect(s.compose).not.toHaveBeenCalled();
    expect(s.w.store.plans.open.value).toBeNull(); // the board makes way for the composer
  });

  it('says "no reports yet" only N minutes after the lead started, from the next message on (no timer)', async () => {
    const s = setup();
    const at = COS.cos.at as number;
    s.w.store.cos.setLeads(s.w.key('App'), [{ lead: 'kaava-docs-lead', session_id: 3, since: at - 9 * 60_000 }]);
    const g = await open(s);
    const docs = (): HTMLElement => [...g.querySelectorAll<HTMLElement>('.cg-leads li')].find((l) => l.textContent?.startsWith('kaava-docs-lead'))!;
    await until(() => docs(), 'the docs lead');
    expect(docs().dataset.state).toBe('starting');
    vi.setSystemTime(at + 60_000); // 10 minutes (the heartbeat) after its start
    s.w.store.cos.take({ ...COS, cos: { ...COS.cos } });
    await until(() => docs()?.dataset.state === 'none', 'no reports yet');
    expect(docs().textContent).toContain('no reports yet');
    expect(button(docs(), 'Ask for a status')).toBeDefined();
  });

  it('drills down on demand: Peek of the implementer tab, and Show subagents of the lead', async () => {
    const s = setup();
    const peek = vi.fn();
    (s.w.actions as { peek?: unknown }).peek = { show: peek, open: { value: null } };
    s.w.store.cos.setLeads(s.w.key('App'), [{ lead: 'kaava-lead', session_id: 1 }]);
    // Tab 2 works on T02's branch (the plan's merge check names it).
    s.w.store.sessions.value = s.w.store.sessions.value.map((f) => (f.id === 2 ? { ...f, worktree: 'worktree-agent-a2' } : f));
    s.w.store.children.value = new Map([[1, [{ id: 'a2', name: 'T02 schema', role: 'subagent' as const, word: 'Working', agentType: 'kaava-supervisor-impl-1' }, { id: 'a9', name: 'other work', role: 'subagent' as const }]]]);
    const g = await open(s);
    (g.querySelector('[data-task="T02"]') as HTMLButtonElement).click();
    const p = await until(() => button(g, 'Peek'), 'Peek');
    expect(g.querySelector('[aria-label="Subagents"]'), 'nothing listed before the click').toBeNull();
    p.click();
    expect(peek).toHaveBeenCalledWith(2, expect.anything(), 'card', false);
    button(g, 'Show subagents')!.click();
    const list = await until(() => g.querySelector<HTMLElement>('[aria-label="Subagents"]'), 'subagents');
    expect([...list.querySelectorAll('li')].map((l) => l.textContent)).toEqual(['T02 schema · kaava-supervisor-impl-1 · Working']);
    expect(s.compose).not.toHaveBeenCalled();
  });

  it('offers Re-scout for a stale ticket, and Nudge while the lead is idle with tickets ready', async () => {
    const s = setup();
    s.w.store.cos.setLeads(s.w.key('App'), [{ lead: 'kaava-lead', session_id: 1 }]);
    const g = await open(s);
    await until(() => g.querySelector('.cg-leads li'), 'leads');
    (g.querySelector('[data-task="T02"]') as HTMLButtonElement).click();
    const re = await until(() => button(g, 'Re-scout stale sections'), 'Re-scout');
    re.click();
    expect(s.w.store.composer.text.value).toBe('Re-scout these context pack sections: interfaces. Have the scouts refresh them in docs/cos/context/ at the integration tip.');
    expect([...s.w.store.composer.to.value]).toEqual([1]);
    // S01 is not working (idle) and T03 is ready; but no build prompt yet (the team not approved): no Nudge (B9).
    await reopen(s);
    await until(() => s.root.querySelector('.cg-leads li'), 'leads');
    expect(button(s.root, 'Nudge the lead')).toBeUndefined();
    s.w.store.cos.started(s.w.key('App'), Date.now());
    await reopen(s);
    const nudge = await until(() => button(s.root, 'Nudge the lead'), 'Nudge');
    nudge.click();
    expect(s.w.store.composer.text.value).toBe('T03 is ready (its blockers merged). Start it within the limits.');
    expect(s.compose).not.toHaveBeenCalled();
  });

  // The E2E run (2026-11-28): the lead skipped the scouts and started implementers with an empty pack.
  it("says the scouts haven't run when tickets started with no pack, and Ask the lead fills the composer only", async () => {
    const s = setup();
    s.w.store.cos.setLeads(s.w.key('App'), [{ lead: 'kaava-lead', session_id: 1 }]);
    const g = await open(s);
    s.w.store.cos.take({ type: 'cos', cos: { ...COS.cos, pack: { sections: [] } } } as CosMsg);
    const warn = await until(() => [...g.querySelectorAll<HTMLElement>('.cg-nudge')].find((p) => p.textContent?.startsWith("Scouts haven't run yet")), 'the warning');
    expect(warn.textContent).toContain('started with the context pack at 0/6');
    button(warn, 'Ask the lead to run the scouts')!.click();
    expect(s.w.store.composer.text.value).toBe('Re-scout these context pack sections: modules, interfaces, conventions, rules, commands, pitfalls. Have the scouts refresh them in docs/cos/context/ at the integration tip.');
    expect([...s.w.store.composer.to.value]).toEqual([1]);
    expect(s.compose).not.toHaveBeenCalled();
  });

  it('CS8: 60 tickets render within its budget, under 900 DOM nodes; a change re-renders once; no timer', async () => {
    const s = setup();
    const tasks = Array.from({ length: 60 }, (_, i) => ({ id: `T${i}`, phase: 'S1', name: `A ticket with a name ${i}`, state: ['not_started', 'working', 'done', 'in_review'][i % 4], after: i % 4 === 0 && i ? [`T${i - 1}`] : [], owner: 'kaava-supervisor-lead', model: 'opus', effort: 'medium', tries: 1, context: ['interfaces#x'] }));
    const big = { ...PLAN, plan: { ...PLAN.plan, tasks }, frontier: { ready: tasks.filter((t) => t.state === 'not_started' && !t.after.length).map((t) => t.id), blocked: tasks.filter((t) => t.after.length && t.state === 'not_started').map((t) => ({ task: t.id, waits: t.after })) } } as PlanMsg;
    s.w.store.plans.take({ ...big, path: 'C:\\Work\\App' });
    s.w.store.cos.view(s.w.key('App'), 'C:\\Work\\App'); // the folder's message in place before the board
    s.w.store.cos.take(COS);
    await import('./BuildMapGraph');
    await import('./CosBoard');
    const t0 = performance.now();
    s.w.store.plans.openMap(s.w.key('App'));
    const g = await until(() => s.root.querySelector<HTMLElement>('[data-graph]'), 'graph');
    const first = performance.now() - t0;
    expect(g.querySelectorAll('[data-task]')).toHaveLength(60);
    expect(s.root.querySelector('section.bm-sheet')!.querySelectorAll('*').length).toBeLessThanOrEqual(900);
    // CS8's CDP mark: each render timed as kaava:cosgraph, the first one saying so, with its size.
    const marks = performance.getEntriesByName('kaava:cosgraph') as PerformanceMeasure[];
    const last = marks.at(-1)!;
    expect(last.detail).toMatchObject({ tickets: 60 });
    expect((last.detail as { nodes: number }).nodes).toBeGreaterThan(60);
    expect(marks.some((m) => (m.detail as { first: boolean }).first)).toBe(true);
    vi.useFakeTimers({ toFake: ['setTimeout', 'setInterval', 'requestAnimationFrame'] });
    const before = graphCounters.graph;
    const t1 = performance.now();
    s.w.store.cos.take({ ...COS, cos: { ...COS.cos } });
    const again = performance.now() - t1;
    expect(graphCounters.graph - before).toBeLessThanOrEqual(2);
    expect(vi.getTimerCount()).toBe(0);
    // jsdom is slower than the app's WebView; the budgets (50 ms, 16 ms) are held there by the CDP mark.
    expect(first).toBeLessThan(500);
    expect(again).toBeLessThan(160);
  });
});

describe('the Log', () => {
  it('shows the lint counts read-only, and Ask the lead to lint fills the composer', async () => {
    const s = setup();
    await open(s);
    button(s.root, 'Log')!.click();
    const log = await until(() => s.root.querySelector<HTMLElement>('[aria-label="Project log"]'), 'log');
    expect(log.textContent).toContain('4 pages · index.md · 1 retro');
    expect([...log.querySelectorAll('li')].map((l) => l.textContent)).toEqual(['1 undated claim', '1 page not in index.md', '1 strikethrough with no "superseded" link', '2 claims in the present tense ("currently", "now")']);
    button(log, 'Ask the lead to lint')!.click();
    expect(s.w.store.composer.text.value).toMatch(/^Lint docs\/cos\/log\/: 1 undated claim; /);
    expect(s.compose).not.toHaveBeenCalled();
  });
});

describe('the leeway chip, the cards and the Effect line', () => {
  it('shows the level, the Acknowledge card (composer fills), one offer at a time, and the Effect', async () => {
    const s = setup();
    await open(s);
    const chip = await until(() => s.root.querySelector('[data-leeway]'), 'chip');
    expect(chip.textContent).toBe('Leeway: Plan, then go');
    const ack = await until(() => s.root.querySelector<HTMLElement>('.cos-card[data-ack]'), 'ack card');
    expect(ack.textContent).toContain('kaava-supervisor-lead waits for you · scope R12');
    expect(s.root.querySelectorAll('.cos-card[data-ack]')).toHaveLength(1); // R13 did not say "ack": true
    button(ack, 'Acknowledge')!.click();
    expect(s.w.store.composer.text.value).toBe('ack R12');
    await reopen(s);
    await until(() => s.root.querySelector('[data-offer]'), 'offer');
    button(s.root.querySelector<HTMLElement>('.cos-card[data-ack]')!, 'Decline…')!.click();
    expect(s.w.store.composer.text.value).toBe('no R12: ');
    expect(s.compose).not.toHaveBeenCalled();
    await reopen(s);
    const offer = await until(() => s.root.querySelector<HTMLElement>('[data-offer]'), 'offer');
    expect(s.root.querySelectorAll('[data-offer]')).toHaveLength(1);
    expect(offer.dataset.offer).toBe('tries:T04');
    expect(offer.textContent).toContain('1 of 2');
    expect(s.root.querySelector('[data-effect]')!.textContent).toBe('Effect: Plan, then go: median 38 min to merge · est. 140k tokens/ticket · rework 10 % (3 runs)');
    button(offer, 'Not now')!.click();
    expect(sent(s.send, 'offer_dismiss')).toEqual([{ type: 'offer_dismiss', project: 'C:\\Work\\App', id: 'tries:T04' }]);
    const next = await until(() => s.root.querySelector<HTMLElement>('[data-offer="R3"]'), 'the next offer');
    // A brief tweak with no saved team: said, nothing opened, nothing sent.
    button(next, 'Accept')!.click();
    await until(() => s.root.textContent?.includes('No saved team for this project'), 'note');
    expect(s.compose).not.toHaveBeenCalled();
  });

  // E2E run 3: an Ack card stayed after its answer (the lead's closing line didn't repeat the id).
  it('clears an Ack card once the user sends its answer: answered · waiting for the lead', async () => {
    const s = setup();
    await open(s);
    const ack = await until(() => s.root.querySelector<HTMLElement>('.cos-card[data-ack]'), 'ack card');
    button(ack, 'Acknowledge')!.click();
    expect(s.w.store.composer.text.value).toBe('ack R12');
    await reopen(s);
    expect(s.root.querySelector('.cos-card[data-ack]'), 'filled, not sent: still waiting').not.toBeNull();
    // The user's Enter sent it (the composer's last send, with its text).
    s.w.store.composer.sent.value = { id: 'm1', receipts: new Map([[1, { state: 'sent' }]]), text: 'ack R12' } as never;
    await until(() => s.root.querySelector('[data-answered]'), 'the answered line');
    expect(s.root.querySelector('[data-answered]')!.textContent).toBe('kaava-supervisor-lead · scope R12: answered · waiting for the lead');
    expect(s.root.querySelector('.cos-card[data-ack]')).toBeNull();
    expect(s.compose).not.toHaveBeenCalled();
  });

  // E2E run 3: Claude's auto mode denied the merger's `git merge`, and the blocked line had no card.
  it('gives a denied action its card; Let it run fills the composer only, and the permission mode is never touched', async () => {
    const s = setup();
    await open(s);
    const cos = structuredClone(COS.cos) as unknown as CosMsg["cos"] & { goals: Array<{ reports: Array<{ recent: unknown[] }> }> };
    cos.goals[0].reports[0].recent.push({ at: (COS.cos.at as number) - 1000, kind: 'blocked', ticket: 'T02', id: 'B2', ack: true, outcome: 'kaava-merger: git merge worktree-agent-a2 was denied (auto mode)', decisions: [] });
    s.w.store.cos.take({ type: 'cos', cos });
    const card = await until(() => [...s.root.querySelectorAll<HTMLElement>('.cos-card[data-ack]')].find((c) => c.textContent?.includes('blocked B2')), 'the blocked card');
    expect(card.textContent).toContain('git merge worktree-agent-a2 was denied');
    button(card, 'Let it run…')!.click();
    expect(s.w.store.composer.text.value).toBe('B2: you may run the denied action yourself');
    expect(s.compose).not.toHaveBeenCalled();
    expect(s.send.mock.calls.map((c) => c[0].type)).not.toContain('set_permission_mode');
  });

  it('says "Ask (first run)" only for the project\'s first goal', async () => {
    const s = setup();
    await open(s);
    const at = (settings: Record<string, unknown>, goals: number): CosMsg => ({ type: 'cos', cos: { ...COS.cos, settings, effect: [], goals: Array.from({ length: goals }, (_, i) => ({ ...(COS.cos.goals as Array<Record<string, unknown>>)[0], slug: `g${i}` })) } }) as CosMsg;
    s.w.store.cos.take(at({ heartbeat_min: 10 }, 1));
    await until(() => s.root.querySelector('[data-leeway]')?.textContent === 'Leeway: Ask (first run)', 'first run');
    s.w.store.cos.take(at({ heartbeat_min: 10 }, 2));
    await until(() => s.root.querySelector('[data-leeway]')?.textContent === 'Leeway: Ask', 'a second goal');
    // E2E run 4: the second goal's lead works in a fresh worktree holding only its own goal; Kaava's
    // record (`known_goals`) still names the first.
    s.w.store.cos.take(at({ heartbeat_min: 10 }, 1));
    await until(() => s.root.querySelector('[data-leeway]')?.textContent === 'Leeway: Ask (first run)', 'one goal again');
    s.w.store.cos.take({ type: 'cos', cos: { ...at({ heartbeat_min: 10 }, 1).cos, known_goals: ['goal-a', 'g0'] } } as CosMsg);
    await until(() => s.root.querySelector('[data-leeway]')?.textContent === 'Leeway: Ask', 'another goal in Kaava\'s record');
    s.w.store.cos.take({ type: 'cos', cos: { ...at({ heartbeat_min: 10 }, 1).cos, known_goals: ['g0'] } } as CosMsg);
    await until(() => s.root.querySelector('[data-leeway]')?.textContent === 'Leeway: Ask (first run)', 'only this goal recorded');
  });

  it("a brief tweak, accepted, saves its note into the saved team's role (Team Builder's save) and previews the files", async () => {
    const s = setup();
    const runSent: Array<Record<string, unknown>> = [];
    connectRuns((m) => runSent.push(m as never), ['playbooks', 'agent_files']);
    const pick = { role: 'implementer' as const, notes: 'keep it small' };
    const team = { name: 'Chief of Staff · offline-reading', lead: { label: 'Chief of Staff', subagents: [], tab: true }, teams: [{ label: 'Supervisor lead', subagents: ['impl 1', 'impl 2'], picks: [pick, { role: 'implementer' as const }], tab: false, role: 'team_lead' as const }], limits: { total: 6, parallel: 2 }, agent_files: true };
    const steps = [{ id: 'lead', to: 'new', mode: 'ask' as const, effort: 'high' as const, when: 'now', text: 'Lead.' }];
    runsLink.playbooks.value = [{ id: 'p-team', name: team.name, steps, builtin: false, updated: 1, project: 'C:\\Work\\App', team }];
    try {
      await open(s);
      const first = await until(() => s.root.querySelector<HTMLElement>('[data-offer]'), 'offer');
      button(first, 'Not now')!.click();
      const r3 = await until(() => s.root.querySelector<HTMLElement>('[data-offer="R3"]'), 'the brief tweak');
      button(r3, 'Accept')!.click();
      const save = await until(() => runSent.find((m) => m.type === 'playbook_save'), 'the save');
      expect(save.id).toBe('p-team');
      const saved = JSON.parse(save.text as string);
      const text = "implementers: run the crate's tests, not the workspace's";
      expect(saved.team.teams[0].picks).toEqual([{ role: 'implementer', notes: `keep it small\n${text}` }, { role: 'implementer', notes: text }]);
      expect(saved.team.teams[0].notes, 'the team lead is not an implementer').toBeUndefined();
      expect([saved.name, saved.project, saved.steps]).toEqual([team.name, 'C:\\Work\\App', steps]);
      expect(s.compose).not.toHaveBeenCalled();
    } finally {
      runsLink.playbooks.value = [];
      connectRuns(null, []);
    }
  });

  it('an environment offer, accepted, fills the composer for the lead', async () => {
    const s = setup();
    await open(s);
    const offer = await until(() => s.root.querySelector<HTMLElement>('[data-offer="tries:T04"]'), 'offer');
    button(offer, 'Accept')!.click();
    expect(s.w.store.composer.text.value).toBe('Offer accepted: T04 needed 3 tries; ask the lead for a retro? Make the change and log it.');
    expect(s.compose).not.toHaveBeenCalled();
  });

  it('shows none of it for a plan without a Chief of Staff block, or a supervisor without the feature', async () => {
    const s = setup(['plan', 'compose']);
    s.w.store.plans.take({ ...PLAN, path: 'C:\\Work\\App' });
    s.w.store.plans.openMap(s.w.key('App'));
    await until(() => s.root.querySelector('.bm-board'), 'board');
    expect(s.root.querySelector('[data-graph], [data-leeway]')).toBeNull();
    expect(button(s.root, 'Log')).toBeUndefined();
    expect(sent(s.send, 'watch_cos')).toEqual([]);
  });
});
