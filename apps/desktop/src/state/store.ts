// The chrome's one store: signals the chrome (src/ui) reads, and the `Actions` it calls.
//
// Two writers' rules:
// - main.ts (the terminal glue) writes the session facts, at the points where it already changes
//   the DOM, and implements `Actions`. Nothing else writes them.
// - The chrome only reads, and calls actions. It holds no session state of its own.
//
// The status model's view is published at most 4 times a second (publishThrottled, leading and
// trailing; one timer, armed only while something changes), and not at all for an event that only
// turned a title's spinner glyph (`titleOf`). Output frames never touch the store.
import { computed, signal, type ReadonlySignal, type Signal } from '@preact/signals';
import type { BriefInfo, Conversation, OsShortcut, Program, RestoreMode, ShellCommand } from '../protocol';
import type { ToolNow } from '../spy';
import type { RepoState } from '../repo';
import type { ReviewMark } from '../review';
import { NO_COLLISIONS, type Collisions } from './collisions';
import type { PeekUi } from '../peek';
import { storedChoice, type Theme } from '../design/theme';
import type { TerminalFont } from '../terminalFont';
import type { TerminalColors, WtSchemes } from '../terminalColors';
import type { Arrangement, PaneIndex } from '../split';
import { Projects, type ProjectInfo, type ProjectKey } from './projects';
import { StatusModel, publishThrottled, type SessionId, type StatusEvent, type StatusView } from './status';
import { createComposer, type Composer } from './compose';
// The quota forecaster (FEATURE_USAGE; state/usage.ts).
import { createUsageSignals, type UsageSignals } from './usage-signals';
import type { UsageClientMsg } from '../usage';
// The Build Map (the controller plan, M1.6): its own block.
import { createPlans, type Plans } from './plans';
import { createCos, type Cos } from './cos';

export type Layout = 'agents' | 'focus';
export const LAYOUTS: readonly Layout[] = ['focus', 'agents'];
export const LAYOUT_KEY = 'kaava.layout';
/** How often the status view may be published, at most: 4 times a second. */
export const PUBLISH_MS = 250;

/** What the chrome knows of a session (one per tab, in tab order). */
/** How long a Watch-only pane says it refuses input, after a press or a paste on it (DESIGN §7b). */
export const WATCH_NOTICE_MS = 2500;

/** One pane of the split, as the pane headers show it. */
export interface SplitPaneView {
  session: SessionId;
  /** Watch only. */
  locked: boolean;
}

/** The split (main.ts's, split.ts), as the chrome shows it. */
export interface SplitView {
  arrangement: Arrangement;
  /** Two to four panes, in pane order. */
  panes: readonly SplitPaneView[];
  /** The pane with the keyboard; null while every pane is Watch only. */
  typing: PaneIndex | null;
  /** The Watch-only pane saying it refuses input (for 2.5 s), if any. */
  notice: PaneIndex | null;
}

export interface SessionFacts {
  id: SessionId;
  /** The supervisor's "S01 · Claude". */
  title: string;
  program: string;
  folder: string | null;
  project: ProjectKey;
  alive: boolean;
  exitCode: number | null;
  /** Its supervisor is gone: shown ended until closed. */
  orphan: boolean;
  /** Its screen is saved (off: "Don't save this tab's screen"). */
  saveScreen: boolean;
  /** A restored session's saved screen: when it was saved (ms since the epoch). */
  savedAt?: number;
  /** A Claude tab's link to its conversation (Phase 1, Task 10). */
  link?: 'pending' | 'linked' | 'not_linked';
  /** A Resume reused this tab: the old session's last screen and brief are under its Brief (D9 as changed 2026-11-27). */
  before?: boolean;
  /** Its terminal's number in its project (state/chips.ts): on its tab, its pane and in the rail. */
  chip: number;
  /** An isolated session's branch (its own worktree, Claude Code's: `worktree-kaava-s02-…`). */
  worktree?: string;
  /** Its stable key (the supervisor's, the same across its runs, unlike `id`). */
  key?: string;
}

