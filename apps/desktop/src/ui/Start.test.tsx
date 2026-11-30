// @vitest-environment jsdom
// Start (the controller plan, M1.4): the five one-step playbooks fill the composer and send
// nothing; "Start a new Claude tab for this" starts a plain Claude tab on the click and sends to it
// only on the user's Enter, held by the supervisor until it is linked and Idle.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ComposeClientMsg } from '../compose';
import { fill, placeholder, PLAYBOOKS } from '../state/playbooks';
import { PLACEHOLDER, TEMPLATES } from '../state/composeLogic';
import { byRole, mount } from '../testing/render';
import { world } from '../testing/status-world';
import { Composer } from './Composer';
import runFixtures from '../../../../crates/kaava-ipc/fixtures/playbooks_msgs.json';
import { connectRuns, runsLink } from '../runs';
import { take } from '../state/runs';

let cleanup: Array<() => void> = [];
afterEach(() => {
  for (const c of cleanup) c();
  cleanup = [];
});

const text = (el: Element | null): string => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();

/** Project Alpha with Claude tabs 2 and 3 (chips 2, 3: the lead is the lowest chip) and a shell. */
function setup() {
  const w = world({ Alpha: [2, 3] });
  const facts = w.store.sessions.peek();
  w.store.sessions.value = [{ ...facts[0], id: 9, title: 'S09 · Shell', program: 'shell', chip: 1 }, ...facts.map((f, i) => ({ ...f, chip: i + 2 }))];
  const sent: ComposeClientMsg[] = [];
  w.store.composer.connect((m) => sent.push(m), ['compose']);
  const m = mount(<Composer store={w.store} actions={w.actions} />);
  cleanup.push(m.unmount);
  return { w, root: m.root, sent, field: () => m.root.querySelector('textarea')! };
}

async function openStart(root: HTMLElement): Promise<HTMLElement[]> {
  byRole(root, 'button', 'Start ▾')[0].click();
  await vi.dynamicImportSettled();
  return [...document.querySelectorAll<HTMLElement>('[role="menu"][aria-label="Start"] [role="menuitem"]:not([data-run-plan])')];
}

describe('the playbooks', () => {
  it('are the five of §2.3, each with its caret mark once, in the plan\'s words', () => {
    expect(PLAYBOOKS.map((p) => [p.label, p.mode])).toEqual([
      ['Build a feature', 'delegate'],
      ['Fix an issue', 'plan'],
      ['Refactor', 'plan'],
      ['Plan & delegate', 'delegate'],
      ['Review & QA', 'review'],
    ]);
    for (const p of PLAYBOOKS) {
      expect(p.text.split('▌').length, p.id).toBe(2);
      const f = fill(p);
      expect(f.text.includes('▌'), p.id).toBe(false);
      // The placeholder where the words go, and it is what is selected.
      expect(f.text.slice(f.caret[0], f.caret[1]), p.id).toBe(placeholder(p));
      expect(f.text.slice(0, f.caret[0]) + '▌' + f.text.slice(f.caret[1])).toBe(p.text);
      expect(f.text, `${p.id}: no empty goal ("Plan  as phases")`).not.toMatch(/ {2}| \.|: \./);
      expect(PLACEHOLDER.test(f.text), `${p.id}: the composer knows it for a placeholder`).toBe(true);
    }
    expect(fill(PLAYBOOKS[3]).text.startsWith('Plan ‹what to build› as phases'), 'the hands-on case').toBe(true);
    expect(PLAYBOOKS[0].text, 'Build a feature always asks for the plan file (question 8)').toContain('docs/BUILD-PLAN.md');
    expect(PLAYBOOKS.map((p) => p.effort), 'Opus effort levels, never another model').toEqual(['medium', 'high', 'medium', 'high', 'low']);
  });
});

