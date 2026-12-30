// Kaava Remote's state and its half of the protocol (docs/design/phone-remote/DESIGN.md, section 10;
// crates/kaava-ipc/src/remote.rs), with no DOM: what the PC says goes in, what the views draw comes
// out, and `onChange` says there is something new. The rules kept here:
// - nothing is ever sent by itself after a drop: a text on its way goes back to its tab's draft, marked
//   as one that may have arrived;
// - an answer goes in two steps, arrows then Enter, each only if the PC still shows what was read;
// - every Send says `not_asking`.
import type { Transport } from '../bridge';
import { item, step, type Item as TalkItem, type Step } from './talk';
import { merge, type Shell } from './shell';
import { duos as duosOf, type Duo, type DuoKind } from './duo';
import { agents, cleanTask, isAgent, NAME, seen as seenOf, tasks as tasksOf, type Agent, type Seen, type Task } from './tasks';
import { lastAt, pressing, type How, type Round } from './together';
import { boxHolds, gist, readMenu, rowText, type Menu, type Row, type Run, type Style } from './text';

export const APP = '0.3.0';
/** The channel's major version (crates/kaava-ipc/src/bridge.rs `PHONE_PROTOCOL`). */
const PROTOCOL = 1;
export const HISTORY = 200;
export const HISTORY_MOST = 1000;
/** The PC unused for this long: nobody is at it, and Automatic fits a tab to the phone. */
export const AWAY_MS = 5 * 60_000;
const PING_MS = 25_000;
const PONG_MS = 10_000;
/** The same as the phone is looked at again: a connection that died while it slept says nothing by itself. */
const WOKE_MS = 4_000;
/** A conversation that moved this many bytes at once has more to come: the PC reads it in steps. */
const BEHIND = 1 << 20;
const LIST_MS = 5_000;
const TALK_MS = 1_500;
/** The items a chat opens with, and the most kept. */
export const TALK_FIRST = 80;
const TALK_MOST = 600;
/** A shell's commands are asked for again this long after the last answer, while its screen moves. */
const SHELL_MS = 400;
const SHELL_MOST = 60;
/** The most opened calls kept. */
const STEPS_MOST = 40;
const ANSWER_MS = 4_000;
const REPLY_MS = 10_000;
/** One picture may take this long to go up. */
const PHOTO_MS = 90_000;
/** A task's copy is read whole before it is answered. */
const SEE_MS = 30_000;
/** The PC remembers a task it was given this long: the same one again is not given twice. */
const GIVEN_MS = 60_000;
/** How long an agent has to take an Enter before the screen is looked at. */
const ENTER_MS = 800;

export type Conn = 'connecting' | 'live' | 'lost' | 'asleep' | 'off' | 'old';
export type AgentState = 'working' | 'needs_you' | 'done' | 'idle';
export type Key =
  | 'enter' | 'esc' | 'tab' | 'shift_tab' | 'up' | 'down' | 'left' | 'right' | 'home' | 'end' | 'page_up' | 'page_down'
  | 'backspace' | 'delete' | 'ctrl_c' | 'ctrl_d' | 'ctrl_l' | 'ctrl_o' | 'ctrl_r' | 'ctrl_z';
export type Kind = 'shell' | Agent;
/** How a change of the PIN went: null once the PC has saved it. */
export type PinWent = { why: 'wrong' | 'not_saved' | 'late' | 'unsent'; tries: number } | null;
export type Refusal = 'off' | 'no_session' | 'ended' | 'asking' | 'changed' | 'lines' | 'bad' | 'no_project' | 'limit' | 'failed' | 'no_window' | 'no_task' | 'no_photo';
type Item = { kind: 'text'; text: string } | { kind: 'paste'; text: string; enter?: true; lines?: true } | { kind: 'key'; name: Key };
type Guard = { rows?: Array<{ row: number; text: string }>; not_asking?: true };

/** What a tab is, in a word and a mark. */
export type Mark = 'need' | 'work' | 'done' | 'fail' | 'idle';

export interface Tab {
  id: number;
  name: string;
  project: string;
  /** Its project's colour on the PC, by its word. */
  color: string | null;
  kind: Kind;
  state: AgentState | null;
  since: number;
  alive: boolean;
  exitCode: number | null;
  /** "asks to run npm install": the hook feed's words, when there are any. */
  label: string | null;
  mark: Mark;
  /** Done or failed, and not opened since; not while agents it sent out still work. */
  unseen: boolean;
  /** The agents it sent out that still work. */
  helpers: number;
  /** When it was last worked on: its state's change, or this phone's own message since. */
  last: number;
  /** The agents that can be given a task from it now. */
  gives: Agent[];
  /** The agent that would critique what it builds; null: the PC has none for it. */
  critic: Agent | null;
  /** An agent at rest: how its answer starts, once the PC has sent it. */
  gist: string;
}
export interface Project {
  id: string;
  name: string;
  color: string | null;
  groups: Array<{ mission: string | null; tabs: Tab[] }>;
}
export interface Screen {
  id: number;
  cols: number;
  rows: number;
  top: number;
  alt: boolean;
  mouse: boolean;
  fast: boolean;
  /** A phone holds the size. */
  phone: boolean;
  cursor: [number, number] | null;
  lines: Map<number, Row>;
  /** Rises with each picture. */
  version: number;
  /** The history asked for. */
  history: number;
}
export interface Answer {
  text: string;
  prompt: string | null;
  at: number | null;
  cut: boolean;
}
/** An agent tab's conversation as far as it is here. */
export interface Chat {
  conv: string;
  /** Up to here (the PC's own place in it). */
  to: number;
  items: TalkItem[];
  /** There is more before these. */
  more: boolean;
}
export interface Pending {
  tab: number;
  id: string;
  text: string;
  at: number;
  /** Tells whoever sent it how it went; without it, the tab's own box is told. */
  done?: (how: How) => void;
  /** Always told how it went: what goes with the text (its pictures) is someone else's. */
  went?: (how: How) => void;
}

interface Session {
  alive: boolean;
  exitCode: number | null;
  title: string;
  agent: string | null;
  /** The tab's own for good: numbers start over when the supervisor does. */
  key: string | null;
}
type Obj = Record<string, unknown>;

export interface Clock {
  now(): number;
  after(fn: () => void, ms: number): () => void;
}
const realClock: Clock = {
  now: () => Date.now(),
  after: (fn, ms) => {
    const t = setTimeout(fn, ms);
    return () => clearTimeout(t);
  },
};
export interface Kept {
  get(key: string): string | null;
  set(key: string, value: string): void;
}

const num = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);
const str = (v: unknown): v is string => typeof v === 'string';

