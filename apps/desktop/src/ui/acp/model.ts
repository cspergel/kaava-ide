// The ACP tabs' model (Task X6), pure: no DOM, no timers, no signals. It takes the supervisor's
// `acp_*` messages (crates/kaava-ipc/src/acp.rs; fixtures/acp_msgs.json) and the user's acts, and
// sends only what an act of the user's asks for:
// - **A permission request is answered only by `answer`**, which the card's buttons alone call
//   (a click): one answer per request, never for one that is closed, answered or refused.
// - **Stop** is `acp_cancel`; **Close** asks first while a request is open (the supervisor then
//   answers it `cancelled`).
// - **A mode** that asks less (`asks_less`) gets the warning sheet first, then `confirmed: true`.
// - Events come from a sequence number: a batch's events before the next one expected are skipped,
//   so a watch again (after a reconnect) from the last one applies nothing twice.
// Agent text is kept as the agent wrote it; the view shows it as text (text.tsx).

export type AcpState = 'starting' | 'sign_in' | 'idle' | 'working' | 'needs_you' | 'done' | 'stopped' | 'failed' | 'ended';

export interface Mode {
  id: string;
  name: string;
  description?: string;
  asks_less?: boolean;
}

export interface AuthMethod {
  id: string;
  name: string;
  description?: string;
}

export interface Info {
  id: number;
  agent: string;
  label: string;
  cwd: string;
  profile?: string;
  state: AcpState | string;
  conv_id?: string;
  modes?: Mode[];
  current_mode?: string;
  auth_methods?: AuthMethod[];
  resume?: string;
  list?: boolean;
  row?: number;
  ended?: number;
  detail?: string;
}

export interface Ended {
  row: number;
  agent: string;
  label: string;
  cwd: string;
  profile?: string;
  conv_id?: string;
  started: number;
  ended?: number;
  resume?: string;
}

export interface Diff {
  path: string;
  old_text?: string;
  new_text: string;
}

export interface Tool {
  tool_call_id: string;
  kind?: string;
  title?: string;
  status?: string;
  command?: string;
  raw_input?: string;
  paths?: string[];
  outside?: boolean;
  diffs?: Diff[];
  output?: string;
}

export interface Option {
  option_id: string;
  name: string;
  kind: string;
}

export interface Perm {
  k: 'perm';
  request_id: string;
  tool: Tool;
  options: Option[];
  /** The option the user clicked, on its way. */
  answering?: string;
  /** The supervisor took the answer. */
  answered?: boolean;
  /** Why the answer was not sent (`stale`, …). */
  refused?: string;
  closed?: { outcome: string; option_id?: string };
}

export type Item =
  | { k: 'msg'; role: string; id?: string; text: string }
  | { k: 'tool'; tool: Tool }
  | Perm
  | { k: 'note'; text: string; tone?: 'error' | 'quiet' };

export interface PlanEntry {
  content: string;
  priority?: string;
  status?: string;
}

export interface Pending {
  prompt_id: string;
  text: string;
  state: 'sending' | 'held' | 'refused';
  reason?: string;
}

export interface Conv {
  /** The next sequence number expected. */
  next: number;
  /** Watched on this connection. */
  watched: boolean;
  /** Watched before the connection dropped: watched again from `next` at the next list. */
  rewatch: boolean;
  items: Item[];
  plan: PlanEntry[] | null;
  usage: { used: number; size: number; cost?: { amount: number; currency: string } } | null;
  pending: Pending[];
  /** The mode last asked for (a `confirm` refusal shows its sheet). */
  wantMode: string | null;
  /** The warning sheet's mode. */
  confirm: Mode | null;
  /** Close asked while a request is open: the question is up. */
  closeAsk: boolean;
  /** Choose conversation…'s list, once asked. */
  conversations: { list: Array<{ conv_id: string; title?: string; updated?: string }>; refused?: string } | null | 'asking';
  /** The last refused act, in words. */
  refusal: string | null;
}

export interface Refused {
  agent: string;
  reason: string;
  detail?: string;
}

/** The modes that ask less, by a word in their id or name (kaava-ipc `ASKS_LESS_WORDS`). */
export const ASKS_LESS_WORDS = ['auto', 'yolo', 'full', 'bypass', 'accept', 'trust', 'dangerous', 'skip', 'never', 'unrestricted', 'allow'];
export const saysAsksLess = (m: Mode): boolean => ASKS_LESS_WORDS.some((w) => m.id.toLowerCase().includes(w) || m.name.toLowerCase().includes(w));

