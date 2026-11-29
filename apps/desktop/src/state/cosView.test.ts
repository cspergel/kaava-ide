// The Chief of Staff's message checked whole and its words (state/cosView.ts), over the shared
// fixture (crates/kaava-ipc/fixtures/cos_msgs.json): CS4 (never invents), CS10 (honest lateness,
// exactly at twice the heartbeat, never while nothing runs), CS13 (an ack card only from `"ack":
// true`; Effect only from 2 runs), the pack's freshness per ticket, the log's lint, the citation count.
import { describe, expect, it } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/cos_msgs.json';
import { lintWords } from '../ui/CosLog';
import { citeWords } from '../ui/ReviewAxes';
import { acks, checkCos, cosOf, effectWords, fillAt, goalOf, leadNow, leadWords, say, scouted, WAITS, waitsLine, type LeadReport } from './cosView';
import { LEEWAY } from './cosPrompts';

const raw = (name: string): Record<string, unknown> => (fixtures.server.find((e) => e.name === name)!.json as { cos: Record<string, unknown> }).cos;
const COS = checkCos(raw('cos'))!;
const clock = (at: number): string => new Date(at).toISOString().slice(11, 16);

describe('checkCos', () => {
  it('reads the full fixture whole, and the empty one', () => {
    expect(COS).not.toBeNull();
    expect(COS.settings).toEqual({ leeway: 'plan', heartbeat_min: 10 });
    expect(COS.goals[0].reports.map((r) => [r.lead, r.state])).toEqual([
      ['kaava-supervisor-lead', 'fresh'],
      ['kaava-desktop-lead', 'late'],
      ['kaava-lead', 'ended_no_final'],
      ['kaava-docs-lead', 'none'],
    ]);
    expect(COS.goals[0].reports[0].recent.map((l) => l.kind)).toEqual(['started', 'done', 'scope', 'replan', 'other']);
    expect(COS.pack.map((p) => p.freshness)).toEqual(['stale', 'fresh', 'unchecked']);
    const empty = checkCos(raw('cos_empty'))!;
    expect(empty).toMatchObject({ goals: [], pack: [], offers: [], merges: [], effect: [], found: false, settings: { heartbeat_min: 10 } });
  });

  it('refuses a field of the wrong kind anywhere, and keeps what it does not know as unknown', () => {
    const bad = (f: (c: any) => void): boolean => {
      const c = JSON.parse(JSON.stringify(raw('cos')));
      f(c);
      return checkCos(c) === null;
    };
    expect(bad((c) => (c.at = '1'))).toBe(true);
    expect(bad((c) => (c.goals[0].reports[0].recent[0].running = -1))).toBe(true);
    expect(bad((c) => (c.goals[0].reviews.standards.findings[0].text = 4))).toBe(true);
    expect(bad((c) => (c.pack.sections[0].claims = 'x'))).toBe(true);
    expect(bad((c) => (c.effect[0].level = 'yolo'))).toBe(true);
    expect(bad((c) => (c.settings.leeway = 'yolo'))).toBe(true); // a level decides what waits: never guessed
    const c = JSON.parse(JSON.stringify(raw('cos')));
    c.goals[0].reports[0].recent[0].kind = 'teleported';
    c.goals[0].reports[0].state = 'drifting';
    c.goals[0].reviews.standards.findings[0].severity = 'dire';
    c.offers[0].kind = 'novel';
    const k = checkCos(c)!;
    expect(k.goals[0].reports[0].recent[0].kind).toBe('other');
    expect(k.goals[0].reports[0].state).toBe('unknown');
    expect(k.goals[0].reviews.standards!.findings[0].severity).toBe('unknown');
    expect(k.offers[0].kind).toBe('unknown');
    expect(checkCos(null)).toBeNull();
  });

  it('checks a message object once (cosOf)', () => {
    const r = raw('cos');
    expect(cosOf(r)).toBe(cosOf(r));
    expect(cosOf(undefined)).toBeNull();
  });
});

describe('lateness (CS10: computed when drawn, against the event clock)', () => {
  const r: LeadReport = { lead: 'L', last_at: 1_000_000, state: 'fresh', final_seen: false, recent: [], bad_lines: 0, running: 1 };
  const N = 10;
  it('goes late exactly at twice the heartbeat, while work runs', () => {
    expect(leadNow(r, 1_000_000 + 2 * N * 60_000 - 1, N, true)).toBe('fresh');
    expect(leadNow(r, 1_000_000 + 2 * N * 60_000, N, true)).toBe('late');
  });
  it('is never late while nothing runs, and keeps what the supervisor said otherwise', () => {
    expect(leadNow(r, 1_000_000 + 99 * 60 * 60_000, N, false)).toBe('fresh');
    for (const state of ['late', 'none', 'ended_no_final'] as const) expect(leadNow({ ...r, state }, 0, N, false)).toBe(state);
  });
  it('says each state in words', () => {
    expect(leadWords(r, 'fresh', clock)).toBe(`last report ${clock(1_000_000)}`);
    expect(leadWords(r, 'late', clock)).toBe(`report late (no line since ${clock(1_000_000)})`);
    expect(leadWords(r, 'none', clock)).toBe('no reports yet');
    expect(leadWords(r, 'ended_no_final', clock)).toBe('ended without a final report');
  });
});