/**
 * An agent working under a terminal's session: a Claude session's subagent or teammate, as the
 * Spy tells them (the Spy plan, Task 5: read-only, from Claude Code's own files). The rail lists
 * them under their terminal's chip; until a `spy` comes, there are none.
 */
export interface ChildAgent {
  id: string;
  name: string;
  role: 'subagent' | 'teammate';
  /** What it is doing, in words ("Working", "Done"), if known. */
  word?: string;
  /** Its state (the Spy's: working, done, failed, lost, unknown). */
  state?: 'working' | 'done' | 'failed' | 'lost' | 'unknown';
  /** Its last tool call in words ("Editing `src/a.ts`"). */
  detail?: string;
  /** Its tool calls so far. */
  tools?: number;
  /** When it started (ms since the epoch): shown as a clock time, never a ticking duration. */
  since?: number;
  /** 1 for the session's own, 2 for theirs. */
  depth?: number;
  agentType?: string;
  model?: string;
  branch?: string;
  finishedAt?: number;
}

/** A terminal's own agent as the Spy tells it: its tool call now, and its subagents counted. */
export interface SpyLead {
  tool?: ToolNow;
  tools: number;
  /** Subagents done, of all it launched (the folded ones included). */
  done: number;
  total: number;
  folded: { done: number; failed: number; lost: number };
  plan?: { done: number; total: number };
  /** Claude's permission mode, as its transcript last named it (the controller plan, M2.9): shown, never switched. */
  mode?: string;
}

