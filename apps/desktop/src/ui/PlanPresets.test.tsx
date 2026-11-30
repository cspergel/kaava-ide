// @vitest-environment jsdom
// The planning presets where they show (the controller plan, "Decided 2026-11-27 (the user):
// planning presets for existing projects"): the Build Map's empty state, Mission Control's rows
// without a plan, the empty project's screen and Start. The survey is asked for once it shows (and
// only from a supervisor that lists it); an existing project shows "Map this project" first, a new
// folder "Create a build plan"; a preset fills the composer for the lead and sends nothing; on the
// empty project's screen it starts a plain Claude tab for the message, held for it.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/plan_msgs.json';
import type { ComposeClientMsg } from '../compose';
import type { PlanClientMsg, PlanMsg, PlanSurveyMsg } from '../plan';
import { byRole, mount } from '../testing/render';
import { working, world, type World } from '../testing/status-world';
import { Composer } from './Composer';
import { Empty, Overlays } from './mount';

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
});

const APP = 'C:\\Work\\App';
const NONE = { ...(fixtures.server.find((e) => e.name === 'plan_none')!.json as unknown as PlanMsg), path: APP };
const SURVEY: PlanSurveyMsg = { type: 'plan_survey', path: APP, existing: true, history: true, files: [{ path: 'ROADMAP.md', bytes: 900 }, { path: 'CHANGELOG.md', bytes: 4000 }] };

function setup(features = ['plan', 'plan_survey'], tabs = [1, 2]): { w: World; root: HTMLElement; k: string; planSent: PlanClientMsg[]; sent: ComposeClientMsg[] } {
  const w = world({ App: tabs });
  const k = w.key('App');
  const planSent: PlanClientMsg[] = [];
  const sent: ComposeClientMsg[] = [];
  w.store.plans.connect((m) => planSent.push(m), features);
  w.store.plans.sync(w.store.projects.value);
  w.store.composer.connect((m) => sent.push(m), ['compose']);
  const m = mount(
    <>
      <Overlays store={w.store} actions={w.actions} />
      <Empty store={w.store} actions={w.actions} />
    </>,
  );
  unmounts.push(m.unmount);
  return { w, root: m.root, k, planSent, sent };
}

const surveys = (sent: PlanClientMsg[]): PlanClientMsg[] => sent.filter((m) => m.type === 'plan_survey');
const presets = async (root: HTMLElement): Promise<HTMLButtonElement[]> =>
  vi.waitFor(() => {
    const b = [...root.querySelectorAll<HTMLButtonElement>('.plan-presets button[data-preset]')];
    return b.length > 0 ? b : Promise.reject(new Error('no presets yet'));
  }, { timeout: 5000, interval: 5 });
const labels = (bs: HTMLButtonElement[]): string[] => bs.map((b) => b.textContent ?? '');