describe('the pack, the log, the reviews', () => {
  it('marks a ticket stale, scouted or not scouted from its context sections', () => {
    expect(scouted(['interfaces#cache', 'commands#tests'], COS.pack)).toEqual({ state: 'stale', words: 'stale · 2 cited files changed since a1b2c3d', sections: ['interfaces'] });
    expect(scouted(['commands#tests'], COS.pack).words).toBe('scouted ✓');
    expect(scouted(['pitfalls'], COS.pack).state).toBe('unchecked');
    expect(scouted(['rules', 'commands'], COS.pack)).toEqual({ state: 'unscouted', words: 'not scouted · rules missing', sections: ['rules'] });
    expect(scouted([], COS.pack).words).toBe('not scouted');
  });
  it("counts the log's lint, quietly", () => {
    expect(lintWords(COS.log)).toEqual(['1 undated claim', '1 page not in index.md', '1 strikethrough with no "superseded" link', '2 claims in the present tense ("currently", "now")']);
    expect(lintWords(checkCos(raw('cos_empty'))!.log)).toEqual([]);
  });
  it("counts the reports that cite the pack (Kaava's check), from the text", () => {
    expect(citeWords(COS.goals[0])).toBe('1 of 2 reports cite the pack; T02 cites none');
  });
  it('finds the goal by the plan folder, else the only one', () => {
    expect(goalOf(COS, 'docs/cos/offline-reading')?.slug).toBe('offline-reading');
    expect(goalOf(COS)?.slug).toBe('offline-reading');
    expect(goalOf({ ...COS, goals: [...COS.goals, { ...COS.goals[0], slug: 'b' }] }, 'docs/cos/x')).toBeUndefined();
  });
});