/** What the chrome may ask for; main.ts carries each out. */
export interface Actions {
  /** Shows the session's tab (and makes its project current). */
  activate(session: SessionId): void;
  /**
   * A new session in the current project; `isolated` (Claude only): "New isolated session", in its
   * own worktree (`claude --worktree <name>`). `folder`: one of the project's folders (the binders
   * plan, PB11: New Claude tab in ▸, New terminal in ▸); none: its primary one.
   */
  /** `profile`: a launch profile's id, or `default` (Your environment); absent: the project's default. */
  /** `program`: a supervisor program, or another agent's id (`spawn_agent`). */
  /** `command` (FEATURE_SHELL_COMMAND): a shell profile's program and arguments, for a `shell` tab; never sent to a supervisor without the feature. */
  spawn(program: string, isolated?: boolean, folder?: string, profile?: string, command?: ShellCommand): void;
  /** Kills a live session (the user's own act: it raises no alert). */
  kill(session: SessionId): void;
  /** Closes a tab (killing its session first if it is live). */
  close(session: SessionId): void;
  /** Makes a project current: its last shown tab is shown. */
  openProject(project: ProjectKey): void;
  /** Opens a folder as a project (from the path box), even with no session in it yet. */
  openFolder(folder: string): void;
  /** The path box's Browse…: Windows' folder picker (lib.rs `pick_folder`); the folder, or null for a cancel. */
  pickFolder(): Promise<string | null>;
  /** Gives the keyboard back to the shown terminal. */
  focusTerminal(): void;
  /** The stage's columns changed (the Chief of Staff dock opened, collapsed or went): each terminal on screen is fitted once. */
  refit?(): void;
  setLayout(layout: Layout): void;
  /** Dark, light or auto (stored under `kaava.theme`, on `<html data-theme>`). */
  setTheme(theme: Theme): void;
  /** The sidebar's ambient light on or off (`kaava.ambient`, `<html data-ambient>`). */
  setAmbient(on: boolean): void;
  /** What a relaunch brings back (the supervisor's `restore_mode` setting). */
  setRestoreMode(mode: RestoreMode): void;
  /** A session's screen saved, or never (its saved screen deleted at once). */
  setSaveScreen(session: SessionId, on: boolean): void;
  /** Deletes a session's saved screen, or (none) every saved screen, after asking. */
  clearSaved(session?: SessionId): void;
  /** Opens an ended Claude tab's recovery brief (Phase 1, Task 12). */
  openBrief(session: SessionId): void;
  /**
   * Resume a Claude tab's conversation in a fresh tab. `choose` (not linked): Kaava's own picker of
   * its folder's conversations, under `anchor`, where it can be; else Claude's (`claude --resume`).
   */
  resume(session: SessionId, choose: boolean, anchor?: Rect): void;
  /** Kaava's picker: asks for folder `folder`'s conversations (the reply lands in `conversations`). */
  listConversations(folder: string): void;
  /**
   * Resumes the conversation picked (the user's click): on ended tab `from` through its Resume, or,
   * with none, in a new tab in `folder`. Exactly `claude --resume <id>`, after the checks.
   */
  resumeConversation(folder: string, id: string, from?: SessionId): void;
  /** Customize → Terminal colours: Match theme, Always dark, or Windows Terminal's scheme (`kaava.terminalColors`). */
  setTerminalColors(choice: TerminalColors): void;
  /** The one-time hint about Claude Code's own colours: dismissed, and never shown again. */
  dismissClaudeHint(): void;
  /** The caption buttons of Kaava's own title bar (plan Task 11). */
  minimize(): void;
  toggleMaximize(): void;
  closeWindow(): void;
  /** Quit Kaava… (ui/Quit.tsx): `keep` closes the window only (the sessions run on); `end` ends every session (`shutdown`) and then closes it. */
  quit?(how: 'keep' | 'end'): void;
  /** Split ▾ and its keys: two to four panes in an arrangement (split.ts); null: one session. */
  setSplit(arrangement: Arrangement | null): void;
  /**
   * Shows a session in pane `pane` (a tab dropped on a pane, Show in pane N, Alt+N, the pane's
   * picker): one already in another pane swaps with the one there; a pane past the split's last
   * makes the split as big; pane 0 with no split shows it alone.
   */
  showIn(session: SessionId, pane: PaneIndex): void;
  /** The keyboard to a pane (refused on a Watch-only one). */
  typeIn(pane: PaneIndex): void;
  /** A pane Watch only, or not. */
  lockPane(pane: PaneIndex, locked: boolean): void;
  /** Remove from split: the other panes stay on screen; this one's session keeps running. */
  removePane(pane: PaneIndex): void;
  /** For the status model's events the chrome causes (Mark all seen, Later, the toast's timer). */
  feed(event: StatusEvent): void;
  /** Asks for a child agent's last tool calls (its detail popover; the Spy plan, Task 5). */
  spyDetail(session: SessionId, child: string): void;
  /** Customize → Show the tour: the first-run tour from stop 1, whether or not it was seen (src/tour). */
  showTour?(): void;
  // ---- The Windows notification (FEATURE_OS_NOTIFY; the review cards plan, Task 9). Optional, as below. ----
  /** Customize's switch: the supervisor's `os_notify` setting. */
  setOsNotify?(on: boolean): void;
  /** Asks the supervisor for the switch and the shortcut again (the panel opens). */
  osNotifyStatus?(): void;
  /** The panel's Create (`true`) or Remove shortcut (`false`): only on the user's click. */
  osNotifyShortcut?(create: boolean): void;
  // ---- The review cards (FEATURE_REVIEW; review.ts; the review cards plan, Task 7). Optional, so
  // a chrome without them (another lane's test double) still type-checks; main.ts has them all. ----
  /** Expands a Done or ended card's review in place (RV1: the terminal shown stays); one at a time. */
  reviewOpen?(session: SessionId): void;
  /** Collapses it (Esc, a second click, Approve, the card gone). */
  reviewClose?(session: SessionId): void;
  /** Approve: Kaava's own mark (RV6), sent once; the card collapses on `reviewed`. */
  reviewApprove?(session: SessionId): void;
  /**
   * Ask for changes (RV7): the master controller's composer, `To:` this session, the field empty;
   * `resume`: the tab has ended ("Resume and send"). Offered only while `review.ask` says so.
   */
  askForChanges?(session: SessionId, resume: boolean): void;
  // ---- The collision radar (FEATURE_COLLISIONS; state/collisions.ts; the radar plan, Task 8). Optional, as the review's. ----
  /** Not now: `collision_dismiss` for each (a new edit of one of its files warns again). */
  dismissCollision?(ids: readonly string[]): void;
  /** Show both: the two side by side, the second Watch only. */
  showBoth?(a: SessionId, b: SessionId): void;
  /** Peek and the preview grid (peek.ts; the Spy plan, Task 6), when the app has them. */
  peek?: PeekUi;
  // ---- The quota forecaster (FEATURE_USAGE; usage.ts, state/usage.ts). Optional, as above. ----
  /**
   * A usage message (usage.ts `usageMsg`), sent only to a supervisor that lists its feature: the
   * popover opened (`watch_usage` again, so its reset and idle facts are as of now, no timer here),
   * a setting, the sheet's snippet; the radar plan's Interrupt and Hold (FEATURE_INTERRUPT).
   */
  usageSend?(m: UsageClientMsg): void;
  /**
   * Team controls' Interrupt (the controller plan, M3.2), after its own two taps: `interrupt` (Esc)
   * to each session, as the radar's Interrupt sends it, only to a supervisor that lists FEATURE_INTERRUPT.
   */
  interruptMany?(sessions: readonly SessionId[]): void;
  /** Lower effort…: the composer to this one tab with `/effort low` in the field, shown and editable; nothing is sent. */
  lowerEffort?(session: SessionId): void;
  /** Puts `text` on the clipboard, exactly. */
  copyText?(text: string): void;
  /** Opens an https link in the default browser (a fixed one Kaava shows, such as Tailscale's download page). */
  openUrl?(url: string): void;
}

