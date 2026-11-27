// The status model, pure (no DOM, no timers): events about sessions in, each session's state and
// each project's alerts out, by DESIGN.md §7 and §7a. One model feeds every surface (sidebar rows,
// tabs, rail cards, the pill, the bell, the attention queue, the toast), so they always agree.
//
// - A session's *state* shows where the session is. A project's *alerts* are the unseen part:
//   unseen Done and Failed, and Needs you (a badge until the agent is answered, lit until seen).
// - Agent-agnostic: what a session's terminal signals mean is its agent adapter's to say
//   (agents.ts). A session no adapter detects, or whose signals say nothing the adapter knows,
//   is never called Working or Needs you: it is idle (with today's activity dot), then Done or
//   Failed from its exit. The model never guesses.
// - `publish()` returns the view and clears the one-time arrivals (a row's pulse or highlight, a
//   tab's pulse): each is set only by the event that caused it, and at most once per project per
//   motion.delay.arrivalGap (a brief pulse when a state starts, then steady: a storm of state
//   changes never keeps a row or a tab animating).
import { DELAY_ARRIVAL_GAP, DELAY_TOAST_COLLAPSE } from '../design/tokens';
import { AGENTS, type AgentAdapter, type Phase, type SessionSignals } from './agents';

export type { Phase } from './agents';
export type SessionId = number;
export type ProjectKey = string;

export type SessionState = 'starting' | 'working' | 'idle' | 'needsYou' | 'done' | 'failed' | 'ended';
/** DESIGN §7's glyphs: each alert state has a shape of its own. */
export type Glyph = 'half' | 'ringDot' | 'diamond' | 'check' | 'ring';
export type RowState = 'needsYou' | 'failed' | 'done' | 'working' | 'idle';
export type AlertKind = 'needsYou' | 'failed' | 'done';

export type StatusEvent = { at: number } & (
  /** A session the client now holds. `ended`: it had already ended when restored (a reload, a
   *  reconnect): it shows Done or Failed by its exit code and raises nothing. `ended.lost`: it was
   *  still running when an earlier supervisor run ended (Kaava closed, a crash, a reboot): it is
   *  Ended, "Ended when Kaava closed", never Failed, and raises nothing. */
  | { type: 'spawned'; session: SessionId; project: ProjectKey; program: string; title?: string; ended?: { code: number | null; lost?: boolean } }
  | { type: 'exited'; session: SessionId; code: number | null }
  /** The user killed or closed it: it raises nothing, not even when its exit follows. */
  | { type: 'killedByUser'; session: SessionId }
  /** Its tab was closed: forgotten, alerts and all. */
  | { type: 'removed'; session: SessionId }
  /** It is in another project now (a binder's membership, the binders plan PB3): its state and alerts go with it. */
  | { type: 'moved'; session: SessionId; project: ProjectKey }
  | { type: 'supervisorGone' }
  /** New output in a session the client holds (the supervisor's `activity`). */
  | { type: 'activity'; session: SessionId }
  /** The client drew its first output of a session it shows: it is running (no dot: it was seen). */
  | { type: 'output'; session: SessionId }
  | { type: 'signals'; session: SessionId; signals: SessionSignals }
  /** The user typed into it (or pasted). */
  | { type: 'inputSent'; session: SessionId }
  /** Its tab is shown; its project becomes the current one. */
  /** `beside`: the split's other panes, on screen too (plan Task 15; one, or a list). */
  | { type: 'shown'; session: SessionId; beside?: SessionId | readonly SessionId[] }
  /** The project is made current. */
  | { type: 'visited'; project: ProjectKey }
  | { type: 'markAllSeen' }
  | { type: 'windowFocus'; focused: boolean }
  /** Time has passed (the toast component's one timer): Done and Failed toasts due by now fold away. */
  | { type: 'toastTimeout' }
  /** Later, on a toast: it goes, the item stays in the queue. */
  | { type: 'toastLater'; session: SessionId }
  /** Approve on its review (the review cards plan, RV6): its Done or Failed alert is seen, as if shown. */
  | { type: 'reviewed'; session: SessionId }
);

