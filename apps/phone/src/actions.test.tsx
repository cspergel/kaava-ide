// @vitest-environment jsdom
// The phone's actions (the phone companion plan, §2.6, CP7, PH9; Task 9): each act exactly as the
// bridge's fixtures write it, with `based_on`; two taps each (the first sends nothing); nothing
// offered that the bridge's role can't do, and nothing enabled while the PC can't be reached or
// before its fresh state; the role's message rules before a message is even offered; a stale sheet
// refused in the plan's words, here and when the PC refuses it; a drop mid-action "Not sent" and
// never retried; a draft kept and never sent by a reconnect; the keepalive.
import { options, render } from 'preact';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import bridgeMsgs from '../../../crates/kaava-ipc/fixtures/bridge_msgs.json';
import phoneMsgs from '../../../crates/kaava-ipc/fixtures/phone_msgs.json';
import { acts, messageRefusal, offered, parseReviewRefused } from './actions';
import { parseInMsg } from './bridge';
import { REVIEW, STATE } from './devBridge';
import { FakeTransport, welcomePhone } from './fake';
import { createPhone, PING_MS, PONG_MS, type Phone } from './phone';
import { FakeVisibility, utc } from './testing';
import { App } from './ui/App';

options.debounceRendering = (cb) => cb();
const WAIT = { timeout: 5000, interval: 5 };
type Fixture = { name: string; json: Record<string, unknown> };
const phoneFx = (name: string): Record<string, unknown> => (phoneMsgs.phone as Fixture[]).find((f) => f.name === name)!.json;
const T0 = Date.UTC(2026, 10, 27, 14, 0);
const APP = 'C:\\Work\\App';
const FEATURES = ['signals', 'review', 'compose', 'interrupt', 'bridge_role', 'remote_link'];
const TO_AT = (REVIEW.review as { window: { to_at: number } }).window.to_at;

/** A clock the test moves: `run(ms)` fires what is due. */
class Timers {
  now = 0;
  private due: Array<{ at: number; fn: () => void; live: boolean }> = [];
  schedule = (fn: () => void, ms: number): (() => void) => {
    const t = { at: this.now + ms, fn, live: true };
    this.due.push(t);
    return () => {
      t.live = false;
    };
  };
  run(ms: number): void {
    const end = this.now + ms;
    for (;;) {
      const next = this.due.filter((t) => t.live && t.at <= end).sort((a, b) => a.at - b.at)[0];
      if (!next) break;
      next.live = false;
      this.now = next.at;
      next.fn();
    }
    this.now = end;
  }
  pending(): number {
    return this.due.filter((t) => t.live).length;
  }
}

const claude = (id: number, chip: string, alive = true) => ({ session_id: id, title: `${chip} · Claude Code`, program: 'claude', alive, exit_code: alive ? null : 0, cwd: APP });
const working = (id: number) => ({ type: 'signals', session_id: id, title: '◐ Fixing the lint errors', cursor_hidden: false });
const idle = (id: number) => ({ type: 'signals', session_id: id, title: '✳ Fixing the lint errors', cursor_hidden: false });
const waiting = (id: number) => ({ type: 'signals', session_id: id, title: '✳ Fixing the lint errors', cursor_hidden: true });

interface Live {
  phone: Phone;
  t: FakeTransport;
  timers: Timers;
  vis: FakeVisibility;
}

/** A live phone: App's S01 (session 1) at its prompt, S02 (2) Done, S03 (3) Working, a shell (5). */
function live(features = FEATURES): Live {
  const timers = new Timers();
  const vis = new FakeVisibility();
  const phone = createPhone({ clock: utc, now: () => T0 + timers.now, schedule: timers.schedule, visibility: vis });
  const t = new FakeTransport();
  phone.attach(t);
  fresh(t, features);
  return { phone, t, timers, vis };
}

/** The PC's fresh state on channel `t`, each session with its rev. */
function fresh(t: FakeTransport, features = FEATURES): void {
  t.deliver(welcomePhone(features));
  t.deliver({ ...STATE, layout: undefined });
  t.deliver({ type: 'sessions', sessions: [claude(1, 'S01'), claude(2, 'S02'), claude(3, 'S03'), { session_id: 5, title: 'S04 · Shell', program: 'shell', alive: true, exit_code: null, cwd: APP }] });
  for (const id of [1, 2, 3, 5]) t.deliver({ type: 'rev', session_id: id, rev: 1 });
  t.deliver(idle(1));
  t.deliver(working(2));
  t.deliver(idle(2));
  t.deliver(working(3));
  for (const id of [1, 2, 3]) t.deliver({ type: 'rev', session_id: id, rev: 4 });
}