export class Client {
  conn: Conn = 'connecting';
  /** When the last thing shown was true. */
  asOf: number | null = null;
  pcName = 'Your PC';
  /** The PIN is asked: tries left. */
  locked: number | null = null;
  pinSet = false;
  push: Obj | null = null;
  screen: Screen | null = null;
  answers = new Map<number, Answer | null>();
  drafts = new Map<number, string>();
  /** Agent tabs' conversations; null: the PC knows none. */
  chats = new Map<number, Chat | null>();
  /** Shells' commands; null: the PC knows none (its prompt says nothing of them). */
  shells = new Map<number, Shell | null>();
  /** Calls opened here, by [`stepKey`]: undefined until the PC answers, null if it has none. */
  steps = new Map<string, Step | null | undefined>();
  /** What was sent from here and is not in the conversation yet. */
  sent = new Map<number, Array<{ text: string; at: number; pics: number }>>();
  /** The texts being sent, one a tab, and the one a drop left in doubt. */
  private going = new Map<number, Pending>();
  /** The change of the PIN on its way. */
  private pinAsked: { set: boolean; done: (went: PinWent) => void } | null = null;
  /** The tab `picking` is in, and which pick it is. */
  private pickIn: { tab: number } | null = null;
  unsure: number | null = null;
  /** What was sent to several at once. */
  rounds: Round[] = [];
  /** The chats shown as one. The PC sends one screen at a time, so theirs take turns. */
  pair: number[] = [];
  /** Whose question is shown, when several of them ask. */
  private front: number | null = null;
  /** Tabs of the pair whose screen is to be looked at after a send, in turn. */
  private checks: number[] = [];
  /** The choice being picked. */
  picking: number | null = null;
  /** The PC's Kaava window is open: how far a task is comes from there, and only it takes a new one. */
  windowOpen = false;
  /** The PC can tell tasks, and be given one. */
  canTask = false;
  /** The PC takes pictures for an agent. */
  canPhoto = false;
  /** The picture on its way. */
  private photoGoes: { id: string; done: (name: string | null, why?: Refusal | 'late') => void } | null = null;
  /** What tasks changed, by their numbers, as last read. */
  looked = new Map<number, Seen>();
  /** The task being read now. */
  looking: number | null = null;
  /** The task being given. */
  giving = false;
  /** The PC can set two agents on one thing: its supervisor, and its window. */
  private duoOn = false;
  private duoTaken = false;
  private duoList: Duo[] = [];
  /** One is being asked for. */
  pairing = false;
  onChange: () => void = () => {};
  /** One true thing to say, once. */
  onSay: (words: string) => void = () => {};
  /** A chat that is not on the screen is done, and so is every agent it sent out. */
  onDone: (t: Tab) => void = () => {};
  /** The PC has kept or changed this tab's text box (a refused or dropped send). */
  onDraft: (tab: number) => void = () => {};
  onStarted: (req: string, tab: number) => void = () => {};
  onStartRefused: (req: string, why: Refusal) => void = () => {};
  onLines: (tab: number, text: string) => void = () => {};

  private link: Transport | null = null;
  private subscribed = false;
  private sessions = new Map<number, Session>();
  private states = new Map<number, { agent: string | null; state: AgentState | null; since: number; helpers: number }>();
  private asks = new Map<number, string>();
  private missions = new Map<number, { title: string; leads: number[]; last: number }>();
  private workspace: Array<{ id: string; name: string; color: string | null; tabs: Array<{ id: number; name: string; gives: Agent[]; critic: Agent | null }> }> = [];
  private taskList: Task[] = [];
  /** How each task stood when it was last read, and the one to read next. */
  private lookedAt = new Map<number, string>();
  private lookNext: Task | null = null;
  private lookN = 0;
  /** The last task given: its number is asked again, not a new one, while the PC remembers it. */
  private gave: { id: string; what: string; at: number; done: ((why: Refusal | 'late' | null) => void) | null } | null = null;
  /** The last critique or discussion asked for, the same way. */
  private duoGave: { id: string; what: string; at: number; done: ((why: string | null, late: boolean) => void) | null } | null = null;
  /** The turn (by its `since`) whose answer was asked for, per tab. */
  private asked = new Map<number, number>();
  /** The last text sent to each agent tab, and how many Enters were followed there. */
  private sentLast = new Map<number, string>();
  /** When this phone last wrote to a tab: one at work already has no new state to tell. */
  private wrote = new Map<number, number>();
  private enters = new Map<number, number>();
  private seen: Record<string, number>;
  /** Each answer's gist, read out of it once: a tab is made anew for every look at it. */
  private gists = new WeakMap<Answer, string>();
  private waits = new Map<string, (r: { ok: boolean; why?: Refusal }) => void>();
  private idle: Array<(ms: number) => void> = [];
  private n = 0;
  /** The PC can tell a conversation. */
  private talks = false;
  /** The PC can scroll a full screen program for the phone. */
  private scrolls = false;
  /** The PC can tell what a call printed and changed. */
  canStep = false;
  private canShell = false;
  /** The question about a shell's commands on its way, and whether its screen moved since. */
  private shellAsked: { id: number; at: number } | null = null;
  private shellMoved = false;
  private shellWaits = false;
  private paged = 0;
  private talkAsked = new Map<number, number>();
  private talkTick = 0;
  /** How many items each tab's chat starts with. */
  private talkMost = new Map<number, number>();
  private stops: Array<() => void> = [];
  private stopPong: (() => void) | null = null;
  private stopWoke: (() => void) | null = null;

  constructor(
    private readonly kept: Kept = { get: () => null, set: () => {} },
    private readonly clock: Clock = realClock,
  ) {
    let seen: unknown = null;
    try {
      const s = JSON.parse(kept.get('kaava.remote.last') ?? 'null') as Obj | null;
      if (s && str(s.pc)) this.pcName = s.pc;
      seen = JSON.parse(kept.get('kaava.remote.seen') ?? '{}');
    } catch {
      /* a kept value that can't be read is none */
    }
    this.seen = typeof seen === 'object' && seen !== null ? (seen as Record<string, number>) : {};
  }

  // ---- the channel ----

  attach(t: Transport): void {
    this.link = t;
    t.onMessage((text) => {
      if (this.link === t) this.take(text);
    });
    t.onClose(() => {
      if (this.link === t) this.dropped('lost');
    });
    this.send({ type: 'hello_phone', v: PROTOCOL, app_version: APP });
  }

  /** The PC can't be reached (or the connection has gone). */
  dropped(conn: 'lost' | 'asleep'): void {
    if (this.conn === 'asleep' && conn === 'lost') conn = 'asleep';
    this.link = null;
    this.subscribed = false;
    for (const s of this.stops) s();
    this.stops = [];
    this.stopPong?.();
    this.stopWoke?.();
    this.stopPong = this.stopWoke = null;
    if (this.conn === 'live') this.asOf = this.clock.now();
    // Switched off at the PC stays the reason, until the PC answers again.
    if (this.conn !== 'old' && !(this.conn === 'off' && conn === 'lost')) this.conn = conn;
    const going = [...this.going.values()];
    this.going.clear();
    this.checks = [];
    for (const p of going) {
      p.went?.('maybe');
      if (p.done) {
        p.done('maybe');
        continue;
      }
      this.unsure = p.tab;
      this.giveBack(p.tab, p.text);
    }
    this.waits.clear();
    if (this.looking !== null) this.lookedAt.delete(this.looking);
    this.looking = this.lookNext = null;
    this.given('late');
    this.duoDone(null, true);
    this.photoDone(null, 'late');
    this.idle = [];
    this.pinWent({ why: 'late', tries: 0 });
    this.picking = this.pickIn = null;
    this.onChange();
  }

  /** A text that didn't go is in its box again, before what was written there since. */
  private giveBack(id: number, text: string): void {
    this.drafts.set(id, [text, this.drafts.get(id) ?? ''].filter((t) => t.trim() !== '').join('\n'));
    this.onDraft(id);
  }

  get pending(): Pending | null {
    return this.going.values().next().value ?? null;
  }
  sending(id: number): Pending | null {
    return this.going.get(id) ?? null;
  }
  /** Its conversation is on the phone's screen. */
  private here(id: number): boolean {
    return this.screen?.id === id || this.pair.includes(id);
  }