export interface SessionView {
  session: SessionId;
  project: ProjectKey;
  state: SessionState;
  word: string;
  glyph: Glyph;
  /** "S01 · Claude Code: Needs you". */
  label: string;
  title?: string;
  exitCode?: number | null;
  /** Why it failed when no exit code says ("the supervisor stopped"). */
  reason?: string;
  /** New output it has not shown (today's dot). */
  activity: boolean;
  /** An event arrived for it in the current project: its tab pulses once. */
  pulse: boolean;
}

export interface ProjectRowView {
  project: ProjectKey;
  name: string;
  state: RowState;
  badge: 'Needs you' | 'Failed' | '✓ Done' | null;
  /** "2 need you · 1 done", or "Idle". */
  counts: string;
  /** Something unseen: the row's tint and edge. */
  lit: boolean;
  /** The one-time motion of an arrival: the Needs you pulse, or the Done / Failed highlight. */
  arrival: 'pulse' | 'highlight' | null;
  /** "DippMe: 2 need you, 1 done, new". */
  label: string;
}

export interface QueueItem {
  session: SessionId;
  project: ProjectKey;
  kind: AlertKind | 'working';
  at: number;
  title?: string;
  exitCode?: number | null;
  reason?: string;
}

export interface ToastView {
  item: QueueItem & { kind: AlertKind };
  /** How many more are waiting. */
  more: number;
  /** When it folds into the bell; null: it stays until handled. */
  until: number | null;
}

/** A session's state changed (the rail's Recent Activity). */
export interface ActivityItem {
  session: SessionId;
  /** Its title then, or "S01". */
  name: string;
  state: SessionState;
  word: string;
  at: number;
}

/** Recent Activity keeps this many changes per project. */
export const RECENT_MAX = 8;

export interface StatusView {
  current: ProjectKey | null;
  sessions: Map<SessionId, SessionView>;
  rows: ProjectRowView[];
  /** Across projects: "3 need you · 1 failed · 2 done · 11 working"; '' when all are zero. */
  pill: string;
  /** Needs you only. */
  bell: number;
  queue: { needsYou: QueueItem[]; failed: QueueItem[]; finished: QueueItem[]; working: QueueItem[] };
  toast: ToastView | null;
  /** Each project's last state changes, newest first, at most RECENT_MAX. */
  recent: Map<ProjectKey, ActivityItem[]>;
}

/** A lost session's word (`spawned`'s `ended.lost`). */
export const LOST_WORD = 'Ended when Kaava closed';
const WORDS: Record<SessionState, string> = { starting: 'Starting', working: 'Working', idle: 'Idle', needsYou: 'Needs you', done: 'Done', failed: 'Failed', ended: 'Ended' };
const GLYPHS: Record<SessionState, Glyph> = { starting: 'ring', working: 'half', idle: 'ring', needsYou: 'ringDot', done: 'check', failed: 'diamond', ended: 'ring' };

export interface Counts {
  needsYou: number;
  failed: number;
  done: number;
  working: number;
}

/** Every non-zero count in precedence order: "1 needs you · 2 need you", "1 failed", "1 done", "3 working". */
export function countsLine(c: Counts, sep = ' · '): string {
  const parts: string[] = [];
  if (c.needsYou > 0) parts.push(`${c.needsYou} ${c.needsYou === 1 ? 'needs' : 'need'} you`);
  if (c.failed > 0) parts.push(`${c.failed} failed`);
  if (c.done > 0) parts.push(`${c.done} done`);
  if (c.working > 0) parts.push(`${c.working} working`);
  return parts.join(sep);
}

/**
 * The two titles differ only in a spinner glyph: each is one glyph (not a letter, a digit or a
 * space), a space and the same text, and the glyphs differ ("◐ Fix the build" and "◑ Fix the
 * build"). Agent-agnostic: whether a glyph means working is the adapter's to say.
 */
export function spinnerOnly(before: string, after: string): boolean {
  const a = SPINNER_PREFIX.exec(before);
  const b = SPINNER_PREFIX.exec(after);
  return a !== null && b !== null && a[1] !== b[1] && a[2] === b[2];
}
const SPINNER_PREFIX = /^([^\p{L}\p{N}\s]) (.*)$/su;

