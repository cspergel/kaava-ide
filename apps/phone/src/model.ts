// The phone's workspace, pure (no DOM, no timers, no signals): the bridge's messages in, what the
// phone shows out (the phone companion plan, §2.5). The states and words are the desktop's own
// status model's (state/status.ts), fed the same events main.ts feeds it for the same messages, so
// a session is "Needs you" on the phone exactly when it is on the PC (PH8; the parity test is
// apps/desktop/src/phoneParity.main.test.ts). Chips are the desktop's: its saved layout's numbers
// (`load_state { client: "desktop" }`), then the lowest free one, as main.ts gives them.
//
// What differs from the PC, on purpose:
// - Nothing is ever "on screen" here: the phone doesn't know which tab the PC shows, so it reads the
//   model as the PC's would with its window not focused (a turn ending is Done until seen).
// - The channel closing is not the supervisor going: the last workspace stays, greyed, "as of"
//   its last message, with the bridge's last word ("PC asleep") or none ("PC unreachable"). It is
//   never turned into Failed, as the desktop does when its own supervisor goes.
import type { InMsg, PcState, TransportKind } from './bridge';
import type { ReceiptState, ReceiptReason } from './shared';
import { refusedWords, versionWords } from './bridge';
import type { StartBinder, StartOptions, StartProfile } from './starts';
import {
  StatusModel, Projects, applyCollision, bannerFor, bannerWords, chipFor, checkUsage, clock as desktopClock, folderKey, isReviewed, NO_COLLISIONS, parseLayout,
  planRestore, queueItems, segment, sessionSignals, titleWords,
  type SavedTabs, type BannerWords, type Collisions, type Glyph, type ProjectKey, type ReviewMark, type SessionInfo, type SessionState, type StatusView, type UsageState,
} from './shared';

export type SessionId = number;

/** The channel, as the phone shows it. */
export type Link =
  /** No channel yet (pairing and the channel are Task 6's). */
  | { kind: 'unpaired' }
  | { kind: 'connecting' }
  | { kind: 'live' }
  /** The bridge said the PC is going to sleep (`pc { asleep, at }`), then the channel closed. */
  | { kind: 'asleep'; at: number }
  /** The channel closed with no last word: off, asleep or offline. `at`: when it closed. */
  | { kind: 'unreachable'; at: number }
  /** The bridge speaks another major version: one thing to do, and nothing more. */
  | { kind: 'version'; words: string };

/** What the phone knows of a session beyond the status model's view. */
interface Facts {
  id: SessionId;
  project: ProjectKey;
  key?: string;
  chip: number;
  program: string;
  /** The supervisor's title ("S01 · Claude Code"), until signals bring the terminal's. */
  title: string;
  alive: boolean;
  held: boolean;
  /** Its folder, as the supervisor names it (a Build Map plan is asked for by it). */
  cwd?: string;
  /** Started or resumed from a phone: the device's name (start from phone). */
  fromPhone?: string;
}

/** The latest receipt of a message this phone sent (`compose` ids `phone-…`). */
export interface PhoneReceipt {
  id: string;
  state: ReceiptState;
  reason?: ReceiptReason;
}

/** One project's Build Map plan as the bridge summed it up (checked whole by its view's chunk). */
export interface PlanLine {
  project: ProjectKey;
  name: string;
  /** Unchecked here: the Build Map view's chunk reads it whole (state/buildmap.ts `checkPlan`) or not at all. */
  plan?: Record<string, unknown>;
  /** The plan file can't be read now (its line, if any): the last good plan is still shown. */
  error?: { line?: number };
  seenAt?: number;
}

