import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import serverMsgs from '../../../../crates/kaava-ipc/fixtures/server_msgs.json';
import { alertsEnd } from './alerts';
import { batch } from './batch';
import { AWAY_MS, Client, pinWords, type Clock, type PinWent } from './client';
import { bits } from './talk';

/** The PC's end of a channel, and a clock the test turns. */
class Pc implements Clock {
  t = 1_000_000;
  sent: Array<Record<string, any>> = [];
  timers: Array<{ at: number; fn: () => void }> = [];
  said: string[] = [];
  closed = false;
  private msg: (t: string) => void = () => {};
  private end: () => void = () => {};
  now = (): number => this.t;
  after = (fn: () => void, ms: number): (() => void) => {
    const x = { at: this.t + ms, fn };
    this.timers.push(x);
    return () => {
      this.timers = this.timers.filter((y) => y !== x);
    };
  };
  pass(ms: number): void {
    const end = this.t + ms;
    for (;;) {
      const next = this.timers.filter((x) => x.at <= end).sort((a, b) => a.at - b.at)[0];
      if (!next) break;
      this.timers = this.timers.filter((x) => x !== next);
      this.t = next.at;
      next.fn();
    }
    this.t = end;
  }
  transport(): any {
    return { send: (t: string) => this.sent.push(JSON.parse(t)), onMessage: (f: any) => (this.msg = f), onClose: (f: any) => (this.end = f), close: () => this.drop() };
  }
  say(m: object): void {
    this.msg(JSON.stringify(m));
  }
  drop(): void {
    this.closed = true;
    this.end();
  }
  take(type: string): Array<Record<string, any>> {
    const out = this.sent.filter((m) => m.type === type);
    this.sent = this.sent.filter((m) => m.type !== type);
    return out;
  }
}

let pc: Pc;
let c: Client;
const session = (id: number, o: object = {}): object => ({ session_id: id, title: `S0${id} · Shell`, program: 'shell', alive: true, exit_code: null, ...o });
const welcome = { type: 'welcome_phone', v: 1, pc_name: 'Studio', features: ['phone_remote'], transport: 'tailscale', pc: 'awake' };
const view = (id: number, seq: number, lines: string[], o: object = {}): object => ({ type: 'view', session_id: id, seq, full: true, cols: 60, rows: lines.length, top: 0, styles: [[null, null, 0]], changed: lines.map((t, at) => ({ at, runs: t ? [[0, t.length, 0, t]] : [] })), ...o });

beforeEach(() => {
  pc = new Pc();
  c = new Client(undefined, pc);
  c.onSay = (w) => pc.said.push(w);
  c.attach(pc.transport());
  pc.say(welcome);
  pc.say({ type: 'sessions', sessions: [session(1), session(2), session(3)] });
  pc.say({ type: 'workspace', projects: [{ id: 'p1', name: 'shop', tabs: [{ session_id: 1, name: 'Checkout' }, { session_id: 2, name: 'dev server' }] }] });
  pc.say({ type: 'tab_state', session_id: 1, agent: 'claude', state: 'working', since: 500 });
});

const Q = ['Run npm install?', '❯ 1. Yes', '  2. No'];
it('keeps a command apart from the line under it: only the screen\'s own width says a line was wrapped', () => {
  c.view(1);
  pc.say(view(1, 1, ['Bash command', '', '  npm install zod@4 --save-exact', '  Install the validator', '', 'Do you want to proceed?', '❯ 1. Yes', '  2. No']));
  expect(c.menu()!.body).toContain('--save-exact\n  Install the validator');
});

function ask(at = 0): void {
  pc.say({ type: 'tab_state', session_id: 1, agent: 'claude', state: 'needs_you', since: 600 });
  c.view(1);
  pc.say(view(1, 1, Q.map((l, i) => (i === 0 ? l : `${i - 1 === at ? '❯' : ' '}${l.slice(1)}`))));
  pc.sent = [];
}

describe('finding a tab', () => {
  it("shows the desktop's projects and names, missions, states, and tabs it hasn't named", () => {
    pc.say({ type: 'mission', id: 4, title: 'Checkout flow', leads: [1], last_at: 9 });
    pc.say({ type: 'hook', session_id: 1, hook: { seq: 1, turn: 'needs_you', asks: [{ label: 'asks to run npm install' }] } });
    pc.say({ type: 'tab_state', session_id: 1, agent: 'claude', state: 'needs_you', since: 600 });
    const p = c.projects();
    expect(p.map((x) => [x.name, x.groups.map((g) => [g.mission, g.tabs.map((t) => t.name)])])).toEqual([
      ['shop', [[null, ['dev server']], ['Checkout flow', ['Checkout']]]],
      ['Other tabs', [[null, ['Shell']]]],
    ]);
    expect(c.needs()).toMatchObject([{ id: 1, kind: 'claude', mark: 'need', label: 'asks to run npm install' }]);
    expect(c.tab(2)).toMatchObject({ kind: 'shell', mark: 'idle', state: null });
  });

  it('marks a finished or failed tab until it is opened, and again when it finishes again', () => {
    pc.say({ type: 'tab_state', session_id: 1, agent: 'claude', state: 'done', since: 700 });
    expect(c.tab(1)!.unseen).toBe(true);
    c.sawTab(1);
    expect(c.tab(1)!.unseen).toBe(false);
    pc.say({ type: 'tab_state', session_id: 1, agent: 'claude', state: 'done', since: 900 });
    expect(c.tab(1)!.unseen).toBe(true);
    pc.say({ type: 'exited', session_id: 2, exit_code: 1, killed: false });
    expect(c.tab(2)).toMatchObject({ mark: 'fail', alive: false, exitCode: 1 });
  });

  it('says once that a chat elsewhere is done, and only when its helpers are too', () => {
    const told: number[] = [];
    c.onDone = (t) => told.push(t.id);
    const state = (state: string, since: number, helpers?: number): void => pc.say({ type: 'tab_state', session_id: 1, agent: 'claude', state, since, helpers });
    state('done', 700, 2);
    expect([c.tab(1)!.unseen, c.tab(1)!.helpers, told]).toEqual([false, 2, []]);
    state('done', 800);
    state('done', 800);
    expect([c.tab(1)!.unseen, told]).toEqual([true, [1]]);
    // One found finished as the phone looks is Home's to tell; the one on the screen says it itself.
    pc.say({ type: 'tab_state', session_id: 3, agent: 'codex', state: 'done', since: 900 });
    c.view(1);
    state('working', 1000);
    state('done', 1100);
    expect(told).toEqual([1]);
  });

  it('a message from here makes a chat at work the last worked on', () => {
    expect(c.tab(1)!.last).toBe(500);
    pc.pass(9_000);
    c.sendText(1, 'And the footer');
    pc.say({ type: 'remote_input_ok', id: pc.take('remote_input')[0].id });
    expect(c.tab(1)!.last).toBeGreaterThan(500);
    expect(c.tab(1)!.since).toBe(500);
  });

  it("gives a tab its project's colour, and none where there is none", () => {
    pc.say({ type: 'workspace', projects: [{ id: 'p1', name: 'shop', color: 'Teal', tabs: [{ session_id: 1, name: 'Checkout' }] }, { id: 'p2', name: 'lab', tabs: [{ session_id: 2, name: 'dev server' }] }] });
    expect([c.tab(1)!.color, c.tab(2)!.color, c.tab(3)!.color]).toEqual(['teal', null, null]);
    expect(c.projects().map((p) => p.color)).toEqual(['teal', null, null]);
  });

  it('asks once a turn how an unseen finished tab answered, and never shows the last turn\'s words', () => {
    pc.sent = [];
    const done = (since: number): void => pc.say({ type: 'tab_state', session_id: 1, agent: 'claude', state: 'done', since });
    done(700);
    pc.say({ type: 'sessions', sessions: [session(1), session(2)] });
    expect(pc.take('last_answer')).toMatchObject([{ session_id: 1 }]);
    expect(c.tab(1)!.gist).toBe('');
    pc.say({ type: 'last_answer', session_id: 1, answer: { text: '## Done\n\nThe **form** checks itself.' } });
    expect(c.tab(1)!.gist).toBe('The form checks itself.');
    done(900);
    expect(pc.take('last_answer')).toHaveLength(1);
    expect(c.tab(1)!.gist).toBe('');
    c.sawTab(1);
    pc.say({ type: 'last_answer', session_id: 1, answer: { text: 'Read already.' } });
    expect(c.tab(1)!.gist, 'read, it is still what its project last said').toBe('Read already.');
    pc.say({ type: 'tab_state', session_id: 1, agent: 'claude', state: 'working', since: 950 });
    expect([c.tab(1)!.gist, pc.take('last_answer')]).toEqual(['', []]);
  });

  it("takes every one of the PC's messages without failing", () => {
    for (const f of serverMsgs as Array<{ name: string; json: object }>) expect(() => pc.say(f.json), f.name).not.toThrow();
  });
});