/** A title in words: without its leading glyph and space (a spinner, Claude Code's `✳`); null if no words are left. */
export function titleWords(title: string | undefined): string | null {
  if (title === undefined) return null;
  const words = (SPINNER_PREFIX.exec(title)?.[2] ?? title).trim();
  return words === '' ? null : words;
}

/** The facts other than the title (the cursor, progress, a marker) are the same in `next` (or not in it: kept). */
function sameFacts(kept: SessionSignals, next: SessionSignals): boolean {
  const progress = next.progress === undefined || (kept.progress !== undefined && kept.progress.state === next.progress.state && kept.progress.value === next.progress.value);
  return (next.cursorHidden === undefined || next.cursorHidden === kept.cursorHidden) && progress && (next.marker === undefined || next.marker === kept.marker);
}

interface Session {
  id: SessionId;
  project: ProjectKey;
  program: string;
  agent: AgentAdapter | null;
  /** The latest of each signal (a `signals` event carries what changed). */
  signals: SessionSignals;
  state: SessionState;
  title?: string;
  exitCode?: number | null;
  reason?: string;
  /** It was still running when an earlier supervisor run ended (`spawned`'s `ended.lost`). */
  lost?: boolean;
  killed: boolean;
  activity: boolean;
  /** An unseen Done or Failed alert. */
  alert: { kind: 'done' | 'failed'; at: number } | null;
  /** The Needs you badge (until answered), lit until seen. */
  needs: { lit: boolean; at: number } | null;
  pulse: boolean;
}

interface Toast {
  session: SessionId;
  kind: AlertKind;
  at: number;
  until: number | null;
}

const PRIORITY: Record<AlertKind, number> = { needsYou: 0, failed: 1, done: 2 };

export class StatusModel {
  private sessions = new Map<SessionId, Session>();
  /** Projects in the order first seen. */
  private projects: ProjectKey[] = [];
  private current: ProjectKey | null = null;
  private shown: SessionId | null = null;
  /** The split's other panes (plan Task 15): on screen beside the one shown. */
  private beside: SessionId[] = [];
  private focused = true;
  private toasts: Toast[] = [];
  private arrivals = new Map<ProjectKey, 'pulse' | 'highlight'>();
  /** When each project last moved: its row's pulse or highlight, its tab's pulse (`moves`). */
  private moved = new Map<ProjectKey, number>();
  private recent = new Map<ProjectKey, ActivityItem[]>();

  constructor(private readonly agents: readonly AgentAdapter[] = AGENTS) {}

  /** Whether `project` may move at `at` (one motion per DELAY_ARRIVAL_GAP); if so, it moves now. */
  private moves(project: ProjectKey, at: number): boolean {
    if (at - (this.moved.get(project) ?? -DELAY_ARRIVAL_GAP) < DELAY_ARRIVAL_GAP) return false;
    this.moved.set(project, at);
    return true;
  }

  /** The session is on screen: shown, in the current project, with the window focused. */
  private onScreen(s: Session): boolean {
    return this.focused && (this.shown === s.id || this.beside.includes(s.id)) && s.project === this.current;
  }

  /** You are in its project (current, window focused): its alerts are seen as they come. */
  private here(s: Session): boolean {
    return this.focused && s.project === this.current;
  }

  private dropToast(session: SessionId, kinds?: AlertKind[]): void {
    this.toasts = this.toasts.filter((t) => t.session !== session || (kinds !== undefined && !kinds.includes(t.kind)));
  }

  /** A Needs you request: one badge per waiting session (repeats merge), lit unless you are there. */
  private needsYou(s: Session, at: number): void {
    s.state = 'needsYou';
    if (s.needs) return; // already waiting: the same item
    s.needs = { lit: !this.here(s), at };
    // Its row pulses (lit), or its tab (here): one motion per project per DELAY_ARRIVAL_GAP.
    if (this.moves(s.project, at)) {
      if (s.needs.lit) this.arrivals.set(s.project, 'pulse');
      if (s.project === this.current) s.pulse = true;
    }
    if (!this.onScreen(s)) this.toasts.push({ session: s.id, kind: 'needsYou', at, until: null });
  }

  /** The agent was answered (its signals left waiting, or the user sent it input). */
  private answered(s: Session): void {
    s.needs = null;
    this.dropToast(s.id, ['needsYou']);
  }