  get live(): boolean {
    return this.conn === 'live' && this.locked === null;
  }

  private send(m: Obj): boolean {
    if (!this.link) return false;
    this.link.send(JSON.stringify(m));
    return true;
  }

  private every(ms: number, f: () => void): void {
    let stop = (): void => {};
    const again = (): void => {
      stop = this.clock.after(() => {
        f();
        if (this.link) again();
      }, ms);
    };
    again();
    this.stops.push(() => stop());
  }

  /** The phone is looked at again: what is shown is asked for now, and whether the PC is still there. */
  woke(): void {
    if (!this.link || !this.live) return;
    this.talkAsked.clear();
    this.shellAsked = null;
    this.send({ type: 'list' });
    for (const id of new Set([this.screen?.id ?? -1, ...this.pair])) {
      const kind = this.tab(id)?.kind;
      if (kind === 'shell') this.askShell(id);
      else if (kind) this.askAnswer(id), this.askTalk(id);
    }
    // On a slow line its answer would wait behind the picture.
    if (this.photoGoes) return;
    this.send({ type: 'ping' });
    const link = this.link;
    this.stopWoke?.();
    this.stopWoke = this.clock.after(() => this.link === link && link.close(), WOKE_MS);
  }

  private subscribe(): void {
    if (this.subscribed) return;
    this.subscribed = true;
    // What was asked behind the PIN, or before the connection dropped, is never answered.
    this.talkAsked.clear();
    this.shellAsked = null;
    this.send({ type: 'watch_workspace' });
    this.send({ type: 'watch_missions' });
    this.send({ type: 'watch_hooks' });
    this.send({ type: 'list' });
    this.send({ type: 'phone_push', op: 'state' });
    if (this.screen) this.view(this.screen.id, this.screen.history, true);
    for (const id of this.pair) this.askTalk(id);
  }

  private take(text: string): void {
    let m: Obj;
    try {
      m = JSON.parse(text) as Obj;
    } catch {
      return;
    }
    if (typeof m !== 'object' || m === null || Array.isArray(m)) return;
    this.stopPong?.();
    this.stopPong = null;
    const id = num(m.session_id) ? m.session_id : -1;
    switch (m.type) {
      case 'welcome_phone': {
        if (str(m.pc_name)) this.pcName = m.pc_name;
        this.kept.set('kaava.remote.last', JSON.stringify({ pc: this.pcName }));
        const features = Array.isArray(m.features) ? m.features : [];
        if (features.length === 0) {
          // The bridge is there but Kaava's supervisor isn't: as unreachable as the PC.
          this.link?.close();
          return;
        }
        if (!features.includes('phone_remote')) {
          this.conn = 'old';
          break;
        }
        this.conn = m.pc === 'asleep' ? 'asleep' : 'live';
        this.locked = null;
        this.talks = features.includes('phone_talk');
        this.scrolls = features.includes('phone_scroll');
        this.canStep = features.includes('phone_steps');
        this.canShell = features.includes('phone_shells');
        this.canTask = features.includes('phone_tasks');
        this.duoOn = features.includes('phone_duo');
        this.canPhoto = features.includes('phone_photos');
        // What was asked before the connection dropped is never answered.
        for (const [k, v] of this.steps) if (v === undefined) this.steps.delete(k);
        this.every(TALK_MS, () => {
          this.talkTick += 1;
          for (const t of [...new Set([this.screen?.id ?? -1, ...this.pair])].map((id) => this.tab(id))) if (t && t.kind !== 'shell' && (t.mark === 'work' || this.sent.has(t.id) || this.talkTick % 4 === 0)) this.askTalk(t.id);
        });
        this.every(PING_MS, () => {
          // On a slow line a ping would wait behind the picture, and its answer come too late.
          if (this.photoGoes) return;
          this.send({ type: 'ping' });
          this.stopPong ??= this.clock.after(() => this.link?.close(), PONG_MS);
        });
        this.every(LIST_MS, () => this.locked === null && this.send({ type: 'list' }));
        this.subscribe();
        break;
      }
      case 'phone_refused':
        this.conn = 'old';
        break;
      case 'pc':
        if (m.state === 'asleep') this.dropped('asleep');
        break;
      case 'remote_off':
        this.conn = 'off';
        this.screen = null;
        this.pair = [];
        break;
      case 'remote_unlocked':
        this.pinSet = m.pin === true;
        this.locked = null;
        this.subscribe();
        if (this.pinAsked?.set === this.pinSet) this.pinWent(null);
        break;
      case 'remote_pin_refused': {
        const tries = num(m.tries) ? m.tries : 0;
        if (m.reason === 'wrong' && tries === 0) this.locked = 0;
        this.pinWent({ why: m.reason === 'wrong' ? 'wrong' : 'not_saved', tries });
        break;
      }
      case 'remote_locked':
        this.locked = num(m.tries) ? m.tries : 0;
        this.subscribed = false;
        break;
      case 'sessions': {
        const now = new Map<number, Session>();
        for (const s of (Array.isArray(m.sessions) ? m.sessions : []) as Obj[]) {
          if (!num(s.session_id) || s.restored) continue;
          now.set(s.session_id, { alive: s.alive === true, exitCode: num(s.exit_code) ? s.exit_code : null, title: str(s.title) ? s.title : '', agent: str(s.agent) ? s.agent : s.program === 'claude' ? 'claude' : null, key: str(s.key) ? s.key : null });
        }
        if (JSON.stringify([...now]) === JSON.stringify([...this.sessions])) return;
        // Another tab under a number already known (the supervisor started over): nothing kept for the
        // old one is the new one's, a draft above all.
        for (const [n, was] of this.sessions) if (now.has(n) && now.get(n)!.key !== was.key) this.forget(n);
        this.sessions = now;
        break;
      }
      case 'exited':
        if (this.sessions.has(id)) Object.assign(this.sessions.get(id)!, { alive: false, exitCode: num(m.exit_code) ? m.exit_code : null });
        break;
      case 'workspace':
        this.workspace = ((Array.isArray(m.projects) ? m.projects : []) as Obj[]).map((p) => ({ id: String(p.id), name: String(p.name), color: str(p.color) ? p.color.toLowerCase() : null, tabs: ((p.tabs ?? []) as Obj[]).map((t) => ({ id: Number(t.session_id), name: String(t.name), gives: agents(t.gives), critic: agents([t.critic])[0] ?? null })) }));
        this.taskList = tasksOf(m.tasks);
        this.duoTaken = m.duo === true;
        this.duoList = duosOf(m.duos);
        this.windowOpen = m.open === true;
        for (const n of this.looked.keys()) if (!this.taskList.some((t) => t.id === n)) this.looked.delete(n), this.lookedAt.delete(n);
        this.send({ type: 'list' });
        break;
      case 'tab_state': {
        const was = this.states.has(id) ? this.tab(id) : null;
        this.states.set(id, { agent: str(m.agent) ? m.agent : null, state: (m.state as AgentState | undefined) ?? null, since: num(m.since) ? m.since : this.clock.now(), helpers: num(m.helpers) ? m.helpers : 0 });
        const now = this.tab(id);
        // Seen to finish, not found finished: what was so before this phone looked is Home's to tell.
        if (was && now?.mark === 'done' && now.unseen && !was.unseen && !this.here(id)) this.onDone(now);
        if (this.here(id) && m.state === 'done') this.askAnswer(id);
        if (this.here(id)) this.askTalk(id);
        if (!this.sessions.has(id)) this.send({ type: 'list' });
        break;
      }
      case 'mission':
        if (num(m.id)) this.missions.set(m.id, { title: String(m.title ?? ''), leads: Array.isArray(m.leads) ? (m.leads as number[]) : [], last: num(m.last_at) ? m.last_at : 0 });
        break;
      case 'mission_gone':
        this.missions.delete(Number(m.id));
        break;
      case 'hook': {
        const asks = ((m.hook as Obj | undefined)?.asks ?? []) as Obj[];
        const label = asks[0]?.label;
        if (str(label) && label) this.asks.set(id, label);
        else this.asks.delete(id);
        break;
      }
      case 'view':
        this.takeView(id, m);
        break;
      case 'view_refused':
        if (this.screen?.id === id) this.screen = null;
        break;
      case 'last_answer': {
        const a = m.answer as Obj | undefined;
        this.answers.set(id, a && str(a.text) ? { text: a.text, prompt: str(a.prompt) ? a.prompt : null, at: num(a.at) ? a.at : null, cut: a.cut === true } : null);
        break;
      }
      case 'talk':
        this.takeTalk(id, m.talk as Obj | undefined);
        break;
      case 'talk_step':
        for (const [k, v] of this.steps) if (v === undefined && k.startsWith(`${id}/${String(m.conv)}/${String(m.step)}/`)) this.steps.set(k, m.detail ? step(m.detail) : null);
        break;
      case 'shell_commands':
        if (this.shellAsked?.id === id) this.shellAsked = null;
        this.shells.set(id, merge(this.shells.get(id), m.shell));
        if (this.shellMoved) this.shellSoon();
        break;
      case 'task_seen': {
        const n = Number(m.task);
        if (this.taskList.some((t) => t.id === n)) this.looked.set(n, seenOf(m));
        if (this.looking === n) this.lookDone();
        break;
      }
      case 'task_given':
        if (this.gave?.id !== m.id) break;
        if (this.gave!.done) this.given(str(m.refused) ? (m.refused as Refusal) : null);
        else {
          // After it was said to be in doubt.
          this.gave = null;
          this.onSay(str(m.refused) ? refusalWords(m.refused as Refusal) : 'The PC has the task after all.');
        }
        break;
      case 'duo_started': {
        if (this.duoGave?.id !== m.id) break;
        const why = !str(m.refused) ? null : str(m.why) ? m.why : m.refused === 'bad' ? "The PC didn't take these words." : refusalWords(m.refused as Refusal);
        if (this.duoGave!.done) this.duoDone(why);
        else {
          this.duoGave = null;
          this.onSay(why ?? 'The PC has started it after all.');
        }
        break;
      }
      case 'pc_use':
        this.idle.splice(0).forEach((f) => f(num(m.idle_ms) ? m.idle_ms : 0));
        return;
      case 'remote_input_ok':
      case 'remote_input_refused': {
        const f = this.waits.get(String(m.id));
        this.waits.delete(String(m.id));
        f?.({ ok: m.type === 'remote_input_ok', why: m.reason as Refusal | undefined });
        break;
      }
      case 'photo_kept':
        if (this.photoGoes?.id === m.id) this.photoDone(str(m.photo) ? m.photo : null, m.refused as Refusal | undefined);
        break;
      case 'remote_started': {
        const s = m.session as Obj;
        const tab = Number(s?.session_id);
        this.sessions.set(tab, { alive: true, exitCode: null, title: str(s?.title) ? s.title : '', agent: str(s?.agent) ? s.agent : s?.program === 'claude' ? 'claude' : null, key: str(s?.key) ? s.key : null });
        const p = this.workspace.find((w) => w.id === m.project);
        // The desktop names it when it has made the tab; until then the phone's own word.
        if (p && !p.tabs.some((t) => t.id === tab)) p.tabs.push({ id: tab, name: isAgent(s?.agent) ? NAME[s.agent] : s?.program === 'claude' ? 'Claude' : 'Shell', gives: [], critic: null });
        this.onStarted(String(m.id), tab);
        break;
      }
      case 'remote_start_refused':
        this.onStartRefused(String(m.id), m.reason as Refusal);
        break;
      case 'remote_closed':
        this.sessions.delete(id);
        this.states.delete(id);
        for (const p of this.workspace) p.tabs = p.tabs.filter((t) => t.id !== id);
        break;
      case 'phone_push':
        this.push = m;
        break;
      case 'pong':
        this.stopWoke?.();
        this.stopWoke = null;
        return;
      default:
        return;
    }
    this.leftPick();
    this.askGists();
    this.turn();
    this.onChange();
  }