describe('the live screen', () => {
  it('keeps rows by their numbers, acknowledges each picture, and keeps what scrolled by', () => {
    c.view(1);
    pc.sent = [];
    pc.say(view(1, 1, ['a', 'b']));
    pc.say({ type: 'view', session_id: 1, seq: 2, cols: 60, rows: 2, top: 1, styles: [[2, null, 1]], changed: [{ at: 2, runs: [[1, 1, 0, 'c']], wrapped: true }], cursor: [2, 1] });
    expect(pc.take('view_ack').map((m) => m.seq)).toEqual([1, 2]);
    expect([...c.screen!.lines.keys()]).toEqual([0, 1, 2]);
    expect(c.shown()[1]).toEqual({ wrapped: true, runs: [{ col: 1, cells: 1, style: [2, null, 1], text: 'c' }] });
    pc.say({ type: 'view', session_id: 9, seq: 5, cols: 1, rows: 1, top: 0, changed: [] });
    expect(pc.take('view_ack')).toMatchObject([{ session_id: 9, seq: 5 }]);
    expect(c.screen!.id).toBe(1);
  });
});

describe('answering', () => {
  it('moves to the choice, sees it marked, and only then sends Enter, each with what was read', () => {
    ask();
    c.pick(1, 1, c.menu()!);
    const [move] = pc.take('remote_input');
    expect(move.items).toEqual([{ kind: 'key', name: 'down' }]);
    expect(move.guard.rows).toEqual([{ row: 0, text: 'Run npm install?' }, { row: 1, text: '❯ 1. Yes' }, { row: 2, text: '  2. No' }]);
    pc.say({ type: 'remote_input_ok', id: move.id });
    pc.pass(500);
    expect(pc.take('remote_input'), 'Enter before the screen showed the mark there').toEqual([]);
    pc.say(view(1, 2, ['Run npm install?', '  1. Yes', '❯ 2. No']));
    pc.pass(100);
    const [enter] = pc.take('remote_input');
    expect(enter.items).toEqual([{ kind: 'key', name: 'enter' }]);
    expect(enter.guard.rows[2]).toEqual({ row: 2, text: '❯ 2. No' });
    pc.say({ type: 'remote_input_ok', id: enter.id });
    expect([c.picking, pc.said]).toEqual([null, ['Sent: No']]);
  });

  it('sends nothing more once the question has changed, here or on the PC', () => {
    ask();
    const read = c.menu()!;
    pc.say(view(1, 2, ['Run rm -r?', '❯ 1. Yes', '  2. No']));
    c.pick(1, 0, read);
    expect([pc.take('remote_input'), pc.said]).toEqual([[], ['The question changed. Read it again.']]);
    c.pick(1, 0, c.menu()!);
    const [enter] = pc.take('remote_input');
    pc.say({ type: 'remote_input_refused', id: enter.id, reason: 'changed' });
    expect([c.picking, pc.take('remote_input'), pc.said.length]).toEqual([null, [], 2]);
  });

  it('gives up, saying so, when the mark never moves', () => {
    ask();
    c.pick(1, 1, c.menu()!);
    pc.say({ type: 'remote_input_ok', id: pc.take('remote_input')[0].id });
    pc.pass(6000);
    expect([c.picking, pc.take('remote_input'), pc.said]).toEqual([null, [], ["The mark didn't move there. Use the keys."]]);
  });
});

describe('sending text', () => {
  it('is one paste with Enter, never into a question; the draft goes once the PC has it', () => {
    c.drafts.set(1, 'fix it');
    expect(c.sendText(1, 'fix it')).toBe(true);
    expect(c.sendText(1, 'fix it'), 'a second tap while it is on its way').toBe(false);
    const [m] = pc.take('remote_input');
    expect(m).toMatchObject({ session_id: 1, items: [{ kind: 'paste', text: 'fix it', enter: true }], guard: { not_asking: true } });
    pc.say({ type: 'remote_input_ok', id: m.id });
    expect([c.pending, c.drafts.get(1)]).toEqual([null, '']);
  });

  it('gives the text back when refused, and asks before running several lines', () => {
    const lines: string[] = [];
    c.onLines = (_, t) => lines.push(t);
    c.sendText(1, 'x');
    pc.say({ type: 'remote_input_refused', id: pc.take('remote_input')[0].id, reason: 'asking' });
    expect([c.drafts.get(1), pc.said]).toEqual(['x', ['Not sent: it is asking something. Answer that first.']]);
    c.sendText(2, 'a\nb');
    pc.say({ type: 'remote_input_refused', id: pc.take('remote_input')[0].id, reason: 'lines' });
    expect([lines, c.drafts.get(2), pc.said.length]).toEqual([['a\nb'], 'a\nb', 1]);
    c.sendText(2, 'a\nb', { lines: true });
    expect(pc.take('remote_input')[0].items[0].lines).toBe(true);
  });

  it('after a drop is back in its box, said to be in doubt, and never sent by itself', () => {
    c.sendText(1, 'run it');
    c.key(1, 'enter');
    pc.drop();
    expect([c.conn, c.drafts.get(1), c.unsure, c.pending]).toEqual(['lost', 'run it', 1, null]);
    expect(c.sendText(1, 'run it')).toBe(false);
    pc.sent = [];
    c.attach(pc.transport());
    pc.say(welcome);
    pc.pass(20_000);
    expect(c.live).toBe(true);
    expect(pc.take('remote_input')).toEqual([]);
  });

  it('never moves to another tab that has taken the same number', () => {
    pc.say({ type: 'sessions', sessions: [session(1, { key: 'a' }), session(2, { key: 'b' })] });
    c.drafts.set(1, 'for a');
    c.drafts.set(2, 'for b');
    pc.drop();
    c.attach(pc.transport());
    pc.say(welcome);
    pc.say({ type: 'sessions', sessions: [session(1, { key: 'c' }), session(2, { key: 'b' })] });
    expect([c.drafts.get(1), c.drafts.get(2)]).toEqual([undefined, 'for b']);
  });

  it('is in doubt too when the PC never answers', () => {
    c.sendText(1, 'run it');
    pc.say({ type: 'pong' });
    pc.pass(10_000);
    expect([c.pending, c.unsure, c.drafts.get(1)]).toEqual([null, 1, 'run it']);
  });

  it('typed directly goes as characters, a line end as Enter', () => {
    c.type(2, 'ls\n');
    expect(pc.take('remote_input')[0].items).toEqual([{ kind: 'text', text: 'ls' }, { kind: 'key', name: 'enter' }]);
  });
});

