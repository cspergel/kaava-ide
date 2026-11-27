// @vitest-environment jsdom
// Strategy Studio (the controller plan, M2.5; "Decided 2026-11-27 (the user): Studio = Describe /
// Presets / Visual builder (tree) with model and effort pickers"): Describe puts a request in the
// composer and only the user's Enter sends it; the reply is read when that tab's turn ends and loads
// into the builder, or shows the parser's line and column with "Ask Claude to fix it"; the tree
// moves by drag and by its Ready menu; the pickers write the JSON; Dry run and Save send exactly
// their messages, scoped to the project; Run plan types nothing; a built-in is read-only until
// duplicated; and no timer is armed.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/playbooks_msgs.json';
import { connectRuns, runsLink } from '../runs';
import '../state/composeLogic';
import { describeRequest } from '../state/playbookSteps';
import { take } from '../state/runs';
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
  take(JSON.stringify(server('playbooks')));
  sent = [];
});
afterEach(() => {
  unmount?.();
  unmount = null;
  connectRuns(null, []);
  vi.useRealTimers();
});

async function open(id?: string, preview = false) {
  const w = world({ App: [1, 2] });
  const compose: Array<Record<string, unknown>> = [];
  w.store.composer.connect((m) => compose.push(m as never), ['compose']);
  const m = mount(<Overlays store={w.store} actions={w.actions} />);
  unmount = m.unmount;
  runsLink.studio.value = { project: w.key('App'), folder: 'C:\\Work\\App', ...(id ? { id } : {}), preview };
  const s = await vi.waitFor(() => document.querySelector<HTMLElement>('section.studio') ?? Promise.reject(new Error('no sheet yet')), { timeout: 5000, interval: 5 });
  vi.useFakeTimers();
  vi.clearAllTimers(); // the store's own publish timer: what is armed after this is the sheet's
  return { w, s, compose };
}
const tab = (s: HTMLElement, name: string): void => byRole(s, 'tab', name)[0].click();
const input = (el: Element, value: string): void => {
  (el as HTMLInputElement).value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
};
const choose = (el: Element, value: string): void => {
  (el as HTMLSelectElement).value = value;
  el.dispatchEvent(new Event('change', { bubbles: true }));
};
const json = (s: HTMLElement): { name: string; project?: string; steps: Array<Record<string, unknown>> } => {
  tab(s, 'JSON');
  const j = JSON.parse(s.querySelector<HTMLTextAreaElement>('textarea.st-json')!.value);
  tab(s, 'Builder');
  return j;
};
const SAVED = `{"schema": "kaava.playbook/1", "name": "Two reviews", "steps": [
  {"id": "plan", "to": "lead", "mode": "plan", "effort": "high", "model": "opus", "when": "now", "text": "Plan {goal}."},
  {"id": "a", "to": "new", "mode": "review", "effort": "low", "when": "finished:plan", "text": "Review A."},
  {"id": "b", "to": "new", "mode": "review", "effort": "low", "when": "finished:plan", "text": "Review B."},
  {"id": "merge", "to": "step:plan", "mode": "ask", "effort": "medium", "when": "finished:a,b", "text": "Merge."}]}`;