  /** Asks once a turn for the answer Home tells of a project: its most pressing chat's, at rest. */
  private askGists(): void {
    if (!this.subscribed) return;
    for (const p of this.projects()) {
      const t = pressing(p.groups.flatMap((g) => g.tabs))[0];
      if (!t || t.kind === 'shell' || !t.alive || (t.mark !== 'done' && t.mark !== 'idle') || this.asked.get(t.id) === t.since) continue;
      this.asked.set(t.id, t.since);
      this.answers.delete(t.id);
      this.askAnswer(t.id);
    }
  }

  private forget(id: number): void {
    this.drafts.delete(id);
    this.answers.delete(id);
    this.asked.delete(id);
    this.chats.delete(id);
    this.shells.delete(id);
    this.sent.delete(id);
    this.talkMost.delete(id);
    this.rounds = this.rounds.filter((r) => !r.tabs.has(id));
    this.pair = this.pair.filter((x) => x !== id);
    delete this.seen[id];
    if (this.unsure === id) this.unsure = null;
    if (this.screen?.id === id) this.screen = null;
    this.onDraft(id);
  }

  private takeView(id: number, m: Obj): void {
    // Acknowledged whatever it is, or no other comes.
    this.send({ type: 'view_ack', session_id: id, seq: m.seq });
    const s = this.screen;
    if (!s || s.id !== id) return;
    const styles = (m.styles ?? []) as Style[];
    if (m.full === true) s.lines.clear();
    for (const r of (m.changed ?? []) as Array<{ at: number; runs: Array<[number, number, number, string]>; wrapped?: boolean }>) {
      s.lines.set(r.at, { wrapped: r.wrapped === true, runs: r.runs.map(([col, cells, style, text]): Run => ({ col, cells, style: styles[style] ?? [null, null, 0], text })) });
    }
    Object.assign(s, { cols: m.cols, rows: m.rows, top: m.top, alt: m.alt === true, mouse: m.mouse === true, fast: m.fast === true, phone: m.phone === true, cursor: (m.cursor as [number, number] | undefined) ?? null });
    // What scrolled by while the tab is open stays, up to the most a view may hold.
    const first = s.top - HISTORY_MOST;
    if (s.lines.size > HISTORY_MOST + s.rows) for (const at of s.lines.keys()) if (at < first) s.lines.delete(at);
    s.version += 1;
    if (this.tab(id)?.kind === 'shell') {
      this.shellMoved = true;
      if (!this.shellAsked) this.shellSoon();
    }
    this.asOf = this.clock.now();
  }

  // ---- finding a tab ----

  tab(id: number): Tab | null {
    for (const p of this.workspace) for (const t of p.tabs) if (t.id === id) return this.make(id, t.name, p.name, p.color, t.gives, t.critic);
    return this.sessions.has(id) ? this.make(id, this.sessions.get(id)!.title.replace(/^S\d+ · /, ''), 'Other tabs') : null;
  }