describe('the connection', () => {
  it('closes itself when the PC stops answering, and picks the open tab up again', () => {
    c.view(1, 400);
    pc.pass(25_000);
    expect(pc.take('ping')).toHaveLength(1);
    pc.pass(9_999);
    expect(pc.closed).toBe(false);
    pc.pass(1);
    expect([pc.closed, c.conn]).toEqual([true, 'lost']);
    expect(c.asOf).not.toBeNull();
    pc.sent = [];
    c.attach(pc.transport());
    pc.say(welcome);
    expect(pc.take('view_open')).toEqual([{ type: 'view_open', session_id: 1, lines: 400 }]);
  });

  it('waits behind the PIN and asks for everything again once past it', () => {
    pc.say({ type: 'remote_locked', tries: 5 });
    expect([c.locked, c.live]).toEqual([5, false]);
    expect(c.sendText(1, 'x')).toBe(false);
    pc.sent = [];
    c.unlock('481516');
    pc.say({ type: 'remote_locked', tries: 4 });
    expect(c.locked).toBe(4);
    pc.say({ type: 'remote_unlocked', pin: true });
    expect([c.locked, c.live, c.pinSet]).toEqual([null, true, true]);
    expect(pc.sent.map((m) => m.type)).toEqual(['remote_unlock', 'watch_workspace', 'watch_missions', 'watch_hooks', 'list', 'phone_push']);
  });

  it('says when Remote is off, the PC sleeps, or Kaava there is too old', () => {
    pc.say({ type: 'remote_off' });
    expect(c.conn).toBe('off');
    c.dropped('lost');
    expect(c.conn, 'off stays the reason when its connection ends').toBe('off');
    c.attach(pc.transport());
    pc.say({ type: 'pc', state: 'asleep', at: 5 });
    expect(c.conn).toBe('asleep');
    c.dropped('lost');
    expect(c.conn, 'asleep stays the reason').toBe('asleep');
    c.attach(pc.transport());
    pc.say({ ...welcome, features: ['peek'] });
    expect(c.conn).toBe('old');
  });

  it('fits a tab by itself only when nobody is at the PC', () => {
    let fitted = 0;
    c.ifAway(() => (fitted += 1));
    pc.say({ type: 'pc_use', idle_ms: AWAY_MS - 1 });
    c.ifAway(() => (fitted += 1));
    pc.say({ type: 'pc_use', idle_ms: AWAY_MS });
    expect(fitted).toBe(1);
  });
});

describe('an agent tab\'s conversation', () => {
  const talk = (o: object): void => pc.say({ type: 'talk', session_id: 1, talk: { conv: 'k', from: 0, to: 100, items: [{ kind: 'you', text: 'Fix it' }, { kind: 'said', text: 'Fixed.' }], more: true, ...o } });
  const texts = (): string[] => (c.chats.get(1)?.items ?? []).map((i) => ('text' in i ? i.text : i.kind));
  beforeEach(() => {
    pc.say({ ...welcome, features: ['phone_remote', 'phone_talk'] });
    pc.sent = [];
    c.view(1);
  });

  it('is asked for when the tab opens, then only what is new, one question at a time', () => {
    expect(pc.take('talk')).toEqual([{ type: 'talk', session_id: 1, most: 80 }]);
    pc.pass(3_000);
    expect(pc.take('talk')).toEqual([]);
    talk({ from: 40 });
    expect(bits(c.chats.get(1)!.items)).toHaveLength(2);
    pc.pass(1_500);
    expect(pc.take('talk')).toEqual([{ type: 'talk', session_id: 1, conv: 'k', from: 100, most: 80 }]);
    talk({ from: 100, to: 150, items: [{ kind: 'said', text: 'And more.' }], more: false });
    expect(texts()).toEqual(['Fix it', 'Fixed.', 'And more.']);
    expect(bits(c.chats.get(1)!.items), 'read again once more came').toHaveLength(3);
    expect(c.chats.get(1)).toMatchObject({ to: 150, more: true });
  });

  it('starts over with another conversation', () => {
    talk({});
    talk({ conv: 'new', from: 0, to: 9, items: [{ kind: 'you', text: 'Hello' }], more: false });
    expect(texts()).toEqual(['Hello']);
  });

  it('asks for more of what came before, once', () => {
    talk({});
    pc.take('talk');
    expect(c.canEarlier(1)).toBe(true);
    c.earlier(1);
    expect(pc.take('talk')).toEqual([{ type: 'talk', session_id: 1, most: 600 }]);
    expect(c.canEarlier(1)).toBe(false);
  });

  it('shows what was sent until the conversation has it', () => {
    talk({});
    pc.say(view(1, 1, ['> ']));
    pc.take('remote_input');
    c.sendText(1, 'Add  a test');
    const [m] = pc.take('remote_input');
    expect(c.sent.get(1)).toBeUndefined();
    pc.say({ type: 'remote_input_ok', id: m.id });
    expect(c.sent.get(1)).toMatchObject([{ text: 'Add  a test' }]);
    talk({ from: 100, to: 120, items: [{ kind: 'you', text: 'Add a test' }], more: false });
    expect(c.sent.has(1)).toBe(false);
  });

  it('asks what a call printed once, again when it has ended, and once more after a drop', () => {
    talk({});
    c.askStep(1, 't1', 'open');
    expect(pc.take('talk_step')).toEqual([]);
    pc.say({ ...welcome, features: ['phone_remote', 'phone_talk', 'phone_steps'] });
    c.askStep(1, 't1', 'open');
    c.askStep(1, 't1', 'open');
    expect(pc.take('talk_step')).toEqual([{ type: 'talk_step', session_id: 1, conv: 'k', step: 't1' }]);
    pc.say({ type: 'talk_step', session_id: 1, conv: 'other', step: 't1', detail: { output: 'no' } });
    expect(c.steps.get(c.stepKey(1, 't1', 'open'))).toBeUndefined();
    pc.say({ ...welcome, features: ['phone_remote', 'phone_talk', 'phone_steps'] });
    c.askStep(1, 't1', 'open');
    expect(pc.take('talk_step')).toHaveLength(1);
    pc.say({ type: 'talk_step', session_id: 1, conv: 'k', step: 't1', detail: { output: 'yes' } });
    expect(c.steps.get(c.stepKey(1, 't1', 'open'))).toMatchObject({ output: 'yes' });
    c.askStep(1, 't1', 'open');
    expect(pc.take('talk_step')).toEqual([]);
    c.askStep(1, 't1', 'done');
    expect(pc.take('talk_step')).toHaveLength(1);
    pc.say({ type: 'talk_step', session_id: 1, conv: 'k', step: 't1' });
    expect(c.steps.get(c.stepKey(1, 't1', 'done'))).toBeNull();
  });

  it('is never asked of a PC that cannot tell it, nor for a shell', () => {
    pc.say(welcome);
    pc.sent = [];
    c.view(1);
    pc.pass(10_000);
    expect(pc.take('talk')).toEqual([]);
    pc.say({ ...welcome, features: ['phone_remote', 'phone_talk'] });
    c.view(2);
    pc.sent = [];
    pc.pass(10_000);
    expect(pc.take('talk')).toEqual([]);
  });
});