describe('leeway (CS13)', () => {
  it('makes an Acknowledge card only from a line that says "ack": true, and not once a later line carries its id', () => {
    const g = COS.goals[0];
    expect(acks(g).cards.map((c) => [c.lead, c.id, c.kind])).toEqual([['kaava-supervisor-lead', 'R12', 'scope']]);
    const later = { ...g, reports: [{ ...g.reports[0], recent: [...g.reports[0].recent, { ...g.reports[0].recent[2], ack: false }] }] };
    expect(acks(later).cards).toEqual([]);
  });
  // E2E run 2 (2026-11-28): a budget request (B01) had no card: "ack B01" had to be typed.
  it('makes a card for every line with an id whose kind waits at the level, R*, B* and the rest', () => {
    const g = COS.goals[0];
    const base = g.reports[0].recent[0];
    const line = (kind: (typeof base)['kind'], id: string) => ({ ...base, kind, id, ack: false, outcome: kind });
    const recent = [line('budget', 'B01'), line('replan', 'R02'), line('scope', 'S03'), line('outside', 'O04'), line('done', 'D05')];
    const at = (level: 'ask' | 'plan' | 'goal') => acks({ ...g, reports: [{ ...g.reports[0], recent }] }, level).cards.map((c) => c.id);
    expect(at('ask')).toEqual(['B01', 'R02', 'S03', 'O04']);
    expect(at('plan')).toEqual(['B01', 'S03', 'O04']);
    expect(at('goal')).toEqual(['B01', 'O04']);
    // A change: its change_plan waits at Ask always, at Plan, then go only when it cancels a ticket, at Goal-level never; a look question at every level.
    const ch = [{ ...line('change_plan', 'C1'), cancelled: [] }, { ...line('change_plan', 'C2'), cancelled: ['T07'] }, line('look_question', 'Q4')];
    const at2 = (level: 'ask' | 'plan' | 'goal') => acks({ ...g, reports: [{ ...g.reports[0], recent: ch }] }, level).cards.map((c) => c.id);
    expect([at2('ask'), at2('plan'), at2('goal')]).toEqual([['C1', 'C2', 'Q4'], ['C2', 'Q4'], ['Q4']]);
    // As the supervisor's Leeway::waits_line (cos_change_contract.rs's cases): at Plan, then go a
    // change_plan also waits when it reopens a merged ticket (`done`, or with a `merged` commit);
    // without the plan only the cancellations decide.
    const tasks = [{ id: 'T01', state: 'done' }, { id: 'T02', state: 'reopened', merged: 'abc' }, { id: 'T03', state: 'working' }];
    const cases: Array<[{ reopened: string[]; cancelled: string[]; added: string[] }, [boolean, boolean, boolean]]> = [
      [{ reopened: [], cancelled: ['T03'], added: [] }, [true, true, false]],
      [{ reopened: ['T01'], cancelled: [], added: [] }, [true, true, false]],
      [{ reopened: ['T02'], cancelled: [], added: [] }, [true, true, false]],
      [{ reopened: ['T03'], cancelled: [], added: ['T09'] }, [true, false, false]],
      [{ reopened: [], cancelled: [], added: ['T09'] }, [true, false, false]],
      [{ reopened: ['T99'], cancelled: [], added: [] }, [true, false, false]],
    ];
    for (const [fields, want] of cases) {
      const l = { kind: 'change_plan' as const, ...fields };
      expect([fields, (['ask', 'plan', 'goal'] as const).map((lv) => waitsLine(lv, l, tasks))]).toEqual([fields, want]);
    }
    expect(waitsLine('plan', { kind: 'change_plan', reopened: ['T01'], cancelled: [] })).toBe(false);
    expect(waitsLine('plan', { kind: 'change_plan', reopened: [], cancelled: ['T03'] })).toBe(true);
    for (const lv of ['ask', 'plan', 'goal'] as const) {
      expect([lv, waitsLine(lv, { kind: 'look_question' }, tasks), waitsLine(lv, { kind: 'feasibility' }, tasks), waitsLine(lv, { kind: 'change_applied' }, tasks)]).toEqual([lv, true, false, false]);
    }
    // acks makes the card from it: a reopened merged ticket's change_plan waits at Plan, then go.
    const reopens = [{ ...line('change_plan', 'C5'), reopened: ['T02'], cancelled: [] }, { ...line('change_plan', 'C6'), reopened: ['T03'], cancelled: [] }];
    const at3 = (level: 'ask' | 'plan' | 'goal', t?: typeof tasks) => acks({ ...g, reports: [{ ...g.reports[0], recent: reopens }] }, level, t).cards.map((c) => c.id);
    expect([at3('ask', tasks), at3('plan', tasks), at3('goal', tasks), at3('plan')]).toEqual([['C5', 'C6'], ['C5'], [], []]);
    // The build prompt's leeway line names the build's kinds; a change's two are the change prompt's and the role bodies' (the change-requests plan, §2.4).
    for (const [lv, kinds] of Object.entries(WAITS)) expect(kinds.filter((k) => k !== 'change_plan' && k !== 'look_question').sort()).toEqual([...LEEWAY[lv as 'ask'].waits].sort());
    expect(WAITS.ask).toContain('change_plan');
    for (const kinds of Object.values(WAITS)) expect(kinds).toContain('look_question');
    // Answered (a later line carries its id without ack): no card.
    expect(acks({ ...g, reports: [{ ...g.reports[0], recent: [...recent, line('heartbeat', 'B01')] }] }, 'goal').cards.map((c) => c.id)).toEqual(['O04']);
  });
  it('shows a line that went ahead without its Acknowledge', () => {
    const g = COS.goals[0];
    const m = { ...g, reports: [{ ...g.reports[0], recent: [{ ...g.reports[0].recent[3], mismatch: true }] }] };
    expect(acks(m).mismatches.map((c) => c.id)).toEqual(['R13']);
  });
  it('says the Effect from 2 runs of a level, never from fewer', () => {
    expect(effectWords(COS.effect[0])).toBe('Plan, then go: median 38 min to merge · est. 140k tokens/ticket · rework 10 % (3 runs)');
    expect(effectWords({ ...COS.effect[0], runs: 1 })).toBeNull();
    expect(effectWords({ ...COS.effect[0], tokens: undefined, est: false, median_merge_ms: undefined })).toBe('Plan, then go: rework 10 % (3 runs)');
  });
});

describe('composer fills (R2)', () => {
  it('puts the caret where ▌ was, and the texts are the plan’s', () => {
    expect(fillAt(say.status('L', false))).toEqual({ text: 'Report status for your tickets in your report file: ', caret: [52, 52] });
    expect(say.nudge(['T05', 'T06'])).toBe('T05 and T06 are ready (their blockers merged). Start them within the limits.');
    expect(say.ack('R12')).toBe('ack R12');
    expect(fillAt(say.decline('R12')).text).toBe('no R12: ');
  });
});