/** One session as the phone lists it. */
export interface PhoneSession {
  id: SessionId;
  project: ProjectKey;
  projectName: string;
  chip: number;
  /** "S02": the PC's chip, as the PC's notifications name it. */
  tab: string;
  /** The title in words ("Fix the lint errors"), or null. */
  title: string | null;
  program: string;
  state: SessionState;
  /** The PC's word for it ("Needs you", "Done", "Ended when Kaava closed"). */
  word: string;
  glyph: Glyph;
  /** The PC's accessible name for it ("Fix the lint errors: Needs you"). */
  label: string;
  /** When its Needs you, Done or Failed began (a clock time is shown, never a ticking duration). */
  at?: number;
  alive: boolean;
  held: boolean;
  /** Its Approve stands and nothing came since (`review_mark`). */
  reviewed: boolean;
  /** It is in a collision with a banner (L1, L2, CR8). */
  colliding: boolean;
  /**
   * The bridge's state revision this view was built from (`rev`), if one came: an action on it
   * carries `based_on { kind: state, rev }` (Task 9), so the PC refuses one on a stale view.
   */
  rev?: number;
  /** Start from phone: the PC offers its Resume (`claude --resume <conversation>`, in `folder`). */
  resume?: { conversation: string; folder: string };
  /** Its own Remote Control link (Open in Claude), of the strict shape. */
  remote?: string;
  /**
   * While it needs you and its agent waits (the Spy's lead tool, `waiting`; phone approvals): what
   * for, the tool, and its command's first line (agent text: shown inside the app only, with any
   * hidden character made visible; never in a push).
   */
  waiting?: { kind: 'permission' | 'question' | 'dialog'; tool: string; command?: string };
  /** Started or resumed from a phone: the device's name. */
  fromPhone?: string;
  /** Its folder (the Build Map's plan is watched by it). */
  cwd?: string;
  /** The latest message this phone sent it, and where it stands (Task 9). */
  message?: PhoneReceipt;
}

export interface ProjectLine {
  key: ProjectKey;
  name: string;
  /** "2 need you · 1 done", or "Idle": the PC's sidebar words. */
  counts: string;
  badge: string | null;
  label: string;
  /** Start from phone: the PC's project (binder) whose primary folder this is, when starts are on. */
  binder?: StartBinder;
}

export interface CollisionLine {
  /** "App: S02 and S03, 3 files". */
  text: string;
  sessions: SessionId[];
}

export interface WorkspaceView {
  link: Link;
  pcName: string;
  transport: TransportKind | null;
  /** When the last message came: "as of" this while the PC can't be reached. */
  lastAt: number | null;
  /** Needs you, Failed, Done, Working, then the rest; each in project order, then chip order. */
  groups: { needsYou: PhoneSession[]; failed: PhoneSession[]; done: PhoneSession[]; working: PhoneSession[]; rest: PhoneSession[] };
  sessions: ReadonlyMap<SessionId, PhoneSession>;
  projects: ProjectLine[];
  /** Across projects, the PC's pill: "1 needs you · 2 done · 3 working". */
  pill: string;
  collisions: CollisionLine[];
  /** The forecaster's words with their own labels ("from Claude Code", "est."); null until a `usage`. */
  quota: { text: string; label: string; attention: boolean; source: 'claude_code' | 'estimate' } | null;
  features: readonly string[];
  /**
   * Start from phone, while the PC says it is on (null: off, or not said): the profiles to offer,
   * and the PC's projects that have no tab here (the others are on their project rows).
   */
  starts: { profiles: StartProfile[]; extra: StartBinder[] } | null;
  /** The Build Map's plans of the projects shown, in project order (none without the feature). */
  plans: PlanLine[];
}

export const tabName = (chip: number): string => `S${String(chip).padStart(2, '0')}`;

export class PhoneModel {
  private status = new StatusModel();
  private projectsModel = new Projects();
  /** In the order first listed (the desktop's tab order for a fresh list). */
  private facts = new Map<SessionId, Facts>();
  private keptChips: Record<string, number> = {};
  /** The desktop's saved tabs, for the next `sessions` (its order, as main.ts restores them). */
  private saved: SavedTabs | null = null;
  private marks = new Map<SessionId, ReviewMark>();
  private collisionBook: Collisions = NO_COLLISIONS;
  private usage: UsageState | null = null;
  private lastWord: { state: PcState; at: number } | null = null;
  /** Each session's state revision, as the bridge last sent it (`rev`): what Task 9's `based_on` names. */
  private revs = new Map<SessionId, number>();
  link: Link = { kind: 'unpaired' };
  pcName = '';
  transport: TransportKind | null = null;
  features: readonly string[] = [];
  lastAt: number | null = null;
  /** The review the phone has open, as the supervisor sent it (checked by the review view's chunk). */
  review: { session: SessionId; raw: Record<string, unknown> } | null = null;
  reviewOpen: SessionId | null = null;
  /** Start from phone: the PC's last options (null: none yet) and how many came on this channel. */
  starts: StartOptions | null = null;
  optionsRev = 0;
  /** Each session's Remote Control link (`remote_link`, already of the strict shape). */
  private remote = new Map<SessionId, string>();
  /** Each session's lead tool call now, while its agent waits (the Spy's `spy`). */
  private waits = new Map<SessionId, { name: string; target?: string; waiting: string }>();
  /** The messages this phone sent, by session: the latest one's latest receipt. */
  private receipts = new Map<SessionId, PhoneReceipt>();
  /** The Build Map's plans, by project. */
  private plans = new Map<ProjectKey, { plan?: Record<string, unknown>; error?: { line?: number }; seenAt?: number }>();
  /** The Peek the phone has open, and its latest frame. */
  peekOpen: SessionId | null = null;
  peekFrame: { session: SessionId; screen: unknown } | null = null;

