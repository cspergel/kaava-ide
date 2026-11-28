// @vitest-environment jsdom
// The terminal panel's strip, the tab states and the status bar (plan Task 8), from a real store
// and status model. The switcher's fit, the persisted preset and Kill's messages are checked with
// the real main.ts in shell.test.ts.
import { afterEach, describe, expect, it } from 'vitest';
import { mount } from '../testing/render';
import { waiting, working, world, type World } from '../testing/status-world';
import { Overlays } from './mount';
import { StatusBar } from './StatusBar';
import { bindTabState, tabParts } from './tabState';
import { savedLabel, TerminalStrip } from './TerminalStrip';

let cleanup: Array<() => void> = [];
afterEach(() => {
  for (const c of cleanup) c();
  cleanup = [];
});

function strip(w: World): HTMLElement {
  const m = mount(
    <>
      <div id="strip">
        <TerminalStrip store={w.store} actions={w.actions} />
      </div>
      <div id="statusbar">
        <StatusBar store={w.store} actions={w.actions} />
      </div>
      <div id="overlays">
        <Overlays store={w.store} actions={w.actions} />
      </div>
    </>,
  );
  cleanup.push(m.unmount);
  return m.root;
}

const text = (el: Element | null): string => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();

describe('the terminal strip', () => {
  it("shows the project and the session's title, and follows the title its program sets", () => {
    const w = world({ Alpha: [1, 2] });
    const root = strip(w);
    expect(text(root.querySelector('#strip .title'))).toBe('Alpha — ✳ Claude Code');
    expect(text(root.querySelector('#strip .role')), "the agent adapter's name").toBe('Claude Code');
    w.feed(working(1));
    expect(text(root.querySelector('#strip .title'))).toBe('Alpha — ◐ Fixing the build');
    w.feed(working(2));
    expect(text(root.querySelector('#strip .title')), 'another session’s title').toBe('Alpha — ◐ Fixing the build');
    w.actions.activate(2);
    expect(text(root.querySelector('#strip .title'))).toBe('Alpha — ◐ Fixing the build');
  });

  it('⋯ offers Kill session and Close tab for a live session, Close tab only for an ended one', () => {
    const w = world({ Alpha: [1] });
    const root = strip(w);
    root.querySelector<HTMLButtonElement>('#strip .more')!.click();
    const items = (): string[] => [...root.querySelectorAll('#overlays [role="menuitem"] .lbl')].map(text);
    expect(items()).toEqual(['Kill session', 'Close tab']);
    expect(root.querySelector('#overlays [role="menu"]')!.contains(document.activeElement), 'focus in the menu').toBe(true);
    [...root.querySelectorAll<HTMLButtonElement>('#overlays [role="menuitem"]')][0].click();
    expect(w.actions.kill).toHaveBeenCalledWith(1);
    expect(root.querySelector('#overlays [role="menu"]')).toBeNull();
    expect(w.actions.focusTerminal).toHaveBeenCalled();
    w.store.sessions.value = w.store.sessions.peek().map((s) => ({ ...s, alive: false }));
    root.querySelector<HTMLButtonElement>('#strip .more')!.click();
    expect(items()).toEqual(['Close tab']);
    [...root.querySelectorAll<HTMLButtonElement>('#overlays [role="menuitem"]')][0].click();
    expect(w.actions.close).toHaveBeenCalledWith(1);
  });

  it('a restored session with a saved screen says when it was saved; a live one says nothing', () => {
    const w = world({ Alpha: [1, 2] });
    const at = new Date(2026, 10, 24, 21, 7).getTime();
    w.store.sessions.value = w.store.sessions.value.map((s) => (s.id === 1 ? { ...s, alive: false, savedAt: at } : s));
    const root = strip(w);
    expect(text(root.querySelector('#strip .saved'))).toBe(`Saved ${savedLabel(at)}`);
    expect(savedLabel(at), 'its date and time').toMatch(/21:07|9:07/);
    w.actions.activate(2);
    expect(root.querySelector('#strip .saved'), 'no saved screen').toBeNull();
  });

  it('a saved time is the time alone the same day, with its date on another', () => {
    const at = new Date(2026, 10, 24, 21, 7).getTime();
    const time = new Date(at).toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' });
    const date = new Date(at).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
    expect(savedLabel(at, new Date(2026, 10, 24, 23, 59).getTime())).toBe(time);
    expect(savedLabel(at, new Date(2026, 10, 25, 0, 0).getTime()), 'the next day, at midnight').toBe(`${date}, ${time}`);
    expect(savedLabel(at, new Date(2026, 10, 24, 0, 0).getTime()), 'that day, at its start').toBe(time);
  });

  it('a shell is named Shell: nothing outside the agent adapters names an agent', () => {
    const w = world({ Alpha: [1] });
    w.store.sessions.value = w.store.sessions.peek().map((s) => ({ ...s, program: 'shell' }));
    const root = strip(w);
    expect(text(root.querySelector('#strip .role'))).toBe('Shell');
  });
});

