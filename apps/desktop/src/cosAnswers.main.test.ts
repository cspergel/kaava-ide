// @vitest-environment jsdom
// The user's run of 2026-11-30 ("the chief of staff is not controlling claude"; "Answers don't
// reach it"), replayed in the real main.ts with the fake socket and a fake supervisor that answers
// `compose` by the real one's rule (crates/kaava-supervisor/src/compose.rs `check`): a Claude tab,
// Needs you skipped (held only once waiting), Working held, a **draft skipped** (never held: rule
// 10), a key just pressed skipped (rule 11), one held message a tab (`already_holding`).
//
// Door 2 (Run…) → Go → the autonomous brief, once → the lead works and stops at its prompt with no
// `kaava-questions` block and no plan for the run (another prompt took it off its brief). Then:
// - the Build Map, opened from the Watch view, offers no planning preset while the run is on (A);
// - the panel's cards (Acknowledge, an offer's Accept, a round's Answer) go to the lead's tab (not
//   the project's first Claude tab), and say truthfully what became of them. The cause (B): the
//   lead at its Idle prompt with a draft (a digit typed to pick a Claude menu's option, or Up/Down,
//   with no Enter after it). The supervisor skips the answer (`draft`); the panel said "waiting ·
//   sends when it can" and waited for the tab's next state change, which never came: nothing
//   reached the lead, and nothing said so. Now it fails, says why and offers Retry;
// - Restart the run sends the brief again after a confirm (C).
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import cosFixtures from '../../../crates/kaava-ipc/fixtures/cos_msgs.json';
import findFixtures from '../../../crates/kaava-ipc/fixtures/plan_find_msgs.json';
import { FakeSocket, session, startApp, stubApp } from './testing/fake-socket';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    activate(): void {}
    onContextLoss(): void {}
    dispose(): void {}
  },
}));

const APP = 'C:\\Work\\App';
const FEATURES = ['focus', 'kitty', 'pause', 'snapshot', 'signals', 'compose', 'plan', 'cos', 'playbooks', 'plan_find'];
const IDLE = '✳ Claude Code';
const BUSY = '◐ Mapping the project';
const WAITING = '✳ Fixing the build';
const COS = cosFixtures.server.find((e) => e.name === 'cos')!.json as { type: 'cos'; cos: Record<string, unknown> };
const ROUND = cosFixtures.server.find((e) => e.name === 'questions_reply')!.json;
const FOUND = findFixtures.server.find((e) => e.name === 'plan_found')!.json;

type Phase = 'idle' | 'working' | 'needsYou';
interface Tab {
  phase: Phase;
  /** The user's draft at its prompt, as the supervisor's tracker sees it. */
  draft: boolean;
  /** A key pressed in the last 2 s. */
  typing: boolean;
  held?: { id: string; text: string };
}

/**
 * The supervisor's side of `compose` (compose.rs `check`, session.rs `compose`/`retry_held`), and
 * what each tab was typed. A test moves a tab with `phase`, which sends its signals as the real one
 * does and checks a held copy again.
 */
class FakeSupervisor {
  tabs = new Map<number, Tab>();
  typed: Array<[number, string]> = [];
  private seen = 0;
  constructor(private ws: FakeSocket) {}
  tab(id: number, t: Partial<Tab> = {}): void {
    this.tabs.set(id, { phase: 'idle', draft: false, typing: false, ...t });
  }
  private receipt(id: string, session: number, state: string, reason?: string): void {
    this.ws.receive({ type: 'receipt', id, session_id: session, state, ...(reason ? { reason } : {}) });
  }
  /** One copy checked: typed, held or skipped. */
  private check(id: string, s: number, text: string, held: boolean): void {
    const t = this.tabs.get(s);
    if (!t) return this.receipt(id, s, 'skipped', 'no_session');
    const verdict: [string, string?] =
      t.phase === 'needsYou' ? (held ? ['held', 'needs_you'] : ['skipped', 'needs_you'])
      : t.phase === 'working' ? ['held', 'working']
      : t.draft ? (held ? ['held', 'draft'] : ['skipped', 'draft'])
      : t.typing ? (held ? ['held', 'typing'] : ['skipped', 'typing'])
      : ['type'];
    if (verdict[0] === 'type') {
      t.held = undefined;
      this.typed.push([s, text]);
      return this.receipt(id, s, 'sent');
    }
    if (verdict[0] === 'held') t.held = { id, text };
    else if (held) t.held = undefined;
    this.receipt(id, s, verdict[0], verdict[1]);
  }
  /** Each `compose` the app sent since the last pump, and the questions read. */
  pump(): void {
    for (const m of this.ws.sent.slice(this.seen)) {
      if (m.type === 'compose') {
        for (const s of m.to as number[]) {
          if (this.tabs.get(s)?.held) this.receipt(m.id as string, s, 'skipped', 'already_holding');
          else this.check(m.id as string, s, m.text as string, false);
        }
      }
    }
    this.seen = this.ws.sent.length;
  }
  phase(id: number, p: Phase): void {
    const t = this.tabs.get(id)!;
    t.phase = p;
    this.ws.receive({ type: 'signals', session_id: id, title: p === 'working' ? BUSY : p === 'needsYou' ? WAITING : IDLE, cursor_hidden: p === 'needsYou' });
    if (t.held) this.check(t.held.id, id, t.held.text, true);
    this.pump();
  }
}

