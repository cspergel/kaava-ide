// @vitest-environment jsdom
// The Build Map's second source (the controller plan, M3.1), from a real store and the shared
// fixture (crates/kaava-ipc/fixtures/agent_teams_msgs.json; the team files behind it are assumed,
// to confirm by recording): an agent team led by one of the project's tabs shows its task list
// apart from the plan, labelled "can lag", in counts (no percentage), with the file it couldn't read
// named and its teammates via the lead. A team led by no tab of this project is not shown. Watched
// while the Build Map is open, again at a welcome, and let go when it closes; without the feature
// nothing loads and nothing is sent.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/agent_teams_msgs.json';
import plans from '../../../../crates/kaava-ipc/fixtures/plan_msgs.json';
import { connectTeams, teamsLink } from '../agentTeams';
import type { PlanMsg } from '../plan';
import { checkTeams, teamCounts, viaText } from '../state/agentTeams';
import { mount } from '../testing/render';
import { world } from '../testing/status-world';
import { Overlays } from './mount';
import { teamTasksCounters } from './TeamTasks';

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  connectTeams(null, []);
});

const TEAMS = fixtures.server.find((e) => e.name === 'agent_teams')!.json;
const FULL = plans.server.find((e) => e.name === 'plan_full')!.json as unknown as PlanMsg;
const text = (el: Element | null): string => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();

function setup(features: string[]) {
  const w = world({ App: [1, 2, 3], Other: [4] });
  const raw: { type: string }[] = [];
  let reply = JSON.stringify(TEAMS);
  connectTeams((m) => {
    raw.push(m);
    if (m.type === 'watch_agent_teams') teamsLink.take?.(reply);
  }, features);
  w.store.plans.connect(vi.fn(), ['plan', ...features]);
  w.store.plans.sync(w.store.projects.value);
  w.store.plans.take({ ...FULL, path: 'C:\\Work\\App' });
  const m = mount(<Overlays store={w.store} actions={w.actions} />);
  unmounts.push(m.unmount);
  const open = (name: string): void => w.store.plans.openMap(w.key(name));
  return { w, root: m.root, raw, open, setReply: (r: string) => (reply = r) };
}

const section = (root: HTMLElement): Promise<HTMLElement> => vi.waitFor(() => root.querySelector<HTMLElement>('section.bm-team') ?? Promise.reject(new Error('no team yet')), { timeout: 5000, interval: 5 });

describe("an agent team's task list on the Build Map", () => {
  it('is shown apart, labelled can lag, in counts, with its bad file named and its teammates via the lead', async () => {
    const { root, raw, open } = setup(['agent_teams']);
    open('App');
    const s = await section(root);
    expect(raw).toEqual([{ type: 'watch_agent_teams' }]);
    const head = text(s.querySelector('.bm-src'));
    expect(head).toContain('Agent team tasks · kaava-demo · led by 3 S03 · Claude · read-only · can lag · 1 of 4 completed · 1 in progress · 1 pending · 1 unknown');
    expect(head).toContain('1 left out');
    expect(head).toContain('teammates via the lead: @researcher, @api-worker');
    expect(s.querySelector('.bm-src')!.getAttribute('title')).toContain('not yet confirmed by a recording');
    expect([...s.querySelectorAll('li')].map(text)).toEqual([
      '#1 Survey the cache options · Completed · @researcher',
      '#2 Build the offline API · In progress · @api-worker · after 1',
      '#3 (no subject) · Pending · after 2',
      '#5 (no subject) · Unknown',
    ]);
    expect(text(s.querySelector('.bm-err'))).toBe("tasks/kaava-demo/4.json can't be read: not JSON: line 2, column 0");
    expect(root.textContent).not.toMatch(/%/);
    // The plan's own board is still there, apart.
    expect(root.querySelector('.bm-board')).not.toBeNull();
  });

  it("shows no team led by another project's tab, watches again at a welcome, and lets go on close", async () => {
    const { w, root, raw, open, setReply } = setup(['agent_teams']);
    setReply(JSON.stringify(TEAMS).replace('"session_id":3', '"session_id":4'));
    open('App');
    await vi.waitFor(() => (raw.length > 0 ? undefined : Promise.reject(new Error('not watched'))), { timeout: 5000, interval: 5 });
    expect(root.querySelector('section.bm-team')).toBeNull();
    const send = teamsLink.send!;
    connectTeams(send, ['agent_teams']); // a reconnect's welcome
    await vi.waitFor(() => (raw.filter((m) => m.type === 'watch_agent_teams').length === 2 ? undefined : Promise.reject(new Error('not again'))), { timeout: 5000, interval: 5 });
    w.store.plans.close();
    await vi.waitFor(() => (raw.at(-1)?.type === 'unwatch_agent_teams' ? undefined : Promise.reject(new Error('still watched'))), { timeout: 5000, interval: 5 });
  });

  it('loads nothing and sends nothing without the feature', async () => {
    const { root, raw, open } = setup([]);
    const before = teamTasksCounters.renders;
    open('App');
    await vi.waitFor(() => root.querySelector('section.bm-sheet') ?? Promise.reject(new Error('no sheet')), { timeout: 5000, interval: 5 });
    await new Promise((r) => setTimeout(r, 50));
    expect(raw).toEqual([]);
    expect(teamTasksCounters.renders, 'the team section drawn without the feature').toBe(before);
    expect(root.querySelector('section.bm-team')).toBeNull();
  });
});

describe('the teams message, checked', () => {
  it('keeps what it can read and never guesses', () => {
    const teams = checkTeams(TEAMS)!;
    expect(teams.map((t) => [t.name, t.session_id, t.tasks.length])).toEqual([['kaava-demo', 3, 4], ['session-abcdef12', undefined, 0]]);
    expect(checkTeams({ type: 'agent_teams' })).toEqual([]);
    expect(checkTeams({ type: 'plan' })).toBeNull();
    const odd = checkTeams({ type: 'agent_teams', teams: [{ name: 'x', tasks: [{ id: '1', status: 'exploded' }, { status: 'pending' }], members: [{}, { name: 'a' }], bad: [{ file: 'f' }] }, { tasks: [] }] })!;
    expect(odd).toEqual([{ name: 'x', session_id: undefined, members: [{ name: 'a', agent_type: undefined }], tasks: [{ id: '1', subject: undefined, status: 'unknown', owner: undefined, blocked_by: [] }], dropped: 0, bad: [], read_at: 0 }]);
    expect(teamCounts(odd[0])).toBe('0 of 1 completed · 1 unknown');
    expect(viaText('Message @a: hi', 'b')).toBe('Message @b: hi');
  });
});