/** The longest prompt, in bytes (kaava-ipc `MAX_ACP_PROMPT`). */
export const MAX_PROMPT = 256 * 1024;

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const str = (v: unknown): v is string => typeof v === 'string';
const optStr = (v: unknown): boolean => v === undefined || typeof v === 'string';
const isNum = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);
const isInfo = (v: unknown): v is Info => isObj(v) && isNum(v.id) && str(v.agent) && str(v.label) && str(v.cwd) && str(v.state) && (v.modes === undefined || (Array.isArray(v.modes) && v.modes.every(isMode))) && (v.auth_methods === undefined || (Array.isArray(v.auth_methods) && v.auth_methods.every((a) => isObj(a) && str(a.id) && str(a.name))));
const isMode = (v: unknown): v is Mode => isObj(v) && str(v.id) && str(v.name) && optStr(v.description);
const isEnded = (v: unknown): v is Ended => isObj(v) && isNum(v.row) && str(v.agent) && str(v.label) && str(v.cwd) && isNum(v.started);
const isTool = (v: unknown): v is Tool => isObj(v) && str(v.tool_call_id) && optStr(v.title) && optStr(v.command) && optStr(v.raw_input) && optStr(v.output) && (v.paths === undefined || (Array.isArray(v.paths) && v.paths.every(str))) && (v.diffs === undefined || (Array.isArray(v.diffs) && v.diffs.every((d) => isObj(d) && str(d.path) && str(d.new_text) && optStr(d.old_text))));
const isOption = (v: unknown): v is Option => isObj(v) && str(v.option_id) && str(v.name) && str(v.kind);

/** The order a request's options are shown in, by kind (a UI hint only: the name says the scope). */
const KIND_ORDER = ['allow_once', 'allow_always', 'reject_once', 'reject_always'];
export const ordered = (options: readonly Option[]): Option[] => [...options].sort((a, b) => rank(a.kind) - rank(b.kind));
const rank = (k: string): number => {
  const i = KIND_ORDER.indexOf(k);
  return i < 0 ? KIND_ORDER.length : i;
};

/** A session can take a prompt (not starting, signing in, or gone). */
export const canPrompt = (i: Info | undefined): boolean => !!i && !i.ended && ['idle', 'working', 'needs_you', 'done', 'stopped', 'failed'].includes(i.state);
/** A turn runs (Stop is offered). */
export const running = (i: Info | undefined): boolean => !!i && !i.ended && (i.state === 'working' || i.state === 'needs_you');

const RECEIPT_REASON: Record<string, string> = {
  unknown_session: 'the session is gone',
  not_ready: 'the agent is not ready',
  bad_prompt: 'empty, or too long',
  too_many_held: 'four prompts are held already',
  stopped: 'you stopped the turn',
  failed: 'the agent answered with an error',
};
export const reasonWords = (r: string | undefined): string => (r ? (RECEIPT_REASON[r] ?? r.replace(/_/g, ' ')) : 'refused');

export class Model {
  sessions = new Map<number, Info>();
  ended: Ended[] = [];
  convs = new Map<number, Conv>();
  /** Tabs the user closed (gone from the tab row). */
  closed = new Set<number>();
  /** The last start that started nothing. */
  refused: Refused | null = null;
  /** A start asked for, until its session (or refusal) comes. */
  starting: { agent: string; cwd: string } | null = null;
  /** A session this model saw start on the user's act: main shows it. */
  started: number | null = null;
  private prompts = 0;

  constructor(
    private readonly send: (m: Record<string, unknown>) => void,
    private readonly changed: () => void = () => {},
  ) {}

  conv(id: number): Conv {
    let c = this.convs.get(id);
    if (!c) {
      c = { next: 0, watched: false, rewatch: false, items: [], plan: null, usage: null, pending: [], wantMode: null, confirm: null, closeAsk: false, conversations: null, refusal: null };
      this.convs.set(id, c);
    }
    return c;
  }

  /** The connection dropped or came back: each watch is to be made again, from where it was. */
  reset(): void {
    for (const c of this.convs.values()) {
      if (c.watched) c.rewatch = true;
      c.watched = false;
      // An answer on its way that wasn't taken: the request is the user's to answer again (the
      // supervisor sends at most one per request, and refuses a closed one as stale).
      for (const it of c.items) if (it.k === 'perm' && it.answering !== undefined && !it.answered) it.answering = undefined;
      if (c.conversations === 'asking') c.conversations = null;
    }
    this.starting = null;
    this.changed();
  }