  private make(id: number, name: string, project: string, color: string | null = null, gives: Agent[] = [], critic: Agent | null = null): Tab | null {
    const s = this.sessions.get(id);
    if (!s) return null;
    const st = this.states.get(id);
    const agent = st?.agent ?? s.agent;
    const kind: Kind = isAgent(agent) ? agent : 'shell';
    const state = s.alive && kind !== 'shell' ? (st?.state ?? null) : null;
    const mark: Mark = !s.alive ? (s.exitCode === 0 ? 'idle' : 'fail') : state === 'needs_you' ? 'need' : state === 'working' ? 'work' : state === 'done' ? 'done' : 'idle';
    const since = st?.since ?? 0;
    const helpers = s.alive && kind !== 'shell' ? (st?.helpers ?? 0) : 0;
    const unseen = ((mark === 'done' && helpers === 0) || mark === 'fail') && (this.seen[id] ?? -1) < since;
    return { id, name, project, color, kind, state, since, alive: s.alive, exitCode: s.exitCode, label: state === 'needs_you' ? (this.asks.get(id) ?? null) : null, mark, unseen, helpers, last: Math.max(since, this.wrote.get(id) ?? 0), gives, critic, gist: kind !== 'shell' && s.alive && (mark === 'done' || mark === 'idle') ? this.gistOf(id) : '' };
  }
  private gistOf(id: number): string {
    const a = this.answers.get(id);
    if (!a) return '';
    let g = this.gists.get(a);
    if (g === undefined) this.gists.set(a, (g = gist(a.text)));
    return g;
  }

  projects(): Project[] {
    const placed = new Set<number>();
    const out = this.workspace.map((p) => {
      const tabs = p.tabs.flatMap((t) => {
        placed.add(t.id);
        return this.make(t.id, t.name, p.name, p.color, t.gives, t.critic) ?? [];
      });
      return { id: p.id, name: p.name, color: p.color, groups: this.grouped(tabs) };
    });
    const rest = [...this.sessions.keys()].filter((id) => !placed.has(id)).flatMap((id) => this.tab(id) ?? []);
    if (rest.length > 0) out.push({ id: '', name: 'Other tabs', color: null, groups: this.grouped(rest) });
    return out;
  }

  private grouped(tabs: Tab[]): Project['groups'] {
    const by = new Map<string | null, Tab[]>();
    for (const t of tabs) {
      const m = [...this.missions.values()].filter((x) => x.leads.includes(t.id)).sort((a, b) => b.last - a.last)[0];
      const k = m?.title ?? null;
      by.set(k, [...(by.get(k) ?? []), t]);
    }
    return [...by].sort((a, b) => Number(b[0] === null) - Number(a[0] === null)).map(([mission, t]) => ({ mission, tabs: t }));
  }

  tabs(): Tab[] {
    return this.projects().flatMap((p) => p.groups.flatMap((g) => g.tabs));
  }
  /** What waits for the user, the longest first. */
  needs(): Tab[] {
    return this.tabs()
      .filter((t) => t.mark === 'need')
      .sort((a, b) => a.since - b.since);
  }

  // ---- tasks ----

  /** The tasks open on the PC. With its window closed, what an agent does since is its tab's word. */
  tasks(): Task[] {
    if (!this.canTask) return [];
    return this.windowOpen ? this.taskList : this.taskList.map((t) => ({ ...t, stage: this.stageSince(t) }));
  }
  private stageSince(t: Task): Task['stage'] {
    const tab = t.tab === null ? null : this.tab(t.tab);
    if (tab?.mark === 'work') return 'working';
    if (tab?.mark === 'need') return 'needs_you';
    return ['making', 'working', 'needs_you', 'counting', 'bringing'].includes(t.stage) ? 'rested' : t.stage;
  }
  /** Reads what `t` changed, unless it was read as it stands; `again`: whatever was read. One at a time. */
  lookAt(t: Task, again = false): void {
    if (!this.live || !this.canTask) return;
    const now = [t.stage, t.files, t.added, t.removed, t.mark].join();
    if (!again && this.lookedAt.get(t.id) === now) return;
    if (this.looking !== null) {
      if (this.looking !== t.id || !again) this.lookNext = t;
      return;
    }
    this.lookedAt.set(t.id, now);
    this.looking = t.id;
    const n = (this.lookN += 1);
    this.send({ type: 'task_see', task: t.id });
    this.clock.after(() => {
      if (this.looking !== t.id || this.lookN !== n) return;
      this.looked.set(t.id, seenOf({ why: "The PC hasn't answered" }));
      this.lookDone();
      this.onChange();
    }, SEE_MS);
  }
  private lookDone(): void {
    this.looking = null;
    const next = this.lookNext;
    this.lookNext = null;
    if (next) this.lookAt(next);
  }
  /**
   * Gives `agent` a task from tab `lead`. `done`: null once the PC has it, why not, or 'late' when it is
   * not known: the same words again within a minute are the same task to the PC, never a second one.
   */
  give(lead: number, agent: Agent, text: string, done: (why: Refusal | 'late' | null) => void): boolean {
    const words = cleanTask(text);
    if (!this.live || !this.canTask || this.giving || !words) return false;
    const now = this.clock.now();
    const what = JSON.stringify([lead, agent, words]);
    const same = this.gave && this.gave.what === what && now - this.gave.at < GIVEN_MS ? this.gave : null;
    this.n += 1;
    const g = (this.gave = { id: same?.id ?? `t${now.toString(36)}-${this.n}`, what, at: same?.at ?? now, done });
    this.giving = true;
    this.send({ type: 'task_give', id: g.id, session_id: lead, agent, text: words });
    this.clock.after(() => {
      if (this.gave !== g) return;
      this.given('late');
      this.onChange();
    }, REPLY_MS);
    this.onChange();
    return true;
  }
  private given(why: Refusal | 'late' | null): void {
    const done = this.gave?.done;
    if (!this.gave || !done) return;
    this.gave.done = null;
    this.giving = false;
    // Settled: the same words later are a new task.
    if (why !== 'late') this.gave = null;
    done(why);
  }

  /** Sends one picture (a JPEG, base64), for a message to come. `done`: its name on the PC, or why not. */
  photo(data: string, done: (name: string | null, why?: Refusal | 'late') => void): boolean {
    if (!this.live || !this.canPhoto || this.photoGoes) return false;
    this.n += 1;
    const g = (this.photoGoes = { id: `f${this.clock.now().toString(36)}-${this.n}`, done });
    this.send({ type: 'photo_put', id: g.id, data });
    // Nothing for this long: the connection is no good, and goes.
    this.clock.after(() => this.photoGoes === g && this.link?.close(), PHOTO_MS);
    return true;
  }
  private photoDone(name: string | null, why?: Refusal | 'late'): void {
    const g = this.photoGoes;
    this.photoGoes = null;
    g?.done(name, why);
  }

  // ---- two agents on one thing ----