  /** A Done or Failed: an unseen alert unless you are there; a toast unless it is on screen. */
  private finished(s: Session, kind: 'done' | 'failed', at: number): void {
    s.state = kind;
    this.answered(s);
    this.dropToast(s.id);
    s.alert = this.here(s) ? null : { kind, at };
    // Its row's highlight (unseen), or its tab's pulse: one motion per project per DELAY_ARRIVAL_GAP.
    if (this.moves(s.project, at)) {
      if (s.alert) this.arrivals.set(s.project, 'highlight');
      if (s.project === this.current) s.pulse = true;
    }
    // A Done or Failed toast folds into the bell after motion.delay.toastCollapse.
    if (!this.onScreen(s)) this.toasts.push({ session: s.id, kind, at, until: at + DELAY_TOAST_COLLAPSE });
  }

  private visit(project: ProjectKey): void {
    this.current = project;
    for (const s of this.sessions.values()) {
      if (s.project !== project) continue;
      s.alert = null;
      if (s.needs) s.needs.lit = false;
      this.dropToast(s.id, ['done', 'failed']);
    }
  }

  /** The event being applied changed only a title's spinner glyph (see `apply`). */
  private quiet = false;

  /**
   * Applies one event, and notes each session state it changed (Recent Activity). Returns false
   * when the event changed nothing any surface shows from the published view but the spinner
   * glyph of a session's title (`spinnerOnly`): the view then need not be published again (the
   * strip shows the title from the store's title signal, store.ts `titleOf`). True otherwise.
   */
  apply(e: StatusEvent): boolean {
    const before = new Map([...this.sessions.values()].map((s) => [s.id, s.state]));
    this.quiet = false;
    this.applyEvent(e);
    for (const s of this.sessions.values()) {
      const was = before.get(s.id);
      if (was === undefined || was === s.state) continue;
      const list = this.recent.get(s.project) ?? [];
      list.unshift({ session: s.id, name: s.title ?? `S${String(s.id).padStart(2, '0')}`, state: s.state, word: WORDS[s.state], at: e.at });
      if (list.length > RECENT_MAX) list.length = RECENT_MAX;
      this.recent.set(s.project, list);
    }
    return !this.quiet;
  }

