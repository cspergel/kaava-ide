// @vitest-environment jsdom
// Smart mode's UI (the Chief of Staff plan, Part S): Team Builder's Models: Fixed · Smart row
// (ui/SmartLead.tsx), the Build Map's Spend view (ui/CosSpend.tsx), and a routing ledger offer's
// Accept (ui/briefTweak.ts `withNote`): opt-in per lead, Fixed the default; Smart only with per-agent
// models and for a lead without a tab; the allowlist and budget edit the tree only; the budget's
// marks; Ask the lead to wrap up fills the composer and sends nothing; Read its spawns sends one
// `spawn_facts` and shows the reply with its honest comparison.
import { signal } from '@preact/signals';
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/smart_msgs.json';
import type { RunsLink, TeamNode, TeamSpec } from '../runs';
import type { LeadReport } from '../state/cosView';
import type { Store } from '../state/store';
import { byRole, mount } from '../testing/render';
import { CosSpend, spendCounters } from './CosSpend';
import { withNote } from './briefTweak';
import { budgetOf, SmartLead, toggle } from './SmartLead';

let unmount: (() => void) | null = null;
afterEach(() => {
  unmount?.();
  unmount = null;
});

const choose = (el: Element, value: string): void => {
  (el as HTMLSelectElement).value = value;
  el.dispatchEvent(new Event('change', { bubbles: true }));
};
const lead = (patch: Partial<TeamNode> = {}): TeamNode => ({ label: 'Supervisor lead', subagents: ['impl 1'], role: 'team_lead', ...patch });

describe("Team Builder's Smart row", () => {
  // E2E run 3: a flat tree (every small run) has no team lead, so Smart was out of reach.
  it("is the lead's own too in a Chief of Staff team: its tab is no bar, per-agent models still are", () => {
    const set = vi.fn();
    const main = { label: 'Chief of Staff', subagents: ['impl 1'], tab: true } as TeamNode;
    const m = mount(<SmartLead node={main} files set={set} main />);
    unmount = m.unmount;
    const sel = m.root.querySelector('select')!;
    expect(sel.disabled).toBe(false);
    expect(sel.title).toContain('routing brief in its build prompt');
    choose(sel, 'smart');
    expect(set).toHaveBeenCalledWith({ models: 'smart' });
    m.unmount();
    const off = mount(<SmartLead node={main} files={false} set={set} main />);
    unmount = off.unmount;
    expect(off.root.querySelector('select')!.disabled, 'without per-agent models').toBe(true);
  });

  it('is Fixed by default and turns Smart only on a choice, editing the tree only', () => {
    const set = vi.fn();
    const m = mount(<SmartLead node={lead()} files set={set} />);
    unmount = m.unmount;
    const sel = byRole(m.root, 'combobox', 'Supervisor lead: models')[0] ?? m.root.querySelector('select')!;
    expect((sel as HTMLSelectElement).value).toBe('fixed');
    expect(m.root.textContent).not.toContain('Allowed');
    choose(sel, 'smart');
    expect(set).toHaveBeenCalledWith({ models: 'smart' });
    choose(sel, 'fixed');
    expect(set).toHaveBeenLastCalledWith({ models: undefined });
  });

  it('offers Smart only with per-agent models and for a lead without a tab', () => {
    for (const [files, tab] of [[false, false], [true, true]] as const) {
      const m = mount(<SmartLead node={lead({ tab })} files={files} set={() => {}} />);
      expect(m.root.querySelector('select')!.disabled, `files ${files}, tab ${tab}`).toBe(true);
      m.unmount();
    }
    // A Smart lead the team can't carry says why.
    const m = mount(<SmartLead node={lead({ models: 'smart' })} files={false} set={() => {}} />);
    unmount = m.unmount;
    expect(m.root.querySelector('.st-warn')?.textContent).toContain('Smart needs Per-agent models');
  });

  it('edits the allowlist (the default ticked) and the budget', () => {
    const set = vi.fn();
    const m = mount(<SmartLead node={lead({ models: 'smart' })} files set={set} />);
    unmount = m.unmount;
    const box = (name: string): HTMLInputElement => m.root.querySelector<HTMLInputElement>(`input[aria-label="Supervisor lead: allow ${name}"]`)!;
    expect(['haiku', 'sonnet', 'opus', 'fable'].map((x) => box(x).checked)).toEqual([true, true, true, false]);
    box('opus').checked = false;
    box('opus').dispatchEvent(new Event('change', { bubbles: true }));
    expect(set).toHaveBeenLastCalledWith({ allowed: ['haiku', 'sonnet'] });
    const budget = m.root.querySelector<HTMLInputElement>('input[aria-label="Supervisor lead: token budget"]')!;
    budget.value = '600,000';
    budget.dispatchEvent(new Event('input', { bubbles: true }));
    expect(set).toHaveBeenLastCalledWith({ budget: 600_000 });
    expect([budgetOf(''), budgetOf('0'), budgetOf('-5'), budgetOf('1.5'), budgetOf('2_000_000_000')]).toEqual([undefined, undefined, undefined, undefined, 1_000_000_000]);
    expect(toggle(['haiku'], 'haiku', false)).toBeUndefined();
    expect(toggle(undefined, 'fable', true)).toEqual(['fable']);
  });
});