describe('scrolling a full screen program', () => {
  it('is told to a PC that can, a step at most 60 lines, and never while it asks', () => {
    pc.say({ ...welcome, features: ['phone_remote', 'phone_scroll'] });
    c.view(1);
    pc.sent = [];
    c.scroll(1, -3);
    c.scroll(1, 500);
    c.scroll(1, 0);
    expect(pc.sent).toEqual([{ type: 'view_scroll', session_id: 1, lines: -3 }, { type: 'view_scroll', session_id: 1, lines: 60 }]);
    pc.say({ type: 'tab_state', session_id: 1, agent: 'claude', state: 'needs_you', since: 1 });
    pc.sent = [];
    c.scroll(1, -3);
    expect(pc.take('view_scroll')).toEqual([]);
  });

  it('is Page Up and Page Down to an older one, one for each half screen', () => {
    pc.say(welcome);
    pc.say({ type: 'tab_state', session_id: 1, agent: 'claude', state: 'idle', since: 1 });
    c.view(1);
    pc.say(view(1, 1, Array(20).fill('x')));
    pc.sent = [];
    for (let i = 0; i < 9; i += 1) c.scroll(1, -1);
    expect(pc.take('remote_input')).toEqual([]);
    c.scroll(1, -1);
    expect(pc.take('remote_input').map((m) => m.items)).toEqual([[{ kind: 'key', name: 'page_up' }]]);
    expect(pc.take('view_scroll')).toEqual([]);
  });
});

it('never narrows a Codex tab', () => {
  pc.say(welcome);
  pc.say({ type: 'tab_state', session_id: 1, agent: 'codex', state: 'idle', since: 1 });
  c.view(1);
  pc.sent = [];
  c.fit(1, 49, 30);
  expect([c.fits(1), pc.sent]).toEqual([false, []]);
  pc.say({ type: 'tab_state', session_id: 1, agent: 'claude', state: 'idle', since: 2 });
  c.fit(1, 49, 30);
  expect([c.fits(1), pc.take('size_take').length]).toEqual([true, 1]);
});

describe("a shell's commands", () => {
  const shell = (o: object = {}): object => ({ type: 'shell_commands', session_id: 2, shell: { run: 'k', rev: 5, first: 0, commands: [{ n: 0, line: 'ls', at: 1, cols: 60 }], ...o } });
  const start = (features: string[]): void => {
    pc.say({ ...welcome, features });
    pc.say({ type: 'sessions', sessions: [session(2)] });
    c.view(2);
  };
  it('are asked for when it is opened, then what is new when its screen moved, one question at a time', () => {
    start(['phone_remote', 'phone_shells']);
    expect(pc.take('shell_commands')).toEqual([{ type: 'shell_commands', session_id: 2, most: 60 }]);
    c.askShell(2);
    pc.say(view(2, 1, ['a']));
    pc.pass(1000);
    expect(pc.take('shell_commands'), 'the first is not answered yet').toEqual([]);
    pc.say(shell());
    expect(c.shells.get(2)!.commands[0].line).toBe('ls');
    pc.pass(400);
    expect(pc.take('shell_commands')).toEqual([{ type: 'shell_commands', session_id: 2, run: 'k', after: 5, most: 60 }]);
    pc.say(shell({ rev: 6, commands: [] }));
    pc.pass(5000);
    expect(pc.take('shell_commands'), 'a quiet shell is not asked about').toEqual([]);
  });
  it('are not asked of a PC that has none, and null says its prompt tells nothing', () => {
    start(['phone_remote']);
    pc.say(view(2, 1, ['a']));
    pc.pass(1000);
    expect(pc.take('shell_commands')).toEqual([]);
    pc.say({ type: 'shell_commands', session_id: 2 });
    expect(c.shells.get(2)).toBeNull();
  });
});

describe('an Enter the agent lost', () => {
  const MSG = 'please look at the checkout form again';
  const box = (seq: number, own: string): void => pc.say(view(1, seq, ['› an earlier message', '• Its answer', '', `› ${own}`, '  gpt · shop']));
  const ok = (type = 'remote_input_ok', o: object = {}): Record<string, any> => {
    const [m] = pc.take('remote_input');
    pc.say({ type, session_id: 1, id: m.id, ...o });
    return m;
  };
  beforeEach(() => {
    pc.say({ type: 'tab_state', session_id: 1, agent: 'codex', state: 'idle', since: 600 });
    c.view(1);
    box(1, 'Ask Codex to do anything');
    pc.sent = [];
    c.sendText(1, MSG);
    ok();
  });

  it('goes again while the text is in the box, only onto that very row, and stops once it is taken', () => {
    box(2, MSG);
    pc.pass(700);
    expect(pc.take('remote_input'), 'not at once').toEqual([]);
    pc.pass(200);
    const again = ok();
    expect(again).toMatchObject({ items: [{ kind: 'key', name: 'enter' }], guard: { rows: [{ row: 3, text: `› ${MSG}` }], not_asking: true } });
    pc.say(view(1, 3, [`› ${MSG}`, '', '› Ask Codex to do anything']));
    pc.pass(5000);
    expect(pc.take('remote_input')).toEqual([]);
    expect(pc.said).toEqual([]);
  });

  it('is not pressed again for a text that was taken: above the empty box it is only the conversation', () => {
    pc.say(view(1, 2, [`› ${MSG}`, '', '› Ask Codex to do anything']));
    pc.pass(5000);
    expect(pc.take('remote_input')).toEqual([]);
  });

  it('says so after three tries', () => {
    box(2, MSG);
    for (let i = 0; i < 3; i += 1) {
      pc.pass(800);
      ok();
    }
    pc.pass(5000);
    expect(pc.take('remote_input')).toEqual([]);
    expect(pc.said).toEqual([expect.stringContaining("hasn't taken it")]);
  });

  it('leaves a question alone, and a tab no longer open', () => {
    box(2, MSG);
    pc.say(view(1, 3, [`› ${MSG}`, 'Run it?', '› 1. Yes', '  2. No']));
    pc.pass(5000);
    expect(pc.take('remote_input')).toEqual([]);
    c.key(1, 'enter');
    ok();
    box(4, MSG);
    c.view(2);
    pc.pass(5000);
    expect(pc.take('remote_input')).toEqual([]);
  });

  it('never takes a choice for the text, nor a letter of the box\'s hint', () => {
    pc.pass(5000);
    for (const [text, rows] of [['1. Yes, and run it', ['Run it?', '› 1. Yes, and run it', '  2. No']], ['a', ['', '› Ask Codex to do anything']]] as Array<[string, string[]]>) {
      c.sendText(1, text);
      ok();
      pc.say(view(1, 9, rows));
      pc.pass(5000);
      expect(pc.take('remote_input'), text).toEqual([]);
    }
    expect(pc.said).toEqual([]);
  });

  it('follows only the last one sent', () => {
    box(2, MSG);
    pc.pass(500);
    c.sendText(1, 'and the second thing too');
    ok();
    pc.pass(500);
    expect(pc.take('remote_input')).toEqual([]);
  });

  it('follows the Enter key too', () => {
    pc.pass(5000);
    box(2, MSG);
    c.key(1, 'enter');
    ok();
    pc.pass(800);
    expect(pc.take('remote_input')).toHaveLength(1);
  });

  it('knows a long text the program folded', () => {
    box(2, '[Pasted Content 1200 chars]');
    pc.pass(800);
    expect(pc.take('remote_input')).toHaveLength(1);
  });
});