  /** Session `id`'s events, from the next one expected (once per connection). */
  watch(id: number): void {
    const c = this.conv(id);
    const info = this.sessions.get(id);
    if (c.watched || !info) return;
    c.watched = true;
    c.rewatch = false;
    this.send({ type: 'acp_watch', id, from_seq: c.next });
  }

  /** A message of the supervisor's; false: not one this model reads. */
  take(m: Record<string, unknown>): boolean {
    switch (m.type) {
      case 'acp_sessions': {
        if (!Array.isArray(m.list) || !m.list.every(isInfo)) return false;
        this.sessions = new Map((m.list as Info[]).map((i) => [i.id, i]));
        this.ended = Array.isArray(m.ended) ? (m.ended as unknown[]).filter(isEnded) : [];
        for (const [id, c] of this.convs) if (c.rewatch && this.sessions.has(id)) this.watch(id);
        break;
      }
      case 'acp_session': {
        if (!isInfo(m.info)) return false;
        const info = m.info;
        const fresh = !this.sessions.has(info.id);
        this.sessions.set(info.id, info);
        if (info.row !== undefined) this.ended = this.ended.filter((e) => e.row !== info.row);
        if (fresh && this.starting && this.starting.agent === info.agent) {
          this.starting = null;
          this.started = info.id;
        }
        break;
      }
      case 'acp_refused':
        if (!str(m.agent) || !str(m.reason)) return false;
        this.refused = { agent: m.agent, reason: m.reason, ...(str(m.detail) ? { detail: m.detail } : {}) };
        this.starting = null;
        break;
      case 'acp_events':
        if (!isNum(m.id) || !isNum(m.seq) || !Array.isArray(m.events)) return false;
        this.events(m.id, m.seq, m.events, isNum(m.truncated_before) ? m.truncated_before : undefined);
        break;
      case 'acp_receipt': {
        if (!isNum(m.id) || !str(m.prompt_id) || !str(m.state)) return false;
        const c = this.conv(m.id);
        const p = c.pending.find((x) => x.prompt_id === m.prompt_id);
        if (!p) break;
        if (m.state === 'sent') c.pending = c.pending.filter((x) => x !== p);
        else if (m.state === 'held') p.state = 'held';
        else {
          p.state = 'refused';
          p.reason = str(m.reason) ? m.reason : undefined;
        }
        break;
      }
      case 'acp_answered': {
        const p = isNum(m.id) && str(m.request_id) ? this.perm(m.id, m.request_id) : undefined;
        if (p) p.answered = true;
        break;
      }
      case 'acp_answer_refused': {
        const p = isNum(m.id) && str(m.request_id) ? this.perm(m.id, m.request_id) : undefined;
        if (p) {
          p.answering = undefined;
          p.refused = str(m.reason) ? m.reason : 'refused';
        }
        break;
      }
      case 'acp_act_refused': {
        if (!isNum(m.id) || !str(m.op) || !str(m.reason)) return false;
        const c = this.conv(m.id);
        if (m.op === 'acp_set_mode' && m.reason === 'confirm') {
          const mode = this.sessions.get(m.id)?.modes?.find((x) => x.id === c.wantMode);
          if (mode) c.confirm = mode;
        } else c.refusal = `${m.op.replace(/^acp_/, '').replace(/_/g, ' ')}: ${reasonWords(m.reason)}`;
        break;
      }
      case 'acp_conversations': {
        if (!str(m.agent) || !str(m.cwd) || !Array.isArray(m.list)) return false;
        const list = (m.list as unknown[]).filter((x): x is { conv_id: string; title?: string; updated?: string } => isObj(x) && str(x.conv_id) && optStr(x.title) && optStr(x.updated));
        for (const [id, i] of this.sessions) {
          const c = this.convs.get(id);
          if (c?.conversations === 'asking' && i.agent === m.agent && i.cwd === m.cwd) c.conversations = { list, ...(str(m.refused) ? { refused: m.refused } : {}) };
        }
        break;
      }
      default:
        return false;
    }
    this.changed();
    return true;
  }

  private perm(id: number, request_id: string): Perm | undefined {
    return this.convs.get(id)?.items.find((x): x is Perm => x.k === 'perm' && x.request_id === request_id);
  }

