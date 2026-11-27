// @vitest-environment jsdom
// Start (the controller plan, M1.4): the five one-step playbooks fill the composer and send
// nothing; "Start a new Claude tab for this" starts a plain Claude tab on the click and sends to it
// only on the user's Enter, held by the supervisor until it is linked and Idle.
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ComposeClientMsg } from '../compose';
import { fill, PLAYBOOKS } from '../state/playbooks';
import { TEMPLATES } from '../state/composeLogic';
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
  return [...document.querySelectorAll<HTMLElement>('[role="menu"][aria-label="Start"] [role="menuitem"]')];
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
      expect(f.text.slice(0, f.caret) + '▌' + f.text.slice(f.caret)).toBe(p.text);
    }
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
      expect([field().selectionStart, document.activeElement]).toEqual([fill(p).caret, field()]);
      expect(sent, `${p.id}: sent on choosing`).toEqual([]);
      for (const c2 of cleanup) c2();
      cleanup = [];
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
    expect(items.map((i) => text(i.querySelector('.lbl')))).toEqual(['Three reviews', 'Build a feature', 'Fix an issue', 'Refactor', 'Plan & delegate', 'Review & QA', 'Map this project', 'Pick up where we left off', 'Plan the next milestone', 'Stabilize', 'Fix an issue', 'Edit presets…', 'Start a new Claude tab for this']);
    items[0].click();
    expect(runsLink.studio.value).toEqual({ project: w.key('Alpha'), folder: 'C:\\Work\\Alpha', id: 'pb-0a1b2c3d4e5f', preview: true });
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