describe('Start', () => {
  it('offers the five chips, then the planning presets (a project not surveyed: new), and a new tab', async () => {
    const { w, root } = setup();
    w.store.composer.summon();
    const items = await openStart(root);
    expect(items.map((i) => text(i.querySelector('.lbl')))).toEqual([
      'Build a feature', 'Fix an issue', 'Refactor', 'Plan & delegate', 'Review & QA',
      'Map this project', 'Pick up where we left off', 'Plan the next milestone', 'Stabilize',
      'Start a new Claude tab for this',
    ]);
  });

  it('names each row whole in its title, and brings its own CSS (the rows wrap: start.css)', async () => {
    const { w, root } = setup();
    w.store.composer.summon();
    const items = await openStart(root);
    expect(items.slice(0, 5).map((i) => i.title)).toEqual([
      'Build a feature: Delegate · suits /effort medium',
      'Fix an issue: Plan first · suits /effort high',
      'Refactor: Plan first · suits /effort medium',
      'Plan & delegate: Delegate · suits /effort high',
      'Review & QA: Review · suits /effort low',
    ]);
    expect(items.at(-1)!.title).toBe('Start a new Claude tab for this: sends once it is ready');
    for (const i of items) expect(i.title, 'its name and its description, whole').toBe(`${text(i.querySelector('.lbl'))}: ${text(i.querySelector('.hint'))}`);
    expect(document.querySelector('style[data-kaava="start"]'), 'adopted, as a lazy chunk must (adopt-css.ts)').not.toBeNull();
    expect(readFileSync(path.join((import.meta as unknown as { dirname: string }).dirname, 'Start.tsx'), 'utf8')).toContain("import css from './start.css?inline';");
  });

  it('fills To with the lead tab, the Mode and the text, the caret at the words, and sends nothing', async () => {
    for (const [i, p] of PLAYBOOKS.entries()) {
      const { w, root, sent, field } = setup();
      w.store.composer.summon([3]);
      w.store.composer.setMode('review');
      (await openStart(root))[i].click();
      const c = w.store.composer;
      expect(c.to.value, `${p.id}: the lead, never the shell`).toEqual([2]);
      expect(c.mode.value).toBe(p.mode);
      expect(field().value).toBe(fill(p).text);
      expect(field().value.startsWith(TEMPLATES.review.before), `${p.id}: no leftover template`).toBe(p.id === 'review');
      expect([field().selectionStart, field().selectionEnd, document.activeElement]).toEqual([...fill(p).caret, field()]);
      expect(sent, `${p.id}: sent on choosing`).toEqual([]);
      for (const c2 of cleanup) c2();
      cleanup = [];
    }
  });

  // Planning presets for an existing project (main 7b208a3): an existing project with a plan to
  // import has 11 rows, the most Start holds. Each is named whole; a preset (no words needed) fills
  // no placeholder and leaves no empty goal, and Send is not refused for it.
  it('with all 11 rows (an existing project with a plan to import): each named whole; a preset has no placeholder and sends', async () => {
    const { w, root, sent, field } = setup();
    const key = w.store.current.peek()!;
    w.store.plans.connect(() => {}, ['plan', 'plan_survey']);
    w.store.plans.sync(w.store.projects.value);
    w.store.plans.take({ type: 'plan_survey', path: w.store.model.get(key)!.folder!, existing: true, history: true, files: [{ path: 'ROADMAP.md', bytes: 900 }, { path: 'CHANGELOG.md', bytes: 4000 }] });
    w.store.composer.summon();
    const items = await openStart(root);
    expect(items.length).toBe(11);
    expect(items.map((i) => text(i.querySelector('.lbl'))).slice(0, 5)).toEqual(['Map this project', 'Import my existing plan', 'Pick up where we left off', 'Plan the next milestone', 'Stabilize']);
    for (const i of items) expect(i.title).toBe(`${text(i.querySelector('.lbl'))}: ${text(i.querySelector('.hint'))}`);
    expect(document.querySelectorAll('[role="menu"][aria-label="Start"] .menu-sep').length, 'Run plan…, the presets, the chips, the new tab').toBe(3);
    for (let n = 0; n < 5; n++) {
      // Open from the second on (the first time it is open already).
      (n === 0 ? items : await openStart(root))[n].click();
      const v = field().value;
      expect(PLACEHOLDER.test(v), `${n}: a placeholder in a preset`).toBe(false);
      expect(v, `${n}: an empty goal`).not.toMatch(/ {2}|‹undefined›/);
      expect([field().selectionStart, field().selectionEnd], `${n}: the caret at its end`).toEqual([v.length, v.length]);
      expect(w.store.composer.blocked.value, `${n}: Send refused`).toBeNull();
    }
    expect(sent, 'nothing sent by choosing').toEqual([]);
  });

  it('refuses to send while the placeholder is there, and sends once typing replaced it', async () => {
    const { w, root, sent, field } = setup();
    w.store.composer.summon();
    (await openStart(root))[3].click(); // Plan & delegate
    const enter = (): void => void field().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    enter();
    expect(sent, 'sent with ‹what to build› in it').toEqual([]);
    expect(w.store.composer.blocked.value).toBe('Replace ‹what to build› with your words first');
    expect(root.querySelector('.cmp-note')?.textContent).toBe('Replace ‹what to build› with your words first');
    expect((root.querySelector('button[aria-label="Send"]') as HTMLButtonElement).disabled).toBe(true);
    // Typing over the selection replaces the placeholder (as the browser does with a selection).
    field().setRangeText('offline reading', field().selectionStart!, field().selectionEnd!, 'end');
    field().dispatchEvent(new Event('input', { bubbles: true }));
    expect(w.store.composer.blocked.value).toBeNull();
    enter();
    expect(sent).toEqual([{ type: 'compose', id: w.store.composer.sent.value!.id, to: [2], text: fill(PLAYBOOKS[3]).text.replace('‹what to build›', 'offline reading'), hold: true }]);
    expect((sent[0] as { text: string }).text.startsWith('Plan offline reading as phases')).toBe(true);
  });

  it('a placeholder anywhere refuses; ‹ › that is not one (empty, or across a line) does not', () => {
    const { w } = setup();
    const c = w.store.composer;
    c.summon([2]);
    for (const [text, refused] of [
      ['Fix: ‹the issue›. Then the tests.', true],
      ['Build: offline reading, and ‹what to build› too', true],
      ['Build: offline reading', false],
      ['Quote ‹› as is', false],
      ['A ‹line\nbreak› is no placeholder', false],
    ] as const) {
      c.text.value = text;
      expect(c.blocked.value !== null, text).toBe(refused);
    }
  });

  it('starts a plain Claude tab on the click and sends to it only on Enter, held for it', async () => {
    const { w, root, sent, field } = setup();
    w.store.composer.summon();
    const items = await openStart(root);
    items[items.length - 1].click();
    expect(w.actions.spawn.mock.calls, 'a plain Claude tab: no isolation, no flag').toEqual([['claude']]);
    expect(w.store.composer.blocked.value).toBe('The new Claude tab is starting…');
    // Its tab appears (main.ts's `spawned`).
    const f = w.store.sessions.peek()[1];
    w.store.sessions.value = [...w.store.sessions.peek(), { ...f, id: 7, title: 'S07 · Claude', chip: 4 }];
    expect(w.store.composer.to.value).toEqual([7]);
    expect(sent).toEqual([]);
    field().value = 'Build: offline reading';
    field().dispatchEvent(new Event('input', { bubbles: true }));
    field().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    expect(sent).toEqual([{ type: 'compose', id: w.store.composer.sent.value!.id, to: [7], text: 'Build: offline reading', hold: true }]);
  });
});

