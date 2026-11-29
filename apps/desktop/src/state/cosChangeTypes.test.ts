// The change-request and mockups contract on the desktop side (state/cosChangeTypes.ts; task
// CM-A0), over the shared fixture (crates/kaava-ipc/fixtures/cos_change_msgs.json): every message
// is one the mirror names and every enum word one it lists; and today's readers, from before this
// plan, still read what they read (the new fields ignored, the new report kinds `other`, the new
// message types skipped).
import { describe, expect, it } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/cos_change_msgs.json';
import { parseServerMsg } from '../protocol';
import { checkPlan } from './buildmap';
import {
  CAPTURE_REFUSALS, CHANGE_KINDS, CHANGE_REPORT_KINDS, CHANGE_STATES, IMAGE_REFUSALS, INBOX_REFUSALS, INBOX_STATES, LOOK_VERDICTS, MISMATCH_KINDS, MOCKUP_KINDS, MOCKUPS_CLIENT_TYPES, MOCKUPS_SERVER_TYPES, NOTIFY_HOWS, SCORE_AXES, TASK_KINDS, TASK_STATES,
  type ChangeLineFields, type CosStateMockupFields, type GoalChangeFields, type MockupsServerMsg, type PlanChangeFields, type ReviewChangeFields, type ReviewsChangeFields, type TaskChangeFields,
} from './cosChangeTypes';
import { checkCos } from './cosView';
import { checkFrontier } from './frontier';

type O = Record<string, unknown>;
const server = (name: string): O => fixtures.server.find((e) => e.name === name)!.json as unknown as O;
const words = (list: readonly string[], vs: readonly (string | undefined)[]): void => {
  for (const v of vs) if (v !== undefined) expect(list, v).toContain(v);
};

describe('the mirror names every message and word of the fixture', () => {
  it('each client message is one of the new types; each server one is `cos`, `plan` or a new type', () => {
    expect(new Set(fixtures.client.map((e) => e.json.type))).toEqual(new Set(MOCKUPS_CLIENT_TYPES));
    for (const e of fixtures.server) expect(['cos', 'plan', ...MOCKUPS_SERVER_TYPES], e.name).toContain(e.json.type);
    expect(new Set(fixtures.server.map((e) => e.json.type))).toEqual(new Set(['cos', 'plan', ...MOCKUPS_SERVER_TYPES]));
  });

  it("the plan's states, kinds and changes, and the frontier's additions", () => {
    const p = server('plan_changes');
    const plan = p.plan as { tasks: (TaskChangeFields & { state: string })[]; phases: { spec_rev?: number }[] } & PlanChangeFields;
    words(TASK_STATES, plan.tasks.map((t) => t.state));
    words(TASK_KINDS, plan.tasks.map((t) => t.kind));
    words(CHANGE_KINDS, (plan.changes ?? []).map((c) => c.kind));
    words(CHANGE_STATES, (plan.changes ?? []).map((c) => c.state));
    expect(plan.tasks.map((t) => t.state)).toEqual(expect.arrayContaining(['reopened', 'cancelled']));
    expect(plan.phases[0].spec_rev).toBe(2);
    const f = p.frontier as { ready: string[] } & { cancelled: string[]; waits_on_cancelled: { id: string; on: string }[] };
    expect(f.ready.some((r) => f.cancelled.includes(r))).toBe(false);
    expect(f.waits_on_cancelled).toEqual([{ id: 'T08', on: 'T07' }]);
  });

  it("the cos message's lines, reviews, goal and project additions", () => {
    const cos = (server('cos_changes').cos as O) as O & CosStateMockupFields;
    const goal = (cos.goals as (O & GoalChangeFields)[])[0];
    const lines = (goal.reports as { recent: (ChangeLineFields & { kind: string })[] }[]).flatMap((r) => r.recent);
    expect(lines.map((l) => l.kind)).toEqual(['change_plan', 'change_notified', 'rescout', 'change_applied', 'change_plan', 'look_question', 'feasibility']);
    words(CHANGE_REPORT_KINDS, lines.map((l) => l.kind));
    words(NOTIFY_HOWS, lines.flatMap((l) => (l.tickets ?? []).map((t) => t.how)));
    for (const c of lines.flatMap((l) => l.criteria ?? [])) expect(c.score >= 1 && c.score <= 5 && Number.isInteger(c.score), c.name).toBe(true);
    const reviews = goal.reviews as { standards: ReviewChangeFields; spec: ReviewChangeFields } & ReviewsChangeFields;
    words(SCORE_AXES, [...(reviews.standards.scores ?? []), ...(reviews.spec.scores ?? [])].map((s) => s.axis));
    words(LOOK_VERDICTS, (reviews.look ?? []).map((p) => p.verdict));
    expect((reviews.look ?? []).every((p) => typeof p.mockup_found === 'boolean' && typeof p.shot_found === 'boolean')).toBe(true);
    words(CHANGE_STATES, (goal.changes ?? []).map((c) => c.state));
    words(MISMATCH_KINDS, (goal.changes ?? []).flatMap((c) => (c.mismatches ?? []).map((m) => m.kind)));
    words(LOOK_VERDICTS, (goal.look_history ?? []).map((h) => h.verdict));
    words(MOCKUP_KINDS, (cos.mockups ?? []).map((m) => m.kind));
    expect((cos.shots ?? []).some((s) => s.screen === undefined)).toBe(true);
  });

  it('the inbox, image and capture replies', () => {
    const msgs = fixtures.server.filter((e) => (MOCKUPS_SERVER_TYPES as readonly string[]).includes(e.json.type)).map((e) => e.json as unknown as MockupsServerMsg);
    for (const m of msgs) {
      if (m.type === 'inbox_staged') words(INBOX_REFUSALS, [m.refused]), words(MOCKUP_KINDS, [m.kind]);
      if (m.type === 'inbox_state') words(INBOX_STATES, (m.entries ?? []).map((e) => e.state));
      if (m.type === 'image') words(IMAGE_REFUSALS, [m.refused]);
      if (m.type === 'captured') words(CAPTURE_REFUSALS, [m.refused]);
    }
    expect(msgs.length).toBe(fixtures.server.length - 3);
  });
});

