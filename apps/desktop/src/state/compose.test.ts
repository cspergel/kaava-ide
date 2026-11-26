// The composer's state (the controller plan, M1.3): recipients, Mode templates, the confirmation
// for many, Watch only, and receipts, from a real store and status model (no DOM).
import { describe, expect, it, vi } from 'vitest';
import type { ComposeClientMsg } from '../compose';
import { working, world } from '../testing/status-world';
import type { Mode } from './compose';
import { applyMode, receiptWords, TEMPLATES } from './composeLogic';

/** A world of one project with Claude tabs 1-3 and a shell (4), the composer connected. */
function setup() {
  const w = world({ Alpha: [1, 2, 3] });
  const facts = w.store.sessions.peek();
  w.store.sessions.value = [...facts, { ...facts[0], id: 4, title: 'S04 · Shell', program: 'shell', chip: 4 }];
  const sent: ComposeClientMsg[] = [];
  w.store.composer.connect((m) => sent.push(m), ['compose']);
  return { w, c: w.store.composer, sent };
}

describe('Mode templates', () => {
  it("swap the template and never touch the user's words", () => {
    const words = 'add offline reading, with résumé\nwhere the user left off';
    let text = words;
    let from: Mode = 'ask';
    for (const to of ['plan', 'review', 'delegate', 'ask', 'review', 'plan'] as Mode[]) {
      text = applyMode(text, from, to);
      expect(text).toBe(TEMPLATES[to].before + words + TEMPLATES[to].after);
      from = to;
    }
  });

  it('keep a template the user edited, as words, rather than remove anything', () => {
    const edited = 'Plan this first, please: ship it';
    expect(applyMode(edited, 'plan', 'review')).toBe(`Review ${edited} for correctness, security and tests; don't edit.`);
    // The boundary: an empty field takes the template alone, and gives it back.
    expect(applyMode('', 'ask', 'review')).toBe(TEMPLATES.review.before + TEMPLATES.review.after);
    expect(applyMode(applyMode('', 'ask', 'review'), 'review', 'ask')).toBe('');
  });

  it('show in the field when switched, around what is there', () => {
    const { c } = setup();
    c.text.value = 'fix the lint';
    c.setMode('plan');
    expect(c.text.value).toBe('Plan this first and wait for my go-ahead before editing: fix the lint');
  });
});