// M2 ("Decided 2026-11-27"): the project's saved presets first, then the chips, then the built-in
// multi-step presets and Edit presets…, each opening Studio for the project; nothing sent.
describe("Start's presets", () => {
  afterEach(() => connectRuns(null, []));

  async function withPresets(folder: string) {
    connectRuns(() => {}, ['playbooks']);
    await vi.dynamicImportSettled();
    const list = (runFixtures.server.find((e) => e.name === 'playbooks')!.json as { list: Array<Record<string, unknown>> }).list;
    take(JSON.stringify({ type: 'playbooks', list: list.map((p) => (p.builtin ? p : { ...p, project: folder })) }));
    return setup();
  }

  it("lists the project's saved presets first and the built-ins after the chips and the planning presets; a preset opens Studio to run it", async () => {
    const { w, root, sent } = await withPresets('C:\\Work\\Alpha');
    w.store.composer.summon();
    const items = await openStart(root);
    expect(items.map((i) => text(i.querySelector('.lbl')))).toEqual(['Three reviews', 'Build a feature', 'Fix an issue', 'Refactor', 'Plan & delegate', 'Review & QA', 'Map this project', 'Pick up where we left off', 'Plan the next milestone', 'Stabilize', 'Fix an issue', 'Opus lead + Opus team', 'Chief of Staff…', 'Team Builder…', 'Edit presets…', 'Start a new Claude tab for this']);
    items[0].click();
    expect(runsLink.studio.value).toEqual({ project: w.key('Alpha'), folder: 'C:\\Work\\Alpha', id: 'pb-0a1b2c3d4e5f', preview: true });
    expect(sent).toEqual([]);
  });

  it('offers the Opus lead + Opus team preset and Team Builder…, each opening Team Builder for the project; nothing sent', async () => {
    const { w, root, sent } = await withPresets('C:\\Work\\Alpha');
    w.store.composer.summon();
    let items = await openStart(root);
    items.find((i) => text(i.querySelector('.lbl')) === 'Opus lead + Opus team')!.click();
    expect([runsLink.team.value, runsLink.studio.value]).toEqual([{ project: w.key('Alpha'), folder: 'C:\\Work\\Alpha', preset: 'opus' }, null]);
    runsLink.team.value = null;
    w.store.composer.summon();
    items = await openStart(root);
    items.find((i) => text(i.querySelector('.lbl')) === 'Team Builder…')!.click();
    expect(runsLink.team.value).toEqual({ project: w.key('Alpha'), folder: 'C:\\Work\\Alpha' });
    runsLink.team.value = null;
    expect(sent).toEqual([]);
  });

  it("leaves out another project's saved preset, and Edit presets… opens Studio on the project's first saved one, or a new one", async () => {
    const { w, root } = await withPresets('C:\\Work\\Elsewhere');
    w.store.composer.summon();
    const items = await openStart(root);
    expect(text(items[0].querySelector('.lbl'))).toBe('Build a feature');
    items.find((i) => text(i.querySelector('.lbl')) === 'Edit presets…')!.click();
    expect(runsLink.studio.value).toEqual({ project: w.key('Alpha'), folder: 'C:\\Work\\Alpha', preview: false });
  });
});