const actsSent = (t: FakeTransport): Array<Record<string, unknown>> => t.sent.filter((m) => m.type === 'act');

let root: HTMLElement;
beforeEach(() => {
  root = document.createElement('div');
  document.body.append(root);
});
afterEach(() => {
  render(null, root);
  root.remove();
});
const $ = (sel: string): HTMLElement | null => root.querySelector<HTMLElement>(sel);
const $$ = (sel: string): HTMLElement[] => [...root.querySelectorAll<HTMLElement>(sel)];
const buttonOrNull = (text: string): HTMLButtonElement | null => ($$('button').find((b) => b.textContent === text) as HTMLButtonElement | undefined) ?? null;
const button = (text: string): HTMLButtonElement => {
  const b = buttonOrNull(text);
  if (!b) throw new Error(`no button "${text}" in: ${$$('button').map((x) => x.textContent).join(' | ')}`);
  return b;
};
const waitButton = (text: string): Promise<HTMLButtonElement> => vi.waitFor(() => buttonOrNull(text) ?? Promise.reject(new Error(`no button "${text}" in: ${$$('button').map((x) => x.textContent).join(' | ')}`)), WAIT);
const sheet = (): Promise<HTMLElement> => vi.waitFor(() => $('.sheet') ?? Promise.reject(new Error('no sheet')), WAIT);
const sheetState = (): string => $('.sheet .sheet-state')!.textContent!;
const openRow = (tab: string): void => {
  const r = $$('button.row').find((b) => b.getAttribute('aria-label')!.startsWith(`App · ${tab}`));
  if (!r) throw new Error(`no row ${tab}`);
  (r as HTMLButtonElement).click();
};

describe('the acts, as the bridge reads them', () => {
  it('are exactly phone_msgs.json’s, each with what it was based on', () => {
    expect(acts.approve('a1', 1764166800000, 2)).toEqual(phoneFx('act_approve'));
    expect(acts.interrupt('a2', 7, 3)).toEqual(phoneFx('act_interrupt'));
    expect(acts.hold('a3', 7, 3, true)).toEqual(phoneFx('act_hold'));
    expect(acts.hold('a4', 8, 3, false)).toEqual(phoneFx('act_release'));
    expect(acts.compose('a5', 4, 2, 'Please run the tests again')).toEqual(phoneFx('act_compose'));
    expect(acts.cancel('a6', 5, 2, 'phone-a5')).toEqual(phoneFx('act_cancel_held'));
  });

  it('a message follows the role’s rules (bridge_msgs.json’s cases): only a leading / ! # is a command', () => {
    type Case = { to: number[]; text: string; hold: boolean; refused: string | null };
    for (const c of (bridgeMsgs as unknown as { compose_rule_cases: Case[] }).compose_rule_cases) {
      // The phone always sends one recipient, held: only the command rule is the text's.
      if (c.to.length !== 1 || !c.hold) continue;
      expect([c.text, messageRefusal(c.text) !== null]).toEqual([c.text, c.refused === 'command']);
    }
    expect(messageRefusal('')).toBe('Type a message first.');
    expect(messageRefusal('   ')).toBe('Type a message first.');
    expect(messageRefusal('a\u001b[201~b')).not.toBeNull();
    expect(messageRefusal('two\nlines')).toBeNull();
    expect(messageRefusal('x'.repeat(64 * 1024))).toBeNull();
    expect(messageRefusal('x'.repeat(64 * 1024 + 1))).not.toBeNull();
  });

  it('reads Approve’s refusal (bridge_msgs.json), and nothing like it', () => {
    for (const f of (bridgeMsgs.server as Fixture[]).filter((x) => x.json.type === 'review_refused')) expect(parseInMsg(JSON.stringify(f.json))).toEqual(f.json);
    expect(parseReviewRefused({ type: 'review_refused', session_id: 2, reason: 'later' })).toBeNull();
    expect(parseReviewRefused({ type: 'review_refused', session_id: -2, reason: 'stale' })).toBeNull();
    expect(parseReviewRefused({ type: 'review_refused', session_id: 2, reason: 'stale', extra: 1 })).toBeNull();
  });
});