  get canDuo(): boolean {
    return this.duoOn && this.duoTaken;
  }
  /** Those of the tabs `ids`, as the PC tells them. */
  duos(ids: number[]): Duo[] {
    return this.canDuo ? this.duoList.filter((d) => d.tabs.some((t) => ids.includes(t))) : [];
  }
  /**
   * Asks the PC's window to set two agents on `text`: `tab` builds, or is the first of the two that
   * discuss; `with`: the other one shown. `done`: why not in words, null once it has begun; `late`: not
   * known, and the same again within a minute is the same one to the PC.
   */
  duo(kind: DuoKind, tab: number, other: number | null, text: string, done: (why: string | null, late: boolean) => void): boolean {
    const words = cleanTask(text);
    if (!this.live || !this.canDuo || this.pairing || !words) return false;
    const now = this.clock.now();
    const what = JSON.stringify([kind, tab, other, words]);
    const same = this.duoGave && this.duoGave.what === what && now - this.duoGave.at < GIVEN_MS ? this.duoGave : null;
    this.n += 1;
    const g = (this.duoGave = { id: same?.id ?? `d${now.toString(36)}-${this.n}`, what, at: same?.at ?? now, done });
    this.pairing = true;
    this.send({ type: 'duo_start', id: g.id, session_id: tab, ...(other === null ? {} : { with: other }), kind, text: words });
    this.clock.after(() => {
      if (this.duoGave !== g) return;
      this.duoDone(null, true);
      this.onChange();
    }, REPLY_MS);
    this.onChange();
    return true;
  }
  private duoDone(why: string | null, late = false): void {
    const done = this.duoGave?.done;
    if (!this.duoGave || !done) return;
    this.duoGave.done = null;
    this.pairing = false;
    if (!late) this.duoGave = null;
    done(why, late);
  }
  stopDuo(run: number): void {
    if (this.live) this.send({ type: 'duo_stop', run });
  }

  sawTab(id: number): void {
    const t = this.tab(id);
    if (!t?.unseen) return;
    this.seen[id] = t.since;
    // Only tabs that are still there: ids are the supervisor's run's.
    this.seen = Object.fromEntries(Object.entries(this.seen).filter(([k]) => this.sessions.has(Number(k))));
    this.kept.set('kaava.remote.seen', JSON.stringify(this.seen));
  }

  // ---- one tab ----

  view(id: number, history = HISTORY, again = false): void {
    if (!again) this.pair = [];
    this.open(id, history, again);
  }
  /** Shows the chats `ids` as one. */
  both(ids: number[]): void {
    this.pair = ids;
    this.front = null;
    this.checks = [];
    for (const id of ids) {
      this.askAnswer(id);
      this.askTalk(id);
    }
    if (!this.live && !ids.includes(this.screen?.id ?? -1)) this.open(ids[0]);
    this.turn();
    this.onChange();
  }
  /** Those of the pair that ask, the one shown first. */
  askers(): number[] {
    const all = this.pair.flatMap((id) => this.tab(id) ?? []).filter((t) => t.mark === 'need').sort((a, b) => a.since - b.since).map((t) => t.id);
    return this.front !== null && all.includes(this.front) ? [this.front, ...all.filter((id) => id !== this.front)] : all;
  }
  /** Shows that one's question. */
  ask(id: number): void {
    if (this.picking !== null) return;
    this.front = id;
    this.turn();
    this.onChange();
  }
  /** The pair's one screen goes where it is needed: to a text just sent, then to a question. */
  private turn(): void {
    if (this.pair.length === 0 || this.picking !== null || !this.live) return;
    const asks = this.askers()[0] ?? null;
    // The question shown stays the one shown.
    this.front = asks;
    const at = this.screen?.id ?? -1;
    const next = this.checks[0] ?? asks ?? (this.pair.includes(at) ? at : this.pair[0]);
    if (at !== next) this.open(next);
  }
  /** A choice being made ends with its screen. */
  private leftPick(): void {
    if (this.pickIn && this.screen?.id !== this.pickIn.tab) this.picking = this.pickIn = null;
  }
  private open(id: number, history = HISTORY, again = false): void {
    if (!again || this.screen?.id !== id) this.screen = { id, cols: 0, rows: 0, top: 0, alt: false, mouse: false, fast: false, phone: false, cursor: null, lines: new Map(), version: 0, history };
    this.screen!.history = history;
    this.leftPick();
    this.send({ type: 'view_open', session_id: id, lines: history });
    if (this.tab(id)?.kind !== 'shell') {
      this.askAnswer(id);
      this.askTalk(id);
    } else this.askShell(id);
  }
  /** Scrolls a program that scrolls itself, `lines` rows (less than 0: back). */
  scroll(id: number, lines: number): void {
    if (!this.live || lines === 0 || this.tab(id)?.mark === 'need') return;
    if (this.scrolls) {
      this.send({ type: 'view_scroll', session_id: id, lines: Math.max(-60, Math.min(60, lines)) });
      return;
    }
    // An older Kaava on the PC: Page Up and Page Down, one for each half screen.
    this.paged += lines;
    const half = Math.max(4, Math.floor((this.screen?.rows ?? 24) / 2));
    if (Math.abs(this.paged) < half) return;
    this.key(id, this.paged < 0 ? 'page_up' : 'page_down');
    this.paged = 0;
  }
  closeView(): void {
    this.pair = [];
    if (this.screen) this.send({ type: 'view_close', session_id: this.screen.id });
    this.screen = null;
    this.leftPick();
  }
  /** A shell's commands, those that changed since the last answer. One question at a time. */
  askShell(id: number): void {
    if (!this.canShell || !this.live) return;
    const now = this.clock.now();
    if (this.shellAsked?.id === id && now - this.shellAsked.at < REPLY_MS) return;
    this.shellAsked = { id, at: now };
    this.shellMoved = false;
    const had = this.shells.get(id);
    this.send({ type: 'shell_commands', session_id: id, ...(had ? { run: had.run, after: had.rev } : {}), most: SHELL_MOST });
  }
  /** The PC has yet to say whether shell `id` tells of its commands. */
  shellUnsaid(id: number): boolean {
    return this.canShell && this.tab(id)?.kind === 'shell' && !this.shells.has(id);
  }
  private shellSoon(): void {
    if (this.shellWaits || !this.canShell) return;
    this.shellWaits = true;
    this.clock.after(() => {
      this.shellWaits = false;
      if (this.screen && this.shellMoved) this.askShell(this.screen.id);
    }, SHELL_MS);
  }
  askAnswer(id: number): void {
    this.send({ type: 'last_answer', session_id: id });
  }