describe('tasks', () => {
  const works = (o: object = {}, tasks: object[] = [{ id: 12, session_id: 2, lead: 1, title: 'Add tests', agent: 'codex', stage: 'working' }, { id: 13, lead: 1, title: 'Docs', agent: 'claude', stage: 'ready', files: 1, added: 2 }]): void =>
    pc.say({ type: 'workspace', projects: [{ id: 'p1', name: 'shop', tabs: [{ session_id: 1, name: 'Checkout', gives: ['codex', 'nonsense', 'claude'] }, { session_id: 2, name: 'Add tests' }] }], tasks, open: true, ...o });
  beforeEach(() => {
    pc.say({ ...welcome, features: ['phone_remote', 'phone_tasks'] });
    works();
    pc.sent = [];
  });

  it('come only from a Kaava that can tell them', () => {
    expect(c.tasks().map((t) => [t.id, t.stage])).toEqual([[12, 'working'], [13, 'ready']]);
    expect([c.tab(1)!.gives, c.tab(2)!.gives]).toEqual([['codex', 'claude'], []]);
    pc.say(welcome);
    expect(c.tasks()).toEqual([]);
    c.lookAt({ id: 12 } as any);
    expect(c.give(1, 'codex', 'Add tests', () => {})).toBe(false);
    expect([pc.take('task_see'), pc.take('task_give')]).toEqual([[], []]);
  });

  it("follow their agent's own tab once the PC's window is closed", () => {
    works({ open: false });
    expect(c.tasks().map((t) => t.stage)).toEqual(['rested', 'ready']);
    pc.say({ type: 'tab_state', session_id: 2, agent: 'codex', state: 'needs_you', since: 5 });
    expect(c.tasks()[0].stage).toBe('needs_you');
    works();
    expect(c.tasks()[0].stage).toBe('working');
  });

  it('are read one at a time, again only when they changed or when asked', () => {
    const [a, b] = c.tasks();
    c.lookAt(a);
    c.lookAt(a);
    c.lookAt(b);
    expect(pc.take('task_see').map((m) => m.task)).toEqual([12]);
    pc.say({ type: 'task_seen', task: 12, changes: { tree: '', files: [{ path: 'a.rs', added: 1, removed: 0, kind: 'new' }], added: 1, removed: 0 } });
    expect(c.looked.get(12)!.files[0].path).toBe('a.rs');
    expect(pc.take('task_see').map((m) => m.task)).toEqual([13]);
    pc.say({ type: 'task_seen', task: 13, why: 'No', gone: false });
    c.lookAt(a);
    expect(pc.take('task_see')).toEqual([]);
    c.lookAt({ ...a, stage: 'ready' });
    expect(pc.take('task_see')).toHaveLength(1);
    pc.pass(30_000);
    expect([c.looking, c.looked.get(12)!.why]).toEqual([null, "The PC hasn't answered"]);
    c.lookAt({ ...a, stage: 'ready' }, true);
    expect(pc.take('task_see')).toHaveLength(1);
    // Gone from the PC's list: nothing kept of it.
    works({}, []);
    expect(c.looked.size).toBe(0);
  });

  it('are read again when what they changed is other, though the counts are the same', () => {
    const at = (mark: string | undefined, stage = 'ready'): number => {
      works({}, [{ id: 13, lead: 1, title: 'Docs', agent: 'claude', stage, files: 1, added: 2, mark }]);
      c.lookAt(c.tasks()[0]);
      const asked = pc.take('task_see').length;
      if (asked) pc.say({ type: 'task_seen', task: 13, changes: { tree: '', files: [], added: 0, removed: 0 } });
      return asked;
    };
    expect([at('m1'), at('m1'), at('m2'), at('m2'), at('m1')]).toEqual([1, 0, 1, 0, 1]);
    // At work: once as it starts, then nothing until something is told.
    expect([at('m1', 'working'), at('m1', 'working'), at('m1', 'working')]).toEqual([1, 0, 0]);
    pc.pass(30_000);
    expect([c.live, pc.take('task_see')]).toEqual([true, []]);
    // An older Kaava tells no mark.
    expect([at(undefined), at(undefined)]).toEqual([1, 0]);
  });

  it('are given once, and why not is said', () => {
    const said: unknown[] = [];
    const give = (text = ' Add tests\u0007 '): boolean => c.give(1, 'codex', text, (w) => said.push(w));
    expect(give('  ')).toBe(false);
    expect(give()).toBe(true);
    expect(give()).toBe(false);
    const [m] = pc.take('task_give');
    expect(m).toMatchObject({ session_id: 1, agent: 'codex', text: 'Add tests' });
    pc.say({ type: 'task_given', id: 'another', task: 3 });
    expect(said).toEqual([]);
    pc.say({ type: 'task_given', id: m.id, refused: 'no_window' });
    pc.say({ type: 'task_given', id: m.id, task: 3 });
    expect([said, c.giving]).toEqual([['no_window'], false]);
    // Settled: the same words are a new task.
    give();
    const [n] = pc.take('task_give');
    expect(n.id).not.toBe(m.id);
    // Not answered: the same words go under the same number while the PC remembers it, then a new one.
    pc.pass(10_000);
    expect(said).toEqual(['no_window', 'late']);
    give();
    expect(pc.take('task_give')[0].id).toBe(n.id);
    pc.drop();
    expect(said).toEqual(['no_window', 'late', 'late']);
    c.attach(pc.transport());
    pc.say({ ...welcome, features: ['phone_remote', 'phone_tasks'] });
    expect(pc.take('task_give')).toEqual([]);
    pc.pass(60_000);
    c.attach(pc.transport());
    pc.say({ ...welcome, features: ['phone_remote', 'phone_tasks'] });
    give();
    const [o] = pc.take('task_give');
    expect(o.id).not.toBe(n.id);
    // The answer comes after all.
    pc.pass(10_000);
    pc.say({ type: 'task_given', id: o.id, task: 5 });
    expect(pc.said.at(-1)).toBe('The PC has the task after all.');
  });
});