describe('a tab shows its session state (glyph, and the word for Needs you and Failed)', () => {
  function tab(w: World, id: number): { button: HTMLButtonElement; glyph: HTMLElement; word: HTMLElement } {
    const button = document.createElement('button');
    button.className = 'tab';
    const label = document.createElement('span');
    label.className = 'label';
    label.textContent = `S0${id} · Claude`;
    button.append(label);
    document.body.append(button);
    const parts = tabParts(button);
    const unbind = bindTabState(parts, w.store, id);
    cleanup.push(unbind, () => button.remove());
    return parts as { button: HTMLButtonElement; glyph: HTMLElement; word: HTMLElement };
  }

  it('follows the state on the same elements', () => {
    const w = world({ Home: [1], Alpha: [2] });
    const t = tab(w, 2);
    const seen = (): [string, string, string | undefined] => [t.glyph.className, t.word.textContent ?? '', t.button.dataset.state];
    expect(seen()).toEqual(['st st-idle', '', 'idle']);
    w.feed(working(2));
    expect(seen()).toEqual(['st st-working', '', 'working']);
    w.feed(waiting(2));
    expect(seen()).toEqual(['st st-attention', 'Needs you', 'attention']);
    expect(t.button.getAttribute('aria-label')).toBe('Fixing the build: Needs you');
    w.feed({ type: 'inputSent', session: 2 }, working(2), { type: 'signals', session: 2, signals: { title: '✳ Fixed', cursorHidden: false } });
    expect(seen(), 'a turn ended out of sight').toEqual(['st st-done', '', 'done']);
    w.feed({ type: 'exited', session: 2, code: 4 });
    expect(seen()).toEqual(['st st-error', 'Failed', 'error']);
    expect(t.button.firstElementChild).toBe(t.glyph);
    expect(t.button.querySelectorAll('.st')).toHaveLength(1);
    expect(t.button.querySelector('.label')!.textContent).toBe('S02 · Claude');
  });

  it('pulses once for an event in the current project (not lit, no toast)', () => {
    const w = world({ Alpha: [1, 2] });
    const t = tab(w, 2);
    w.feed({ type: 'exited', session: 2, code: 0 });
    expect(t.button.classList.contains('pulse')).toBe(true);
    expect(w.store.status.peek().toast, 'a toast: the session is not on screen').not.toBeNull();
    w.feed({ type: 'windowFocus', focused: true });
    expect(t.button.classList.contains('pulse')).toBe(false);
  });

  it('stops following once unbound', () => {
    const w = world({ Home: [1], Alpha: [2] });
    const t = tab(w, 2);
    cleanup.shift()!(); // unbind
    w.feed({ type: 'exited', session: 2, code: 1 });
    expect(t.glyph.className).toBe('st st-idle');
  });
});

describe('the status bar', () => {
  // E2E run 2 (2026-11-28): "2 sessions" with 3 tabs open (one ended).
  it('counts every tab open, names the ended ones and those at work, and has the layout switcher', () => {
    const w = world({ Alpha: [1, 2], Beta: [3] });
    const root = strip(w);
    expect(text(root.querySelector('.counts'))).toBe('3 sessions');
    w.feed(working(3));
    expect(text(root.querySelector('.counts'))).toBe('3 sessions · 1 working');
    w.store.sessions.value = w.store.sessions.peek().map((s) => ({ ...s, alive: s.id !== 1 }));
    expect(text(root.querySelector('.counts'))).toBe('3 sessions · 1 ended · 1 working');
    const buttons = [...root.querySelectorAll<HTMLButtonElement>('[data-layout-option]')];
    expect(buttons.map((b) => [text(b), b.getAttribute('aria-pressed')])).toEqual([
      ['Focus', 'false'],
      ['Agents', 'true'],
    ]);
    buttons[0].click();
    expect(w.actions.setLayout).toHaveBeenCalledWith('focus');
  });
});