  constructor(private readonly clock: (at: number) => string = desktopClock) {}

  /** One message from the bridge, at `now`. */
  take(m: InMsg, now: number): void {
    this.lastAt = now;
    switch (m.type) {
      case 'welcome_phone': {
        const words = versionWords(m.v);
        if (words) {
          this.link = { kind: 'version', words };
          return;
        }
        this.link = { kind: 'live' };
        this.lastWord = null;
        // A new channel counts its revisions from none again: no action is offered on a session
        // until its fresh `rev` came (CP7: actions come back only with fresh state).
        this.revs.clear();
        // A new channel: the bridge counts its options from none again.
        this.starts = null;
        this.optionsRev = 0;
        this.pcName = m.pc_name;
        this.transport = m.transport;
        this.features = m.features;
        return;
      }
      case 'pc':
        this.lastWord = { state: m.state, at: m.at };
        return;
      case 'phone_refused':
        this.link = { kind: 'version', words: refusedWords(m.reason) };
        return;
      case 'rev':
        this.revs.set(m.session_id, m.rev);
        return;
      case 'pong':
      case 'act_refused': // the actions' sheets say it (phone.ts)
      case 'start_refused':
        return;
      // Start from phone: the options, counted as the bridge counts them; a link; a tab it started.
      case 'start_options':
        this.starts = m;
        this.optionsRev += 1;
        return;
      case 'remote_link':
        this.remote.set(m.session_id, m.url);
        return;
      case 'phone_started':
        this.add(m.session, now);
        return;
      case 'state': {
        const layout = parseLayout(m.layout);
        this.keptChips = layout?.chips ?? {};
        this.saved = { mode: m.restore_mode, tabs: m.tabs };
        return;
      }
      case 'sessions': {
        // The desktop's own plan (restore.ts): the saved tabs first, in their order, then the rest;
        // a restored session no saved tab names is not shown (the PC removes it).
        const plan = planRestore({ first: false, tabIds: [...this.facts.keys()], sessions: m.sessions, pending: [], saved: this.saved });
        this.saved = null;
        const listed = new Set(m.sessions.map((s) => s.session_id));
        for (const id of [...this.facts.keys()]) {
          if (listed.has(id)) continue;
          this.facts.delete(id);
          this.marks.delete(id);
          this.remote.delete(id);
          this.waits.delete(id);
          this.revs.delete(id);
          this.receipts.delete(id);
          this.status.apply({ type: 'removed', at: now, session: id });
        }
        for (const s of m.sessions) if (this.facts.has(s.session_id)) this.add(s, now);
        for (const s of plan.create) this.add(s, now);
        return;
      }
      case 'spawned':
        this.add(m.session, now);
        return;
      case 'exited': {
        const f = this.facts.get(m.session_id);
        if (!f) return;
        f.alive = false;
        // Kaava ended it (a Kill or a close on the PC, its supervisor's stop): Ended, as the PC shows
        // a kill of its own, never Failed whatever the code.
        if (m.killed === true) this.status.apply({ type: 'killedByUser', at: now, session: m.session_id });
        this.status.apply({ type: 'exited', at: now, session: m.session_id, code: m.exit_code });
        return;
      }
      case 'activity':
        if (this.facts.has(m.session_id)) this.status.apply({ type: 'activity', at: now, session: m.session_id });
        return;
      case 'signals':
        if (this.facts.has(m.session_id)) this.status.apply({ type: 'signals', at: now, session: m.session_id, signals: sessionSignals(m) });
        return;
      case 'review_mark':
        this.marks.set(m.session_id, { reviewed_at: m.reviewed_at, unreviewed_since: m.unreviewed_since });
        return;
      case 'reviewed':
        this.marks.set(m.session_id, { reviewed_at: m.at });
        this.status.apply({ type: 'reviewed', at: m.at, session: m.session_id });
        return;
      case 'review':
        if (this.reviewOpen === m.session_id) this.review = { session: m.session_id, raw: m.review };
        return;
      case 'collision':
      case 'collision_cleared':
        this.collisionBook = applyCollision(this.collisionBook, m);
        return;
      case 'usage':
        if (checkUsage(m.usage)) this.usage = m.usage;
        return;
      // The Spy: only what the lead waits on (the waiting card); the rest is the PC's rail's.
      case 'spy':
        this.spyLead(m.session_id, m.spy.lead.tool);
        return;
      case 'spies':
        for (const s of m.spies) this.spyLead(s.session_id, s.spy.lead.tool);
        return;
      case 'peek':
        if (this.peekOpen === m.session_id) this.peekFrame = { session: m.session_id, screen: m.screen };
        return;
      // A message this phone sent: its latest receipt (another client's are not the phone's to say).
      case 'receipt':
        if (m.id.startsWith('phone-') && this.facts.has(m.session_id)) {
          const known = this.receipts.get(m.session_id);
          // A later message's receipts replace an earlier one's; an earlier one's late receipts don't.
          if (!known || known.id === m.id || m.state === 'held' || m.state === 'sent' || m.state === 'skipped') {
            this.receipts.set(m.session_id, { id: m.id, state: m.state, ...(m.reason ? { reason: m.reason } : {}) });
          }
        }
        return;
      // The Build Map's summary (the bridge leaves the plan, its error's line and when it was seen).
      case 'plan': {
        if (m.type !== 'plan') return;
        const key = folderKey(m.path);
        this.plans.set(key, { ...(m.plan ? { plan: m.plan } : {}), ...(m.error ? { error: m.error.line === undefined ? {} : { line: m.error.line } } : {}), ...(m.seen_at !== undefined ? { seenAt: m.seen_at } : {}) });
        return;
      }
      default:
        return;
    }
  }

