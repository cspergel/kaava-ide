// @vitest-environment jsdom
// "Approve/Answer sends" (the user's decision, 2026-11-30; ui/cosAnswer.ts). In the first greenfield
// run the user clicked Approve on the Chief of Staff's question and nothing happened in the
// terminal: the answer only filled the lead's composer, which was not shown, so nothing reached
// the lead. Now a Chief of Staff card's Acknowledge or Accept sends that answer to the lead's tab on
// the click, through the composer's own `compose` with `hold`: once per card, held while the lead
// works (or sent again once a dialog or a draft passes), refused when stale; the card says sending,
// waiting, sent or failed. Decline… and Let it run… (and everything else) still only fill.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/cos_msgs.json';
import type { ComposeClientMsg } from '../compose';
import type { PlanMsg } from '../plan';
import type { CosMsg } from '../state/cos';
import { mount } from '../testing/render';
import { waiting, working, world, type World } from '../testing/status-world';
import { ackKey, answerLead, answerOf, offerKey, retryAnswer } from './cosAnswer';
import { Overlays } from './mount';

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  vi.useRealTimers();
});

const PLAN = fixtures.server.find((e) => e.name === 'plan_v2')!.json as unknown as PlanMsg;
const COS = fixtures.server.find((e) => e.name === 'cos')!.json as unknown as CosMsg;
const ACK = { lead: 'kaava-supervisor-lead', id: 'R12' };

interface Setup {
  w: World;
  root: HTMLElement;
  compose: ComposeClientMsg[];
}

async function setup(lead = 1): Promise<Setup> {
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(COS.cos.at as number);
  const w = world({ App: [1, 2, 3] });
  const compose: ComposeClientMsg[] = [];
  w.store.plans.connect(() => {}, ['plan', 'cos', 'compose']);
  w.store.cos.connect(() => {}, ['plan', 'cos', 'compose']);
  w.store.composer.connect((m) => compose.push(m), ['plan', 'cos', 'compose']);
  w.store.plans.sync(w.store.projects.value);
  // The lead's tab, as the Chief of Staff sheet names it.
  w.store.cos.setLeads(w.key('App'), [{ lead: 'kaava-lead', session_id: lead }]);
  const m = mount(<Overlays store={w.store} actions={w.actions} />);
  unmounts.push(m.unmount);
  w.store.plans.take({ ...PLAN, path: 'C:\\Work\\App' });
  w.store.plans.openMap(w.key('App'));
  await until(() => m.root.querySelector('[data-graph]'), 'graph');
  w.store.cos.take(COS);
  return { w, root: m.root, compose };
}

const until = <T,>(get: () => T | null | undefined | false, what: string): Promise<T> =>
  vi.waitFor(() => get() || Promise.reject(new Error(`no ${what} yet`)), { timeout: 5000, interval: 5 }) as Promise<T>;
const button = (root: HTMLElement, text: string): HTMLButtonElement | undefined => [...root.querySelectorAll('button')].find((b) => b.textContent === text);
const ackCard = (s: Setup): Promise<HTMLElement> => until(() => s.root.querySelector<HTMLElement>('.cos-card[data-ack]'), 'ack card');
const answeredLine = (s: Setup): string | null | undefined => s.root.querySelector('[data-answered]')?.textContent;
const key = (s: Setup): string => {
  const k = [...s.w.store.composer.delivered.value.keys()].find((x) => x.startsWith(`ack:${ACK.lead}#${ACK.id}#`));
  if (!k) throw new Error('no delivery');
  return k;
};

