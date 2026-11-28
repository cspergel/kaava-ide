// @vitest-environment jsdom
// Team Builder ("Decided 2026-11-27 (the user): Team Builder and the Opus team preset"): opened from
// Mission Control's row, Start and Studio; the tree edited with clicks and keys; the protection check
// on the sheet; Check sends exactly the run's dry run and starts nothing; Launch only after it, and
// typing nothing (the lead's instructions fill the composer for the user's Enter); Describe asks
// Claude through the composer and loads the reply's team; Save keeps the team as a preset; no timer.
import { options } from 'preact';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/team_msgs.json';
import runFixtures from '../../../../crates/kaava-ipc/fixtures/playbooks_msgs.json';
import { connectRuns, runsLink } from '../runs';
import '../state/composeLogic';
import { take } from '../state/runs';
import { interview, opusPreset, teamRequest } from '../state/teams';
import { byRole, mount } from '../testing/render';
import { working, world } from '../testing/status-world';
import { Overlays } from './mount';

const server = (name: string): unknown => fixtures.server.find((e) => e.name === name)!.json;
const idle = (session: number) => ({ type: 'signals' as const, session, signals: { title: '✳ Claude Code', cursorHidden: false } });

let sent: Array<Record<string, unknown>>;
let unmount: (() => void) | null = null;
beforeEach(async () => {
  sent = [];
  connectRuns((m) => sent.push(m), ['playbooks']);
  await vi.dynamicImportSettled();
  take(JSON.stringify(runFixtures.server.find((e) => e.name === 'playbooks')!.json));
  sent = [];
  try {
    localStorage.clear();
  } catch {
    /* none */
  }
});
afterEach(() => {
  unmount?.();
  unmount = null;
  connectRuns(null, []);
  vi.useRealTimers();
});

async function open(extra: { id?: string; preset?: 'opus' } = {}, sessions: Record<string, number[]> = { App: [1, 2] }) {
  const w = world(sessions);
  const compose: Array<Record<string, unknown>> = [];
  w.store.composer.connect((m) => compose.push(m as never), ['compose']);
  const m = mount(<Overlays store={w.store} actions={w.actions} />);
  unmount = m.unmount;
  runsLink.team.value = { project: w.key('App'), folder: 'C:\\Work\\App', ...extra };
  const s = await vi.waitFor(() => document.querySelector<HTMLElement>('section.team') ?? Promise.reject(new Error('no sheet yet')), { timeout: 5000, interval: 5 });
  vi.useFakeTimers();
  vi.clearAllTimers();
  return { w, s, compose };
}
const input = (el: Element, value: string): void => {
  (el as HTMLInputElement).value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
};
const choose = (el: Element, value: string): void => {
  (el as HTMLSelectElement).value = value;
  el.dispatchEvent(new Event('change', { bubbles: true }));
};
const q = <T extends Element = HTMLElement>(s: Element, sel: string): T => s.querySelector<T>(sel) ?? (() => { throw new Error(`no ${sel}`); })();
const labels = (s: HTMLElement): string[] => [...s.querySelectorAll<HTMLInputElement>('.tb-node > .st-row:first-child input')].map((i) => i.value);
const checks = (s: HTMLElement): string => q(s, 'ul[aria-label="Protection check"]').textContent ?? '';