/** The review cards' state (main.ts writes it; the rail and the card's chunk read it). */
export interface ReviewSignals {
  /** The supervisor lists FEATURE_REVIEW: Done and ended agent cards expand into their review. */
  on: Signal<boolean>;
  /** "Ask for changes" can be offered: the supervisor lists FEATURE_COMPOSE and a composer is wired (main.ts). */
  ask: Signal<boolean>;
  /** Each agent session's mark (`review_mark`); an unchanged one keeps its object. */
  marks: Signal<ReadonlyMap<SessionId, ReviewMark>>;
  /** The one card expanded, if any. */
  open: Signal<SessionId | null>;
  /** The open card's latest review, unchecked (the card's chunk checks it: state/review.ts). */
  current: Signal<{ session: SessionId; review: Record<string, unknown> } | null>;
  /** An Approve sent and not yet answered (so it is sent once). */
  approving: Signal<SessionId | null>;
}

/** Where a popover hangs from: its trigger's box (getBoundingClientRect), or none (the toast's corner). */
export interface Rect {
  top: number;
  bottom: number;
  left: number;
  right: number;
}

export type QueueTab = 'needsYou' | 'finished' | 'working';

/**
 * The one open popover, rendered in #overlays (position: fixed, so no contained region clips it):
 * the attention queue (from the pill, the bell or a toast's View, at an item), the project menu,
 * or the folder path box.
 */
/** How an in-page question (ui/Ask.tsx) was answered: its OK, its Cancel (or Esc), or neither (a click elsewhere, another popover). */
export type AskChoice = 'ok' | 'cancel' | 'dismiss';

/**
 * A question asked in the page, never with window.confirm, alert or prompt (they block the page,
 * and the WebView with it). `cancel` null: a notice with OK alone. `input`: a text field, its first
 * value (a prompt's). `answer` runs once.
 */
export interface Ask {
  label: string;
  text: string;
  ok?: string;
  cancel?: string | null;
  input?: string;
  answer: (choice: AskChoice, value: string) => void;
}