describe("today's readers, from before this plan", () => {
  it("read the cos message whole: the new kinds named (CM-B3), their ids and acks kept, the new fields beside them", () => {
    const c = checkCos(server('cos_changes').cos);
    expect(c).not.toBeNull();
    const recent = c!.goals[0].reports.flatMap((r) => r.recent);
    expect(recent.map((l) => l.kind)).toEqual(['change_plan', 'change_notified', 'rescout', 'change_applied', 'change_plan', 'look_question', 'feasibility']);
    expect(checkCos({ ...(server('cos_changes').cos as O), goals: [{ slug: 'g', reports: [{ lead: 'l', state: 'fresh', recent: [{ kind: 'something_new' }] }] }] })!.goals[0].reports[0].recent[0].kind).toBe('other');
    expect(recent.filter((l) => l.ack).map((l) => l.id)).toEqual(['C1', 'Q4']);
    expect(c!.goals[0].reviews.spec?.file).toBe('docs/cos/settings-page/reviews/spec.md');
    expect(checkCos(server('cos_mockups_error').cos)).not.toBeNull();
  });

  it("read the plan's frontier with its additions ignored", () => {
    const f = checkFrontier(server('plan_changes').frontier);
    expect(f?.ready).toEqual(['T05', 'T09', 'T10']);
    expect(f?.blocked.length).toBe(4);
  });

  it('read a plan with the two new states, now that the Build Map names them (CM-B3; the phone too)', () => {
    // The Build Map checks a plan whole, and a state it doesn't name refuses it (buildmap.test.ts):
    // CM-B3 lists `reopened` and `cancelled`, so the plan is read, its states kept as they are.
    const p = checkPlan(server('plan_changes').plan);
    expect(p).not.toBeNull();
    expect(p!.tasks.filter((t) => t.state === 'reopened' || t.state === 'cancelled').map((t) => t.id)).toEqual(['T04', 'T05', 'T06', 'T07']);
    expect(checkPlan({ ...(server('plan_changes').plan as O), tasks: [{ id: 'X', phase: 'S1', name: 'x', state: 'paused' }] })).toBeNull();
  });

  it('skip the new message types (no envelope known), and take `cos` and `plan` as before', () => {
    for (const e of fixtures.server) {
      const got = parseServerMsg(JSON.stringify(e.json));
      if ((MOCKUPS_SERVER_TYPES as readonly string[]).includes(e.json.type)) expect(got, e.name).toBeNull();
      else expect(got, e.name).not.toBeNull();
    }
  });
});