  private spyLead(id: SessionId, tool: { name: string; target?: string; waiting?: string } | undefined): void {
    if (tool && typeof tool.waiting === 'string') this.waits.set(id, { name: tool.name, ...(tool.target !== undefined ? { target: tool.target } : {}), waiting: tool.waiting });
    else this.waits.delete(id);
  }

  /** The channel ended at `now`: the last workspace stays, greyed, with the bridge's last word or none. */
  closed(now: number): void {
    if (this.link.kind === 'version') return;
    this.link = this.lastWord?.state === 'asleep' ? { kind: 'asleep', at: this.lastWord.at } : { kind: 'unreachable', at: now };
    this.peekOpen = null;
    this.peekFrame = null;
    this.reviewOpen = null;
    this.review = null;
  }

  /** A new channel is starting: what was shown stays until the fresh state comes. */
  connecting(): void {
    if (this.link.kind !== 'live') this.link = { kind: 'connecting' };
  }

  private add(s: SessionInfo, now: number): void {
    const known = this.facts.get(s.session_id);
    if (known) {
      // As main.ts: a known tab's state comes from its `exited`, never from a later list.
      known.held = s.held === true;
      return;
    }
    const project = this.projectsModel.add(s.cwd);
    const taken = [...this.facts.values()].filter((f) => f.project === project).map((f) => f.chip);
    const chip = chipFor(taken, s.key === undefined ? undefined : this.keptChips[s.key]);
    this.facts.set(s.session_id, {
      id: s.session_id, project, key: s.key, chip, program: s.program, title: s.title, alive: s.alive, held: s.held === true,
      ...(s.cwd ? { cwd: s.cwd } : {}),
      ...(s.started_from ? { fromPhone: s.started_from.device } : {}),
    });
    this.status.apply({
      type: 'spawned', at: now, session: s.session_id, project, program: s.program, title: s.title,
      ...(s.alive ? {} : { ended: { code: s.exit_code, ...(s.restored?.lost ? { lost: true } : {}) } }),
    });
  }