describe('two agents on one thing', () => {
  const on = { ...welcome, features: ['phone_remote', 'phone_duo'] };
  const works = (o: object = {}): void => pc.say({ type: 'workspace', projects: [{ id: 'p1', name: 'shop', tabs: [{ session_id: 1, name: 'Checkout', critic: 'codex' }, { session_id: 2, name: 'Tests', critic: 'nonsense' }] }], open: true, duo: true, duos: [{ run: 7, tabs: [1, 2], on: true, words: 'Claude builds' }], ...o });
  let went: unknown[];
  const ask = (text = ' Add a limit\u0007 ', other: number | null = 2): boolean => c.duo('critique', 1, other, text, (why, late) => went.push(late ? 'late' : why));
  beforeEach(() => {
    went = [];
    pc.say(on);
    works();
    pc.sent = [];
  });

  it('only with a supervisor and a window that both know it', () => {
    expect([c.canDuo, c.tab(1)!.critic, c.tab(2)!.critic, c.duos([2]).length, c.duos([3]).length]).toEqual([true, 'codex', null, 1, 0]);
    works({ duo: false });
    expect([c.canDuo, ask(), c.duos([1])]).toEqual([false, false, []]);
    works();
    pc.say(welcome);
    expect([c.canDuo, ask(), pc.take('duo_start')]).toEqual([false, false, []]);
  });

  it('begins once, and the PC says why not in its own words', () => {
    expect([ask('  '), ask(), ask()]).toEqual([false, true, false]);
    const [m, ...more] = pc.take('duo_start');
    expect(more).toEqual([]);
    expect(m).toEqual({ type: 'duo_start', id: m.id, session_id: 1, with: 2, kind: 'critique', text: 'Add a limit' });
    pc.say({ type: 'duo_started', id: 'another' });
    expect(went).toEqual([]);
    pc.say({ type: 'duo_started', id: m.id, refused: 'failed', why: 'Codex is still working.' });
    expect([went, c.pairing]).toEqual([['Codex is still working.'], false]);
    ask('Add a limit', null);
    const [n] = pc.take('duo_start');
    expect([n.id === m.id, 'with' in n]).toEqual([false, false]);
    pc.say({ type: 'duo_started', id: n.id });
    ask();
    pc.say({ type: 'duo_started', id: pc.take('duo_start')[0].id, refused: 'bad' });
    ask();
    pc.say({ type: 'duo_started', id: pc.take('duo_start')[0].id, refused: 'no_window' });
    expect(went.slice(1)).toEqual([null, "The PC didn't take these words.", "Kaava's window is closed on the PC. Open it there first."]);
  });

  it('a lost answer is in doubt, never a second start; an answer that comes after is said', () => {
    ask();
    const [m] = pc.take('duo_start');
    pc.pass(10_000);
    expect(went).toEqual(['late']);
    ask();
    expect(pc.take('duo_start')[0].id).toBe(m.id);
    pc.drop();
    expect(went).toEqual(['late', 'late']);
    c.attach(pc.transport());
    pc.say(on);
    works();
    expect(pc.take('duo_start'), 'nothing goes by itself').toEqual([]);
    ask();
    expect(pc.take('duo_start')[0].id, 'the same within a minute').toBe(m.id);
    pc.say({ type: 'duo_started', id: m.id });
    expect(went.at(-1)).toBeNull();
    ask();
    const [n] = pc.take('duo_start');
    expect(n.id).not.toBe(m.id);
    pc.pass(10_000);
    pc.say({ type: 'duo_started', id: n.id });
    expect(pc.said.at(-1)).toBe('The PC has started it after all.');
  });

  it('Stop names the one it stops', () => {
    c.stopDuo(7);
    expect(pc.take('duo_stop')).toEqual([{ type: 'duo_stop', run: 7 }]);
  });
});

describe('two chats shown as one', () => {
  const state = (id: number, agent: string, st: string, since = 600): void => pc.say({ type: 'tab_state', session_id: id, agent, state: st, since });
  const opened = (): number[] => pc.take('view_open').map((m) => m.session_id);
  const reply = (id: number, type = 'remote_input_ok', o: object = {}): Record<string, any> => {
    const m = pc.sent.find((x) => x.type === 'remote_input' && x.session_id === id)!;
    pc.sent = pc.sent.filter((x) => x !== m);
    pc.say({ type, session_id: id, id: m.id, ...o });
    return m;
  };
  const Q2 = ['Run npm test?', '› 1. Yes', '  2. No'];
  beforeEach(() => {
    pc.say({ ...welcome, features: ['phone_remote', 'phone_talk'] });
    state(1, 'claude', 'idle');
    state(2, 'codex', 'idle');
    pc.sent = [];
    c.both([1, 2]);
  });

  it('asks for both conversations, and goes on asking for each', () => {
    expect(pc.take('talk').map((m) => m.session_id)).toEqual(expect.arrayContaining([1, 2]));
    for (const id of [1, 2]) pc.say({ type: 'talk', session_id: id, talk: { conv: `k${id}`, from: 0, to: 9, items: [{ kind: 'said', text: 'x' }] } });
    pc.take('talk');
    state(1, 'claude', 'working', 700);
    state(2, 'codex', 'working', 700);
    for (const id of [1, 2]) pc.say({ type: 'talk', session_id: id, talk: { conv: `k${id}`, from: 9, to: 9, items: [] } });
    pc.take('talk');
    pc.pass(1_500);
    expect(pc.take('talk')).toMatchObject([{ session_id: 1, from: 9 }, { session_id: 2, from: 9 }]);
  });

  it('a message to both is one to each session, and its way with each is told', () => {
    let went: unknown = null;
    expect(c.sendAll([1, 2], 'Is it clear?', (w) => (went = w))).toBe(true);
    expect(pc.sent.filter((m) => m.type === 'remote_input')).toMatchObject([1, 2].map((session_id) => ({ session_id, items: [{ kind: 'paste', text: 'Is it clear?', enter: true }], guard: { not_asking: true } })));
    expect(c.sendAll([1, 2], 'Again', () => {}), 'not while it is on its way').toBe(false);
    reply(1);
    expect(went, 'told once all have answered').toBeNull();
    reply(2, 'remote_input_refused', { reason: 'asking' });
    expect(went).toEqual([{ tab: 1, how: 'has' }, { tab: 2, how: 'asking' }]);
    expect([c.sent.get(1)?.length, c.sent.get(2)]).toEqual([1, undefined]);
    expect([...c.rounds[0].tabs.keys()]).toEqual([1]);
    expect([c.drafts.get(2) ?? '', c.unsure, pc.said], 'no tab of its own is told').toEqual(['', null, []]);
    c.sendAll([2], 'Is it clear?', () => {});
    reply(2);
    expect([c.rounds.length, [...c.rounds[0].tabs.keys()]], 'sent the rest, it is one message to both').toEqual([1, [1, 2]]);
    c.sendAll([2], 'Is it clear?', () => {});
    reply(2);
    expect(c.rounds, 'again to one alone is another').toHaveLength(1);
  });

  it('one that never answers may have it, and so may what a drop cut off; nothing is sent again', () => {
    const went: unknown[] = [];
    c.sendAll([1, 2], 'One', (w) => went.push(w));
    reply(1);
    pc.pass(10_000);
    expect(went).toEqual([[{ tab: 1, how: 'has' }, { tab: 2, how: 'maybe' }]]);
    c.sendAll([2], 'Two', (w) => went.push(w));
    pc.sent = [];
    pc.drop();
    expect(went[1]).toEqual([{ tab: 2, how: 'maybe' }]);
    c.attach(pc.transport());
    pc.say({ ...welcome, features: ['phone_remote', 'phone_talk'] });
    expect(pc.take('remote_input')).toEqual([]);
    expect(pc.take('talk').map((m) => m.session_id), 'both are followed again').toEqual(expect.arrayContaining([1, 2]));
  });

  it('shows the question of the one that asks, and of the longest waiting when both do', () => {
    expect(opened()).toEqual([1]);
    state(2, 'codex', 'needs_you', 800);
    expect(opened()).toEqual([2]);
    pc.say(view(2, 1, Q2));
    expect(c.menu()?.choices).toHaveLength(2);
    state(1, 'claude', 'needs_you', 700);
    expect([opened(), c.askers()], 'the one being read stays').toEqual([[], [2, 1]]);
    c.ask(1);
    expect([opened(), c.askers()]).toEqual([[1], [1, 2]]);
    pc.say(view(1, 1, Q));
    pc.sent = [];
    c.pick(1, 0, c.menu()!);
    state(2, 'codex', 'needs_you', 800);
    expect(opened(), 'never away from an answer on its way').toEqual([]);
    expect(reply(1)).toMatchObject({ session_id: 1, items: [{ name: 'enter' }] });
    state(1, 'claude', 'working', 900);
    expect([opened(), c.askers()], 'then the other').toEqual([[2], [2]]);
  });

  it('looks after a lost Enter with each, one screen after the other', () => {
    c.sendAll([1, 2], 'please look at the form', () => {});
    reply(1);
    reply(2);
    pc.sent = [];
    pc.say(view(1, 1, ['› please look at the form', '', '› ']));
    pc.pass(800);
    expect([opened(), pc.take('remote_input')], 'the first had it').toEqual([[2], []]);
    pc.say(view(2, 1, ['an answer', '› please look at the form']));
    pc.pass(1_600);
    expect(reply(2)).toMatchObject({ session_id: 2, items: [{ kind: 'key', name: 'enter' }], guard: { rows: [{ row: 1, text: '› please look at the form' }] } });
  });
});