  /** What is new in a tab's conversation, or its end. One question a tab at a time, so nothing comes twice. */
  askTalk(id: number, afresh = false): void {
    if (!this.talks || !this.live) return;
    const now = this.clock.now();
    if (now - (this.talkAsked.get(id) ?? -REPLY_MS) < REPLY_MS) return;
    this.talkAsked.set(id, now);
    const had = afresh ? null : this.chats.get(id);
    this.send({ type: 'talk', session_id: id, ...(had ? { conv: had.conv, from: had.to } : {}), most: this.talkMost.get(id) ?? TALK_FIRST });
  }
  /** A call's place in `steps`: asked again once it has ended. */
  stepKey(id: number, call: string, state: string): string {
    return `${id}/${this.chats.get(id)?.conv ?? ''}/${call}/${state}`;
  }
  /** Asks what a call printed and changed, once. */
  askStep(id: number, call: string, state: string): void {
    const conv = this.chats.get(id)?.conv;
    const key = this.stepKey(id, call, state);
    if (!conv || !this.canStep || !this.live || (this.steps.has(key) && this.steps.get(key) !== null)) return;
    this.steps.delete(key);
    this.steps.set(key, undefined);
    for (const k of this.steps.keys()) if (this.steps.size > STEPS_MOST) this.steps.delete(k);
    this.send({ type: 'talk_step', session_id: id, conv, step: call });
  }
  /** Shows more of what came before. */
  earlier(id: number): void {
    this.talkMost.set(id, TALK_MOST);
    this.talkAsked.delete(id);
    this.askTalk(id, true);
  }
  /** Whether more of it can be asked for. */
  canEarlier(id: number): boolean {
    return this.live && this.chats.get(id)?.more === true && this.talkMost.get(id) !== TALK_MOST;
  }
  private takeTalk(id: number, t: Obj | undefined): void {
    this.talkAsked.delete(id);
    if (!t || !str(t.conv) || !num(t.to) || !Array.isArray(t.items)) {
      this.chats.set(id, null);
      return;
    }
    const items = t.items.flatMap((x) => item(x) ?? []);
    const had = this.chats.get(id);
    if (had && had.conv === t.conv && t.from === had.to) {
      had.to = t.to;
      if (items.length > 0) had.items = [...had.items, ...items];
      const over = had.items.length - TALK_MOST * 2;
      if (over > 0) Object.assign(had, { items: had.items.slice(over), more: true });
      if (t.to - (t.from as number) >= BEHIND) this.askTalk(id);
    } else if (had && had.conv === t.conv && t.more !== true && t.from !== 0 && num(t.from) && t.from > 0) {
      // An answer to a question asked before this chat was read afresh: its place is not here.
      return;
    } else this.chats.set(id, { conv: t.conv, to: t.to, items, more: t.more === true });
    this.settle(id, items);
  }
  /** What was sent and is in the conversation now is no longer waiting to be. */
  private settle(id: number, items: TalkItem[]): void {
    let left = this.sent.get(id);
    if (!left) return;
    const flat = (s: string): string => s.replace(/\s+/g, ' ').trim();
    for (const i of items) {
      if (i.kind !== 'you') continue;
      const at = left.findIndex((s) => flat(s.text) === flat(i.text) || (i.text.startsWith('/') && flat(s.text).startsWith(flat(i.text))));
      if (at >= 0) left = left.filter((_, k) => k !== at);
    }
    if (left.length > 0) this.sent.set(id, left);
    else this.sent.delete(id);
  }

  /** The screen's own rows (no history), a missing one empty. */
  shown(): Row[] {
    const s = this.screen;
    if (!s) return [];
    return Array.from({ length: s.rows }, (_, y) => s.lines.get(s.top + y) ?? { runs: [], wrapped: false });
  }
  menu(): Menu | null {
    return this.screen && this.screen.version > 0 ? readMenu(this.shown(), this.screen.cols) : null;
  }

  private input(id: number, items: Item[], guard: Guard, done: (r: { ok: boolean; why?: Refusal }) => void, photos: string[] = []): string {
    this.n += 1;
    const req = `p${this.clock.now().toString(36)}-${this.n}`;
    this.waits.set(req, done);
    this.send({ type: 'remote_input', session_id: id, id: req, items, ...(guard.rows || guard.not_asking ? { guard } : {}), ...(photos.length > 0 ? { photos } : {}) });
    return req;
  }

  /**
   * Sends `text` to each of `ids`, each in its own right: one that can't take it keeps nobody else
   * from having it. `done` hears how it went with every one.
   */
  sendAll(ids: number[], text: string, done: (went: Array<{ tab: number; how: How }>) => void, photos: string[] = []): boolean {
    if (!this.live || !(text || photos.length > 0) || ids.length === 0 || ids.some((id) => this.going.has(id))) return false;
    // The one that didn't get the last message, now sent the same: still one message to all.
    const last = this.rounds.at(-1);
    const rest = last && last.text === text && ids.every((id) => last.to.includes(id) && !last.tabs.has(id)) ? last : null;
    const round: Round = rest ?? { text, to: ids, tabs: new Map() };
    const told = new Map(ids.map((id) => [id, lastAt(this.chats.get(id))]));
    const went = new Map<number, How>();
    if (!rest && ids.length > 1) this.rounds = [...this.rounds.slice(-49), round];
    for (const id of ids)
      this.sendText(id, text, {
        photos,
        done: (how) => {
          went.set(id, how);
          if (how === 'has') round.tabs.set(id, told.get(id)!);
          if (went.size === ids.length) done(ids.map((tab) => ({ tab, how: went.get(tab)! })));
        },
      });
    return true;
  }

  /** Sends `text` into tab `id` as one paste, its pictures before it, then Enter unless `enter` is false. */
  sendText(id: number, text: string, o: { enter?: boolean; lines?: boolean; done?: (how: How) => void; photos?: string[]; went?: (how: How) => void } = {}): boolean {
    const pics = o.photos?.length ?? 0;
    if (!this.live || this.going.has(id) || !(text || pics > 0)) return false;
    const enter = o.enter !== false;
    const item: Item = !text ? { kind: 'key', name: 'enter' } : { kind: 'paste', text, ...(enter ? { enter: true as const } : {}), ...(o.lines ? { lines: true as const } : {}) };
    const back = (): void => this.giveBack(id, text);
    this.unsure = this.unsure === id ? null : this.unsure;
    const req = this.input(id, [item], enter ? { not_asking: true } : {}, (r) => {
      if (this.going.get(id)?.id !== req) return;
      this.going.delete(id);
      o.went?.(r.ok ? 'has' : (r.why ?? 'bad'));
      if (r.ok) {
        this.wrote.set(id, this.clock.now());
        o.done?.('has');
        if (enter && this.talks && this.tab(id)?.kind !== 'shell') {
          this.sent.set(id, [...(this.sent.get(id) ?? []), { text, at: this.clock.now(), pics }]);
          this.askTalk(id);
        }
        if (enter && this.tab(id)?.kind !== 'shell') this.sentLast.set(id, text), this.entered(id, text);
        if (!enter) this.onSay(`Typed into ${this.tab(id)?.name ?? 'the tab'}, without Enter.`);
        return;
      }
      if (o.done) return o.done(r.why ?? 'bad');
      back();
      if (r.why === 'lines') this.onLines(id, text);
      else this.onSay(refusalWords(r.why));
    }, o.photos);
    this.going.set(id, { tab: id, id: req, text, at: this.clock.now(), done: o.done, went: o.went });
    if (!o.done) this.drafts.set(id, '');
    this.clock.after(() => {
      // The PC is there but doesn't answer: in doubt, as after a drop.
      if (this.going.get(id)?.id !== req) return;
      this.going.delete(id);
      o.went?.('maybe');
      if (o.done) o.done('maybe');
      else {
        this.unsure = id;
        back();
      }
      this.onChange();
    }, pics > 0 ? REPLY_MS * 2 : REPLY_MS);
    this.onChange();
    return true;
  }

  /**
   * An agent now and then loses the Enter after a text (Codex 0.180 did, with or without a pause
   * before it): the text then sits in its box. While the screen still shows it there, Enter goes
   * again, typed only if the PC's own screen has that very row and nothing is asked, so a text
   * that was taken is never sent twice.
   */
  private entered(id: number, text: string): void {
    const n = (this.enters.get(id) ?? 0) + 1;
    this.enters.set(id, n);
    // Of a pair, each has its turn at the one screen.
    if (this.pair.includes(id) && !this.checks.includes(id)) this.checks.push(id);
    this.turn();
    const over = (): void => {
      this.checks = this.checks.filter((x) => x !== id);
      this.turn();
    };
    const until = this.clock.now() + REPLY_MS;
    const look = (left: number): void => {
      this.clock.after(() => {
        if (this.enters.get(id) !== n) return;
        if (this.live && this.checks.includes(id) && (this.screen?.id !== id || this.screen.version === 0) && this.clock.now() < until) return look(left);
        if (!this.live || this.screen?.id !== id) return over();
        const rows = this.shown();
        const row = this.menu() ? -1 : boxHolds(rows, text);
        if (row < 0) return over();
        if (left === 0) return over(), this.onSay(`${this.tab(id)?.name ?? 'The tab'} hasn't taken it. It is still in its box: open the terminal and press Enter.`);
        this.input(id, [{ kind: 'key', name: 'enter' }], { rows: [{ row, text: rowText(rows[row]) }], not_asking: true }, (r) => (r.ok || r.why === 'changed' ? look(left - 1) : over()));
      }, ENTER_MS);
    };
    look(3);
  }

