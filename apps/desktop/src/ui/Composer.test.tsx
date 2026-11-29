// @vitest-environment jsdom
// The composer's UI (the controller plan, M1.3), from a real store and status model: summoned, it
// takes the keyboard; Enter sends exactly the field and gives the keyboard back; Esc gives it back
// with nothing sent; the picker offers Claude tabs and groups only; receipts render per state, a
// held one with Cancel and Send now. Its chunk's own loader is ui/mount.tsx's LazyComposer.
import { afterEach, describe, expect, it } from 'vitest';
import type { ComposeClientMsg } from '../compose';
import { byRole, mount } from '../testing/render';
import { working, world } from '../testing/status-world';
import { Composer } from './Composer';
import { TerminalStrip } from './TerminalStrip';

let cleanup: Array<() => void> = [];
afterEach(() => {
  for (const c of cleanup) c();
  cleanup = [];
});

const text = (el: Element | null): string => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();

function setup() {
  const w = world({ Alpha: [1, 2, 3] });
  const facts = w.store.sessions.peek();
  w.store.sessions.value = [...facts, { ...facts[0], id: 4, title: 'S04 · Shell', program: 'shell', chip: 4 }];
  const sent: ComposeClientMsg[] = [];
  w.store.composer.connect((m) => sent.push(m), ['compose']);
  const m = mount(
    <>
      <div id="strip">
        <TerminalStrip store={w.store} actions={w.actions} />
      </div>
      <div id="composer">
        <Composer store={w.store} actions={w.actions} />
      </div>
    </>,
  );
  cleanup.push(m.unmount);
  const field = (): HTMLTextAreaElement | null => m.root.querySelector('textarea');
  const type = (value: string): void => {
    const a = field()!;
    a.value = value;
    a.dispatchEvent(new Event('input', { bubbles: true }));
  };
  const key = (k: string, mods: KeyboardEventInit = {}): void => {
    field()!.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...mods }));
  };
  return { w, root: m.root, sent, field, type, key };
}