  /**
   * What an Approve of the open review would be based on (Task 9): `based_on { kind: review, rev }`
   * with the review's `window.to_at`, the one the phone showed. Null with no review open, or one
   * whose window can't be read.
   */
  reviewBasis(): { session: SessionId; kind: 'review'; rev: number } | null {
    const w = this.review?.raw.window as Record<string, unknown> | undefined;
    const to = w?.to_at;
    return this.review && Number.isSafeInteger(to) && (to as number) >= 0 ? { session: this.review.session, kind: 'review', rev: to as number } : null;
  }

  /**
   * The folder to watch each project's Build Map plan by: the first listed session's there (the
   * bridge and the supervisor take a plan only for a folder a session works in).
   */
  planFolders(): Map<ProjectKey, string> {
    const out = new Map<ProjectKey, string>();
    for (const f of this.facts.values()) if (f.cwd && !out.has(f.project)) out.set(f.project, f.cwd);
    return out;
  }

  /** A new channel: its plans come again with its watches. */
  forgetPlans(): void {
    this.plans.clear();
  }

  /** The chip of a session, if the phone knows it. */
  chipOf(id: SessionId): number | undefined {
    return this.facts.get(id)?.chip;
  }

  /** Session `me`'s collision banner in the radar's own words (read-only here), or null. */
  bannerOf(me: SessionId): BannerWords | null {
    const b = bannerFor(this.collisionBook, me);
    if (!b) return null;
    return bannerWords(b, { name: (id) => this.nameOf(id), time: this.clock });
  }

  private nameOf(id: SessionId): string {
    const chip = this.chipOf(id);
    return chip === undefined ? 'another session' : tabName(chip);
  }