describe('what is offered', () => {
  it('only what the role can do, where the PC’s checks could take it', () => {
    const { phone } = live();
    const v = phone.view.value;
    const at = (id: number) => offered(v.sessions.get(id)!, v.features);
    expect(at(3)).toEqual({ interrupt: true, hold: 'on', message: { ok: true } });
    expect(at(1)).toEqual({ interrupt: false, hold: 'on', message: { ok: true } });
    expect(at(5), 'a shell is never a recipient').toEqual({ interrupt: false, hold: null, message: null });
    // Without the role's feature (an older PC), nothing acts.
    expect(offered(v.sessions.get(3)!, v.features.filter((f) => f !== 'bridge_role'))).toEqual({ interrupt: false, hold: null, message: null });
  });

  it('a session that needs you: a message is offered but not now, and says why', () => {
    const { phone, t } = live();
    t.deliver(waiting(1));
    const s = phone.view.value.sessions.get(1)!;
    expect(s.state).toBe('needsYou');
    expect(offered(s, phone.view.value.features).message).toEqual({ ok: false, why: 'S01 needs you: answer it in Claude first (Open in Claude, or on the PC).' });
  });

  it('on screen: Interrupt only while Working, Hold or Release as it stands, no action on a shell, none without the role', async () => {
    const { phone, t } = live();
    render(<App phone={phone} />, root);
    openRow('S03');
    await waitButton('Interrupt…');
    expect(buttonOrNull('Hold…')).not.toBeNull();
    phone.back();
    openRow('S01');
    await waitButton('Hold…');
    expect(buttonOrNull('Interrupt…')).toBeNull();
    t.deliver({ type: 'sessions', sessions: [claude(1, 'S01'), claude(2, 'S02'), { ...claude(3, 'S03'), held: true }, { session_id: 5, title: 'S04 · Shell', program: 'shell', alive: true, exit_code: null, cwd: APP }] });
    phone.back();
    openRow('S03');
    await waitButton('Release…');
    phone.back();
    $$('button.row').find((b) => b.getAttribute('aria-label')!.includes('Shell') || b.textContent!.includes('shell'))!.click();
    expect($('.actions')).toBeNull();
    expect($$('textarea')).toHaveLength(0);
    // An older PC without the role's feature: no action anywhere.
    render(null, root);
    const old = live(['signals', 'review', 'compose', 'interrupt']);
    render(<App phone={old.phone} />, root);
    openRow('S03');
    await new Promise((r) => setTimeout(r, 30));
    expect($('.actions')).toBeNull();
    expect(buttonOrNull('Interrupt…')).toBeNull();
  });
});