  /** The requests of session `id` still open. */
  open(id: number): Perm[] {
    return (this.convs.get(id)?.items ?? []).filter((x): x is Perm => x.k === 'perm' && !x.closed);
  }

  private events(id: number, seq: number, events: unknown[], truncated?: number): void {
    const c = this.conv(id);
    if (truncated !== undefined && truncated > c.next && c.next > 0) c.items.push({ k: 'note', text: 'Some earlier events are no longer kept.', tone: 'quiet' });
    const from = Math.max(0, c.next - seq);
    for (const ev of events.slice(from)) if (isObj(ev)) this.apply(id, c, ev);
    c.next = Math.max(c.next, seq + events.length);
  }

  private apply(id: number, c: Conv, e: Record<string, unknown>): void {
    switch (e.type) {
      case 'message': {
        if (!str(e.role) || !str(e.text)) return;
        const mid = str(e.message_id) ? e.message_id : undefined;
        const last = c.items[c.items.length - 1];
        if (last?.k === 'msg' && last.role === e.role && (mid === undefined || last.id === mid)) last.text += e.text;
        else {
          const same = mid === undefined ? undefined : c.items.find((x): x is Extract<Item, { k: 'msg' }> => x.k === 'msg' && x.role === e.role && x.id === mid);
          if (same) same.text += e.text;
          else c.items.push({ k: 'msg', role: e.role, ...(mid !== undefined ? { id: mid } : {}), text: e.text });
        }
        return;
      }
      case 'tool': {
        if (!isTool(e.tool)) return;
        const tool = e.tool;
        const at = c.items.findIndex((x) => x.k === 'tool' && x.tool.tool_call_id === tool.tool_call_id);
        if (at >= 0) c.items[at] = { k: 'tool', tool };
        else c.items.push({ k: 'tool', tool });
        return;
      }
      case 'plan':
        if (Array.isArray(e.entries)) c.plan = (e.entries as unknown[]).filter((x): x is PlanEntry => isObj(x) && str(x.content));
        return;
      case 'permission': {
        if (!str(e.request_id) || !isTool(e.tool) || !Array.isArray(e.options) || !e.options.every(isOption)) return;
        if (this.perm(id, e.request_id)) return;
        c.items.push({ k: 'perm', request_id: e.request_id, tool: e.tool, options: e.options as Option[] });
        return;
      }
      case 'permission_closed': {
        const p = str(e.request_id) ? this.perm(id, e.request_id) : undefined;
        if (p && str(e.outcome)) {
          p.closed = { outcome: e.outcome, ...(str(e.option_id) ? { option_id: e.option_id } : {}) };
          p.answering = undefined;
        }
        return;
      }
      case 'turn': {
        const info = this.sessions.get(id);
        if (info && str(e.state) && !info.ended) info.state = e.state;
        if (e.state === 'stopped') c.items.push({ k: 'note', text: 'Stopped.', tone: 'quiet' });
        else if (e.state === 'failed') c.items.push({ k: 'note', text: `The turn failed${str(e.stop_reason) ? ` (${e.stop_reason.replace(/_/g, ' ')})` : ''}.`, tone: 'error' });
        return;
      }
      case 'usage':
        if (isNum(e.used) && isNum(e.size)) c.usage = { used: e.used, size: e.size, ...(isObj(e.cost) && isNum(e.cost.amount) && str(e.cost.currency) ? { cost: { amount: e.cost.amount, currency: e.cost.currency } } : {}) };
        return;
      case 'mode': {
        const info = this.sessions.get(id);
        if (info && str(e.current)) info.current_mode = e.current;
        return;
      }
      case 'stderr':
        if (str(e.text)) c.items.push({ k: 'note', text: e.text, tone: 'error' });
        return;
      case 'ended':
        c.items.push({ k: 'note', text: str(e.detail) ? e.detail : 'The agent has ended.', tone: 'quiet' });
        return;
      default:
        return; // an event a newer supervisor sends
    }
  }

  // ---- The user's acts ----

  /** Start agent `agent` in `cwd` (a custom command: `command` and `label`). */
  start(agent: string, cwd: string, extra: { command?: { exe: string; args: string[] }; label?: string } = {}): void {
    this.refused = null;
    this.starting = { agent, cwd };
    this.send({ type: 'acp_start', agent, cwd, ...extra });
    this.changed();
  }