const until = <T,>(get: () => T | null | undefined | false, what: string, timeout = 5000): Promise<T> =>
  vi.waitFor(() => get() || Promise.reject(new Error(`no ${what} yet`)), { timeout, interval: 5 }) as Promise<T>;
const buttons = (root: ParentNode, label: string): HTMLButtonElement[] => [...root.querySelectorAll<HTMLButtonElement>('button')].filter((b) => b.textContent === label);
const button = (root: ParentNode, label: string): HTMLButtonElement | undefined => buttons(root, label)[0];
const walk = (): HTMLElement | null => document.querySelector<HTMLElement>('section.walk');
const titled = (t: string): Promise<HTMLElement> => until(() => document.querySelector('#wk-title')?.textContent === t && walk(), t);
const panel = (): HTMLElement | null => document.querySelector<HTMLElement>('section.walk [data-hook="cos-panel"] aside.cdock');

beforeEach(() => {
  stubApp();
  localStorage.clear();
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

/** Door 2 (Run…) on App, Go, to its Watch view: the lead S02 started, the brief typed into it once. */
async function started(): Promise<{ ws: FakeSocket; sup: FakeSupervisor }> {
  const ws = await startApp(FEATURES);
  const sup = new FakeSupervisor(ws);
  sup.tab(1);
  ws.receive({ type: 'sessions', sessions: [session(1, APP, 'claude')] });
  ws.receive({ type: 'signals', session_id: 1, title: IDLE, cursor_hidden: false });
  // Door 2 from the project row (Run…): its plans found, Go with the defaults (Smart, Opus, Goal).
  (await until(() => document.querySelector<HTMLButtonElement>('#sidebar [data-run-plan]'), 'Run…')).click();
  await titled('Run an existing project');
  await until(() => ws.sent.some((m) => m.type === 'plan_find'), 'plan_find');
  // The sheet's redraw hook is set by an effect: the reply comes after it, as a real one does.
  await new Promise((r) => setTimeout(r, 50));
  ws.receive(FOUND);
  button(walk()!, 'Go ▶')!.click();
  await until(() => ws.sent.some((m) => m.type === 'spawn'), 'spawn');
  sup.tab(2);
  ws.receive({ type: 'spawned', session: { ...session(2, APP, 'claude'), title: 'S02 · Claude' } });
  sup.phase(2, 'idle');
  await until(() => ws.sent.some((m) => m.type === 'compose'), 'the brief');
  sup.pump();
  expect(sup.typed).toHaveLength(1);
  expect(sup.typed[0][0]).toBe(2);
  expect(sup.typed[0][1]).toContain('You are the Chief of Staff for this goal');
  await titled('Watching App');
  return { ws, sup };
}

/** The lead's turn: it works, then stops at its prompt; the walkthrough reads its questions (none). */
async function turn(ws: FakeSocket, sup: FakeSupervisor, reply: object = { type: 'questions_reply', session_id: 2 }): Promise<void> {
  const asked = ws.sent.filter((m) => m.type === 'questions_reply').length;
  sup.phase(2, 'working');
  await until(() => walk()?.textContent?.includes('The lead is working'), 'the lead working');
  sup.phase(2, 'idle');
  await until(() => ws.sent.filter((m) => m.type === 'questions_reply').length > asked, 'questions_reply');
  ws.receive(reply);
}

describe('a Chief of Staff run, as the user ran it', { timeout: 30_000 }, () => {
  it('(A) the Build Map from the Watch view offers no planning preset while the run is on', async () => {
    const { ws, sup } = await started();
    await turn(ws, sup);
    button(walk()!, 'Open Build Map')!.click();
    await until(() => ws.sent.some((m) => m.type === 'watch_plan'), 'watch_plan');
    ws.receive({ type: 'plan', path: APP, file: 'docs/BUILD-PLAN.md', versions: [], source: 'build_plan' });
    const map = await until(() => document.querySelector<HTMLElement>('.bm-empty'), 'the empty Build Map');
    expect(map.querySelector('[data-preset]'), 'a planning preset during the run').toBeNull();
    expect(map.textContent).toContain('The Chief of Staff is writing the plan');
    expect(ws.sent.filter((m) => m.type === 'compose'), 'only the brief').toHaveLength(1);
  });

  it('(B) answers go to the lead; skipped for a draft, the card says so and Retry sends it once the draft is gone', async () => {
    const { ws, sup } = await started();
    await turn(ws, sup);
    // The panel's cards: an Ack and an offer from the leads' reports.
    await until(() => ws.sent.some((m) => m.type === 'watch_cos'), 'watch_cos');
    ws.receive(COS);
    const ack = await until(() => panel()?.querySelector<HTMLElement>('.cos-card[data-ack]'), 'the Ack card');
    // The lead at its prompt with a draft the user can't see (a digit typed at a menu, no Enter).
    sup.tabs.get(2)!.draft = true;
    button(ack, 'Acknowledge')!.click();
    sup.pump();
    expect(ws.sent.filter((m) => m.type === 'compose').at(-1)).toMatchObject({ to: [2], text: 'ack R12', hold: true });
    expect(sup.typed, 'skipped: nothing typed').toHaveLength(1);
    // Truthful: not "waiting · sends when it can" (nothing would ever send it), but failed, why, and Retry.
    const failed = await until(() => panel()?.querySelector<HTMLElement>('[data-answer="failed"]'), 'the failed state');
    expect(failed.textContent).toContain('unsent text at the lead');
    expect(panel()!.textContent).not.toContain('sends when it can');
    // Nothing more goes by itself: no state change at an Idle prompt.
    sup.phase(2, 'idle');
    expect(sup.typed).toHaveLength(1);
    // The user clears the draft (Esc in the tab) and clicks Retry: typed, once.
    sup.tabs.get(2)!.draft = false;
    button(panel()!, 'Retry')!.click();
    sup.pump();
    expect(sup.typed.at(-1)).toEqual([2, 'ack R12']);
    await until(() => panel()?.textContent?.includes('scope R12: sent'), 'sent');
    expect(button(panel()!, 'Retry')).toBeUndefined();

    // A key just pressed in the tab: the same (failed, Retry).
    sup.tabs.get(2)!.typing = true;
    const offer = await until(() => panel()?.querySelector<HTMLElement>('[data-offer="tries:T04"]'), 'the offer');
    button(offer, 'Accept')!.click();
    sup.pump();
    await until(() => panel()?.querySelector('[data-offer="tries:T04"] [data-answer="failed"]'), 'the offer failed');
    sup.tabs.get(2)!.typing = false;
    button(panel()!.querySelector<HTMLElement>('[data-offer="tries:T04"]')!, 'Retry')!.click();
    sup.pump();
    expect(sup.typed.at(-1)).toEqual([2, 'Offer accepted: T04 needed 3 tries; ask the lead for a retro? Make the change and log it.']);

    // A round of questions at a dialog: waiting (truthfully), and sent by itself once it is answered.
    await turn(ws, sup, { ...ROUND, session_id: 2 });
    sup.phase(2, 'needsYou');
    // The window's status follows (its publish is throttled): the lead's tile says Needs you.
    await until(() => walk()?.querySelector('[aria-label="Open S02 · Claude"]')?.textContent?.includes('Needs you'), 'the lead needs you');
    const answer = await until(() => panel() && button(panel()!.querySelector<HTMLElement>('.cdock-qs')!, 'Answer'), 'the round');
    answer.click();
    sup.pump();
    await until(() => panel()?.querySelector('.cdock-qs [data-answer="waiting"]')?.textContent?.includes('needs you'), 'waiting at the dialog');
    const sent = ws.sent.filter((m) => m.type === 'compose').length;
    sup.phase(2, 'idle');
    await until(() => ws.sent.filter((m) => m.type === 'compose').length > sent, 'the answer sent again');
    sup.pump();
    expect(sup.typed.at(-1)).toEqual([2, '1. yes\n2. yes']);
    await until(() => panel()?.querySelector('.cdock-qs [data-answer="sent"]'), 'sent');
    // Never the project's first Claude tab.
    expect(sup.typed.filter(([s]) => s !== 2)).toEqual([]);
  });

  it('(C) the lead went off the plan: Restart the run sends the brief again, after a confirm', async () => {
    const { ws, sup } = await started();
    const brief = sup.typed[0][1];
    await turn(ws, sup);
    const p = await until(() => panel(), 'the panel');
    // Off the run: its turn ended, no plan for this run yet, and no blocker question open.
    await until(() => p.querySelector('[data-lead-state="off"]')?.textContent?.includes('gone off the run'), 'the lead off the run');
    expect(p.querySelector('[data-sec="needs"] h3')!.textContent).toBe('Needs you (1)');
    button(p, 'Restart the run…')!.click();
    expect(ws.sent.filter((m) => m.type === 'compose'), 'nothing before the confirm').toHaveLength(1);
    button(panel()!, 'Cancel')!.click();
    button(panel()!, 'Restart the run…')!.click();
    button(panel()!, 'Send the brief again')!.click();
    sup.pump();
    expect(sup.typed).toHaveLength(2);
    expect(sup.typed[1][0]).toBe(2);
    expect(sup.typed[1][1]).toContain(brief);
    // A new run: its round 1 is a new key, answerable.
    await turn(ws, sup, { ...ROUND, session_id: 2, block: { ...ROUND.block, round: 1 } });
    const answer = await until(() => panel() && button(panel()!.querySelector<HTMLElement>('.cdock-qs')!, 'Answer'), 'the round');
    expect(answer.disabled).toBe(false);
  });

  it('(D) a lead with its plan written, or asking a blocker, is not off the run; a blocker answers once with its state', async () => {
    const { ws, sup } = await started();
    // The plan for this run (the Chief of Staff's `cos`): the lead idle after a step is not flagged.
    ws.receive({ type: 'plan', path: APP, file: 'docs/BUILD-PLAN.md', versions: [], source: 'build_plan', plan: { schema: 'kaava.build-plan/2', title: 'App', cos: { folder: 'docs/cos/app', integration: 'cos/app' }, phases: [{ id: 'S1', name: 'one' }], tasks: [{ id: 'T01', phase: 'S1', name: 'a', state: 'done', after: [] }] } });
    await turn(ws, sup);
    const p = await until(() => panel()?.querySelector('[data-lead-state]') && panel(), 'the panel');
    expect(p.querySelector('[data-lead-state]')!.getAttribute('data-lead-state')).toBe('idle');
    expect(p.textContent).not.toContain('gone off the run');
    expect(p.querySelector('[data-sec="needs"] h3')!.textContent).toBe('Needs you (0)');
    // A blocker: one question, round 1, answered in the Watch view's line in one click.
    const one = { ...ROUND, session_id: 2, block: { round: 1, questions: [ROUND.block!.questions![0]] } };
    await turn(ws, sup, one);
    expect(panel()!.querySelector('[data-lead-state]')).toBeNull();
    const line = await until(() => walk()?.querySelector<HTMLElement>('[aria-label="The lead"]'), 'the lead line');
    await until(() => line.textContent?.includes('Keep the cache on disk?'), 'the blocker');
    sup.tabs.get(2)!.draft = true;
    button(line, 'Answer')!.click();
    sup.pump();
    await until(() => walk()?.querySelector('[aria-label="The lead"] [data-answer="failed"]'), 'failed, truthfully');
    sup.tabs.get(2)!.draft = false;
    button(walk()!.querySelector<HTMLElement>('[aria-label="The lead"]')!, 'Retry')!.click();
    sup.pump();
    expect(sup.typed.at(-1)![0]).toBe(2);
    await until(() => walk()?.querySelector('[aria-label="The lead"] [data-answer="sent"]'), 'sent');
    expect(sup.typed.filter(([s]) => s === 2)).toHaveLength(2);
  });
});