describe('Acknowledge sends', () => {
  it('delivers one compose to the lead with exactly the card\'s answer, and the card says so; the composer is untouched', async () => {
    const s = await setup();
    const before = s.w.store.composer.text.value;
    button(await ackCard(s), 'Acknowledge')!.click();
    expect(s.compose).toEqual([{ type: 'compose', id: expect.stringMatching(/^cos-/), to: [1], text: 'ack R12', hold: true }]);
    expect([s.w.store.composer.text.value, s.w.store.composer.open.value], 'nothing filled, nothing summoned').toEqual([before, false]);
    expect(s.w.store.plans.open.value, 'the Build Map stays open').not.toBeNull();
    await until(() => answeredLine(s) === `${ACK.lead} · scope R12: sending… · waiting for the lead`, 'sending');
    expect(s.root.querySelector('.cos-card[data-ack]'), 'no second Acknowledge to click').toBeNull();
    s.w.store.composer.receipt({ type: 'receipt', id: (s.compose[0] as { id: string }).id, session_id: 1, state: 'sent' });
    await until(() => answeredLine(s) === `${ACK.lead} · scope R12: sent · waiting for the lead`, 'sent');
  });

  it('is held while the lead works and delivered at its prompt (the supervisor\'s hold), sent once', async () => {
    const s = await setup();
    s.w.feed(working(1));
    button(await ackCard(s), 'Acknowledge')!.click();
    const id = (s.compose[0] as { id: string }).id;
    expect(s.compose).toEqual([{ type: 'compose', id, to: [1], text: 'ack R12', hold: true }]);
    s.w.store.composer.receipt({ type: 'receipt', id, session_id: 1, state: 'held', reason: 'working' });
    await until(() => answeredLine(s) === `${ACK.lead} · scope R12: waiting: the lead is working · sends when its turn ends · waiting for the lead`, 'waiting');
    s.w.feed(waiting(1));
    s.w.store.composer.receipt({ type: 'receipt', id, session_id: 1, state: 'delivered' });
    await until(() => answeredLine(s) === `${ACK.lead} · scope R12: sent · waiting for the lead`, 'sent');
    expect(s.compose, 'the supervisor typed the held copy: the client sends nothing again').toHaveLength(1);
  });

  it('skipped at a dialog, it goes again at the lead\'s next state change (never into the dialog, no timer)', async () => {
    const s = await setup();
    button(await ackCard(s), 'Acknowledge')!.click();
    const first = (s.compose[0] as { id: string }).id;
    s.w.store.composer.receipt({ type: 'receipt', id: first, session_id: 1, state: 'skipped', reason: 'needs_you' });
    expect(answerOf(s.w.store, key(s))).toMatchObject({ at: 'waiting', words: 'waiting: the lead needs you in its tab first (a permission or a question) · sends once you have answered it there', retry: true });
    expect(s.compose).toHaveLength(1);
    s.w.feed(working(1));
    expect(s.compose).toEqual([s.compose[0], { type: 'compose', id: expect.stringMatching(/^cos-/), to: [1], text: 'ack R12', hold: true }]);
    expect((s.compose[1] as { id: string }).id).not.toBe(first);
    s.w.feed(waiting(1));
    expect(s.compose, 'once: a new state with no new skip sends nothing more').toHaveLength(2);
  });

  // The user's run of 2026-11-30 ("answers don't reach it"): the supervisor skips an answer for a
  // draft at the lead's Idle prompt (it never holds one), and waiting for the tab's next state
  // change left it at "waiting · sends when it can" for good. Now: failed, why, and Retry.
  it('skipped for a draft or a key, it fails and says why, never goes by itself, and Retry sends the same answer once', async () => {
    const s = await setup();
    button(await ackCard(s), 'Acknowledge')!.click();
    const first = (s.compose[0] as { id: string }).id;
    s.w.store.composer.receipt({ type: 'receipt', id: first, session_id: 1, state: 'skipped', reason: 'draft' });
    expect(answerOf(s.w.store, key(s))).toMatchObject({ at: 'failed', retry: true, words: "failed: there is unsent text at the lead's prompt: send it or clear it (Esc) in its tab, then Retry" });
    const card = await until(() => s.root.querySelector<HTMLElement>('.cos-card[data-ack]'), 'the card again');
    expect(card.querySelector('[data-answer="failed"]')!.textContent).toContain('unsent text');
    s.w.feed(working(1));
    s.w.feed(waiting(1));
    expect(s.compose, 'nothing goes by itself').toHaveLength(1);
    button(card, 'Retry')!.click();
    expect(s.compose).toEqual([s.compose[0], { type: 'compose', id: expect.stringMatching(/^cos-/), to: [1], text: 'ack R12', hold: true }]);
    const second = (s.compose[1] as { id: string }).id;
    s.w.store.composer.receipt({ type: 'receipt', id: second, session_id: 1, state: 'skipped', reason: 'typing' });
    expect(answerOf(s.w.store, key(s))).toMatchObject({ at: 'failed', retry: true });
    expect(retryAnswer(s.w.store, key(s))).toBeNull();
    expect(retryAnswer(s.w.store, key(s)), 'on its way: a second Retry is refused').toBe('not sent again: it is on its way already');
    expect(s.compose).toHaveLength(3);
    s.w.store.composer.receipt({ type: 'receipt', id: (s.compose[2] as { id: string }).id, session_id: 1, state: 'sent' });
    expect(answerOf(s.w.store, key(s))).toMatchObject({ at: 'sent', retry: false });
  });

  it('a second click on the same card is refused', async () => {
    const s = await setup();
    const card = await ackCard(s);
    const ack = button(card, 'Acknowledge')!;
    ack.click();
    ack.click();
    expect(s.compose).toHaveLength(1);
    expect(answerLead(s.w.store, { key: key(s), text: 'ack R12', lead: 1 })).toBe('not sent: answered already');
    expect(s.compose).toHaveLength(1);
  });

  it("fails when the lead's tab is gone, says why, and may go again", async () => {
    const s = await setup(9);
    button(await ackCard(s), 'Acknowledge')!.click();
    expect(s.compose, 'nothing sent to a tab that is not there').toEqual([]);
    const card = await until(() => s.root.querySelector<HTMLElement>('.cos-card[data-ack] [data-answer="failed"]'), 'failed');
    expect(card.textContent).toBe("failed: the lead's tab is gone");
    expect(button(s.root.querySelector<HTMLElement>('.cos-card[data-ack]')!, 'Acknowledge')!.disabled).toBe(false);
  });
});

