// Change requests (state/changes.ts; docs/plans/2026-11-29-change-requests-and-mockups.md, §2.4,
// §3.1, §4.2; CM11): the change-request prompt's golden text at each leeway level and for a look-only
// change, its length with 10 attachments, the id Kaava proposes, the goal's change fields checked
// whole over the contract's fixture, the header chip's three states, the mismatches in words, and
// the look history as counts.
import { describe, expect, it } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/cos_change_msgs.json';
import { attachmentsText, changeChip, changePrompt, goalChanges, lookLine, mismatchWords, nextChangeId, noteSent, sentChange, sentOf, type Attachment, type ChangeAsk } from './changes';

const COS = (fixtures.server.find((e) => e.name === 'cos_changes')!.json as { cos: { goals: Record<string, unknown>[] } }).cos;
const GOAL = COS.goals[0];
const lines = (GOAL.reports as { recent: { kind: string; id?: string; change?: string }[] }[]).flatMap((r) => r.recent);
const ATT: Attachment = { path: 'C:\\Kaava\\data\\inbox\\p-3f2a\\20261129-140200-a1b2c3d4.png', screen: 'themes', replaces: 'themes', sha256: 'a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90' };
const ask = (over: Partial<ChangeAsk> = {}): ChangeAsk => ({ n: 1, kind: 'scope_cut', folder: 'docs/cos/settings-page', what: 'drop the font picker', touched: ['T06'], attachments: [], leeway: 'plan', rev: 1, ...over });