  /** The user's text: sent (or held by the supervisor while a turn runs), with its receipts. */
  submit(id: number, text: string): boolean {
    if (!text.trim() || new TextEncoder().encode(text).length > MAX_PROMPT || !canPrompt(this.sessions.get(id))) return false;
    const prompt_id = `p-${++this.prompts}`;
    this.conv(id).pending.push({ prompt_id, text, state: 'sending' });
    this.send({ type: 'acp_prompt', id, prompt_id, text });
    this.changed();
    return true;
  }

  dismiss(id: number, prompt_id: string): void {
    const c = this.conv(id);
    c.pending = c.pending.filter((p) => p.prompt_id !== prompt_id);
    this.changed();
  }

  /**
   * The user's click on option `option_id` of request `request_id`: the only `acp_answer` sent.
   * Once per request; nothing for a request closed, answered, refused, or not one of its options.
   */
  answer(id: number, request_id: string, option_id: string): boolean {
    const p = this.perm(id, request_id);
    if (!p || p.closed || p.answering !== undefined || p.answered || p.refused || !p.options.some((o) => o.option_id === option_id)) return false;
    p.answering = option_id;
    this.send({ type: 'acp_answer', id, request_id, option_id });
    this.changed();
    return true;
  }

  /** Stop: `session/cancel`; the supervisor answers each open request `cancelled`. */
  stop(id: number): void {
    if (!running(this.sessions.get(id))) return;
    this.send({ type: 'acp_cancel', id });
  }

  /** Close the tab: asked first while a request is open; `true` once it is closed. */
  close(id: number, sure = false): boolean {
    const info = this.sessions.get(id);
    const c = this.conv(id);
    if (!sure && info && !info.ended && (this.open(id).length > 0 || info.state === 'needs_you')) {
      c.closeAsk = true;
      this.changed();
      return false;
    }
    c.closeAsk = false;
    if (info && !info.ended) this.send({ type: 'acp_close', id });
    if (c.watched) this.send({ type: 'acp_unwatch', id });
    this.closed.add(id);
    this.changed();
    return true;
  }

  keepOpen(id: number): void {
    this.conv(id).closeAsk = false;
    this.changed();
  }

  /** The user picked mode `mode`: a mode that asks less gets its sheet first. */
  pickMode(id: number, mode: Mode): void {
    const info = this.sessions.get(id);
    if (!info || info.current_mode === mode.id) return;
    const c = this.conv(id);
    c.wantMode = mode.id;
    if (mode.asks_less) c.confirm = mode;
    else this.send({ type: 'acp_set_mode', id, mode_id: mode.id });
    this.changed();
  }

  /** The sheet's Use: the mode, confirmed. */
  confirmMode(id: number): void {
    const c = this.conv(id);
    if (!c.confirm) return;
    this.send({ type: 'acp_set_mode', id, mode_id: c.confirm.id, confirmed: true });
    c.confirm = null;
    this.changed();
  }

  cancelMode(id: number): void {
    const c = this.conv(id);
    c.confirm = null;
    c.wantMode = null;
    this.changed();
  }

  /** A sign-in method's click (agent-handled). */
  authenticate(id: number, method_id: string): void {
    this.send({ type: 'acp_authenticate', id, method_id });
  }

  /** Choose conversation…: the agent's conversations for this folder. */
  listConversations(id: number): void {
    const info = this.sessions.get(id);
    if (!info) return;
    this.conv(id).conversations = 'asking';
    this.send({ type: 'acp_list', agent: info.agent, cwd: info.cwd });
    this.changed();
  }

  closeConversations(id: number): void {
    this.conv(id).conversations = null;
    this.changed();
  }

  /** Resume ended row `row` by its id (never "the latest"). */
  resume(row: number): void {
    this.refused = null;
    const e = this.ended.find((x) => x.row === row) ?? [...this.sessions.values()].find((i) => i.row === row);
    if (e) this.starting = { agent: e.agent, cwd: e.cwd };
    for (const [id, i] of this.sessions) if (i.row === row && i.ended) this.closed.add(id);
    this.send({ type: 'acp_resume', row });
    this.changed();
  }

  /** The row of an ended session or kept row with conversation `conv_id` that can be resumed. */
  rowOf(agent: string, conv_id: string): number | undefined {
    const e = this.ended.find((x) => x.agent === agent && x.conv_id === conv_id && x.resume);
    if (e) return e.row;
    return [...this.sessions.values()].find((i) => i.agent === agent && i.conv_id === conv_id && i.ended && i.resume && i.row !== undefined)?.row;
  }
}