  private applyEvent(e: StatusEvent): void {
    if (e.type === 'spawned') {
      if (!this.projects.includes(e.project)) this.projects.push(e.project);
      const agent = this.agents.find((a) => a.detect({ program: e.program, title: e.title })) ?? null;
      this.sessions.set(e.session, {
        id: e.session, project: e.project, program: e.program, agent, state: 'starting', title: e.title,
        signals: {}, killed: false, activity: false, alert: null, needs: null, pulse: false,
      });
      if (e.ended) {
        const s = this.sessions.get(e.session)!;
        s.exitCode = e.ended.code;
        s.lost = e.ended.lost === true;
        s.state = s.lost ? 'ended' : e.ended.code === 0 ? 'done' : 'failed';
      }
      return;
    }
    switch (e.type) {
      case 'supervisorGone':
        for (const s of this.sessions.values()) {
          if (s.killed || s.state === 'done' || s.state === 'failed' || s.state === 'ended') continue;
          s.reason = 'the supervisor stopped';
          this.finished(s, 'failed', e.at);
        }
        return;
      case 'visited':
        if (!this.projects.includes(e.project)) this.projects.push(e.project);
        this.visit(e.project);
        return;
      case 'markAllSeen':
        for (const s of this.sessions.values()) {
          s.alert = null;
          if (s.needs) s.needs.lit = false;
        }
        this.toasts = this.toasts.filter((t) => t.kind === 'needsYou');
        return;
      case 'windowFocus':
        this.focused = e.focused;
        return;
      case 'toastTimeout':
        this.toasts = this.toasts.filter((t) => t.until === null || t.until > e.at);
        return;
      default:
        break;
    }
    const s = this.sessions.get(e.session);
    if (!s) return;
    switch (e.type) {
      case 'exited':
        // Killed by the user, or its exit already known (restored ended): nothing to raise.
        if (s.killed || s.state === 'ended' || s.exitCode !== undefined) return;
        s.exitCode = e.code;
        this.finished(s, e.code === 0 ? 'done' : 'failed', e.at);
        return;
      case 'killedByUser':
        s.killed = true;
        s.state = 'ended';
        s.alert = null;
        s.needs = null;
        this.dropToast(s.id);
        return;
      case 'moved':
        s.project = e.project;
        if (!this.projects.includes(e.project)) this.projects.push(e.project);
        return;
      case 'removed':
        this.sessions.delete(s.id);
        this.dropToast(s.id);
        if (this.shown === s.id) this.shown = null;
        this.beside = this.beside.filter((b) => b !== s.id);
        return;
      case 'activity':
        if (!this.onScreen(s)) s.activity = true;
        if (s.state === 'starting') s.state = 'idle';
        return;
      case 'output':
        if (s.state === 'starting') s.state = 'idle';
        return;
      case 'signals': {
        // Only the title's spinner glyph changed, and nothing else the signals carry: if the
        // session's agent and state stay as they were too, the event is quiet. (On this path every
        // alert, toast, arrival and pulse comes with a change of state: needsYou, finished, and
        // the end of a turn on screen each set one.)
        const spinner = e.signals.title !== undefined && s.title !== undefined && spinnerOnly(s.title, e.signals.title) && !e.signals.bell && sameFacts(s.signals, e.signals);
        const was = { state: s.state, agent: s.agent };
        this.applySignals(s, e);
        this.quiet = spinner && was.state === s.state && was.agent === s.agent;
        return;
      }
      case 'inputSent':
        if (s.needs) {
          this.answered(s);
          if (s.state === 'needsYou') s.state = 'idle';
        }
        return;
      case 'shown': {
        if (s.project !== this.current) this.visit(s.project);
        this.shown = s.id;
        this.beside = e.beside === undefined ? [] : typeof e.beside === 'number' ? [e.beside] : [...e.beside];
        // Each session on screen is seen: the one shown, and in a split those beside it.
        for (const seen of [s, ...this.beside.map((b) => this.sessions.get(b))]) {
          if (!seen) continue;
          seen.activity = false;
          seen.alert = null;
          if (seen.needs) seen.needs.lit = false;
          this.dropToast(seen.id, ['done', 'failed']);
        }
        return;
      }
      case 'toastLater':
        this.dropToast(s.id);
        return;
      case 'reviewed':
        // Seen, as a show would see it; a question it waits on stays (Approve answers none).
        s.activity = false;
        s.alert = null;
        this.dropToast(s.id, ['done', 'failed']);
        return;
    }
  }

  /** A `signals` event: the latest facts kept, and the session's state by its agent's reading of them. */
  private applySignals(s: Session, e: StatusEvent & { type: 'signals' }): void {
    // Values are kept until they change; a bell belongs to its own event only.
    s.signals = { ...s.signals, ...e.signals, bell: e.signals.bell };
    if (e.signals.title !== undefined) s.title = e.signals.title;
    if (!s.agent && e.signals.title !== undefined) s.agent = this.agents.find((a) => a.detect({ program: s.program, title: s.title })) ?? null;
    if (s.killed || s.state === 'ended' || s.exitCode !== undefined || s.reason) return;
    const phase: Phase | 'unknown' = s.agent ? s.agent.classify(s.signals) : 'unknown';
    if (phase === 'unknown') {
      // Its program has written (a console sets its title): it is running, as its first
      // activity would say, but the model does not guess more than Idle.
      if (s.state === 'starting') s.state = 'idle';
      return;
    }
    const before = s.state;
    if (phase === 'waiting') this.needsYou(s, e.at);
    else if (phase === 'working') {
      this.answered(s);
      s.state = 'working';
    } else if (before === 'working' && !this.onScreen(s)) {
      // A turn ended while the session was not on screen: Done, unseen.
      this.finished(s, 'done', e.at);
    } else {
      if (before === 'working' && s.project === this.current && this.moves(s.project, e.at)) s.pulse = true;
      this.answered(s);
      s.state = 'idle';
    }
  }

