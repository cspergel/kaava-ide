// @vitest-environment jsdom
// The agent rail (plan Task 9): one card per session of the current project, keyed, with its
// identity, title, program and state; Open shows it, ⋯ opens its actions; Recent Activity lists
// the project's last 8 state changes; a project with no session says so. From a real store and
// status model.
import { afterEach, describe, expect, it } from 'vitest';
import { mount } from '../testing/render';
import { waiting, working, world, type World } from '../testing/status-world';
import { Rail } from './Rail';

let unmount: (() => void) | null = null;
afterEach(() => {
  unmount?.();
  unmount = null;
});

function rail(w: World): HTMLElement {
  const m = mount(<Rail store={w.store} actions={w.actions} />);
  unmount = m.unmount;
  return m.root;
}

const cards = (root: HTMLElement): HTMLElement[] => [...root.querySelectorAll<HTMLElement>('[data-session-card]')];
const card = (root: HTMLElement, id: number): HTMLElement => {
  const c = root.querySelector<HTMLElement>(`[data-session-card="${id}"]`);
  if (!c) throw new Error(`no card ${id}: ${cards(root).map((x) => x.dataset.sessionCard).join(', ')}`);
  return c;
};
const button = (el: HTMLElement, name: RegExp): HTMLButtonElement => {
  const b = [...el.querySelectorAll('button')].find((x) => name.test(x.getAttribute('aria-label') ?? x.textContent ?? ''));
  if (!b) throw new Error(`no button ${name}`);
  return b;
};
const activity = (root: HTMLElement): string[] => [...root.querySelectorAll('.activity li')].map((li) => li.textContent ?? '');

describe('the rail', () => {
  it("has one card per session of the current project only, with its title, program and state's word", () => {
    const w = world({ Alpha: [1, 2], Beta: [3] });
    const root = rail(w);
    expect(cards(root).map((c) => c.dataset.sessionCard)).toEqual(['1', '2']);
    expect(root.querySelector('h2')!.textContent).toBe('Sessions in Alpha');
    const c = card(root, 2);
    expect(c.querySelector('.title')!.textContent).toBe('S02 · Claude');
    expect(c.querySelector('.program')!.textContent).toBe('Claude Code');
    expect(c.textContent).toContain('Idle');
    w.feed(waiting(2));
    expect(card(root, 2).textContent).toContain('Needs you');
    expect(card(root, 2).getAttribute('aria-label')).toBe('S02 · Claude: Needs you');
    // The other project's cards replace these when it becomes current.
    w.actions.openProject(w.key('Beta'));
    expect(cards(root).map((c) => c.dataset.sessionCard)).toEqual(['3']);
  });

  it('keeps each card element across state changes (keyed by session), and marks the one shown', () => {
    const w = world({ Alpha: [1, 2, 3] });
    const root = rail(w);
    const before = cards(root);
    w.feed(working(2));
    w.feed(waiting(3));
    const after = cards(root);
    expect(after).toHaveLength(3);
    after.forEach((c, i) => expect(c, `card ${i + 1}`).toBe(before[i]));
    expect(card(root, 1).getAttribute('aria-current')).toBe('true');
    expect(card(root, 2).getAttribute('aria-current')).toBeNull();
  });

  it('gives each session an identity glyph of its own, by session, from the identity tokens', () => {
    const w = world({ Alpha: [1, 2, 9] });
    const root = rail(w);
    const ident = (id: number) => [...card(root, id).querySelector('.ident')!.classList].find((c) => /^ident-\d$/.test(c));
    expect([ident(1), ident(2), ident(9)]).toEqual(['ident-1', 'ident-2', 'ident-1']);
  });

  it('Open shows that session; ⋯ opens its actions', () => {
    const w = world({ Alpha: [1, 2] });
    const root = rail(w);
    button(card(root, 2), /^Open/).click();
    expect(w.actions.activate).toHaveBeenCalledWith(2);
    expect(w.actions.activate).toHaveBeenCalledTimes(1);
    expect(card(root, 2).getAttribute('aria-current')).toBe('true');
    button(card(root, 1), /session actions$/).click();
    expect(w.store.overlay.value).toMatchObject({ kind: 'session', session: 1 });
  });

  it("lists the project's last 8 state changes, newest first, with a clock time, and nothing of other projects", () => {
    const w = world({ Alpha: [1, 2], Beta: [3] });
    const root = rail(w);
    for (let i = 0; i < 5; i++) w.feed(working(2), waiting(2));
    w.feed(working(3));
    const items = activity(root);
    expect(items).toHaveLength(8);
    expect(items[0]).toMatch(/^\d\d:\d\d/);
    expect(items[0]).toContain('Needs you');
    expect(items[1]).toContain('Working');
    expect(items.every((t) => !t.includes('S03'))).toBe(true);
    expect(root.querySelector('.activity')!.children.length).toBe(8);
  });

  it('a project with no session says so, not a blank rail', () => {
    const w = world({ Alpha: [1] });
    const key = w.store.model.add('C:\\Work\\Gamma');
    w.actions.openProject(key);
    const root = rail(w);
    expect(cards(root)).toHaveLength(0);
    expect(root.textContent).toContain('No session in Gamma yet.');
    expect(root.textContent).toContain('Subagents and teammates appear here');
  });
});