function store(): { s: Store; plays: unknown[] } {
  const plays: unknown[] = [];
  const s = {
    usage: { state: signal({ sessions: [{ session_id: 7, tokens_window: 120_000 }] }) },
    plans: { close: () => {} },
    composer: { summon: () => {}, play: (x: unknown) => plays.push(x) },
  } as unknown as Store;
  return { s, plays };
}
const runs = (team: TeamSpec, sent: unknown[]): RunsLink =>
  ({ playbooks: signal([{ id: 'p', name: 'T', builtin: false, updated: 1, steps: [], team }]), smartOn: signal(true), spawns: signal(null), send: (m: unknown) => sent.push(m) }) as unknown as RunsLink;
const report = (name: string, spend?: unknown): LeadReport => ({ lead: name, state: 'fresh', final_seen: false, recent: [], bad_lines: 0, ...(spend ? { spend } : {}) }) as LeadReport;
const team = (n: Partial<TeamNode>): TeamSpec => ({ name: 'T', lead: { label: 'Lead', subagents: [], tab: true }, teams: [lead(n)], limits: { total: 8, parallel: 3 }, agent_files: true });

describe('the Spend view', () => {
  it('shows each lead\'s spend and budget; at 100 % its wrap-up fills the composer and sends nothing', () => {
    const sent: unknown[] = [];
    const { s, plays } = store();
    const over = { ...fixtures.lead_spend, tokens: 600_000 };
    const m = mount(<CosSpend store={s} runs={runs(team({ models: 'smart', budget: 600_000, allowed: ['haiku', 'sonnet'] }), sent)} folder="C:\\Work\\App" reports={[report('kaava-supervisor-lead', over)]} tabs={new Map()} lead={3} />);
    unmount = m.unmount;
    expect(m.root.textContent).toContain('kaava-supervisor-lead: est. 600k tokens · 9 agents: 3 haiku / 4 sonnet / 2 opus');
    expect(m.root.querySelector('[data-mark]')?.getAttribute('data-mark')).toBe('over');
    expect(m.root.textContent).toContain('kaava-supervisor-lead used opus; allowed: haiku, sonnet');
    byRole(m.root, 'button', 'Ask the lead to wrap up')[0].click();
    expect(plays).toHaveLength(1);
    expect(JSON.stringify(plays[0])).toContain('Wrap up');
    expect(sent, 'a fill, never a send').toEqual([]);
  });

  it('reads its spawns once on the click, and says where they and the reports disagree', () => {
    const sent: unknown[] = [];
    const r = runs(team({ models: 'smart' }), sent);
    const { s } = store();
    const m = mount(<CosSpend store={s} runs={r} folder="C:\\Work\\App" reports={[report('kaava-supervisor-lead', { ...fixtures.lead_spend, models: [{ model: 'opus', n: 9 }] })]} tabs={new Map()} lead={3} />);
    unmount = m.unmount;
    const before = spendCounters.renders;
    expect(sent).toEqual([]);
    byRole(m.root, 'button', 'Read its spawns')[0].click();
    expect(sent).toEqual([{ type: 'spawn_facts', session_id: 3 }]);
    expect(m.root.textContent).toContain('Reading…');
    r.spawns.value = { ...fixtures.server.find((e) => e.name === 'spawn_facts')!.json, session_id: 3 };
    expect(m.root.textContent).toContain('T02 cache schema');
    expect(m.root.textContent).toContain('seen haiku · not reported');
    expect(m.root.textContent).toContain('and 2 older');
    expect(spendCounters.renders - before).toBeLessThanOrEqual(3);
  });

  it("stands in the lead tab's usage where the reports give no tokens, and shows nothing without spawns or a Smart lead", () => {
    const { s } = store();
    const m = mount(<CosSpend store={s} runs={runs(team({ models: 'smart' }), [])} folder="C:\\Work\\App" reports={[report('kaava-supervisor-lead')]} tabs={new Map([['kaava-supervisor-lead', 7]])} />);
    expect(m.root.textContent).toContain("est. 120k tokens (its tab's usage)");
    m.unmount();
    const n = mount(<CosSpend store={s} runs={runs(team({}), [])} folder="C:\\Work\\App" reports={[report('kaava-supervisor-lead')]} tabs={new Map()} />);
    unmount = n.unmount;
    expect(n.root.querySelector('[data-spend]')).toBeNull();
  });
});

describe("a routing ledger offer's Accept", () => {
  it("adds its line to that one lead's notes only", () => {
    const t: TeamSpec = { ...team({}), teams: [lead({ label: 'Supervisor lead' }), lead({ label: 'Desktop lead' })] };
    const out = withNote(t, 'team_lead', 'Start size M tickets on sonnet.', 'kaava-supervisor-lead')!;
    expect(out.teams.map((n) => n.notes)).toEqual(['Start size M tickets on sonnet.', undefined]);
    expect(withNote(t, 'team_lead', 'x', 'kaava-nobody'), 'no such lead: none').toBeNull();
    expect(withNote(t, 'team_lead', 'x')!.teams.every((n) => n.notes === 'x'), "a retro's: every node of the role").toBe(true);
  });
});