  view(): WorkspaceView {
    const keys = new Set([...this.facts.values()].map((f) => f.project));
    const infos = this.projectsModel.list(keys);
    const nameOf = (key: ProjectKey): string => infos.find((p) => p.key === key)?.name ?? this.projectsModel.get(key)?.name ?? key;
    const sv: StatusView = this.status.publish(nameOf);
    const at = new Map<SessionId, number>();
    for (const q of [...sv.queue.needsYou, ...sv.queue.failed, ...sv.queue.finished]) if (!at.has(q.session)) at.set(q.session, q.at);
    const banner = new Set<SessionId>();
    for (const c of this.collisionBook.values()) if (c.level !== 'merge_overlap' && c.level !== 'within_lead') for (const s of c.sessions) banner.add(s);

    // Start from phone, while on: each session's Resume, each project's binder.
    const opts = this.starts?.on ? this.starts : null;
    const resumable = new Map((opts?.resumable ?? []).map((r) => [r.session_id, r]));
    const binderOf = (key: ProjectKey): StartBinder | undefined => opts?.binders.find((b) => folderKey(b.folder) === key);
    const order = infos.map((p) => p.key);
    const sessions = new Map<SessionId, PhoneSession>();
    const list: PhoneSession[] = [];
    for (const f of this.facts.values()) {
      const v = sv.sessions.get(f.id);
      if (!v) continue;
      const s: PhoneSession = {
        // The supervisor's own title ("S06 · Claude Code") numbers it its own way, not by chip: not
        // shown as a title (the label, the PC's accessible name, keeps it as the PC does).
        id: f.id, project: f.project, projectName: nameOf(f.project), chip: f.chip, tab: tabName(f.chip), title: v.title === f.title ? null : titleWords(v.title),
        program: f.program, state: v.state, word: v.word, glyph: v.glyph, label: v.label, alive: f.alive, held: f.held,
        reviewed: isReviewed(this.marks.get(f.id)), colliding: banner.has(f.id),
        ...(at.has(f.id) ? { at: at.get(f.id)! } : {}),
        ...(this.revs.has(f.id) ? { rev: this.revs.get(f.id)! } : {}),
        ...(resumable.has(f.id) && !f.alive ? { resume: { conversation: resumable.get(f.id)!.conversation_id, folder: resumable.get(f.id)!.folder } } : {}),
        ...(this.remote.has(f.id) ? { remote: this.remote.get(f.id)! } : {}),
        ...(v.state === 'needsYou' && this.waits.has(f.id) ? { waiting: waitingOf(this.waits.get(f.id)!) } : {}),
        ...(f.fromPhone !== undefined ? { fromPhone: f.fromPhone } : {}),
        ...(f.cwd !== undefined ? { cwd: f.cwd } : {}),
        ...(this.receipts.has(f.id) ? { message: this.receipts.get(f.id)! } : {}),
      };
      sessions.set(f.id, s);
      list.push(s);
    }
    list.sort((a, b) => order.indexOf(a.project) - order.indexOf(b.project) || a.chip - b.chip);
    const groups: WorkspaceView['groups'] = { needsYou: [], failed: [], done: [], working: [], rest: [] };
    for (const s of list) {
      if (s.state === 'needsYou') groups.needsYou.push(s);
      else if (s.state === 'failed') groups.failed.push(s);
      else if (s.state === 'done') groups.done.push(s);
      else if (s.state === 'working') groups.working.push(s);
      else groups.rest.push(s);
    }

    const collisions: CollisionLine[] = queueItems(this.collisionBook).map((q) => {
      const first = sessions.get(q.sessions[0]);
      const who = q.sessions.map((id) => this.nameOf(id)).join(' and ');
      return { text: `${first ? `${first.projectName}: ` : ''}${who}, ${q.files} ${q.files === 1 ? 'file' : 'files'}`, sessions: [...q.sessions] };
    });

    return {
      link: this.link,
      pcName: this.pcName,
      transport: this.transport,
      lastAt: this.lastAt,
      groups,
      sessions,
      projects: sv.rows.filter((r) => keys.has(r.project)).map((r) => {
        const binder = binderOf(r.project);
        return { key: r.project, name: r.name, counts: r.counts, badge: r.badge, label: r.label, ...(binder ? { binder } : {}) };
      }),
      pill: sv.pill,
      collisions,
      quota: this.usage ? segment(this.usage) : null,
      features: this.features,
      starts: opts ? { profiles: opts.profiles, extra: opts.binders.filter((b) => !keys.has(folderKey(b.folder))) } : null,
      // A project with no plan file is left out (most have none).
      plans: this.features.includes('plan') ? order.filter((k) => this.plans.get(k)?.plan || this.plans.get(k)?.error).map((k) => ({ project: k, name: nameOf(k), ...this.plans.get(k)! })) : [],
    };
  }
}

/** The words for the channel's state ("PC asleep since 14:02"), or null while live. */
export function linkWords(link: Link, clock: (at: number) => string = desktopClock): string | null {
  switch (link.kind) {
    case 'live':
      return null;
    case 'unpaired':
      return 'Not connected: pair this phone from Kaava on the PC (Customize, Phone).';
    case 'connecting':
      return 'Connecting to the PC…';
    case 'asleep':
      return `PC asleep since ${clock(link.at)}`;
    case 'unreachable':
      return `PC unreachable since ${clock(link.at)}`;
    case 'version':
      return link.words;
  }
}

/**
 * Agent text made safe to show as it is (AX9's rule): control, zero-width and bidi characters as
 * visible `\u{…}` escapes, so what is shown is what the agent would run.
 */
export function visibleText(t: string): string {
  return t.replace(/[\u0000-\u001f\u007f-\u009f\u00ad\u061c\u180e\u200b-\u200f\u2028-\u202e\u2060-\u2069\ufeff]/g, (c) => `\\u{${c.codePointAt(0)!.toString(16)}}`);
}

/** A waiting lead tool as the card shows it: the kind (the push's rule), the tool, its command. */
function waitingOf(w: { name: string; target?: string; waiting: string }): NonNullable<PhoneSession['waiting']> {
  const kind = w.waiting.trim() === 'permission prompt' ? 'permission' : w.waiting.trim() === 'input needed' ? 'question' : 'dialog';
  return { kind, tool: visibleText(w.name), ...(w.target ? { command: visibleText(w.target) } : {}) };
}