describe('the sheet', () => {
  // E2E run 2 (2026-11-28): several selects changed in one render tick kept only the last edit.
  it('keeps every edit made in one render tick (functional updates)', async () => {
    const { s } = await open({ preset: 'opus' });
    const was = options.debounceRendering;
    const queued: Array<() => void> = [];
    options.debounceRendering = (cb) => void queued.push(cb);
    try {
      choose(q(s, 'select[aria-label="The lead: model"]'), 'sonnet');
      choose(q(s, 'select[aria-label="The lead: effort"]'), 'low');
      input(q(s, 'input[aria-label="Team name"]'), 'Two at once');
      choose(q(s, 'select[aria-label="The lead: subagents\' effort"]'), 'xhigh');
    } finally {
      options.debounceRendering = was;
    }
    for (const f of queued) f();
    expect(q<HTMLSelectElement>(s, 'select[aria-label="The lead: model"]').value).toBe('sonnet');
    expect(q<HTMLSelectElement>(s, 'select[aria-label="The lead: effort"]').value).toBe('low');
    expect(q<HTMLInputElement>(s, 'input[aria-label="Team name"]').value).toBe('Two at once');
    expect(q<HTMLSelectElement>(s, 'select[aria-label="The lead: subagents\' effort"]').value).toBe('xhigh');
  });

  it('opens on the Opus preset: the lead Opus at high, its subagents Opus at medium, and says why high is a hint', async () => {
    const { s } = await open({ preset: 'opus' });
    expect(q<HTMLSelectElement>(s, 'select[aria-label="The lead: model"]').value).toBe('opus');
    expect(q<HTMLSelectElement>(s, 'select[aria-label="The lead: effort"]').value).toBe('high');
    expect(q<HTMLSelectElement>(s, 'select[aria-label="The lead: subagents\' model"]').value).toBe('opus');
    expect(q<HTMLSelectElement>(s, 'select[aria-label="The lead: subagents\' effort"]').value).toBe('medium');
    expect([...q<HTMLSelectElement>(s, 'select[aria-label="The lead: effort"]').options].map((o) => o.value)).toEqual(['low', 'medium', 'high', 'xhigh', 'max']);
    expect(s.textContent).toContain('High is a hint: Claude Code puts a subagent at CLAUDE_CODE_EFFORT_LEVEL when it is set');
    expect(s.textContent).toContain('Type /effort high in its tab (Kaava never types it)');
    // The same effort for both: pinned, no hint.
    choose(q(s, 'select[aria-label="The lead: subagents\' effort"]'), 'high');
    expect(s.textContent).not.toContain('is a hint');
    expect(sent, 'opening sends nothing').toEqual([]);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("is one sheet at a time with Studio; a saved team opens it, any other preset Studio (the entries' own tests click them)", async () => {
    const { w, s } = await open();
    // Studio's Team… (its header): Studio closes, the sheet opens for the project.
    runsLink.team.value = null;
    runsLink.studio.value = { project: w.key('App'), folder: 'C:\\Work\\App' };
    const studio = await vi.waitFor(() => document.querySelector<HTMLElement>('section.studio:not(.team)') ?? Promise.reject(new Error('no Studio yet')), { timeout: 5000, interval: 5 });
    byRole(studio, 'button', 'Team…')[0].click();
    expect([runsLink.studio.value, runsLink.team.value]).toEqual([null, { project: w.key('App'), folder: 'C:\\Work\\App' }]);
    expect(s).toBeDefined();
    const { openTeam, openPreset } = await import('../state/runs');
    runsLink.studio.value = { project: w.key('App'), folder: 'C:\\Work\\App' };
    openTeam(w.key('App'), 'C:\\Work\\App', 'opus');
    expect([runsLink.studio.value, runsLink.team.value]).toEqual([null, { project: w.key('App'), folder: 'C:\\Work\\App', preset: 'opus' }]);
    // A saved team opens Team Builder, any other preset Studio.
    take(JSON.stringify(server('playbooks')));
    const team = runsLink.playbooks.value.find((p) => p.team)!;
    openPreset(w.key('App'), 'C:\\Work\\App', team, true);
    expect(runsLink.team.value).toEqual({ project: w.key('App'), folder: 'C:\\Work\\App', id: team.id });
    openPreset(w.key('App'), 'C:\\Work\\App', { ...team, team: undefined }, true);
    expect([runsLink.team.value, runsLink.studio.value?.preview]).toEqual([null, true]);
  });
});

describe('the tree', () => {
  it('adds, labels, moves (Alt+↑/↓, past an end to the next lead) and removes, and Own worktree needs Own tab', async () => {
    const { s } = await open();
    byRole(s, 'button', '+ team lead')[0].click();
    byRole(s, 'button', '+ team lead')[0].click();
    expect(labels(s)).toEqual(['Lead', 'Team lead 1', 'Team lead 2']);
    input(q(s, 'input[aria-label="Team lead 1: label"]'), 'Backend lead');
    input(q(s, 'input[aria-label="Team lead 2: label"]'), 'Planning lead');
    byRole(s, 'button', '+ subagent')[0].click(); // the lead's
    input(q(s, 'input[aria-label="The lead: subagent 1"]'), 'Researcher');
    // Alt+↓ on the lead's last subagent: down to the Backend lead (the keyboard's re-parent).
    q(s, 'input[aria-label="The lead: subagent 1"]').dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', altKey: true, bubbles: true }));
    expect(q<HTMLInputElement>(s, 'input[aria-label="Backend lead: subagent 1"]').value).toBe('Researcher');
    expect(s.querySelector('input[aria-label="The lead: subagent 1"]')).toBeNull();
    // Alt+↑ on a team lead: it goes above the one before it.
    q(s, 'input[aria-label="Planning lead: label"]').dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', altKey: true, bubbles: true }));
    expect(labels(s)).toEqual(['Lead', 'Planning lead', 'Backend lead']);
    const box = (who: string, what: string): HTMLInputElement => {
      const li = q(s, `input[aria-label="${who}: label"]`).closest('li')!;
      return [...li.querySelectorAll('label')].find((l) => l.textContent!.includes(what))!.querySelector('input')!;
    };
    expect(box('Backend lead', 'Own worktree').disabled, 'no worktree without a tab').toBe(true);
    box('Backend lead', 'Own tab').click();
    expect(box('Backend lead', 'Own worktree').disabled).toBe(false);
    box('Backend lead', 'Own worktree').click();
    expect(box('Backend lead', 'Own worktree').checked).toBe(true);
    box('Backend lead', 'Own tab').click();
    expect([box('Backend lead', 'Own worktree').checked, box('Backend lead', 'Own worktree').disabled], 'the worktree goes with the tab').toEqual([false, true]);
    byRole(s, 'button', 'Remove Planning lead')[0].click();
    expect(labels(s)).toEqual(['Lead', 'Backend lead']);
    expect(sent).toEqual([]);
  });
});

describe('the protection check', () => {
  it('flags the lead and a team lead in one working tree, and Own worktree for each clears it', async () => {
    const { s } = await open();
    byRole(s, 'button', '+ team lead')[0].click();
    expect(checks(s)).toContain('No shared working tree');
    q<HTMLInputElement>(s, 'li.tb-team label input').click(); // Own tab
    expect(checks(s)).toContain('Lead and Team lead 1 would work in one copy of the repository at once');
    byRole(s, 'button', 'Own worktree for each')[0].click();
    expect(checks(s)).not.toContain('one copy');
  });

  it("warns with the sum when the live tabs, new tabs and parallel limit pass this PC's number, and not at it", async () => {
    const { s } = await open();
    // 2 live + 1 new + 3 at once = 6.
    input(q(s, 'input[aria-label="Agents this PC runs comfortably"]'), '6');
    expect(checks(s)).not.toContain('above');
    input(q(s, 'input[aria-label="Agents this PC runs comfortably"]'), '5');
    expect(checks(s)).toContain('2 live Claude tabs + 1 new + 3 agents at once = 6, above the 5 this PC runs comfortably');
    expect((byRole(s, 'button', 'Check')[0] as HTMLButtonElement).disabled, 'a warning, not a stop').toBe(false);
  });
});

describe('Check and Launch', () => {
  it("Check sends the run's dry run and starts nothing; Launch only after it, typing nothing; the composer gets the lead's instructions for the user's Enter", async () => {
    const { w, s, compose } = await open({ preset: 'opus' });
    expect((byRole(s, 'button', 'Launch')[0] as HTMLButtonElement).disabled, 'Check first').toBe(true);
    byRole(s, 'button', 'Check')[0].click();
    expect(sent).toHaveLength(1);
    expect(sent[0]).toMatchObject({ type: 'run_check', project: 'C:\\Work\\App', goal: '' });
    const pb = JSON.parse(sent[0].playbook as string);
    expect(pb.steps[0]).toMatchObject({ id: 'lead', to: 'new', model: 'opus', effort: 'high', subagent_model: 'opus', subagent_effort: 'medium', text: interview(opusPreset()) });
    expect(pb.team.lead.label).toBe('Lead');
    take(JSON.stringify(server('run_plan')));
    expect(s.textContent).toContain('Starts with ANTHROPIC_MODEL=opus · CLAUDE_CODE_EFFORT_LEVEL taken out · CLAUDE_CODE_SUBAGENT_MODEL=opus · CLAUDE_CODE_SUBAGENT_EFFORT=medium');
    expect(sent.map((m) => m.type), 'the dry run starts nothing').toEqual(['run_check']);
    // Check again with the plan shown: one more dry run, still nothing started.
    byRole(s, 'button', 'Check')[0].click();
    expect(sent.map((m) => m.type)).toEqual(['run_check', 'run_check']);
    take(JSON.stringify(server('run_plan')));
    byRole(s, 'button', 'Launch')[0].click();
    expect(sent.at(-1)).toEqual({ type: 'run_start', plan_id: 'p0123456789ab' });
    // The run comes: its lead's new tab is asked for (that click's), then the composer is filled.
    take(JSON.stringify({ type: 'run', run: { run_id: 'r1', project: 'C:\\Work\\App', name: 'Opus lead + Opus team', goal: '', started_at: 1, steps: [{ id: 'lead', state: 'ready', sessions: [], to: 'new', mode: 'ask', effort: 'high', when: 'now', text: 'You lead.', compose_id: 'run-r1-lead', new_tabs: 1 }] } }));
    expect(sent.at(-1)).toEqual({ type: 'run_spawn', run_id: 'r1', step: 'lead' });
    expect(runsLink.team.value, 'the sheet closes for the composer').toBeNull();
    take(JSON.stringify({ type: 'run', run: { run_id: 'r1', project: 'C:\\Work\\App', name: 'Opus lead + Opus team', goal: '', started_at: 1, steps: [{ id: 'lead', state: 'ready', sessions: [3], to: 'new', mode: 'ask', effort: 'high', when: 'now', text: 'You lead.', compose_id: 'run-r1-lead', new_tabs: 1, spawned: true }] } }));
    const c = w.store.composer;
    expect([c.open.value, c.to.value, c.text.value, c.next]).toEqual([true, [3], 'You lead.', 'run-r1-lead']);
    expect(compose, 'nothing sent: the Enter is the user\'s').toEqual([]);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('a changed tree makes the dry run shown stale: Launch is off again', async () => {
    const { s } = await open();
    byRole(s, 'button', 'Check')[0].click();
    take(JSON.stringify(server('run_plan')));
    expect((byRole(s, 'button', 'Launch')[0] as HTMLButtonElement).disabled).toBe(false);
    byRole(s, 'button', '+ team lead')[0].click();
    expect((byRole(s, 'button', 'Launch')[0] as HTMLButtonElement).disabled).toBe(true);
  });

  it('Save keeps the team for this project, its tree beside its steps', async () => {
    const { s } = await open();
    input(q(s, 'input[aria-label="Team name"]'), 'My team');
    byRole(s, 'button', 'Save')[0].click();
    expect(sent).toHaveLength(1);
    expect(sent[0].type).toBe('playbook_save');
    const pb = JSON.parse(sent[0].text as string);
    expect(pb).toMatchObject({ name: 'My team', project: 'C:\\Work\\App', team: { name: 'My team' } });
  });
});

describe('Describe', () => {
  it("asks through the composer (only Enter sends it), reads the reply when that tab's turn ends, and loads its team", async () => {
    const { w, s, compose } = await open();
    byRole(s, 'tab', 'Describe')[0].click();
    input(q(s, 'textarea[aria-label="Describe the team"]'), 'a backend lead');
    byRole(s, 'button', 'Ask Claude to draft it')[0].click();
    expect([w.store.composer.text.value, w.store.composer.to.value]).toEqual([teamRequest('a backend lead'), [1]]);
    expect(compose).toEqual([]);
    w.feed(working(1));
    w.feed(idle(1));
    expect(sent).toMatchObject([{ type: 'team_reply', session_id: 1 }]);
    // Another tab's reply (the fixture's is session 3's): not this one's.
    take(JSON.stringify(server('team_reply')));
    expect(byRole(s, 'tab', 'Team')[0].getAttribute('aria-selected')).toBe('false');
    take(JSON.stringify({ ...(server('team_reply_refused') as object), session_id: 1 }));
    expect(q(s, '.st-err').textContent).toContain("S01's team doesn't parse: line 1, column 40: missing field `lead`");
    // A team of the wrong shape (no limits) is no team: nothing loads.
    take(JSON.stringify({ ...(server('team_reply') as object), session_id: 1, team: { name: 'T', lead: { label: 'L', subagents: [] }, teams: [] } }));
    expect(byRole(s, 'tab', 'Team')[0].getAttribute('aria-selected'), 'nothing loaded').toBe('false');
    expect(s.textContent).not.toContain('team is loaded');
    take(JSON.stringify({ ...(server('team_reply') as object), session_id: 1 }));
    expect(labels(s)).toEqual(['Lead', 'Backend lead', 'Planning lead']);
    expect(q<HTMLSelectElement>(s, 'select[aria-label="Backend lead: effort"]').value).toBe('xhigh');
    expect(sent.map((m) => m.type), 'nothing saved or run').toEqual(['team_reply']);
  });
});

// M3.2: the running team's controls in Team Builder's running view.
describe("Team Builder's running view", () => {
  const RUN = (runFixtures.server.find((e) => e.name === 'run')!.json as unknown as { run: { steps: Array<{ sessions: number[] }> } }).run;
  it('shows the project\'s running team with Interrupt… and Stop…, two taps each, naming who; none without a run', async () => {
    const { w, s } = await open();
    expect(s.querySelector('[aria-label="Running team"]')).toBeNull();
    w.store.plans.connect(vi.fn(), ['plan', 'interrupt']);
    w.feed(working(2));
    take(JSON.stringify({ type: 'run', run: { ...RUN, name: 'Opus team', project: 'C:\\Work\\App', steps: RUN.steps.map((x, i) => ({ ...x, sessions: i === 0 ? [1, 2] : x.sessions })) } }));
    await vi.waitFor(() => s.querySelector('[aria-label="Running team"]') ?? Promise.reject(new Error('no running view')));
    const run = q(s, '[aria-label="Running team"]');
    expect(run.textContent).toContain('Running: Opus team');
    byRole(run, 'button', 'Interrupt…')[0].click();
    expect(w.actions.interruptMany).not.toHaveBeenCalled();
    const ask = q(run, '[role="group"]');
    expect(ask.getAttribute('aria-label')).toBe('Interrupt Opus team');
    expect(ask.textContent).toContain('S01 (not working)');
    byRole(ask, 'button', 'Interrupt S02')[0].click();
    expect(w.actions.interruptMany).toHaveBeenCalledExactlyOnceWith([2]);
    byRole(run, 'button', 'Stop…')[0].click();
    expect(w.actions.close).not.toHaveBeenCalled();
    byRole(q(run, '[role="group"]'), 'button', 'Stop S01 and S02')[0].click();
    expect(w.actions.close.mock.calls).toEqual([[1], [2]]);
    expect(sent.map((m) => m.type), 'nothing typed or sent by the sheet itself').toEqual([]);
  });
});

describe('Smart mode (the Chief of Staff plan, Part S)', () => {
  const shaped = {
    name: 'Chief of Staff · g',
    lead: { label: 'Chief of Staff', subagents: [], tab: true },
    teams: [{ label: 'Supervisor lead', subagents: ['impl 1'], role: 'team_lead' as const, picks: [{ role: 'implementer' as const }] }],
    limits: { total: 8, parallel: 3 },
    agent_files: true,
    cos: { folder: 'docs/cos/g' },
  };
  async function openShaped(features: string[]) {
    connectRuns((m) => sent.push(m), features);
    await vi.dynamicImportSettled();
    take(JSON.stringify(runFixtures.server.find((e) => e.name === 'playbooks')!.json));
    const w = world({ App: [1] });
    const m = mount(<Overlays store={w.store} actions={w.actions} />);
    unmount = m.unmount;
    runsLink.team.value = { project: w.key('App'), folder: 'C:\\Work\\App', shaped };
    const s = await vi.waitFor(() => document.querySelector<HTMLElement>('section.team') ?? Promise.reject(new Error('no sheet yet')), { timeout: 5000, interval: 5 });
    await vi.dynamicImportSettled();
    return s;
  }

  it("shows a team lead's Models: Fixed · Smart (Fixed by default) and keeps Smart in the tree it saves", async () => {
    const s = await openShaped(['playbooks', 'agent_files', 'smart']);
    const sel = await vi.waitFor(() => s.querySelector<HTMLSelectElement>('select[aria-label="Supervisor lead: models"]') ?? Promise.reject(new Error('no chip yet')), { timeout: 5000, interval: 5 });
    expect(sel.value).toBe('fixed');
    choose(sel, 'smart');
    expect(s.querySelector('input[aria-label="Supervisor lead: token budget"]')).not.toBeNull();
    sent = [];
    byRole(s, 'button', 'Save')[0].click();
    const save = sent.find((m) => m.type === 'playbook_save');
    expect(save, JSON.stringify(sent)).toBeDefined();
    expect(JSON.parse(String(save!.text)).team.teams[0].models).toBe('smart');
    expect(sent.some((m) => m.type === 'input' || m.type === 'compose'), 'nothing typed').toBe(false);
  });

  it('shows no Smart chip when the supervisor does not list smart', async () => {
    const s = await openShaped(['playbooks', 'agent_files']);
    expect(s.querySelector('select[aria-label="Supervisor lead: models"]')).toBeNull();
  });
});