  /** The view of every surface; clears the one-time arrivals (they belong to this publish only). */
  publish(nameOf: (project: ProjectKey) => string): StatusView {
    const sessions = new Map<SessionId, SessionView>();
    const total: Counts = { needsYou: 0, failed: 0, done: 0, working: 0 };
    const queue: StatusView['queue'] = { needsYou: [], failed: [], finished: [], working: [] };
    const per = new Map<ProjectKey, Counts & { lit: boolean }>(this.projects.map((p) => [p, { needsYou: 0, failed: 0, done: 0, working: 0, lit: false }]));
    for (const s of this.sessions.values()) {
      const word = s.lost && s.state === 'ended' ? LOST_WORD : WORDS[s.state];
      // The title in words: an accessible name reads no spinner glyph, and stays the same as it turns.
      const name = titleWords(s.title) ?? `S${String(s.id).padStart(2, '0')}`;
      sessions.set(s.id, {
        session: s.id, project: s.project, state: s.state, word, glyph: GLYPHS[s.state], label: `${name}: ${word}`,
        title: s.title, exitCode: s.exitCode, reason: s.reason, activity: s.activity, pulse: s.pulse,
      });
      s.pulse = false;
      const c = per.get(s.project)!;
      const item = (kind: QueueItem['kind'], at: number): QueueItem => ({ session: s.id, project: s.project, kind, at, title: s.title, exitCode: s.exitCode, reason: s.reason });
      if (s.needs) {
        c.needsYou++;
        c.lit ||= s.needs.lit;
        queue.needsYou.push(item('needsYou', s.needs.at));
      }
      if (s.alert?.kind === 'failed') {
        c.failed++;
        c.lit = true;
        queue.failed.push(item('failed', s.alert.at));
      }
      if (s.alert?.kind === 'done') {
        c.done++;
        c.lit = true;
        queue.finished.push(item('done', s.alert.at));
      }
      if (s.state === 'working') {
        c.working++;
        queue.working.push(item('working', 0));
      }
    }
    const newestFirst = (a: QueueItem, b: QueueItem): number => b.at - a.at;
    queue.needsYou.sort(newestFirst);
    queue.failed.sort(newestFirst);
    queue.finished.sort(newestFirst);

    const rows: ProjectRowView[] = this.projects.map((project) => {
      const c = per.get(project)!;
      for (const k of ['needsYou', 'failed', 'done', 'working'] as const) total[k] += c[k];
      const state: RowState = c.needsYou > 0 ? 'needsYou' : c.failed > 0 ? 'failed' : c.done > 0 ? 'done' : c.working > 0 ? 'working' : 'idle';
      const badge = state === 'needsYou' ? 'Needs you' : state === 'failed' ? 'Failed' : state === 'done' ? '✓ Done' : null;
      const name = nameOf(project);
      const line = countsLine(c);
      return {
        project, name, state, badge, counts: line || 'Idle', lit: c.lit, arrival: this.arrivals.get(project) ?? null,
        label: line ? `${name}: ${countsLine(c, ', ')}${c.lit ? ', new' : ''}` : `${name}: idle`,
      };
    });
    this.arrivals.clear();

    const live = this.toasts.filter((t) => this.sessions.has(t.session));
    live.sort((a, b) => PRIORITY[a.kind] - PRIORITY[b.kind] || b.at - a.at);
    const first = live[0];
    const s = first ? this.sessions.get(first.session)! : null;
    const toast: ToastView | null =
      first && s
        ? { item: { session: s.id, project: s.project, kind: first.kind, at: first.at, title: s.title, exitCode: s.exitCode, reason: s.reason }, more: live.length - 1, until: first.until }
        : null;

    const recent = new Map(this.projects.map((p) => [p, [...(this.recent.get(p) ?? [])]]));
    return { current: this.current, sessions, rows, pill: countsLine(total), bell: total.needsYou, queue, toast, recent };
  }
}

/**
 * `fn` at most once per `ms`, leading and trailing: the first call publishes at once, calls
 * within the window publish once when it ends. One `setTimeout`, armed only while calls keep
 * coming: once quiet for a window, no timer is pending.
 */
export function publishThrottled(fn: () => void, ms: number): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let dirty = false;
  const arm = (): void => {
    timer = setTimeout(() => {
      timer = undefined;
      if (!dirty) return;
      dirty = false;
      fn();
      arm();
    }, ms);
  };
  return () => {
    if (timer !== undefined) {
      dirty = true;
      return;
    }
    fn();
    arm();
  };
}