describe("the Build Map's empty state", () => {
  it('asks for the survey once, shows Create first until it says existing, then Map this project first', async () => {
    const { w, root, k, planSent } = setup();
    w.store.plans.take(NONE);
    w.store.plans.openMap(k);
    let bs = await presets(root);
    expect(labels(bs)[0], 'not surveyed yet: as before').toBe('Create a build plan');
    expect(surveys(planSent)).toEqual([{ type: 'plan_survey', path: APP }]);
    w.store.plans.take(SURVEY);
    bs = await presets(root);
    expect(labels(bs)).toEqual(['Map this project', 'Import my existing plan', 'Pick up where we left off', 'Plan the next milestone', 'Stabilize', 'Create a build plan']);
    expect(root.querySelector('.plan-presets')!.textContent).toContain('Plan first · suits /effort high');
    expect(surveys(planSent).length, 'asked once while it shows').toBe(1);
    // A new folder: Create first.
    w.store.plans.take({ ...SURVEY, existing: false, files: [] });
    expect(labels(await presets(root))).toEqual(['Create a build plan', 'Map this project', 'Pick up where we left off', 'Plan the next milestone', 'Stabilize']);
  });

  it('a preset fills the composer for the lead, its Mode and its words, and sends nothing', async () => {
    const { w, root, k, planSent, sent } = setup();
    w.store.plans.take(NONE);
    w.store.plans.take(SURVEY);
    w.store.plans.openMap(k);
    const before = planSent.length;
    (await presets(root)).find((b) => b.dataset.preset === 'import')!.click();
    const c = w.store.composer;
    expect(w.store.plans.open.value, 'the map closes for the composer').toBeNull();
    expect([c.open.value, c.to.value, c.mode.value]).toEqual([true, [1], 'plan']);
    expect(c.text.value).toMatch(/^Import my existing plan from `ROADMAP\.md` and `CHANGELOG\.md` \(its latest entries only\) into `docs\/BUILD-PLAN\.md`\./);
    expect(sent, 'sent on choosing').toEqual([]);
    expect(planSent.length, 'nothing else asked of the supervisor').toBe(before);
    expect(w.actions.spawn).not.toHaveBeenCalled();
  });

  it("an older supervisor (no plan_survey) is asked nothing, and Kaava's own plans are offered as the source", async () => {
    const { w, root, k, planSent } = setup(['plan', 'plan_source']);
    w.store.plans.take(NONE);
    w.store.plans.openMap(k);
    expect(labels(await presets(root))[0]).toBe('Create a build plan');
    expect(surveys(planSent)).toEqual([]);
    // A survey that finds Kaava's plan format (from a supervisor that lists both): the source offered.
    const r = setup(['plan', 'plan_source', 'plan_survey']);
    r.w.store.plans.take(NONE);
    r.w.store.plans.take({ ...SURVEY, files: [{ path: 'docs/plans/2026-a.md', bytes: 10 }], kaava_plans: true });
    r.w.store.plans.openMap(r.k);
    const bs = await presets(r.root);
    expect(labels(bs), 'Kaava plans are no import').not.toContain('Import my existing plan');
    bs.find((b) => b.dataset.preset === 'kaava_plans')!.click();
    expect(r.planSent.at(-1)).toEqual({ type: 'set_plan_source', path: APP, source: 'kaava_plans' });
    expect(r.w.store.composer.open.value, 'nothing typed').toBe(false);
    // Without plan_source there is no such source to offer.
    const q = setup(['plan', 'plan_survey']);
    q.w.store.plans.take(NONE);
    q.w.store.plans.take({ ...SURVEY, kaava_plans: true });
    q.w.store.plans.openMap(q.k);
    expect((await presets(q.root)).some((b) => b.dataset.preset === 'kaava_plans')).toBe(false);
    // A survey of a folder no project watches is not kept.
    q.w.store.plans.take({ ...SURVEY, path: 'C:\\Work\\Other' });
    expect([...q.w.store.plans.surveys.value.keys()]).toEqual([q.k]);
  });
});

describe("Mission Control's rows without a plan", () => {
  it('each offers its first preset beside it: Map this project for an existing project, Create for a new one', async () => {
    const { w, root, planSent, sent } = setup();
    w.store.plans.take(NONE);
    w.store.plans.openMission();
    const first = await vi.waitFor(() => root.querySelector<HTMLButtonElement>('.mc-none-row button[data-preset]') ?? Promise.reject(new Error('no row yet')), { timeout: 5000, interval: 5 });
    expect(first.textContent).toBe('Create a build plan');
    expect(surveys(planSent)).toEqual([{ type: 'plan_survey', path: APP }]);
    w.store.plans.take(SURVEY);
    await vi.waitFor(() => expect(root.querySelector('.mc-none-row button[data-preset]')!.textContent).toBe('Map this project'), { timeout: 5000, interval: 5 });
    expect(root.querySelector('.mc-none-row button[data-preset]')!.getAttribute('title')).toBe('Plan first · suits /effort high');
    root.querySelector<HTMLButtonElement>('.mc-none-row button[data-preset]')!.click();
    expect([w.store.plans.open.value, w.store.composer.mode.value]).toEqual([null, 'plan']);
    expect(w.store.composer.text.value).toMatch(/^Map this project as it stands/);
    expect(sent).toEqual([]);
    // Opening it again surveys again (a planning file made since is named).
    w.store.plans.openMission();
    await vi.waitFor(() => expect(surveys(planSent).length).toBe(2), { timeout: 5000, interval: 5 });
  });
});