describe("an offer's Accept sends", () => {
  it('sends the offer\'s answer to the lead once (its caret dropped), and the card says so', async () => {
    const s = await setup();
    const offer = await until(() => s.root.querySelector<HTMLElement>('[data-offer="tries:T04"]'), 'offer');
    button(offer, 'Accept')!.click();
    expect(s.compose).toEqual([{ type: 'compose', id: expect.stringMatching(/^cos-/), to: [1], text: 'Offer accepted: T04 needed 3 tries; ask the lead for a retro? Make the change and log it.', hold: true }]);
    await until(() => s.root.querySelector('[data-offer="tries:T04"] [data-answer="sending"]'), 'sending');
    const again = button(s.root.querySelector<HTMLElement>('[data-offer="tries:T04"]')!, 'Accept')!;
    expect(again.disabled).toBe(true);
    again.click();
    expect(s.compose).toHaveLength(1);
  });
});

describe('every other Chief of Staff button still only fills', () => {
  it('Decline… fills the composer for the lead and sends nothing', async () => {
    const s = await setup();
    button(await ackCard(s), 'Decline…')!.click();
    expect([s.w.store.composer.text.value, s.w.store.composer.to.value]).toEqual(['no R12: ', [1]]);
    expect(s.compose).toEqual([]);
  });

  it('Let it run… (a denied tool) fills the composer and sends nothing', async () => {
    const s = await setup();
    const cos = structuredClone(COS.cos) as unknown as CosMsg['cos'] & { goals: Array<{ reports: Array<{ recent: unknown[] }> }> };
    cos.goals[0].reports[0].recent.push({ at: (COS.cos.at as number) - 1000, kind: 'blocked', ticket: 'T02', id: 'B2', ack: true, outcome: 'kaava-merger: git merge was denied (auto mode)', decisions: [] });
    s.w.store.cos.take({ type: 'cos', cos });
    const card = await until(() => [...s.root.querySelectorAll<HTMLElement>('.cos-card[data-ack]')].find((c) => c.textContent?.includes('blocked B2')), 'the blocked card');
    button(card, 'Let it run…')!.click();
    expect(s.w.store.composer.text.value).toBe('B2: you may run the denied action yourself');
    expect(s.compose).toEqual([]);
  });

  it('with no lead tab known, Acknowledge falls back to filling the composer (nothing sent to a guessed tab)', async () => {
    const s = await setup();
    s.w.store.cos.setLeads(s.w.key('App'), []);
    s.w.store.plans.openMap(s.w.key('App'));
    button(await ackCard(s), 'Acknowledge')!.click();
    expect(s.w.store.composer.text.value).toBe('ack R12');
    expect(s.compose).toEqual([]);
  });
});

// Last: an Ack answered by the user's own Enter stays answered for the window (state/cosView.ts `isAnswered`).
describe('stale', () => {
  it('a stale card (answered already, or withdrawn) is refused, nothing sent', async () => {
    const s = await setup();
    expect(answerLead(s.w.store, { key: ackKey({ ...ACK, at: 1 }), text: 'ack R12', lead: 1, stale: 'answered already' })).toBe('not sent: answered already');
    expect(answerLead(s.w.store, { key: offerKey('gone'), text: 'Offer accepted: x', lead: 1, stale: 'the offer was withdrawn' })).toBe('not sent: the offer was withdrawn');
    expect(s.compose).toEqual([]);
    // The user's own Enter answered it first (the composer's last send): the card is already answered.
    s.w.store.composer.sent.value = { id: 'm1', receipts: new Map([[1, { state: 'sent' }]]), text: 'ack R12' } as never;
    await until(() => answeredLine(s) === `${ACK.lead} · scope R12: answered · waiting for the lead`, 'answered');
    expect(button(s.root, 'Acknowledge')).toBeUndefined();
    expect(s.compose).toEqual([]);
  });
});