  key(id: number, name: Key, said?: string): void {
    if (!this.live) return;
    this.input(id, [{ kind: 'key', name }], {}, (r) => {
      if (!r.ok) return this.onSay(refusalWords(r.why));
      if (said) this.onSay(said);
      const last = this.sentLast.get(id);
      if (name === 'enter' && last !== undefined) this.entered(id, last);
    });
  }
  /** Direct typing: finished characters, a line end as Enter. */
  type(id: number, text: string): void {
    if (!this.live) return;
    const items = text
      .split(/(\n)/)
      .filter((t) => t !== '')
      .map((t): Item => (t === '\n' ? { kind: 'key', name: 'enter' } : { kind: 'text', text: t }));
    if (items.length > 0) this.input(id, items, {}, (r) => !r.ok && this.onSay(refusalWords(r.why)));
  }

  /** The rows a menu was read from, as the PC checks them. */
  private guardOf(m: Menu, rows: Row[]): Guard {
    const out: Array<{ row: number; text: string }> = [];
    for (let y = m.top; y <= m.end; y += 1) out.push({ row: y, text: rowText(rows[y]) });
    return { rows: out };
  }

  /**
   * Answers choice `i` of the question the user read (`read`): arrows to its row, and once the screen
   * shows that row marked, Enter. Each step is written only if the PC still shows the same question.
   */
  pick(id: number, i: number, read: Menu): void {
    if (!this.live || this.picking !== null || this.screen?.id !== id) return;
    const same = (m: Menu | null): m is Menu => m !== null && m.body === read.body && m.choices.length === read.choices.length && m.choices.every((c, k) => c.text === read.choices[k].text);
    const mine = { tab: id };
    const stop = (words: string): void => {
      if (this.pickIn !== mine) return;
      this.picking = this.pickIn = null;
      this.onSay(words);
      this.onChange();
    };
    const until = this.clock.now() + ANSWER_MS;
    const changed = 'The question changed. Read it again.';
    this.picking = i;
    this.pickIn = mine;
    this.onChange();
    this.clock.after(() => stop("The PC hasn't answered. Read it again."), REPLY_MS);
    const step = (moved: boolean): void => {
      if (this.pickIn !== mine) return;
      const m = this.menu();
      if (!same(m)) return stop(changed);
      const guard = this.guardOf(m, this.shown());
      if (m.at === i) {
        this.input(id, [{ kind: 'key', name: 'enter' }], guard, (r) => {
          if (!r.ok) return stop(r.why === 'changed' ? changed : refusalWords(r.why));
          if (this.pickIn === mine) this.picking = this.pickIn = null;
          this.onSay(`Sent: ${m.choices[i].text}`);
        });
        return;
      }
      if (moved) {
        // The arrows are in: wait for the screen to say so.
        if (this.clock.now() > until) return stop("The mark didn't move there. Use the keys.");
        this.clock.after(() => step(true), 60);
        return;
      }
      const by = i - m.at;
      const items = Array.from({ length: Math.abs(by) }, (): Item => ({ kind: 'key', name: by > 0 ? 'down' : 'up' }));
      this.input(id, items, guard, (r) => (r.ok ? step(true) : stop(r.why === 'changed' ? changed : refusalWords(r.why))));
    };
    step(false);
  }

  // ---- size, starting, closing, the PIN ----

  /** Codex prints its history again whenever its width changes, which garbles it: it keeps the width it has. */
  fits(id: number): boolean {
    return this.tab(id)?.kind !== 'codex';
  }
  fit(id: number, cols: number, rows: number): void {
    if (!this.fits(id)) return;
    if (this.live) this.send({ type: 'size_take', session_id: id, cols, rows });
  }
  unfit(id: number): void {
    if (this.live) this.send({ type: 'size_release', session_id: id });
  }
  /** Whether nobody is at the PC. */
  ifAway(f: () => void): void {
    if (!this.live) return;
    this.idle.push((ms) => ms >= AWAY_MS && f());
    this.send({ type: 'pc_use' });
  }
  start(project: string, kind: Kind, cols: number, rows: number): string {
    this.n += 1;
    const req = `s${this.clock.now().toString(36)}-${this.n}`;
    this.send({ type: 'remote_start', id: req, project, kind, cols, rows });
    return req;
  }
  close(id: number): void {
    if (this.live) this.send({ type: 'remote_close', session_id: id });
  }
  unlock(pin: string): void {
    this.send({ type: 'remote_unlock', pin });
  }
  /** Sets the PIN, or removes it (null); `old`: the one there is, if there is one. `done` hears what the PC says. */
  setPin(pin: string | null, old: string | null, done: (went: PinWent) => void): void {
    if (this.pinAsked) return;
    if (!this.live || !this.send({ type: 'remote_pin', ...(pin ? { pin } : {}), ...(old ? { old } : {}) })) return done({ why: 'unsent', tries: 0 });
    const asked = (this.pinAsked = { set: pin !== null, done });
    this.clock.after(() => this.pinAsked === asked && this.pinWent({ why: 'late', tries: 0 }), REPLY_MS);
  }
  private pinWent(went: PinWent): void {
    const a = this.pinAsked;
    this.pinAsked = null;
    a?.done(went);
  }
  /** False: there is no connection to send it on. */
  sendPush(m: Obj): boolean {
    return this.send(m);
  }
}

export function pinWords(went: PinWent): string {
  if (!went) return '';
  const { why, tries } = went;
  if (why === 'wrong') return `Wrong PIN. ${tries ? `${tries} ${tries === 1 ? 'try' : 'tries'} left` : 'This phone is locked out'}.`;
  if (why === 'late') return "The PC hasn't answered. Check in Settings.";
  return `${why === 'unsent' ? 'Not connected' : "The PC didn't save it"}. Nothing was changed.`;
}

export function refusalWords(why: Refusal | undefined): string {
  switch (why) {
    case 'off':
      return 'Kaava Remote is off on the PC.';
    case 'no_session':
      return 'That tab is gone.';
    case 'ended':
      return 'This tab has ended.';
    case 'asking':
      return 'Not sent: it is asking something. Answer that first.';
    case 'changed':
      return 'The screen changed, so nothing was sent.';
    case 'no_project':
      return 'That project is not on the PC any more.';
    case 'limit':
      return 'Too many started from the phone in the last hour. Start it at the PC.';
    case 'failed':
      return "The PC couldn't start it.";
    case 'no_window':
      return "Kaava's window is closed on the PC. Open it there first.";
    case 'no_photo':
      return 'The PC no longer had a picture. It goes there again; then press Send once more.';
    case 'no_task':
      return "This tab can't be given a task now.";
    default:
      return 'The PC refused this.';
  }
}