describe('two taps, each', () => {
  it('Interrupt: the first tap sends nothing, the sheet’s button sends exactly one act on the rev shown, a second tap nothing', async () => {
    const { phone, t } = live();
    render(<App phone={phone} />, root);
    openRow('S03');
    (await waitButton('Interrupt…')).click();
    await sheet();
    expect($('.sheet h2')!.textContent).toBe('Interrupt S03?');
    expect(actsSent(t)).toEqual([]);
    button('Interrupt').click();
    expect(actsSent(t)).toEqual([{ type: 'act', id: 'a1', based_on: { kind: 'state', rev: 4 }, msg: { type: 'interrupt', session_id: 3 } }]);
    expect(sheetState()).toBe('Sent to the PC…');
    phone.confirm();
    expect(actsSent(t)).toHaveLength(1);
    t.deliver({ type: 'interrupted', session_id: 3 });
    expect(sheetState()).toBe('Esc typed into S03: its turn stops.');
  });

  it('Cancel on the sheet sends nothing', async () => {
    const { phone, t } = live();
    render(<App phone={phone} />, root);
    openRow('S03');
    (await waitButton('Hold…')).click();
    await sheet();
    button('Cancel').click();
    expect($('.sheet')).toBeNull();
    expect(actsSent(t)).toEqual([]);
  });

  it('Hold: one act, then the list that says whether it was taken; Release likewise', async () => {
    const { phone, t } = live();
    render(<App phone={phone} />, root);
    openRow('S03');
    (await waitButton('Hold…')).click();
    await sheet();
    expect($('.sheet')!.textContent).toContain('Kaava won’t type more messages to it. Its current turn continues.');
    const from = t.sent.length;
    button('Hold').click();
    expect(t.since(from)).toEqual(['act', 'list']);
    expect(actsSent(t)[0]).toEqual({ type: 'act', id: 'a1', based_on: { kind: 'state', rev: 4 }, msg: { type: 'set_hold', session_id: 3, on: true } });
    t.deliver({ type: 'sessions', sessions: [claude(1, 'S01'), claude(2, 'S02'), { ...claude(3, 'S03'), held: true }] });
    expect(sheetState()).toBe('S03 is held: Kaava types nothing more to it until you Release it.');
  });

  it('Interrupt the PC refused: said in the radar’s words, nothing more', async () => {
    const { phone, t } = live();
    render(<App phone={phone} />, root);
    openRow('S03');
    (await waitButton('Interrupt…')).click();
    await sheet();
    button('Interrupt').click();
    t.deliver({ type: 'interrupt_refused', session_id: 3, reason: 'not_working' });
    expect(sheetState()).toMatch(/^Not typed\. S03 isn't working/);
  });
});

describe('a message', () => {
  it('the draft, exactly, to one recipient, held, with what Kaava will do; its receipt on the session’s screen', async () => {
    const { phone, t } = live();
    render(<App phone={phone} />, root);
    openRow('S03');
    const box = await vi.waitFor(() => $('textarea') ?? Promise.reject(new Error('no composer')), WAIT);
    expect(button('Message…').disabled, 'nothing typed').toBe(true);
    phone.setDraft(3, 'Please run the tests again');
    expect((box as HTMLTextAreaElement).value).toBe('Please run the tests again');
    button('Message…').click();
    await sheet();
    expect($('.sheet [data-text]')!.textContent).toBe('Please run the tests again');
    expect($('.sheet')!.textContent).toContain('To S03 only.');
    expect($('.sheet')!.textContent).toContain('S03 is working: Kaava will type it when its turn ends.');
    expect(actsSent(t)).toEqual([]);
    button('Send to S03').click();
    expect(actsSent(t)).toEqual([{ type: 'act', id: 'a1', based_on: { kind: 'state', rev: 4 }, msg: { type: 'compose', id: 'phone-a1', to: [3], text: 'Please run the tests again', hold: true } }]);
    expect(phone.drafts.value.get(3), 'the draft became the message').toBeUndefined();
    t.deliver({ type: 'receipt', id: 'phone-a1', session_id: 3, state: 'held', reason: 'working' });
    expect(sheetState()).toContain('Held: working · sends when idle');
    button('Close').click();
    expect($('.receipt')!.textContent).toContain('Your last message: Held: working · sends when idle');
    // Its cancel: two taps too, on the message's own id.
    button('Cancel it…').click();
    await sheet();
    button('Cancel the message').click();
    expect(actsSent(t)[1]).toEqual({ type: 'act', id: 'a2', based_on: { kind: 'state', rev: 4 }, msg: { type: 'cancel_held', id: 'phone-a1', session_id: 3 } });
    t.deliver({ type: 'receipt', id: 'phone-a1', session_id: 3, state: 'cancelled' });
    expect(sheetState()).toBe('Cancelled: it won’t be typed.');
  });

  it('a command is never offered: the button stays off and says why, and the call alone sends nothing', async () => {
    const { phone, t } = live();
    render(<App phone={phone} />, root);
    openRow('S01');
    await vi.waitFor(() => $('textarea') ?? Promise.reject(new Error('no composer')), WAIT);
    for (const text of ['/clear', '!dir', '#remember this', '  \n/compact']) {
      phone.setDraft(1, text);
      expect(button('Message…').disabled, text).toBe(true);
      expect($('[data-why]')!.textContent).toBe('Commands (a message starting with /, ! or #) are typed on the PC only.');
      phone.askMessage(1);
      expect(phone.sheet.value).toBeNull();
    }
    // The boundary: a / that isn't first is a message.
    phone.setDraft(1, 'see a/b and #3!');
    expect(button('Message…').disabled).toBe(false);
    expect(actsSent(t)).toEqual([]);
  });

  it('to a session that needs you: off, named', async () => {
    const { phone, t } = live();
    t.deliver(waiting(1));
    render(<App phone={phone} />, root);
    openRow('S01');
    await vi.waitFor(() => $('textarea') ?? Promise.reject(new Error('no composer')), WAIT);
    phone.setDraft(1, 'hello');
    expect(button('Message…').disabled).toBe(true);
    expect($('[data-why]')!.textContent).toContain('S01 needs you');
    phone.askMessage(1);
    expect(phone.sheet.value).toBeNull();
  });
});

describe('Approve', () => {
  it('only under the review shown, on its to_at (the PC’s seen_to); approved, said', async () => {
    const { phone, t } = live();
    render(<App phone={phone} />, root);
    openRow('S02');
    expect(buttonOrNull('Approve…'), 'no review shown yet').toBeNull();
    phone.askApprove(2);
    expect(phone.sheet.value).toBeNull();
    button('Show the review').click();
    // Asked for, not here yet: nothing to approve.
    await vi.waitFor(() => ($('.review .note')?.textContent === 'Asking the PC for the review…' ? true : Promise.reject(new Error('the review view is not up'))), WAIT);
    expect(buttonOrNull('Approve…')).toBeNull();
    t.deliver({ ...REVIEW, session_id: 2, review: { ...(REVIEW.review as object), window: 'not a window' } });
    await new Promise((r) => setTimeout(r, 20));
    expect(buttonOrNull('Approve…'), 'a review that cannot be read').toBeNull();
    t.deliver({ ...REVIEW, session_id: 2 });
    (await waitButton('Approve…')).click();
    await sheet();
    expect($('.sheet h2')!.textContent).toBe("Approve S02's work?");
    expect($('.sheet')!.textContent).toContain(`Covers its work up to ${utc(TO_AT)}`);
    expect($('.sheet')!.textContent).toContain('Kaava’s own mark: nothing is committed, merged or pushed.');
    expect(actsSent(t)).toEqual([]);
    button('Approve').click();
    expect(actsSent(t)).toEqual([{ type: 'act', id: 'a1', based_on: { kind: 'review', rev: TO_AT }, msg: { type: 'review_approve', session_id: 2 } }]);
    t.deliver({ type: 'reviewed', session_id: 2, at: T0 + 60_000 });
    expect(sheetState()).toBe("Approved at 14:01: Kaava's own mark. Nothing was committed, merged or pushed.");
  });

  it('the PC says S02 did more since: refused in the plan’s words', async () => {
    const { phone, t } = live();
    render(<App phone={phone} />, root);
    openRow('S02');
    button('Show the review').click();
    t.deliver({ ...REVIEW, session_id: 2 });
    (await waitButton('Approve…')).click();
    await sheet();
    button('Approve').click();
    t.deliver({ type: 'review_refused', session_id: 2, reason: 'stale' });
    expect(sheetState()).toBe('S02 did more since you looked: open its review again.');
  });

  it('a newer review while the sheet is open: its confirm goes off, and the call alone is refused here', async () => {
    const { phone, t } = live();
    render(<App phone={phone} />, root);
    openRow('S02');
    button('Show the review').click();
    t.deliver({ ...REVIEW, session_id: 2 });
    (await waitButton('Approve…')).click();
    await sheet();
    const review = REVIEW.review as { window: Record<string, unknown> };
    t.deliver({ ...REVIEW, session_id: 2, review: { ...review, window: { ...review.window, to_at: TO_AT + 1 } } });
    expect(button('Approve').disabled).toBe(true);
    expect($('.sheet-stale')!.textContent).toBe('S02 changed since you opened this: close it and look again.');
    phone.confirm();
    expect(actsSent(t)).toEqual([]);
    expect(sheetState()).toBe('S02 did more since you looked: open its review again.');
  });
});

describe('stale, offline and dropped', () => {
  it('a session that moved on while the sheet was open: refused here; one the bridge finds stale: said', async () => {
    const { phone, t } = live();
    render(<App phone={phone} />, root);
    openRow('S03');
    (await waitButton('Interrupt…')).click();
    await sheet();
    t.deliver({ type: 'rev', session_id: 3, rev: 5 });
    expect(button('Interrupt').disabled).toBe(true);
    phone.confirm();
    expect(actsSent(t)).toEqual([]);
    expect(sheetState()).toBe('S03 changed since you looked: check it before trying again.');
    button('Close').click();
    // The race the phone can't see: the bridge's own check answers.
    (await waitButton('Interrupt…')).click();
    await sheet();
    button('Interrupt').click();
    expect(actsSent(t)[0].based_on).toEqual({ kind: 'state', rev: 5 });
    t.deliver({ type: 'act_refused', id: 'a2', reason: 'stale' });
    expect(sheetState()).toBe('S03 changed since you looked: check it before trying again.');
  });

  it('the PC unreachable: the actions are off and say so, the asks open nothing, and nothing is sent', async () => {
    const { phone, t } = live();
    render(<App phone={phone} />, root);
    openRow('S03');
    await waitButton('Interrupt…');
    phone.setDraft(3, 'later');
    t.drop();
    for (const b of ['Interrupt…', 'Hold…', 'Message…']) expect(button(b).disabled, b).toBe(true);
    expect($('.actions .note')!.textContent).toBe('Actions come back once the PC is connected.');
    phone.askInterrupt(3);
    phone.askHold(3, true);
    phone.askMessage(3);
    expect(phone.sheet.value).toBeNull();
    expect(actsSent(t)).toEqual([]);
  });

  it('a drop with the act in flight: "Not sent", and the reconnect sends no act, the draft still a draft', async () => {
    const { phone, t } = live();
    render(<App phone={phone} />, root);
    openRow('S03');
    phone.setDraft(1, 'kept for S01');
    (await waitButton('Interrupt…')).click();
    await sheet();
    button('Interrupt').click();
    expect(actsSent(t)).toHaveLength(1);
    t.drop();
    expect(sheetState()).toBe("Not sent: the PC didn't answer. Check S03 before trying again.");
    expect(buttonOrNull('Interrupt'), 'no second tap on a sheet that went out').toBeNull();
    const t2 = new FakeTransport();
    phone.attach(t2);
    // Before the fresh state: nothing can act.
    t2.deliver(welcomePhone(FEATURES));
    expect(button('Interrupt…').disabled).toBe(true);
    expect($('.actions .note')!.textContent).toBe('Waiting for the PC’s fresh state…');
    t2.deliver({ ...STATE, layout: undefined });
    fresh(t2);
    expect(button('Interrupt…').disabled).toBe(false);
    expect(actsSent(t2)).toEqual([]);
    expect(phone.drafts.value.get(1)).toBe('kept for S01');
  });

  it('no answer within 10 s: said, never retried', async () => {
    const { phone, t, timers } = live();
    render(<App phone={phone} />, root);
    openRow('S03');
    (await waitButton('Interrupt…')).click();
    await sheet();
    button('Interrupt').click();
    timers.run(9_999);
    expect(sheetState()).toBe('Sent to the PC…');
    timers.run(1);
    expect(sheetState()).toBe('No answer from the PC in 10 seconds. Check S03 before trying again.');
    expect(actsSent(t)).toHaveLength(1);
  });
});

describe('the keepalive', () => {
  it('a ping every 25 s while shown; no word for 10 s after it: PC unreachable; none in the background', () => {
    const { phone, t, timers, vis } = live();
    const pings = () => t.sent.filter((m) => m.type === 'ping').length;
    timers.run(PING_MS - 1);
    expect(pings()).toBe(0);
    timers.run(1);
    expect(pings()).toBe(1);
    t.deliver({ type: 'pong' });
    timers.run(PONG_MS);
    expect(phone.view.value.link.kind).toBe('live');
    // In the background: no ping at all.
    vis.set(true);
    timers.run(PING_MS * 4);
    expect(pings()).toBe(1);
    expect(timers.pending()).toBe(0);
    // Shown again: the next ping goes unanswered.
    vis.set(false);
    timers.run(PING_MS);
    expect(pings()).toBe(2);
    timers.run(PONG_MS - 1);
    expect(phone.view.value.link.kind).toBe('live');
    timers.run(1);
    expect(phone.view.value.link.kind).toBe('unreachable');
    expect(t.closed).toBe(true);
  });
});