export type Overlay =
  /** A question (ui/Ask.tsx, its own chunk): main.ts's `ask`, one at a time. */
  | { kind: 'ask'; anchor: Rect | null; ask: Ask; n: number }
  | { kind: 'queue'; anchor: Rect | null; tab: QueueTab; at?: SessionId }
  | { kind: 'projects'; anchor: Rect }
  | { kind: 'pathbox'; anchor: Rect }
  /** The tab row's +: a new session in the current project. */
  | { kind: 'new'; anchor: Rect }
  /** The terminal strip's ⋯: Kill session, Close tab. */
  | { kind: 'session'; anchor: Rect; session: SessionId }
  /** The header's Customize: appearance and layout, only rows that work. */
  | { kind: 'customize'; anchor: Rect }
  /** Quit Kaava… (ui/Quit.tsx, its own chunk): Customize, or Ctrl+Q outside the terminal. */
  | { kind: 'quit'; anchor: Rect | null }
  /** Customize → Profiles (the adapters plan, Task B4): its own chunk. */
  | { kind: 'profiles'; anchor: Rect }
  /** New project… (docs/plans/2026-11-29-new-project.md): its own chunk, from the projects menu and Start. */
  | { kind: 'newProject'; anchor: Rect | null }
  /** A project's Model and effort (ui/ProjectModel.tsx, its own chunk): `folder`, else the current project's. */
  | { kind: 'projectModel'; anchor: Rect; folder?: string }
  /** Customize → Phone and push (the phone companion plan, Part 1): its own chunk. */
  | { kind: 'push'; anchor: Rect }
  /** Customize → Turn on Windows notifications… (the review cards plan, Task 9): its own chunk. */
  | { kind: 'winNotify'; anchor: Rect }
  /** Customize → Phone (the phone companion plan, start from phone): its own chunk. */
  | { kind: 'phone'; anchor: Rect }
  /** The tab row's Split ▾: side by side, stacked, one session. */
  | { kind: 'split'; anchor: Rect }
  /** A split pane's ⋯: Watch only, Remove from split. */
  | { kind: 'pane'; anchor: Rect; pane: PaneIndex }
  /** A child agent's detail (the Spy): over the rail only (`rail`, its box), never the terminal. */
  | { kind: 'spy'; anchor: Rect; rail: Rect; session: SessionId; child: string }
  /** A right-click on a tab: Show in pane 1 to 4. */
  | { kind: 'tab'; anchor: Rect; session: SessionId }
  /** A pane header's picker: which of the project's terminals the pane shows. */
  | { kind: 'picker'; anchor: Rect; pane: PaneIndex }
  /** The status bar's repository facts: the shown tab's folder in detail (RepoDetail, read-only). */
  | { kind: 'repo'; anchor: Rect }
  /** The status bar's usage segment: the usage in detail (UsageDetail, the `usage` chunk). */
  | { kind: 'usage'; anchor: Rect | null }
  /** Customize → Usage: exact limits, ceilings and thresholds (StatuslineSheet, the `usage` chunk). */
  | { kind: 'usageSheet'; anchor: Rect | null }
  /** One of the project binders' parts (binders/BinderUi.tsx): a row's menu, All projects…, a close or a reopen. */
  /** Kaava's conversation picker: folder `folder`'s conversations; `from`, the ended tab it resumes on. */
  | { kind: 'conversations'; anchor: Rect | null; folder: string; from?: SessionId }
  /** New ACP session… (ui/acp, its own chunk): the agents found, and a custom command. */
  | { kind: 'acp'; anchor: Rect | null }
  | { kind: 'part'; part: 'BinderMenu' | 'AllProjects' | 'CloseBinder' | 'ResumeAll'; anchor: Rect; project?: ProjectKey };

export const EMPTY_VIEW: StatusView = {
  current: null, sessions: new Map(), rows: [], pill: '', bell: 0,
  queue: { needsYou: [], failed: [], finished: [], working: [] }, toast: null, recent: new Map(),
};

/** Counters the UI perf harness reads (K2, K5): how often the chrome published, how often a terminal was fitted. */
export const counters = { render: 0, fit: 0 };
(globalThis as { kaavaCounters?: typeof counters }).kaavaCounters = counters;

/**
 * The project binders' state the chrome reads (FEATURE_BINDERS, the binders plan; binders/Binders.ts
 * writes it, and nothing else does). Null without the feature: a project is its folder, as before.
 */