describe('Describe', () => {
  it("puts the request in the composer for the tab picked; only Enter sends it; the reply is read when that tab's turn ends and loads into the builder", async () => {
    const { w, s, compose } = await open();
    expect(byRole(s, 'tab', 'Describe')[0].getAttribute('aria-selected')).toBe('true');
    const ask = byRole(s, 'button', 'Ask Claude to draft it')[0] as HTMLButtonElement;
    expect(ask.disabled, 'nothing to ask yet').toBe(true);
    input(s.querySelector('textarea[aria-label="Describe the strategy"]')!, 'plan, then two reviews, then merge');
    expect(s.textContent).toContain('34/2000');
    ask.click();
    const c = w.store.composer;
    expect([c.open.value, c.to.value, c.mode.value, c.text.value, c.next]).toEqual([true, [1], 'ask', describeRequest('plan, then two reviews, then merge'), null]);
    expect(compose, 'nothing sent: the Enter is the user\'s').toEqual([]);
    expect(sent).toEqual([]);
    // The tab turns Working, then its turn ends: the reply is asked for, once, read-only.
    w.feed(working(1));
    expect(sent).toEqual([]);
    w.feed(idle(1));
    expect(sent).toMatchObject([{ type: 'playbook_reply', session_id: 1 }]);
    expect((sent[0].after as number) > 0).toBe(true);
    // Another tab's reply: not this one's.
    take(JSON.stringify({ type: 'playbook_reply', session_id: 2, text: SAVED }));
    expect(byRole(s, 'tab', 'Builder')[0].getAttribute('aria-selected')).toBe('false');
    // None yet: said, nothing loaded.
    take(JSON.stringify({ type: 'playbook_reply', session_id: 1 }));
    expect(s.textContent).toContain("No kaava-playbook block in S01's reply yet.");
    take(JSON.stringify({ type: 'playbook_reply', session_id: 1, text: SAVED, at: 5 }));
    expect(byRole(s, 'tab', 'Builder')[0].getAttribute('aria-selected')).toBe('true');
    expect(s.querySelectorAll('ol[aria-label="Steps"] li.st-step')).toHaveLength(4);
    expect(s.textContent).toContain("S01's draft is loaded: check it, then Save. Nothing runs until you start it.");
    expect(json(s)).toMatchObject({ name: 'Two reviews', project: 'C:\\Work\\App' });
    expect(sent.map((m) => m.type), 'nothing saved, nothing run').toEqual(['playbook_reply']);
    expect(vi.getTimerCount(), 'no timer').toBe(0);
  });

  it("shows a draft that doesn't parse with its line and column, and Ask Claude to fix it fills the composer again", async () => {
    const { w, s, compose } = await open();
    input(s.querySelector('textarea[aria-label="Describe the strategy"]')!, 'x');
    byRole(s, 'button', 'Ask Claude to draft it')[0].click();
    byRole(s, 'button', 'Read the reply')[0].click();
    expect(sent).toMatchObject([{ type: 'playbook_reply', session_id: 1 }]);
    take(JSON.stringify(server('playbook_reply'))); // session 3's: not ours
    expect(s.querySelector('.st-err')).toBeNull();
    take(JSON.stringify({ ...(server('playbook_reply') as object), session_id: 1 }));
    expect(s.querySelector('.st-err')!.textContent).toContain("S01's draft doesn't parse: line 1, column 31: missing field `name`");
    w.store.composer.text.value = '';
    byRole(s, 'button', 'Ask Claude to fix it')[0].click();
    expect(w.store.composer.text.value).toContain('(line 1, column 31: missing field `name`)');
    expect(w.store.composer.to.value).toEqual([1]);
    expect(compose).toEqual([]);
  });

  it('asks a new Claude tab, started on the click, when picked', async () => {
    const { w, s } = await open();
    input(s.querySelector('textarea[aria-label="Describe the strategy"]')!, 'x');
    choose(s.querySelector('select[aria-label="Ask"]')!, '0');
    byRole(s, 'button', 'Ask Claude to draft it')[0].click();
    expect(w.actions.spawn).toHaveBeenCalledWith('claude');
    expect([w.store.composer.awaitingTab.value, w.store.composer.text.value.startsWith('Draft a Kaava playbook')]).toEqual([true, true]);
  });
});