describe('the change-request prompt (§4.2; golden texts per level, CM11)', () => {
  it('at Ask, the change_plan always waits', () => {
    expect(changePrompt(ask({ leeway: 'ask' }))).toMatchInlineSnapshot(`"Change C1 (scope cut) to the goal in docs/cos/settings-page, from me: "drop the font picker". I think these tickets are touched: T06. Look nothing up outside this project. Do this in order: (1) nothing to copy; (2) write docs/cos/settings-page/changes/C1.md (front matter id, at, kind, rev, state; Request, Attachments, Decision); (3) decide what is affected and append one change_plan line to your report file ({"kind": "change_plan", "id": "C1", "change": "C1", "rev": 2, "ack": true, "outcome": "…", "reopened": [], "added": [], "cancelled": [], "resplit": [{"from": "…", "into": []}], "unaffected": 0}); wait for "ack C1" or "no C1: …" before going on; (4) copy spec.md to spec-revs/rev-1.md unchanged, then write rev 2 with its Revisions line, never deleting superseded text; (5) sort the tickets in docs/BUILD-PLAN.md: unaffected carry on; affected ones revised, reopened (with a "## Change C1" section) or cancelled with a why; re-splits with split_from and split_into; new ones with after edges; add the plan's changes entry; (6) through each team lead, stop the implementers of cancelled tickets; let reopened ones finish and re-brief them, or stop them if their work no longer applies; report change_notified; (7) have the scouts refresh the touched pack sections (rescout); (8) append change_applied."`);
  });

  it('at Plan, then go, it waits only when it cancels a ticket or reopens a merged one', () => {
    expect(changePrompt(ask({ leeway: 'plan' }))).toMatchInlineSnapshot(`"Change C1 (scope cut) to the goal in docs/cos/settings-page, from me: "drop the font picker". I think these tickets are touched: T06. Look nothing up outside this project. Do this in order: (1) nothing to copy; (2) write docs/cos/settings-page/changes/C1.md (front matter id, at, kind, rev, state; Request, Attachments, Decision); (3) decide what is affected and append one change_plan line to your report file ({"kind": "change_plan", "id": "C1", "change": "C1", "rev": 2, "ack": true, "outcome": "…", "reopened": [], "added": [], "cancelled": [], "resplit": [{"from": "…", "into": []}], "unaffected": 0}); "ack": true and wait for "ack C1" or "no C1: …" only if it cancels a ticket or reopens a merged one; else no "ack", go on; (4) copy spec.md to spec-revs/rev-1.md unchanged, then write rev 2 with its Revisions line, never deleting superseded text; (5) sort the tickets in docs/BUILD-PLAN.md: unaffected carry on; affected ones revised, reopened (with a "## Change C1" section) or cancelled with a why; re-splits with split_from and split_into; new ones with after edges; add the plan's changes entry; (6) through each team lead, stop the implementers of cancelled tickets; let reopened ones finish and re-brief them, or stop them if their work no longer applies; report change_notified; (7) have the scouts refresh the touched pack sections (rescout); (8) append change_applied."`);
  });

  it('at Goal-level, it goes on', () => {
    expect(changePrompt(ask({ leeway: 'goal' }))).toMatchInlineSnapshot(`"Change C1 (scope cut) to the goal in docs/cos/settings-page, from me: "drop the font picker". I think these tickets are touched: T06. Look nothing up outside this project. Do this in order: (1) nothing to copy; (2) write docs/cos/settings-page/changes/C1.md (front matter id, at, kind, rev, state; Request, Attachments, Decision); (3) decide what is affected and append one change_plan line to your report file ({"kind": "change_plan", "id": "C1", "change": "C1", "rev": 2, "ack": true, "outcome": "…", "reopened": [], "added": [], "cancelled": [], "resplit": [{"from": "…", "into": []}], "unaffected": 0}); no "ack": go on; (4) copy spec.md to spec-revs/rev-1.md unchanged, then write rev 2 with its Revisions line, never deleting superseded text; (5) sort the tickets in docs/BUILD-PLAN.md: unaffected carry on; affected ones revised, reopened (with a "## Change C1" section) or cancelled with a why; re-splits with split_from and split_into; new ones with after edges; add the plan's changes entry; (6) through each team lead, stop the implementers of cancelled tickets; let reopened ones finish and re-brief them, or stop them if their work no longer applies; report change_notified; (7) have the scouts refresh the touched pack sections (rescout); (8) append change_applied."`);
  });

  it('look only, with a mockup: one design-pass ticket, the mockup copied, its feasibility judged', () => {
    expect(changePrompt(ask({ n: 2, kind: 'design', what: 'themes follow the new mockup', touched: [], attachments: [ATT], leeway: 'goal', lookOnly: ['themes'], rev: 2 }))).toMatchInlineSnapshot(`
      "Change C2 (design change) to the goal in docs/cos/settings-page, from me: "themes follow the new mockup". Attachments in C:\\Kaava\\data\\inbox\\p-3f2a\\: 20261129-140200-a1b2c3d4.png (themes, replaces themes, sha256 a1b2c3d4e5f6…). Look nothing up outside this project, except the attached files. Do this in order: (1) copy the attachments into docs/cos/mockups/ as YYYY-MM-DD-<screen>.<ext> and add them to its index.md (\`\`\`kaava-mockups: {"v": 1, "mockups": [{"screen": "…", "file": "mockups/YYYY-MM-DD-….png", "added": "YYYY-MM-DD", "change": "C1", "source": "chatgpt"}]}), a replaced one marked superseded_by, never removed; (2) write docs/cos/settings-page/changes/C2.md (front matter id, at, kind, rev, state; Request, Attachments, Decision); (3) decide what is affected and append one change_plan line to your report file ({"kind": "change_plan", "id": "C2", "change": "C2", "rev": 2, "ack": true, "outcome": "…", "reopened": [], "added": [], "cancelled": [], "resplit": [{"from": "…", "into": []}], "unaffected": 0}); no "ack": go on; (4) copy spec.md to spec-revs/rev-2.md unchanged, then write rev 3 with its Revisions line, never deleting superseded text; (5) look only: add one ticket of kind design_pass, mockups [themes], after the tickets that built them, its Goal "make themes match the mockups; no behaviour changes"; change no other ticket; add the plan's changes entry; (6) through each team lead, stop the implementers of cancelled tickets; let reopened ones finish and re-brief them, or stop them if their work no longer applies; report change_notified; (7) have the scouts refresh the touched pack sections (rescout); (8) append change_applied.

      Before a ticket is built on a new mockup, judge its feasibility here in one \`feasibility\` line: "id" F<n>, "screen", "mockup", "criteria" (effort, platform, states, assets, design_system: each a "name", a "score" 1-5 and a one-line "reason") and "gaps"; a low score is a \`look_question\` with the gaps."
    `);
  });

  it('stays under 3 000 characters with 10 attachments and a 100-character request', () => {
    const t = changePrompt(ask({ what: 'x'.repeat(100), touched: ['T05', 'T06'], attachments: Array.from({ length: 10 }, (_, i) => ({ ...ATT, path: ATT.path.replace('140200', `1402${String(i).padStart(2, '0')}`) })) }));
    expect(t.length).toBeLessThan(3000);
    expect(t.match(/sha256 a1b2c3d4e5f6…/g)).toHaveLength(10);
  });

  it('names no /model or /effort and asks for nothing outside the project but the attachments', () => {
    for (const leeway of ['ask', 'plan', 'goal'] as const) {
      const t = changePrompt(ask({ leeway, attachments: [ATT] }));
      expect(t).not.toMatch(/\/model\b|\/effort\b/);
      expect(t).toContain('Look nothing up outside this project, except the attached files.');
    }
    expect(changePrompt(ask())).toContain('Look nothing up outside this project.');
  });

  it("names the attachments' folder once, then each file, its screen, what it replaces, its hash", () => {
    expect(attachmentsText([ATT, { ...ATT, path: ATT.path.replace('a1b2c3d4.png', '0f1e2d3c.html'), screen: 'account-narrow', replaces: undefined, sha256: '0f1e2d3c4b5a6978' + '0'.repeat(48) }])).toBe(
      'in C:\\Kaava\\data\\inbox\\p-3f2a\\: 20261129-140200-a1b2c3d4.png (themes, replaces themes, sha256 a1b2c3d4e5f6…); 20261129-140200-0f1e2d3c.html (account-narrow, sha256 0f1e2d3c4b5a…)',
    );
  });
});