describe('the composer', () => {
  it('starts with the shown Claude tab as its recipient and sends nothing on summon', () => {
    const { c, sent } = setup();
    c.summon();
    expect(c.open.value).toBe(true);
    expect(c.to.value).toEqual([1]);
    expect(sent).toEqual([]);
  });

  it('sends exactly the text shown, once, on submit, held while a tab works', () => {
    const { c, sent } = setup();
    c.summon();
    c.text.value = 'fix the lint';
    expect(c.submit()).toBe(true);
    expect(sent).toEqual([{ type: 'compose', id: c.sent.value!.id, to: [1], text: 'fix the lint', hold: true }]);
    expect(c.text.value, 'the field empties for the next message').toBe('');
  });

  it('sends nothing with no recipient, no words, or no supervisor that composes', () => {
    const { c, sent } = setup();
    c.summon();
    c.text.value = '   ';
    expect(c.submit()).toBe(false);
    c.setMode('review');
    expect(c.blocked.value, 'a template alone is no message').toBe('Nothing to send yet');
    expect(c.submit()).toBe(false);
    c.text.value = applyMode('x', 'ask', 'review');
    c.remove(1);
    expect(c.submit()).toBe(false);
    c.add(2);
    c.connect(null, []);
    expect(c.submit()).toBe(false);
    c.connect((m) => sent.push(m), ['focus']);
    expect(c.submit(), 'a supervisor without FEATURE_COMPOSE').toBe(false);
    expect(sent).toEqual([]);
  });

  it('asks once before sending to many picked one by one; a group sends at once', () => {
    const { c, sent } = setup();
    c.summon();
    c.add(2);
    c.add(3);
    c.text.value = 'run the tests';
    expect(c.submit()).toBe(false);
    expect(c.confirming.value).toBe(true);
    expect(sent).toEqual([]);
    expect(c.submit()).toBe(true);
    expect(sent.map((m) => m.type === 'compose' && m.to)).toEqual([[1, 2, 3]]);
    c.pick('all');
    c.text.value = 'again';
    expect(c.submit()).toBe(true);
    expect(sent.length).toBe(2);
  });

  it('never makes a shell a recipient, by hand or in a group', () => {
    const { w, c } = setup();
    w.feed(working(2));
    c.add(4);
    expect(c.to.value).toEqual([]);
    c.pick('all');
    expect(c.to.value).toEqual([1, 2, 3]);
    c.pick('working');
    expect(c.to.value).toEqual([2]);
    c.pick('idle');
    expect(c.to.value).toEqual([1, 3]);
  });

  it('skips a Watch-only pane itself and never sends to it', () => {
    const { w, c, sent } = setup();
    w.store.split.value = { arrangement: 'side', panes: [{ session: 1, locked: false }, { session: 2, locked: true }], typing: 0, notice: null };
    c.pick('all');
    c.text.value = 'hi';
    c.submit();
    expect(sent.map((m) => m.type === 'compose' && m.to)).toEqual([[1, 3]]);
    expect(c.sent.value!.receipts.get(2)).toEqual({ state: 'skipped', reason: 'watch_only' });
  });

  it("follows each recipient's receipts for the last message only; held ones can be cancelled or sent now", () => {
    const { c, sent } = setup();
    c.summon();
    c.text.value = 'hi';
    c.submit();
    const id = c.sent.value!.id;
    c.receipt({ type: 'receipt', id: 'older', session_id: 1, state: 'sent' });
    expect(c.sent.value!.receipts.size).toBe(0);
    c.receipt({ type: 'receipt', id, session_id: 1, state: 'held', reason: 'working' });
    expect(receiptWords(c.sent.value!.receipts.get(1)!)).toBe('Held: working · sends when idle');
    c.cancelHeld(1);
    c.sendNow(1);
    expect(sent.slice(1)).toEqual([{ type: 'cancel_held', id, session_id: 1 }, { type: 'send_held', id, session_id: 1 }]);
    c.receipt({ type: 'receipt', id, session_id: 1, state: 'sent' });
    expect(c.sent.value!.receipts.get(1)).toEqual({ state: 'sent' });
  });

  it('keeps its receipts on the next summon until every one is final', () => {
    const { c } = setup();
    c.summon();
    c.text.value = 'hi';
    c.submit();
    const id = c.sent.value!.id;
    c.receipt({ type: 'receipt', id, session_id: 1, state: 'held', reason: 'working' });
    c.summon();
    expect(c.sent.value).not.toBeNull();
    c.receipt({ type: 'receipt', id, session_id: 1, state: 'skipped', reason: 'ended' });
    c.summon();
    expect(c.sent.value).toBeNull();
  });

  it('runs no timer, open or closed', () => {
    vi.useFakeTimers();
    try {
      const { c } = setup();
      const before = vi.getTimerCount(); // the status model's own publish, if any
      c.summon();
      c.text.value = 'typing…';
      c.setMode('plan');
      c.close();
      expect(vi.getTimerCount()).toBe(before);
    } finally {
      vi.useRealTimers();
    }
  });

  it("opens for a review card's Ask for changes: To the session, the field empty, nothing sent", () => {
    const { c, sent } = setup();
    c.text.value = 'an old draft';
    c.setMode('plan');
    c.askFor(3);
    expect([c.open.value, c.to.value, c.text.value, c.mode.value]).toEqual([true, [3], '', 'ask']);
    expect(sent).toEqual([]);
  });

  it('resumes an ended tab first for Resume and send, and sends to the new tab only on submit', () => {
    const { w, c, sent } = setup();
    const resume = vi.fn();
    c.askFor(2, resume);
    expect(resume).toHaveBeenCalledTimes(1);
    expect(c.to.value).toEqual([]);
    const f = w.store.sessions.peek()[0];
    w.store.sessions.value = [...w.store.sessions.peek(), { ...f, id: 8, title: 'S08 · Claude', chip: 5 }];
    expect(c.to.value).toEqual([8]);
    expect(sent).toEqual([]);
    c.text.value = 'please fix the test';
    c.submit();
    expect(sent).toEqual([{ type: 'compose', id: c.sent.value!.id, to: [8], text: 'please fix the test', hold: true }]);
  });

  it('words every reason', () => {
    expect(receiptWords({ state: 'skipped', reason: 'needs_you' })).toBe('Skipped: needs you first');
    expect(receiptWords({ state: 'skipped', reason: 'command_to_many' })).toBe('Skipped: a command goes to one tab only');
    expect(receiptWords({ state: 'held', reason: 'starting' })).toBe('Held: still starting · sends when it can');
  });
});