describe('the builder', () => {
  async function withSaved() {
    const r = await open();
    take(JSON.stringify({ type: 'playbook_reply', session_id: 1, text: SAVED })); // not waited for: ignored
    tab(r.s, 'JSON');
    input(r.s.querySelector('textarea.st-json')!, SAVED);
    tab(r.s, 'Builder');
    return r;
  }

  it('draws the tree: parallel steps under their parent, the join one deeper', async () => {
    const { s } = await withSaved();
    const rows = [...s.querySelectorAll<HTMLElement>('ol[aria-label="Steps"] li.st-step')];
    expect(rows.map((r) => r.style.marginLeft)).toEqual(['0px', '14px', '14px', '28px']);
    expect((rows[3].querySelector('select[aria-label="Step 4: ready"]') as HTMLSelectElement).selectedOptions[0].textContent).toBe('after steps 2 and 3 finish');
  });

  it('moves a step by a drop (after it; Shift: a join; Start: at once) and by its Ready menu from the keyboard, reordered, never into a loop', async () => {
    const { s } = await withSaved();
    const row = (n: number): HTMLElement => s.querySelectorAll<HTMLElement>('ol[aria-label="Steps"] li.st-step')[n];
    const drag = (from: HTMLElement, to: HTMLElement, shift = false): void => {
      from.dispatchEvent(new Event('dragstart', { bubbles: true }));
      const drop = new Event('drop', { bubbles: true, cancelable: true });
      Object.assign(drop, { shiftKey: shift });
      to.dispatchEvent(drop);
    };
    drag(row(2), s.querySelector('.st-start')!); // b at once
    expect(json(s).steps.find((x) => x.id === 'b')!.when).toBe('now');
    drag(row(2), row(1)); // b (still third: nothing it names moved) onto a: after a
    const after = json(s).steps;
    expect(after.map((x) => x.id)).toEqual(['plan', 'a', 'b', 'merge']);
    expect(after.find((x) => x.id === 'b')!.when).toBe('finished:a');
    drag(row(2), row(0), true); // b after a and plan: a join
    expect(json(s).steps.find((x) => x.id === 'b')!.when).toBe('finished:a,plan');
    drag(row(0), row(3)); // plan after merge: a loop, refused
    expect(json(s).steps[0]).toMatchObject({ id: 'plan', when: 'now' });
    // The keyboard: plan's Ready menu offers no step that waits on it (every other one does: a loop).
    const planMenu = [...row(0).querySelectorAll<HTMLOptionElement>('select[aria-label="Step 1: ready"] option')].map((o) => o.value);
    expect(planMenu).toEqual(['now']);
    // a's Ready menu: at the start.
    choose(row(1).querySelector('select[aria-label="Step 2: ready"]')!, 'now');
    expect(json(s).steps.find((x) => x.id === 'a')!.when).toBe('now');
  });

  it('writes the pickers into the JSON (Opus by default), and Save keeps it for this project; a refusal names its line', async () => {
    const { s } = await open();
    tab(s, 'Builder');
    choose(s.querySelector('select[aria-label="Step 1: model"]')!, 'sonnet');
    choose(s.querySelector('select[aria-label="Step 1: effort"]')!, 'max');
    choose(s.querySelector('select[aria-label="Step 1: goes to"]')!, 'new_isolated');
    choose(s.querySelector('select[aria-label="Step 1: new tabs"]')!, '2');
    byRole(s, 'button', '+ step')[0].click();
    expect(json(s).steps).toMatchObject([
      { id: 's1', to: 'new_isolated', count: 2, effort: 'max', model: 'sonnet', when: 'now' },
      { id: 's2', to: 'step:s1', model: 'opus', when: 'finished:s1' },
    ]);
    choose(s.querySelector('select[aria-label="Step 1: model"]')!, '');
    expect(json(s).steps[0].model, "Claude's default: no model").toBeUndefined();
    byRole(s, 'button', 'Save')[0].click();
    expect(sent).toHaveLength(1);
    expect(sent[0].type).toBe('playbook_save');
    expect(sent[0].id).toBeUndefined();
    expect(JSON.parse(sent[0].text as string)).toMatchObject({ schema: 'kaava.playbook/1', name: 'My preset', project: 'C:\\Work\\App' });
    take(JSON.stringify(server('playbook_refused')));
    expect(s.querySelector('.st-err')!.textContent).toBe('Line 4: step 2 ("two"): unknown to "everyone"');
    // A text pasted in the JSON tab with no project, or another's: saved for this project.
    tab(s, 'JSON');
    input(s.querySelector('textarea.st-json')!, SAVED.replace('"name": "Two reviews",', '"name": "Two reviews", "project": "D:\\\\Other",'));
    byRole(s, 'button', 'Save')[0].click();
    expect(JSON.parse(sent.at(-1)!.text as string)).toMatchObject({ name: 'Two reviews', project: 'C:\\Work\\App' });
  });
});