describe('a text that did not go', () => {
  const written = (text: string): void => {
    pc.sent = [];
    c.sendText(1, text);
    c.drafts.set(1, 'and the next one');
  };
  it('is put before what was written since: refused, dropped or never answered', () => {
    written('first');
    pc.say({ type: 'remote_input_refused', id: pc.sent[0].id, reason: 'asking' });
    expect(c.drafts.get(1)).toBe('first\nand the next one');
    written('second');
    pc.pass(10_000);
    expect(c.drafts.get(1)).toBe('second\nand the next one');
    written('third');
    pc.drop();
    expect(c.drafts.get(1)).toBe('third\nand the next one');
  });
  it('leaves what was written since alone when it went', () => {
    written('first');
    pc.say({ type: 'remote_input_ok', id: pc.sent[0].id });
    expect(c.drafts.get(1)).toBe('and the next one');
  });
});

describe('a choice being made', () => {
  it('ends when its screen is left, gone or never answered, so the next can be made', () => {
    ask();
    c.pick(1, 1, c.menu()!);
    expect(c.picking).toBe(1);
    c.view(2);
    expect(c.picking).toBeNull();
    ask();
    c.pick(1, 1, c.menu()!);
    pc.say({ type: 'view_refused', session_id: 1 });
    expect(c.picking).toBeNull();
    ask();
    c.pick(1, 1, c.menu()!);
    c.closeView();
    expect(c.picking).toBeNull();
    ask();
    c.pick(1, 0, c.menu()!);
    pc.pass(10_000);
    expect(c.picking).toBeNull();
    expect(pc.said.at(-1)).toContain("hasn't answered");
  });
  it('left is not taken for the next one of the same place', () => {
    ask();
    c.pick(1, 1, c.menu()!);
    const [late] = pc.take('remote_input');
    c.view(2);
    ask();
    c.pick(1, 1, c.menu()!);
    pc.sent = [];
    pc.say({ type: 'remote_input_refused', id: late.id, reason: 'changed' });
    expect(c.picking).toBe(1);
  });
});

describe('the PIN, changed', () => {
  let went: PinWent[] = [];
  const done = (w: PinWent): void => void went.push(w);
  beforeEach(() => {
    went = [];
    pc.sent = [];
  });
  it('is set or removed only once the PC says so, the old one said', () => {
    c.setPin('481516', null, done);
    expect(pc.take('remote_pin')).toEqual([{ type: 'remote_pin', pin: '481516' }]);
    expect(went).toEqual([]);
    pc.say({ type: 'remote_unlocked', pin: true });
    expect([went, c.pinSet]).toEqual([[null], true]);
    c.setPin(null, '481516', done);
    expect(pc.take('remote_pin')).toEqual([{ type: 'remote_pin', old: '481516' }]);
    // The word that a PIN is set is not the one waited for.
    pc.say({ type: 'remote_unlocked', pin: true });
    expect(went).toHaveLength(1);
    pc.say({ type: 'remote_unlocked', pin: false });
    expect([went.length, went[1], c.pinSet]).toEqual([2, null, false]);
  });
  it('says why not: a wrong one, its tries, not saved, no answer, a drop, no connection', () => {
    const say = (m: object): string => {
      c.setPin(null, '000000', done);
      pc.say({ type: 'remote_pin_refused', ...m });
      return pinWords(went.at(-1)!);
    };
    expect(say({ reason: 'wrong', tries: 4 })).toBe('Wrong PIN. 4 tries left.');
    expect(say({ reason: 'wrong', tries: 1 })).toBe('Wrong PIN. 1 try left.');
    expect(say({ reason: 'not_saved', tries: 5 })).toContain("didn't save it");
    expect(c.locked).toBeNull();
    c.setPin(null, '1', done);
    pc.pass(9_999);
    expect(went).toHaveLength(3);
    pc.pass(1);
    expect(pinWords(went[3])).toContain("hasn't answered");
    say({ reason: 'wrong', tries: 0 });
    expect(c.locked).toBe(0);
    pc.say({ type: 'remote_unlocked', pin: true });
    c.setPin(null, '1', done);
    pc.drop();
    expect(went.at(-1)?.why).toBe('late');
    c.setPin(null, '1', done);
    expect(pinWords(went.at(-1)!)).toBe('Not connected. Nothing was changed.');
  });
});