export interface BindersView {
  /** The open explicit binders' projects: sidebar rows even with no tab in them (PB7). */
  open: readonly ProjectKey[];
  /** How many are closed (All projects…). */
  closed: number;
  /** The rows expanded into their folders (PB9; collapsed by default, kept per binder). */
  expanded: ReadonlySet<ProjectKey>;
  /** The rows with something under them, which alone get the chevron: several folders, or a worktree with a tab. */
  nested(project: ProjectKey): boolean;
  /** How many folders a binder of more than one has ("3 folders · 1 needs you"). */
  folders: ReadonlyMap<ProjectKey, number>;
  /** A tab's folder when it is not its project's primary one, by name (the breadcrumb's "Shop ▾ / web"). */
  root(session: SessionId, folder: string | null): string | null;
  /** A binder's folders other than its primary one (Mission Control's sub-lines, PB13). */
  others(project: ProjectKey): readonly string[];
}

export interface Store {
  /** The project binders (FEATURE_BINDERS), or null. */
  binders: Signal<BindersView | null>;
  sessions: Signal<readonly SessionFacts[]>;
  shown: Signal<SessionId | null>;
  current: Signal<ProjectKey | null>;
  connection: Signal<string>;
  layout: Signal<Layout>;
  theme: Signal<Theme>;
  /** Windows asks for dark (`prefers-color-scheme: dark`): what auto shows. main.ts follows matchMedia. */
  osDark: Signal<boolean>;
  ambient: Signal<boolean>;
  /** What a relaunch brings back; null while the supervisor keeps no state (Customize then has no such row). */
  restoreMode: Signal<RestoreMode | null>;
  /** How many days a saved screen is kept after its tab ends (the supervisor's); null without one. */
  retentionDays: Signal<number | null>;
  /** The window is maximized (the caption's middle button shows Restore). main.ts follows the window. */
  maximized: Signal<boolean>;
  /** The supervisor starts isolated sessions (FEATURE_WORKTREE): the + menu offers one. */
  isolation: Signal<boolean>;
  /** The supervisor lists a folder's conversations (FEATURE_CONVERSATIONS): Kaava's picker. */
  conversationsOk: Signal<boolean>;
  /** The last `conversations` reply: a folder's conversations, for the picker (in memory only). */
  conversations: Signal<{ cwd: string; list: readonly Conversation[] } | null>;
  /** The terminal font read from Windows Terminal (Customize says which), null until read. */
  terminalFont: Signal<TerminalFont | null>;
  /** Customize → Terminal colours (main.ts applies it). */
  terminalColors: Signal<TerminalColors>;
  /** The colour schemes read from Windows Terminal with the font (Customize says which), null until read. */
  wtSchemes: Signal<WtSchemes | null>;
  /** The terminal's colours are light (main.ts writes it as it applies them). */
  terminalLight: Signal<boolean>;
  /** The hint about Claude Code's own colours was dismissed (`kaava.claudeHint`). */
  claudeHintDismissed: Signal<boolean>;
  /** Customize → Windows notifications: the supervisor's `os_notify` setting (off unless set). */
  osNotify: Signal<boolean>;
  /** The supervisor shows Windows notifications (FEATURE_OS_NOTIFY): Customize has the row. */
  osNotifyOk: Signal<boolean>;
  /** Their Start-menu shortcut as the supervisor last said (null until asked), and why a change wasn't made. */
  osShortcut: Signal<{ shortcut: OsShortcut; message: string | null } | null>;
  /** Quit Kaava… → End all sessions and quit is under way (the supervisor is stopping). */
  quitting: Signal<boolean>;
  /** Quit Kaava's one-time note shows (the launch after the first close with sessions running). */
  quitNote: Signal<boolean>;
  /** The window is narrower than 960 px: the sidebar collapses (DESIGN §3). main.ts follows matchMedia. */
  narrow: Signal<boolean>;
  /** The sidebar shows icons only: in Focus, or in a narrow window. */
  collapsed: ReadonlySignal<boolean>;
  recent: Signal<readonly string[]>;
  /** The shown projects: those with a session, and the current one, in the order first seen. */
  projects: ReadonlySignal<readonly ProjectInfo[]>;
  status: Signal<StatusView>;
  /** The open popover, if any (the chrome's own state: which surface is open). */
  overlay: Signal<Overlay | null>;
  /** The recovery brief open, and whose. */
  /**
   * The recovery brief open (session `session`'s). `before`: the one a Resume left under its tab's
   * Brief, with `screen`, the old session's last screen as text (D9 as changed 2026-11-27).
   */
  brief: Signal<{ session: SessionId; brief: BriefInfo; screen?: readonly string[]; before?: boolean } | null>;
  /** The split, or null (main.ts writes it). */
  split: Signal<SplitView | null>;
  /** Each terminal's subagents and teammates (the Spy's, main.ts writes them); empty until a `spy` comes. */
  children: Signal<ReadonlyMap<SessionId, readonly ChildAgent[]>>;
  /** Each terminal's own agent, as the Spy tells it (its card's line). */
  spy: Signal<ReadonlyMap<SessionId, SpyLead>>;
  /** The child detail asked for, once it came (the popover's tool calls). */
  spyDetail: Signal<{ session: SessionId; child: string; tools: readonly ToolNow[] } | null>;
  /** The folders seen so far (main.ts adds each session's). */
  model: Projects;
  /** The review cards (FEATURE_REVIEW). */
  review: ReviewSignals;
  /** The collision radar's collisions by id (FEATURE_COLLISIONS; main.ts writes them, paced: state/collisions.ts). */
  collisions: Signal<Collisions>;
  /**
   * Each watched folder's repository (FEATURE_REPO; repo.ts writes it): null outside a repository,
   * absent until the supervisor says.
   */
  repos: Signal<ReadonlyMap<string, RepoState | null>>;
  /** The folder of the tab shown: the status bar follows it (plan D7). repo.ts writes it. */
  repoFolder: Signal<string | null>;
  /** `folder`'s repository: null outside one, undefined while unknown. */
  repoOf(folder: string | null): RepoState | null | undefined;
  /**
   * The title the session's program set (its signals), one signal per session, undefined until
   * one comes. The strip binds the shown session's to its one text node, so a title whose spinner
   * glyph turns (once a second per working agent) changes that text node and nothing else: such an
   * event is not published (StatusModel.apply).
   */
  titleOf(session: SessionId): ReadonlySignal<string | undefined>;
  /** Applies a status event and publishes (throttled), unless it changed only a title's spinner glyph. */
  feed(event: StatusEvent): void;
  /** Publishes now (tests, and a layout switch that should show the latest at once). */
  publishNow(): void;
  /** The composer (the controller plan, M1.3; state/compose.ts): summoned only. */
  composer: Composer;
  /** The quota forecaster's state (FEATURE_USAGE; main.ts writes it). */
  usage: UsageSignals;
  /** The Build Map and Mission Control (the controller plan, M1.6, M1.7; state/plans.ts). */
  plans: Plans;
  /** The Chief of Staff's folder, watched while a view is open (FEATURE_COS; state/cos.ts). */
  cos: Cos;
}