describe('the composer', () => {
  it('is summoned by Message team, takes the keyboard, and sends exactly the field on Enter', () => {
    const { w, root, sent, field, type, key } = setup();
    expect(field(), 'nothing of it until summoned').toBeNull();
    byRole(root, 'button', 'Message team')[0].click();
    expect(document.activeElement).toBe(field());
    expect(text(root.querySelector('#strip [role="status"]'))).toBe('Typing goes to the team · Esc returns here');
    type('fix the lint\nand the tests');
    key('Enter', { shiftKey: true }); // a new line, not a send
    expect(sent).toEqual([]);
    key('Enter');
    expect(sent).toEqual([{ type: 'compose', id: w.store.composer.sent.value!.id, to: [1], text: 'fix the lint\nand the tests', hold: true }]);
    expect(field(), 'Enter sends and closes').toBeNull();
    expect(w.actions.focusTerminal).toHaveBeenCalledTimes(1);
  });

  it('gives the keyboard back to the terminal on Esc, with nothing sent', () => {
    const { w, root, sent, field, type, key } = setup();
    w.store.composer.summon();
    type('never mind');
    key('Escape');
    expect(field()).toBeNull();
    expect(w.actions.focusTerminal).toHaveBeenCalledTimes(1);
    expect(sent).toEqual([]);
    expect(byRole(root, 'button', 'Message team').length).toBe(1);
  });

  it('asks before sending to several tabs picked one by one; Esc goes back to the field', () => {
    const { w, root, sent, field, type, key } = setup();
    w.store.composer.summon();
    const plus = byRole(root, 'button', 'Add a recipient')[0];
    plus.click();
    const rows = (): string[] => [...document.querySelectorAll('[role="menu"] .menu-row')].map(text);
    expect(rows(), 'Claude tabs with their states, then the groups; no shell').toEqual(['1S01 · ClaudeIdle', '2S02 · ClaudeIdle', '3S03 · ClaudeIdle', 'All Claude tabs (3)', 'All idle (3)', 'All working (0)']);
    (document.querySelectorAll<HTMLButtonElement>('[role="menu"] .menu-row')[1]).click();
    expect(w.store.composer.to.value).toEqual([1, 2]);
    type('run the tests');
    key('Enter');
    expect(text(root.querySelector('[role="alert"]'))).toBe('Send to 2 tabs? Enter sends · Esc goes back');
    expect(sent).toEqual([]);
    key('Escape');
    expect(field(), 'Esc while asking keeps the field').not.toBeNull();
    key('Enter');
    key('Enter');
    expect(sent.length).toBe(1);
  });

  it('offers a group as its tabs now, never a shell', () => {
    const { w, root } = setup();
    w.feed(working(3));
    w.store.composer.summon();
    byRole(root, 'button', 'Add a recipient')[0].click();
    const working3 = [...document.querySelectorAll<HTMLButtonElement>('[role="menu"] .menu-row')].find((b) => text(b) === 'All working (1)')!;
    working3.click();
    expect(w.store.composer.to.value).toEqual([3]);
    expect(text(root.querySelector('.cmp-head')), 'the chip and name of each recipient').toContain('3S03 · Claude');
  });

  it('keeps the words when the Mode changes, and shows the template', () => {
    const { w, field, type } = setup();
    w.store.composer.summon();
    type('add offline reading');
    const select = document.querySelector<HTMLSelectElement>('#cmp-mode')!;
    select.value = 'plan';
    select.dispatchEvent(new Event('change', { bubbles: true }));
    expect(field()!.value).toBe('Plan this first and wait for my go-ahead before editing: add offline reading');
  });

  it('shows each receipt, a held one with Cancel and Send now, after the field closes', () => {
    const { w, root, sent, type, key } = setup();
    w.store.composer.summon();
    w.store.composer.pick('all');
    type('hello');
    key('Enter');
    const id = w.store.composer.sent.value!.id;
    const c = w.store.composer;
    c.receipt({ type: 'receipt', id, session_id: 1, state: 'sent' });
    c.receipt({ type: 'receipt', id, session_id: 2, state: 'skipped', reason: 'needs_you' });
    c.receipt({ type: 'receipt', id, session_id: 3, state: 'held', reason: 'working' });
    const items = [...root.querySelectorAll('.cmp-receipts li')].map(text);
    expect(items.slice(0, 3)).toEqual(['1S01 · ClaudeSent', '2S02 · ClaudeSkipped: needs you first', '3S03 · ClaudeHeld: working · sends when idleCancelSend now']);
    byRole(root, 'button', 'Send now')[0].click();
    byRole(root, 'button', 'Cancel')[0].click();
    expect(sent.slice(1)).toEqual([{ type: 'send_held', id, session_id: 3 }, { type: 'cancel_held', id, session_id: 3 }]);
    byRole(root, 'button', 'Dismiss the receipts')[0].click();
    expect(root.querySelector('.cmp-receipts')).toBeNull();
  });

  // E2E run 3: the receipt row once named "Session 2", a tab a Resume had replaced. The sent text is
  // kept with the send (the Chief of Staff's answered cards read it).
  it('keeps the sent text with its receipts, and names a tab gone since without a stale id', () => {
    const { w, root, type, key } = setup();
    w.store.composer.summon([2]);
    type('ack A1');
    key('Enter');
    const c = w.store.composer;
    expect(c.sent.value!.text).toBe('ack A1');
    c.receipt({ type: 'receipt', id: c.sent.value!.id, session_id: 2, state: 'sent' });
    expect(c.sent.value!.text, 'kept across receipts').toBe('ack A1');
    w.store.sessions.value = w.store.sessions.peek().filter((s) => s.id !== 2);
    const row = [...root.querySelectorAll('.cmp-receipts li')].map(text).join(' ');
    expect(row).toContain('A closed tab');
    expect(row).not.toContain('Session 2');
  });

  it('offers no Message team while the supervisor cannot compose', () => {
    const { w, root } = setup();
    w.store.composer.connect(null, []);
    expect(byRole(root, 'button', 'Message team')).toEqual([]);
  });
});

// ---- The permission mode, shown (the controller plan, M2.9; MC20) ----
describe("Claude's permission mode on the To chips", () => {
  const lead = { tools: 0, done: 0, total: 0, folded: { done: 0, failed: 0, lost: 0 } };

  it('shows each recipient\'s mode (none for the default or none known), and says when Plan first goes to one that acts alone; sends nothing', () => {
    const { w, root, sent } = setup();
    w.store.spy.value = new Map([[1, { ...lead, mode: 'auto' }], [2, { ...lead, mode: 'default' }], [3, { ...lead, mode: 'plan' }]]);
    w.store.composer.summon([1, 2, 3]);
    const chips = [...root.querySelectorAll('.cmp-to')].map((c) => text(c.querySelector('.cmp-pm')));
    expect(chips).toEqual(['· auto mode', '', '· plan mode']);
    expect(root.querySelector('.cmp-pm')!.getAttribute('title')).toMatch(/Kaava never does/);
    expect([...root.querySelectorAll('[data-pm]')].map(text)).toEqual([]);
    w.store.composer.setMode('plan');
    expect([...root.querySelectorAll('[data-pm]')].map(text)).toEqual(['S01 · Claude is in auto mode; Plan first only asks it to plan first.']);
    w.store.spy.value = new Map([[1, { ...lead, mode: 'somethingNew' }]]);
    expect(text(root.querySelector('.cmp-pm'))).toBe('· another mode');
    expect([...root.querySelectorAll('[data-pm]')].map(text)).toEqual([]);
    expect(sent).toEqual([]);
  });
});