describe('alerts, as the phone is unpaired', () => {
  const worker = (off: () => Promise<boolean>): unknown => vi.stubGlobal('navigator', { serviceWorker: { getRegistration: async () => ({ pushManager: { getSubscription: async () => ({ unsubscribe: off }) } }) } });
  afterEach(() => vi.unstubAllGlobals());
  it('end in the browser and at the PC, which is waited for', async () => {
    let ended = 0;
    worker(async () => (ended += 1) > 0);
    pc.say({ type: 'phone_push', on: true, key: 'k' });
    pc.sent = [];
    let waits = 0;
    expect(await alertsEnd(c, async () => void ((waits += 1) === 3 && pc.say({ type: 'phone_push', on: false, key: 'k' })))).toBe(true);
    expect([ended, waits, pc.take('phone_push')]).toEqual([1, 3, [{ type: 'phone_push', op: 'unsubscribe' }]]);
  });
  it('are said to go on when neither could be done', async () => {
    worker(async () => {
      throw new Error('no');
    });
    pc.say({ type: 'phone_push', on: true, key: 'k' });
    expect(await alertsEnd(c, async () => {})).toBe(false);
  });
});

it("a finger's lines go to the tab they were made in, or nowhere", () => {
  let tab = 1;
  const told: number[][] = [];
  const due: Array<() => void> = [];
  const scroll = batch(() => tab, (...x) => told.push(x), (f) => due.push(f));
  scroll(2);
  scroll(3);
  due.shift()!();
  expect(told).toEqual([[1, 5]]);
  scroll(4);
  tab = 2;
  due.shift()!();
  expect(told).toHaveLength(1);
  // The next tab's own lines start from none.
  tab = 1;
  scroll(4);
  tab = 2;
  scroll(-1);
  due.shift()!();
  expect(told.at(-1)).toEqual([2, -1]);
});

describe('pictures for a message', () => {
  const on = { ...welcome, features: ['phone_remote', 'phone_talk', 'phone_photos'] };
  beforeEach(() => {
    c.attach(pc.transport());
    pc.say(on);
    pc.sent = [];
  });

  it('go up one at a time, and only to a PC that takes them', () => {
    const got: unknown[] = [];
    expect(c.photo('AAAA', (...a) => got.push(a))).toBe(true);
    expect(c.photo('BBBB', () => {})).toBe(false);
    const [m] = pc.take('photo_put');
    expect(m).toMatchObject({ data: 'AAAA' });
    pc.say({ type: 'photo_kept', id: 'other', photo: 'x.jpg' });
    expect(got).toEqual([]);
    pc.say({ type: 'photo_kept', id: m.id, photo: 'a.jpg' });
    expect(got).toEqual([['a.jpg', undefined]]);
    c.attach(pc.transport());
    pc.say(welcome);
    expect(c.photo('AAAA', () => {})).toBe(false);
  });
  it('no ping waits behind one, and one that never arrives ends the connection', () => {
    const got: unknown[] = [];
    c.photo('AAAA', (...a) => got.push(a));
    pc.pass(80_000);
    expect([pc.take('ping'), pc.closed]).toEqual([[], false]);
    pc.pass(10_000);
    expect([pc.closed, got]).toEqual([true, [[null, 'late']]]);
  });
  it('are named with the message, which may have no words; it waits in the chat until the conversation has it', () => {
    pc.say({ type: 'sessions', sessions: [session(1, { program: 'claude', agent: 'claude' })] });
    pc.say({ type: 'talk', session_id: 1, talk: { conv: 'c1', from: 0, to: 10, items: [{ kind: 'said', text: 'Hi' }] } });
    const went: string[] = [];
    expect(c.sendText(1, '')).toBe(false);
    expect(c.sendText(1, '', { photos: ['a.jpg'], went: (h) => went.push(h) })).toBe(true);
    const [m] = pc.take('remote_input');
    expect(m).toMatchObject({ items: [{ kind: 'key', name: 'enter' }], photos: ['a.jpg'], guard: { not_asking: true } });
    pc.say({ type: 'remote_input_ok', id: m.id });
    expect([went, c.sent.get(1)]).toMatchObject([['has'], [{ text: '', pics: 1 }]]);
    pc.say({ type: 'talk', session_id: 1, talk: { conv: 'c1', from: 10, to: 20, items: [{ kind: 'you', text: '[Image #1]' }] } });
    expect(c.sent.has(1)).toBe(false);
  });
  it('whoever sent them hears of a refusal, a drop and silence', () => {
    const went: string[] = [];
    const go = (): Record<string, any> => (c.sendText(1, 'Look', { photos: ['a.jpg'], went: (h) => went.push(h) }), pc.take('remote_input')[0]);
    pc.say({ type: 'remote_input_refused', id: go().id, reason: 'no_photo' });
    expect(pc.said.at(-1)).toContain('no longer had a picture');
    go();
    pc.pass(20_000);
    c.unsure = null;
    go();
    pc.drop();
    expect(went).toEqual(['no_photo', 'maybe', 'maybe']);
  });
});

describe('back on the phone after a while', () => {
  const on = { ...welcome, features: ['phone_remote', 'phone_talk'] };
  const said = (from: number, to: number, text: string): object => ({ type: 'talk', session_id: 1, talk: { conv: 'c1', from, to, items: [{ kind: 'said', text }] } });
  beforeEach(() => {
    pc.say(on);
    pc.say({ type: 'tab_state', session_id: 1, agent: 'codex', state: 'done', since: 700 });
    c.view(1);
    pc.say(said(0, 10, 'Before'));
    pc.sent = [];
  });
  it('the chat shown is asked for at once, not at its next turn', () => {
    c.woke();
    expect(pc.take('talk')).toMatchObject([{ session_id: 1, conv: 'c1', from: 10 }]);
    expect(pc.take('last_answer')).toMatchObject([{ session_id: 1 }]);
    pc.say(said(10, 20, 'After'));
    expect(c.chats.get(1)!.items).toHaveLength(2);
  });
  it('a connection that died while it slept is given up within seconds; one that answers is kept', () => {
    c.woke();
    pc.pass(1_000);
    pc.say({ type: 'pong' });
    pc.pass(6_000);
    expect(pc.closed).toBe(false);
    c.woke();
    // What was on its way before is no answer.
    pc.say({ type: 'sessions', sessions: [session(1, { agent: 'codex' })] });
    pc.pass(5_000);
    expect(pc.closed).toBe(true);
  });
  it('behind its PIN, it is asked again as soon as the PIN is in', () => {
    pc.drop();
    pc.closed = false;
    c.attach(pc.transport());
    pc.say(on);
    expect(pc.take('talk')).toHaveLength(1);
    // The PC refused that one: it is never answered.
    pc.say({ type: 'remote_locked', tries: 5 });
    pc.pass(2_000);
    pc.sent = [];
    pc.say({ type: 'remote_unlocked', pin: true });
    expect(pc.take('talk')).toMatchObject([{ session_id: 1, from: 10 }]);
  });
  it('a long way behind, it goes on asking until it has caught up', () => {
    c.woke();
    pc.take('talk');
    pc.say(said(10, 8_000_000, 'Much'));
    expect(pc.take('talk')).toMatchObject([{ from: 8_000_000 }]);
    pc.say(said(8_000_000, 8_000_100, 'The rest'));
    expect(pc.take('talk')).toEqual([]);
  });
});