export function createStore(
  opts: { layout?: Layout; theme?: Theme; ambient?: boolean; recent?: readonly string[]; publishMs?: number; status?: StatusModel; terminalColors?: TerminalColors; claudeHintDismissed?: boolean } = {},
): Store {
  const model = new Projects();
  const sessions = signal<readonly SessionFacts[]>([]);
  const current = signal<ProjectKey | null>(null);
  const binders = signal<BindersView | null>(null);
  const projects = computed(() => {
    const keys = new Set(sessions.value.map((s) => s.project));
    if (current.value !== null) keys.add(current.value);
    for (const k of binders.value?.open ?? []) keys.add(k);
    return model.list(keys);
  });
  const status = signal<StatusView>(EMPTY_VIEW);
  const tracker = opts.status ?? new StatusModel();
  const nameOf = (key: ProjectKey): string => projects.peek().find((p) => p.key === key)?.name ?? model.get(key)?.name ?? key;
  const publishNow = (): void => {
    counters.render++;
    status.value = tracker.publish(nameOf);
  };
  const publish = publishThrottled(publishNow, opts.publishMs ?? PUBLISH_MS);
  const titles = new Map<SessionId, Signal<string | undefined>>();
  const titleOf = (session: SessionId): Signal<string | undefined> => {
    let t = titles.get(session);
    if (!t) titles.set(session, (t = signal<string | undefined>(undefined)));
    return t;
  };
  const layout = signal<Layout>(opts.layout ?? 'agents');
  const narrow = signal(false);
  const repos = signal<ReadonlyMap<string, RepoState | null>>(new Map());
  const shown = signal<SessionId | null>(null);
  const split = signal<SplitView | null>(null);
  const composer = createComposer({
    sessions,
    current,
    shown,
    states: computed(() => status.value.sessions),
    watchOnly: (session) => split.peek()?.panes.some((p) => p.session === session && p.locked) ?? false,
  });
  const plans = createPlans({ states: computed(() => status.value.sessions) });
  return {
    binders,
    composer,
    usage: createUsageSignals(signal),
    plans,
    // A lead link follows its session key (B6); a lead's worktree moves its plan's watch (B2).
    cos: createCos(Date.now, { sessions, onRoot: (k, root) => plans.redirect(k, root), onResumed: (k) => plans.hold(k) }),
    repos,
    repoFolder: signal<string | null>(null),
    repoOf: (folder) => (folder === null ? undefined : repos.value.get(folder)),
    sessions,
    shown,
    current,
    connection: signal('Starting…'),
    layout,
    theme: signal<Theme>(opts.theme ?? 'dark'),
    osDark: signal(true),
    ambient: signal(opts.ambient ?? true),
    restoreMode: signal<RestoreMode | null>(null),
    retentionDays: signal<number | null>(null),
    maximized: signal(false),
    isolation: signal(false),
    conversationsOk: signal(false),
    conversations: signal<{ cwd: string; list: readonly Conversation[] } | null>(null),
    terminalFont: signal<TerminalFont | null>(null),
    terminalColors: signal<TerminalColors>(opts.terminalColors ?? 'match'),
    wtSchemes: signal<WtSchemes | null>(null),
    terminalLight: signal(false),
    claudeHintDismissed: signal(opts.claudeHintDismissed ?? false),
    osNotify: signal(false),
    osNotifyOk: signal(false),
    osShortcut: signal<{ shortcut: OsShortcut; message: string | null } | null>(null),
    quitting: signal(false),
    quitNote: signal(false),
    narrow,
    collapsed: computed(() => layout.value === 'focus' || narrow.value),
    recent: signal<readonly string[]>(opts.recent ?? []),
    projects,
    status,
    overlay: signal<Overlay | null>(null),
    brief: signal<{ session: SessionId; brief: BriefInfo; screen?: readonly string[]; before?: boolean } | null>(null),
    split,
    children: signal<ReadonlyMap<SessionId, readonly ChildAgent[]>>(new Map()),
    spy: signal<ReadonlyMap<SessionId, SpyLead>>(new Map()),
    spyDetail: signal<{ session: SessionId; child: string; tools: readonly ToolNow[] } | null>(null),
    model,
    review: {
      on: signal(false),
      ask: signal(false),
      marks: signal<ReadonlyMap<SessionId, ReviewMark>>(new Map()),
      open: signal<SessionId | null>(null),
      current: signal<{ session: SessionId; review: Record<string, unknown> } | null>(null),
      approving: signal<SessionId | null>(null),
    },
    collisions: signal<Collisions>(NO_COLLISIONS),
    titleOf,
    feed(event) {
      if (event.type === 'signals' && event.signals.title !== undefined) titleOf(event.session).value = event.signals.title;
      if (event.type === 'removed') titles.delete(event.session);
      if (tracker.apply(event)) publish();
    },
    publishNow,
  };
}

/** The layout stored under `kaava.layout`: Agents unless it says Focus (or storage throws). */
export const storedLayout = (read: () => string | null): Layout => storedChoice<Layout>(read, ['focus'], 'agents');