describe('Dry run and Run plan', () => {
  it("shows what each step would send and to whom, its refusal and the shared-copy warning; Run plan starts only that dry run's run and types nothing", async () => {
    const { s, compose } = await open();
    expect((byRole(s, 'button', 'Run plan')[0] as HTMLButtonElement).disabled, 'dry run first').toBe(true);
    input(s.querySelector('input[aria-label="Goal"]')!, 'offline reading');
    byRole(s, 'button', 'Dry run')[0].click();
    expect(sent).toMatchObject([{ type: 'run_check', project: 'C:\\Work\\App', goal: 'offline reading' }]);
    expect(JSON.parse(sent[0].playbook as string).steps).toHaveLength(1);
    take(JSON.stringify(server('run_plan')));
    const rows = [...s.querySelectorAll('ol[aria-label="Dry run"] li')];
    expect(rows[0].querySelector('.st-row')!.textContent).toBe('1To S01 (auto mode) · Plan first · suits Opus · high · now');
    expect(rows[0].textContent).toContain('Its tab may act without asking');
    expect(rows[2].querySelector('.st-row')!.textContent).toContain('To a new isolated session (kaava-r03-review) · Review · starts with low');
    expect(rows[2].querySelector('.st-warn')!.textContent).toContain('Refused: a synced folder: no isolated session: not isolated');
    expect(s.textContent).toContain('would both work in the shared copy at once.');
    expect(s.textContent).toContain('Starts 1 new tab');
    s.querySelector<HTMLInputElement>('.st-warn input[type="checkbox"]')!.click();
    byRole(s, 'button', 'Run plan')[0].click();
    expect(sent.at(-1)).toEqual({ type: 'run_start', plan_id: 'p0123456789ab', isolate_steps: ['plan', 'review'] });
    expect(compose).toEqual([]);
    // A changed goal: the dry run shown is stale, Run plan is off again.
    input(s.querySelector('input[aria-label="Goal"]')!, 'something else');
    expect((byRole(s, 'button', 'Run plan')[0] as HTMLButtonElement).disabled).toBe(true);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("opens a preset to run with its dry run asked at once; no goal typed: Start's placeholder stands for it", async () => {
    await open('pb-0a1b2c3d4e5f', true);
    expect(sent).toMatchObject([{ type: 'run_check', project: 'C:\\Work\\App', goal: '‹the goal›' }]);
  });
});

describe('presets', () => {
  it('lists the saved first, then the built-ins and Start\'s; a built-in is read-only until duplicated; Esc closes', async () => {
    const { w, s } = await open();
    tab(s, 'Presets');
    const names = [...s.querySelectorAll('ol[aria-label="Presets"] button')].map((b) => b.textContent);
    expect(names.slice(0, 3)).toEqual(['Three reviews · 1 step', 'Fix an issue (built-in) · 2 steps', 'Build a feature · 1 step']);
    [...s.querySelectorAll<HTMLButtonElement>('ol[aria-label="Presets"] button')][2].click();
    expect(json(s).steps[0]).toMatchObject({ to: 'lead', mode: 'delegate', effort: 'medium', model: 'opus' });
    expect((json(s).steps[0].text as string).startsWith('Build: {goal}.')).toBe(true);
    tab(s, 'Presets');
    [...s.querySelectorAll<HTMLButtonElement>('ol[aria-label="Presets"] button')][1].click();
    const b = document.querySelector<HTMLElement>('section.studio')!;
    expect((b.querySelector('select[aria-label="Step 1: model"]') as HTMLSelectElement).disabled).toBe(true);
    expect(byRole(b, 'button', 'Save')).toHaveLength(0);
    byRole(b, 'button', 'Duplicate')[0].click();
    expect((b.querySelector('input[aria-label="Preset name"]') as HTMLInputElement).value).toBe('Fix an issue (copy)');
    expect(byRole(b, 'button', 'Save')).toHaveLength(1);
    b.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(runsLink.studio.value).toBeNull();
    expect(w.actions.focusTerminal).toHaveBeenCalled();
  });
});