describe("the empty project's screen", () => {
  it('offers the presets once the project is read without a plan, and one starts a plain Claude tab for the message', async () => {
    const { w, root, sent } = setup(['plan', 'plan_survey'], []);
    expect(root.textContent).toContain('No session in App yet.');
    expect(root.querySelector('.plan-presets'), 'not before the plan is read').toBeNull();
    w.store.plans.take(NONE);
    w.store.plans.take(SURVEY);
    const bs = await presets(root);
    expect(labels(bs)[0]).toBe('Map this project');
    expect(root.querySelector('.plan-presets')!.textContent).toContain('Starts a Claude tab and fills the composer; nothing is sent until you press Enter.');
    bs[0].click();
    expect(w.actions.spawn.mock.calls, 'a plain Claude tab: no flag').toEqual([['claude']]);
    const c = w.store.composer;
    expect([c.open.value, c.awaitingTab.value, c.mode.value]).toEqual([true, true, 'plan']);
    expect(c.text.value).toMatch(/^Map this project as it stands/);
    expect(sent).toEqual([]);
  });

  it('shows none for a project with a plan', async () => {
    const { w, root } = setup(['plan', 'plan_survey'], []);
    w.store.plans.take({ ...(fixtures.server.find((e) => e.name === 'plan_full')!.json as unknown as PlanMsg), path: APP });
    await new Promise((r) => setTimeout(r, 20));
    expect(root.querySelector('.plan-presets')).toBeNull();
    expect(root.textContent).toContain('No session in App yet.');
  });
});

// The user's run of 2026-11-30: during Run plan…'s interview, "Open Build Map" offered "Map this
// project", and that second prompt took the lead off its run. While a project has a Chief of Staff
// run (a lead linked to a live tab, or Run plan…'s "Plan running"), no planning preset is offered,
// in the Build Map, Mission Control or Start: the run's state is, and nothing fills or sends.
describe('during a Chief of Staff run', () => {
  it('the Build Map, Mission Control and Start offer no planning preset, and say what the run is doing', async () => {
    const { w, root, k, sent } = setup();
    w.store.plans.take(NONE);
    w.store.plans.take(SURVEY);
    w.store.cos.setLeads(k, [{ lead: 'kaava-lead', session_id: 2 }]);
    w.feed(working(2));
    w.store.plans.openMap(k);
    const note = await vi.waitFor(() => root.querySelector<HTMLElement>('.bm-empty [data-cos-run]') ?? Promise.reject(new Error('no note yet')), { timeout: 5000, interval: 5 });
    expect(note.textContent).toContain('The Chief of Staff is writing the plan · the lead is working');
    expect(root.querySelector('[data-preset]'), 'a preset during the run').toBeNull();
    w.store.plans.openMission();
    await vi.waitFor(() => expect(root.querySelector('.mc-none-row [data-cos-run]')).not.toBeNull(), { timeout: 5000, interval: 5 });
    expect(root.querySelector('.mc-none-row [data-preset]')).toBeNull();
    w.store.plans.close();
    const m = mount(<Composer store={w.store} actions={w.actions} />);
    unmounts.push(m.unmount);
    w.store.composer.summon();
    byRole(m.root, 'button', 'Start ▾')[0].click();
    await vi.dynamicImportSettled();
    const rows = [...document.querySelectorAll<HTMLElement>('[role="menu"][aria-label="Start"] [role="menuitem"]:not([data-run-plan]) .lbl')].map((e) => e.textContent);
    expect(rows).not.toContain('Map this project');
    expect(rows).toContain('Build a feature');
    expect(sent).toEqual([]);
  });

  it('a lead link to a tab that ended is no run: the presets come back', async () => {
    const { w, root, k } = setup();
    w.store.plans.take(NONE);
    w.store.cos.setLeads(k, [{ lead: 'kaava-lead', session_id: 2 }]);
    w.store.sessions.value = w.store.sessions.peek().map((f) => (f.id === 2 ? { ...f, alive: false } : f));
    w.store.plans.openMap(k);
    expect(labels(await presets(root))[0]).toBe('Create a build plan');
  });
});

describe('Start', () => {
  it('an existing project: the presets first, then the chips; asked for its survey', async () => {
    const { w, planSent } = setup();
    w.store.plans.take(SURVEY);
    const m = mount(<Composer store={w.store} actions={w.actions} />);
    unmounts.push(m.unmount);
    w.store.composer.summon();
    byRole(m.root, 'button', 'Start ▾')[0].click();
    await vi.dynamicImportSettled();
    const rows = [...document.querySelectorAll<HTMLElement>('[role="menu"][aria-label="Start"] [role="menuitem"]:not([data-run-plan]) .lbl')].map((e) => e.textContent);
    expect(rows.slice(0, 6)).toEqual(['Map this project', 'Import my existing plan', 'Pick up where we left off', 'Plan the next milestone', 'Stabilize', 'Build a feature']);
    expect(document.querySelectorAll('[role="menu"][aria-label="Start"] .menu-sep + [role="menuitem"] .lbl')[1].textContent, 'the first is after Run plan…').toBe('Build a feature');
    expect(surveys(planSent)).toEqual([{ type: 'plan_survey', path: APP }]);
  });
});