describe('the id Kaava proposes', () => {
  it("is one past the highest in the plan's changes and the lead's lines", () => {
    expect(nextChangeId(['C1', 'C2', undefined, 'Q4'])).toBe('C3');
    expect(nextChangeId([])).toBe('C1');
    expect(nextChangeId(['C9', 'C10'])).toBe('C11');
  });
});

describe("the goal's change fields", () => {
  it('are read whole from the fixture, an unknown word as unknown', () => {
    const g = goalChanges(GOAL)!;
    expect(g.changes.map((c) => [c.id, c.state])).toEqual([['C2', 'replanning'], ['C1', 'applied']]);
    expect(g.spec_rev?.rev).toBe(2);
    expect(g.dangling).toEqual([{ task: 'T09', change: 'C9' }]);
    expect(goalChanges({ ...GOAL, changes: [{ id: 'C7', state: 'paused', kind: 'vibes' }] })!.changes[0]).toMatchObject({ state: 'unknown', kind: 'unknown' });
  });

  it('refuse the lot when one field is of the wrong kind (never half-shown)', () => {
    expect(goalChanges({ ...GOAL, changes: [{ id: 'C1', reopened: 'T05' }] })).toBeNull();
    expect(goalChanges({ ...GOAL, spec_rev: { rev: '2' } })).toBeNull();
    expect(goalChanges({ ...GOAL, look_history: [{ screen: 'x', at: 1, verdict: 'close' }] })).toBeNull();
  });

  it('say a mismatch in words, never fixed', () => {
    const c1 = goalChanges(GOAL)!.changes.find((c) => c.id === 'C1')!;
    expect(mismatchWords(c1)).toEqual(['C1 says 2 added; the plan has 1 (T09)']);
  });

  it('give the look history as counts, never a percentage', () => {
    const h = goalChanges(GOAL)!.look_history;
    expect(lookLine('themes', h)).toBe('themes: differs (5) → close (2) · 2 reviews');
    expect(lookLine('settings', h)).toBe('settings: matches · 1 review');
    expect(lookLine('login', h)).toBeNull();
  });
});

describe('the header chip (§2.4)', () => {
  const g = goalChanges(GOAL)!;
  it('says re-planning between a change_plan and its change_applied', () => {
    expect(changeChip(g, lines, new Map())).toBe('C2 · re-planning');
  });

  it("says the newest entry's counts once it is applied", () => {
    const applied = { ...g, changes: g.changes.map((c) => ({ ...c, state: 'applied' as const })) };
    expect(changeChip(applied, [...lines, { kind: 'change_applied', change: 'C2' }], new Map())).toBe('Spec rev 2 · 1 added');
    expect(changeChip({ ...applied, changes: applied.changes.filter((c) => c.id === 'C1') }, lines.slice(0, 4), new Map())).toBe('Spec rev 2 · 2 reopened · 1 added · 1 cancelled · 1 re-split');
  });

  it('says "sent · waiting for the lead" from the composer\'s receipt, until the lead writes it', () => {
    expect(sentChange('Change C3 (scope cut) to the goal…')).toBe('C3');
    expect(sentChange('ack C3')).toBeNull();
    noteSent('P', { text: 'Change C3 (scope cut) to the goal in …', receipts: new Map() }, 1);
    expect(sentOf('P').size).toBe(0);
    noteSent('P', { text: 'Change C3 (scope cut) to the goal in …', receipts: new Map([[3, {}]]) }, 1);
    expect(changeChip(g, lines, sentOf('P'))).toBe('C3 sent · waiting for the lead');
    expect(changeChip(g, [...lines, { kind: 'change_plan', id: 'C3', change: 'C3' }], sentOf('P'))).toBe('C3 · re-planning');
    expect(changeChip(null, [], new Map())).toBeNull();
  });
});
