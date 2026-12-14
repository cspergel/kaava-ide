// The Kaava window: tabs of xterm.js terminals attached to supervisor sessions. The webview talks
// to the supervisor directly over WebSocket (JSON control frames, binary output frames); Tauri is
// used only to find or start the supervisor and to open links in the default browser. Every
// decision lives in a pure module with its own tests: session.ts (one tab's attach / replay /
// input), replyguard.ts (no replies to replayed queries), reconnect.ts and restore.ts (connection
// and reattach), keyhandler.ts (keys), clipboard.ts (paste, right-click), links.ts, webgl.ts and
// resize.ts. This file is the DOM and socket glue that carries them out.
//
// The chrome around the terminal (src/ui, Preact) reads the store (state/store.ts) and calls the
// `actions` this file implements. This file writes the session facts into the store where it
// changes the DOM; the chrome never renders into #panes or the tab buttons, which stay this file's.
import { invoke } from '@tauri-apps/api/core';
import { openUrl } from '@tauri-apps/plugin-opener';
import { getCurrentWindow, type AppWindow } from './appwindow';
import { Terminal, type ITerminalOptions } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import { WebglAddon } from '@xterm/addon-webgl';
import { Unicode11Addon } from '@xterm/addon-unicode11';
import { WebLinksAddon } from '@xterm/addon-web-links';
import '@xterm/xterm/css/xterm.css';
import './design/tokens.css';
import './styles.css';
import { shownTheme, storedAmbient, storedTheme, type Theme } from './design/theme';
import { FEATURE_AGENT_LINK, FEATURE_CONVERSATIONS, FEATURE_SHELL_COMMAND, FEATURE_OS_NOTIFY, type BriefInfo, FEATURE_KITTY, FEATURE_PAUSE, FEATURE_PERSIST, FEATURE_SIGNALS, FEATURE_SNAPSHOT, FEATURE_WORKTREE, clientFeaturesMsg, decodeOutput, focusMsg, msg, parseServerMsg, type ClientMsg, type Program, type ServerMsg, type SessionId, type SessionInfo, type StateMsg, type TabRecord, type WindowPlacement, type ShellCommand } from './protocol';
import { PlacementSaver, Placer } from './placement';
import { pasteText, rightClickAction } from './clipboard';
import { appKey, chromeKey, stepTab, type AppAction } from './appkeys';
import { decideKey } from './keyhandler';
import { linkToOpen } from './links';
import { ConnectionPolicy, type Step, type Via } from './reconnect';
import { guardReplies } from './replyguard';
import { ResizeSender, spawnSize } from './resize';
import { planRestore, type SavedTabs } from './restore';
import { migrate, parseLayout, type LayoutRecord, type ProjectLayout, type SplitRecord } from './state/persist';
import { FULL_RESET, SessionView } from './session';
import { SLICE_BYTES, sliceAtLineEnds } from './slices';
import { visibilityStep } from './visibility';
import { FEATURE_REPO, RepoWatch } from './repo';
import { loseContexts, releaseAllBut, type WebglOps } from './webgl';
import { LAYOUT_KEY, WATCH_NOTICE_MS, counters, createStore, storedLayout, type Actions, type Layout, type Ask, type AskChoice, type Rect, type SessionFacts, type SplitPaneView } from './state/store';
import { RECENT_KEY, loadRecent, pushRecent, type KeyValue, type ProjectKey } from './state/projects';
import { kindOf, offered, sessionSignals } from './state/agents';
import { mountChrome } from './ui/mount';
import { FEATURE_SPY, FEATURE_SPY_BATCH, spyMsg, type SpyServerMsg } from './spy';
import { FEATURE_COMPOSE, FEATURE_REVIEW, keepReview, keptReview, reviewMsg, takeReview } from './review';
// The timeline (FEATURE_TIMELINE; the review cards plan, Task 8): its chunk's link.
import { FEATURE_TIMELINE, keepsLink, timelineLink } from './timeline';
// The quota forecaster (FEATURE_USAGE; usage.ts, state/usage.ts).
import { FEATURE_INTERRUPT, FEATURE_USAGE } from './usage';
import { suggestLowerEffort } from './state/usage-signals';
import { loadUsage } from './ui/usage-lazy';
import { batch, effect } from '@preact/signals';
import { FEATURE_COLLISIONS, NO_COLLISIONS, collisionFeed, collisionMsg, hasBanner, type Banner, type CollisionActions } from './state/collisions';
import type { CollisionStrips } from './ui/collisionStrip';
import { loadRadar } from './ui/radar-lazy';
import { loadAlertsCss } from './ui/alerts-lazy';
// The radar's actions (its plan, Task 6): Interrupt and Hold.
import { FEATURE_ISOLATE } from './state/collisions'; // FEATURE_INTERRUPT: the forecaster's import above (the same word)
import { INTERRUPT_ASK_KEY, asksFirst, radarActionMsg } from './state/radarActions';
import { signal } from '@preact/signals';
import { clockTime } from './ui/names';
import { bindTabState, tabParts } from './ui/tabState';
import { ARRANGEMENT_FOR, BOXES, arrange, boxInset, keyArrangement, nearestPane, openSplit, paneOf, removePaneAt, replacePane, setLocked, swapIn, typeIn, watchOnly, type Arrangement, type Direction, type PaneIndex, type Split } from './split';
import { chipColour, chipFor } from './state/chips';
import { isDragRegion } from './ui/Caption';
import { BRANCH } from './ui/icons';
import { FALLBACK_FONT, fontOptions, isTerminalFont, sameFont, type TerminalFont } from './terminalFont';
import { CLAUDE_HINT_KEY, TERMINAL_COLORS_KEY, resolveColors, schemesOf, storedTerminalColors, type ResolvedColors, type TerminalColors } from './terminalColors';
import { TOUR_SEEN, firstLaunch, loadTour, tourGate } from './tour/gate';
// Peek and the preview grid (the Spy plan, Task 6).
import { h, render } from 'preact';
import { FEATURE_PEEK, PeekHub, PeekUi, bindTabPeek } from './peek';
import { GridLayer, PeekLayer } from './ui/PeekLayer';
import { rectOf } from './ui/Popover';
// Project binders (FEATURE_BINDERS; the binders plan): the chunk's handles.
import { FEATURE_BINDERS, bindersChunk, loadBinders } from './binders/lazy';
import { FEATURE_PROFILES, FEATURE_PROJECT_MODEL, modelLink, profilesLink, shellSpawn } from './profiles';
// Playbooks and their runs (FEATURE_PLAYBOOKS; the controller plan, M2.4-M2.5): the `runs` chunk's link.
import { connectRuns, runsLink } from './runs';
// Agent teams, read-only (the controller plan, M3.1): the lazy state/agentTeams.ts's link.
import { connectTeams, teamsLink } from './agentTeams';
import { pushLink } from './push';
import { FEATURE_PHONE_START, phoneStartLink } from './phoneStart';
import { FEATURE_PROJECT_CREATE, newProjectLink } from './newProject';
import { FEATURE_PLAN_FIND, walkLink } from './walkthrough';
// ACP tabs (the ACP plan, Task X6): the `AcpUi` chunk's link.
import { acpLink, acpWelcome, takeAcp } from './ui/acp/lazy';

/** The radar's Hold (its plan, Task 6): the sessions Kaava holds (the supervisor's `held`, and the user's clicks since). */
const heldTabs = signal<ReadonlySet<SessionId>>(new Set());

/** What ensure_supervisor and find_supervisor return: the endpoint's port and token, nothing else. */
interface Connection {
  port: number;
  token: string;
}

interface Tab {
  view: SessionView;
  term: Terminal;
  fit: FitAddon;
  pane: HTMLDivElement;
  button: HTMLButtonElement;
  webgl: { addon: WebglAddon; canvases: HTMLCanvasElement[] } | null;
  resize: ResizeSender;
  /** Its supervisor is gone: shown as ended until closed, no longer in `tabs`. */
  orphan: boolean;
  /** The project (folder) its session runs in (state/projects.ts). */
  project: ProjectKey;
  /** Hidden, with output it has not shown yet (the supervisor's `activity`); mirrored to the button's class. */
  activity: boolean;
  /** Stops the button following its session's state (ui/tabState.ts). */
  unbind: () => void;
  /** Its first output while shown was told to the status model (`output`). */
  drewOutput: boolean;
  /** The terminal font it was last given (a hidden tab is given a new one when next shown). */
  font: TerminalFont;
  /** Its pane's size when it was last fitted: a tab that stays on screen is fitted again only if that changed. */
  fittedTo: { w: number; h: number };
  /** The key of the terminal colours it was last given (a hidden tab is given new ones when next shown). */
  colorsKey: string;
  /** Its terminal's number in its project (state/chips.ts), on its button as a chip. */
  chip: number;
  /** Its pane's place in the split, as last set (split.ts `boxInset`); '' while not in one. */
  inset: string;
}

/** A tab dragged onto a pane: its session id, under this type (the drop is a tab's, not a file's). */
const TAB_DRAG = 'application/x-kaava-tab';
const isTabDrag = (ev: Event): boolean => !!(ev as DragEvent).dataTransfer?.types.includes(TAB_DRAG);

/** What main.ts reads of xterm.js's internals: its core's user-input event (Watch only). */
interface XtermInternals {
  _core?: { coreService?: { onUserInput?: (listener: () => void) => unknown } };
}

/**
 * The hidden tab whose snapshot is being drawn in the background (`prefetch`), if any: it is
 * resumed for that, and paused again once the snapshot is parsed.
 */
let prefetching: Tab | null = null;
let prefetchTimer: ReturnType<typeof setTimeout> | undefined;
let prefetchQueued = false;
/** The tabs drawn in the background on this connection (or tried): each once. */
let prefetched = new WeakSet<Tab>();
/** A background draw whose snapshot has not come by then is given up (the tab is paused again). */
const PREFETCH_TIMEOUT_MS = 5000;
/** A refit of the hidden tabs is queued for idle time (after a layout switch). */
let refitQueued = false;

// The theme: dark unless `kaava.theme` says light or auto (design/theme.ts; on <html> by paintTheme),
// and the sidebar's ambient light, on unless `kaava.ambient` says off.
const THEME_KEY = 'kaava.theme';
const AMBIENT_KEY = 'kaava.ambient';
const startTheme = storedTheme(() => localStorage.getItem(THEME_KEY));
const startAmbient = storedAmbient(() => localStorage.getItem(AMBIENT_KEY));
document.documentElement.dataset.ambient = startAmbient ? 'on' : 'off';
// The terminal's colours (Customize → Terminal colours, terminalColors.ts): Match theme unless
// `kaava.terminalColors` says otherwise; resolved for the theme at start, before anything is drawn.
const startColors = storedTerminalColors(() => localStorage.getItem(TERMINAL_COLORS_KEY));
// What auto shows (the theme button's icon and words follow it; the colours are CSS's).
const darkQuery = typeof window.matchMedia === 'function' ? window.matchMedia('(prefers-color-scheme: dark)') : null;
/** The colours every terminal has (or is given when next shown), and the panel. */
let colors: ResolvedColors = resolveColors(startColors, startTheme, darkQuery?.matches ?? true, null);
const hintDismissed = !storedAmbient(() => localStorage.getItem(CLAUDE_HINT_KEY));

/** Opens a link if it was a Ctrl+click on an http(s) URL (links.ts), in the default browser. */
function openLink(ev: MouseEvent, uri: string): void {
  const url = linkToOpen(ev, uri);
  if (url) openUrl(url).catch((err: unknown) => console.warn('could not open the link', err));
}

const TERMINAL_OPTIONS: ITerminalOptions = {
  allowProposedApi: true, cursorBlink: true, scrollback: 10_000, theme: colors.theme,
  // The user's Windows Terminal font (lib.rs `terminal_font`, read-only), Cascadia Mono 12pt until
  // it is read or when WT sets none. Canvas renderers can't read CSS vars, so it is set here.
  ...fontOptions(FALLBACK_FONT),
  // OSC 8 hyperlinks: xterm.js's default asks with confirm() and opens a popup window.
  linkHandler: { activate: openLink, allowNonHttpProtocols: false },
};

const tabsEl = document.querySelector<HTMLDivElement>('#tabs')!;
const panesEl = document.querySelector<HTMLDivElement>('#panes')!;
const terminalEl = document.querySelector<HTMLElement>('#terminal');
const statusEl = document.querySelector<HTMLSpanElement>('#status')!;
const appEl = document.querySelector<HTMLElement>('#app');

/**
 * The recent folders as a supervisor that keeps state holds them (`recent_folders`), once it does
 * (or once they were sent to it); until then, null: they are in localStorage (state/persist.ts).
 */
let keptRecent: string | null = null;
/**
 * localStorage, which may throw (storage turned off; state/projects.ts catches that), but for the
 * recent folders once the supervisor keeps them: they go to it, not to localStorage (D16).
 */
const storage: KeyValue = {
  getItem: (k) => (k === RECENT_KEY && keptRecent !== null ? keptRecent : localStorage.getItem(k)),
  setItem: (k, v) => {
    if (k === RECENT_KEY && keptRecent !== null) {
      keptRecent = v;
      send(msg.setSetting('recent_folders', v));
    } else localStorage.setItem(k, v);
  },
};
/** The recent folders; the folder box of earlier builds (`kaava.cwd`) seeds an empty list. */
function recentFolders(): string[] {
  const recent = loadRecent(storage);
  if (recent.length > 0) return recent;
  let legacy = '';
  try {
    legacy = localStorage.getItem('kaava.cwd') ?? '';
  } catch {
    /* storage unavailable */
  }
  return legacy.trim() ? pushRecent(storage, legacy.trim()) : [];
}
const store = createStore({ layout: storedLayout(() => localStorage.getItem(LAYOUT_KEY)), theme: startTheme, ambient: startAmbient, recent: recentFolders(), terminalColors: startColors, claudeHintDismissed: hintDismissed });

/** This window (Tauri's), or null where there is none (tests in jsdom). */
const appWindow: AppWindow | null = (() => {
  try {
    return getCurrentWindow();
  } catch {
    return null;
  }
})();
const warnWindow = (err: unknown): void => console.warn('a window call failed', err);

/** This client's name in the supervisor's state (`load_state`, `save_window`, `save_layout`). */
const STATE_CLIENT = 'desktop';
/**
 * The window's placement (placement.ts): placed once, at start, where the supervisor kept it (or
 * where Windows puts it); its moves saved, a drag at a time, to a supervisor that keeps state.
 */
const placer = new Placer((placement) => void invoke('place_window', { placement }).catch(warnWindow));
const placementSaver = new PlacementSaver((p) => {
  if (link === 'open' && features.includes(FEATURE_PERSIST)) send(msg.saveWindow(STATE_CLIENT, p));
});
appWindow?.listen<WindowPlacement>('kaava://placement', (e) => placementSaver.queue(e.payload)).catch(warnWindow);
/**
 * Windows is ending the session (lib.rs, end_session.rs): the supervisor saves every screen that
 * changed, now; its `flushed` is told back to Rust, whose `WM_ENDSESSION` waits for it (2 s at most).
 */
let flushAsked = false;
const flushScreens = (): void => {
  if (link !== 'open' || !features.includes(FEATURE_PERSIST)) return;
  flushAsked = true;
  send(msg.flush());
};
appWindow?.listen('kaava://flush', flushScreens).catch(warnWindow);

/**
 * Quit Kaava… (ui/Quit.tsx; the Phase 1 plan, "Decided 2026-11-27 (the user): Quit Kaava"). End all
 * sessions and quit sends `shutdown`: the supervisor ends its own sessions (nothing else), saving
 * their screens as at any stop, and exits; the window closes once its socket closes, or after this
 * long whatever happens (the supervisor's stop goes on without the window).
 */
export const QUIT_WAIT_MS = 10_000;
/** Quitting: a closed socket closes the window, and no supervisor is looked for or launched. */
let quitting = false;
let windowClosed = false;
const closeNow = (): void => {
  if (windowClosed) return;
  windowClosed = true;
  void appWindow?.close().catch(warnWindow);
};
/** The supervisor's `quit_note` (its state): null until the window is first closed with sessions running. */
let quitNote: string | null = null;
const rememberQuitNote = (v: 'due' | 'seen'): void => {
  if (quitNote === v || quitNote === 'seen' || link !== 'open' || !features.includes(FEATURE_PERSIST)) return;
  quitNote = v;
  send(msg.setSetting('quit_note', v));
};
const liveSessions = (): number => store.sessions.peek().filter((s) => s.alive && !s.orphan).length;
// Ctrl+Q, outside the terminal only (appkeys.ts `chromeKey`): in it, Ctrl+Q is the PTY's.
document.addEventListener('keydown', (ev) => {
  if (chromeKey(ev) !== 'quit' || (ev.target as Element | null)?.closest?.('.xterm')) return;
  ev.preventDefault();
  const at = document.querySelector('[data-opens="customize"]');
  store.overlay.value = { kind: 'quit', anchor: at ? rectOf(at) : null };
});
// Ctrl+Shift+S (Start) and Ctrl+Shift+Enter (Message team) outside a terminal too: in one, its key
// handler takes them (keyhandler.ts `appKey`); with no tab open, or the keyboard in the sidebar or a
// menu, nothing else did, and Start never opened. (Ctrl+Shift+J stays the queue's own inside it.)
document.addEventListener('keydown', (ev) => {
  if ((ev.target as Element | null)?.closest?.('.xterm')) return;
  const action = appKey(ev, { split: false });
  if (action !== 'start' && action !== 'compose') return;
  ev.preventDefault();
  appAction(action);
});
/**
 * The Windows notification (the review cards plan, Task 9, "Decided 2026-11-28"): the supervisor
 * shows it, the window open or not (its `os_notify` setting, off unless Customize turns it on), so
 * nothing of it runs here. This build's identifier (its toasts' AppUserModelID) is told to the
 * supervisor at each welcome (`os_notify_status`); a click reaches this window as `notify_open`, as
 * a second launch's `kaava://notify-open`, or as this launch's own `--open-session` (launch_info).
 */
const OLD_OS_NOTIFY_KEY = 'kaava.osNotify';
const launch = invoke<{ identifier: string; open: number | null } | null>('launch_info').catch((err: unknown) => (warnWindow(err), null));
/** The tab this launch was started to open, until the sessions are there. */
let launchOpen: number | null = null;
void launch.then((l) => {
  launchOpen = l?.open ?? null;
  openLaunched();
});
/** Opens the launch's tab once it exists (the first `sessions` after a welcome). */
function openLaunched(): void {
  if (launchOpen === null || !tabs.has(launchOpen)) return;
  actions.activate(launchOpen);
  launchOpen = null;
}
appWindow?.listen<number>('kaava://notify-open', (e) => actions.activate(e.payload)).catch(warnWindow);
/** Tells this connection's supervisor this build's identifier; it answers `os_notify`. */
function askOsNotify(): void {
  const ws = socket;
  void launch.then((l) => {
    if (ws === socket && store.osNotifyOk.peek() && typeof l?.identifier === 'string') send(msg.osNotifyStatus(l.identifier));
  });
}

/** Stores a preference; storage that throws leaves it for this run. */
function remember(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch {
    /* storage unavailable */
  }
}

/** The current supervisor's sessions that have a tab. */
const tabs = new Map<SessionId, Tab>();
/** Every tab, orphans included, in the order shown. */
const order: Tab[] = [];
/**
 * Windows' caret blink setting (lib.rs `caret_blink`): `null` when Windows has caret blinking
 * turned off, and then no terminal's cursor blinks, as in Windows Terminal. (The rate stays
 * xterm.js's 600 ms: 6.0.0 has no option for it.) Until it is read, cursors blink as before.
 */
const applyCaretBlink = (ms: number | null): void => {
  const blink = ms !== null;
  TERMINAL_OPTIONS.cursorBlink = blink;
  for (const t of order) t.term.options.cursorBlink = blink;
};
invoke<number | null>('caret_blink').then(applyCaretBlink, (err: unknown) => console.warn('could not read the caret blink setting', err));
/** The tab shown, or in a split the one in the typing pane (the last one that typed, while none does). */
let active: Tab | null = null;
/** The split (split.ts: two to four panes), or null: one tab shown. Kept with the layout (`save_layout`). */
let split: Split<Tab> | null = null;
/**
 * Each other project's split, as it was left (DESIGN §7b, saved per project): its panes' tabs are
 * hidden (paused) until the project is current again, and it comes back as it was. Never the
 * current project's (that is `split`).
 */
const parked = new Map<ProjectKey, Split<Tab>>();
/** Each project's preset, once one was chosen there (DESIGN §4); a project with none keeps the one on screen. */
const presets = new Map<ProjectKey, Layout>();
/** The tabs on screen: the split's panes, or the one shown. Each streams; none is paused. */
const shownTabs = (): Tab[] => (split ? [...split.panes] : active ? [active] : []);
const isShown = (tab: Tab): boolean => (split ? paneOf(split, tab) !== null : tab === active);
let socket: WebSocket | null = null;
/** The token of the endpoint the current socket was opened with. */
let socketToken: string | null = null;
/** `features` from this connection's `welcome` (none until then, and from older supervisors). */
let features: readonly string[] = [];
/** This connection sent `watch_signals` (once per connection). */
let watching = false;
/**
 * Questions asked in the page (ui/Ask.tsx), one at a time, in turn: never window.confirm, alert or
 * prompt, which block the page (and every call into the WebView) until answered. `then` runs once,
 * with the answer; an action runs on 'ok' alone. An answer opens no popover of its own.
 */
const asking: Array<Ask & { at?: Rect | null }> = [];
let asked = 0;
const showAsk = (): void => {
  const q = asking[0];
  if (q) store.overlay.value = { kind: 'ask', anchor: q.at ?? null, ask: q, n: ++asked };
};
function ask(label: string, text: string, then?: (choice: AskChoice, value: string) => void, more?: Partial<Ask> & { at?: Rect | null }): void {
  const q: Ask & { at?: Rect | null } = {
    label,
    text,
    ...more,
    answer: (choice, value) => {
      const i = asking.indexOf(q);
      if (i < 0) return;
      asking.splice(i, 1);
      then?.(choice, value);
    },
  };
  asking.push(q);
  if (store.overlay.peek()?.kind !== 'ask') showAsk();
}
/** Yes or no: `yes` on OK alone. */
const confirmed = (text: string, yes: () => void, at?: Rect | null): void => ask('Kaava asks', text, (c) => c === 'ok' && yes(), { at });
/** Where a question about a tab's Resume goes: by the strip's Resume, when it shows. */
const byResume = (): Rect | null => {
  const b = document.querySelector('#strip button.resume');
  return b ? rectOf(b) : null;
};
// The next question once the one before it (or any popover) has gone.
effect(() => {
  if (store.overlay.value === null) showAsk();
});

/** The conversation picked in Kaava's picker for each ended tab, until its Resume runs (a refusal's way out resends it). */
const picked = new Map<SessionId, string>();
/** The conversation picked in a project with no tab (`resume_in`), until its reply. */
let pickedIn: { cwd: string; conversation: string } | null = null;

/**
 * Kaava's own picker for ended Claude tab `id` (the resume-ux lane), in place of Claude's: false
 * when it can't be (not a Claude tab, no folder, a supervisor that lists no conversations).
 */
function pickFor(id: SessionId, anchor: Rect | null = null): boolean {
  const info = tabs.get(id)?.view.info;
  if (!info?.cwd || info.program !== 'claude' || !features.includes(FEATURE_CONVERSATIONS)) return false;
  store.overlay.value = { kind: 'conversations', anchor, folder: info.cwd, from: id };
  return true;
}

/** Why a Resume did not run, and what is offered instead (C§6). */
function refusedResume(id: SessionId, reason: string, live?: SessionId, folder?: string): void {
  if (id === 0) return refusedIn(reason, live, folder);
  const start = tabs.get(id)?.view.info.cwd ?? null;
  // The conversation picked for it, if any, goes again with the way out.
  const conv = picked.get(id);
  const again = (mode: 'resume' | 'fork', at?: string): void =>
    send(conv ? { type: 'resume_agent', session_id: id, mode, conversation: conv, ...(at === undefined ? {} : { folder: at }) } : msg.resumeAgent(id, mode, at));
  if (reason === 'not_linked') {
    if (!pickFor(id)) send(msg.resumeAgent(id, 'choose'));
  } else if (reason === 'live_here') {
    const open = live === undefined ? undefined : tabs.get(live);
    if (open) activate(open);
  } else if (reason === 'live_elsewhere') {
    confirmed('This conversation is open in another terminal. Fork it into a new conversation instead?', () => again('fork'), byResume());
  } else if (reason === 'profile_gone') {
    // Its launch profile was deleted (AP7): never resumed without one unasked.
    confirmed('Its launch profile is gone. Resume it with your own environment?', () => send({ type: 'resume_agent', session_id: id, mode: 'resume', profile: 'default', ...(conv ? { conversation: conv } : {}) }), byResume());
  } else if (reason === 'folder_missing') {
    if (start) confirmed(`${folder ?? 'Its folder'} is gone. Resume in ${start}?`, () => again('resume', start), byResume());
  } else send(msg.brief(id)); // nothing to resume: the brief says what there is
}

/** A `resume_in` refused (session 0: no tab): its way out, as a tab's. */
function refusedIn(reason: string, live?: SessionId, folder?: string): void {
  const p = pickedIn;
  if (!p) return;
  if (reason === 'live_here') {
    const open = live === undefined ? undefined : tabs.get(live);
    if (open) activate(open);
  } else if (reason === 'live_elsewhere') {
    confirmed('This conversation is open in another terminal. Fork it into a new conversation instead?', () => {
      const size = measure();
      send(msg.resumeIn(p.cwd, p.conversation, 'fork', size.cols, size.rows));
    });
  } else ask('Not resumed', reason === 'folder_missing' ? `${folder ?? 'Its folder'} is gone: not resumed.` : 'Nothing to resume: that conversation has no transcript.', undefined, { cancel: null });
}

/**
 * A Resume reuses the tab it came from (decided 2026-11-27, the user; D9 and D13 as changed): the
 * resumed session takes its place in the row, its chip and its pane (in another project's split
 * too), and is shown if the old one was. The old screen stays readable under Brief: its last screen
 * (the text on it) and its recovery brief, kept in memory for the new tab (`beforeOf`). The old
 * session goes from the supervisor once its brief is in (a Dismiss, done for the user). With no
 * tab of its own to reuse (a phone's Resume of one this window never had), a fresh tab.
 * `visible`: false for a Resume from the phone (the user is away): shown only in the old one’s place.
 */
function resumedTab(from: SessionId, info: SessionInfo, visible = true): void {
  const was = tabs.get(from);
  if (!was) {
    const tab = createTab(info);
    if (!visible && active) return follow(tab);
    activate(tab);
    send(msg.attach(info.session_id));
    tab.view.stream();
    return;
  }
  const screen = lastScreen(was.term);
  const shownBefore = shownTabs();
  const onScreen = isShown(was);
  const tab = createTab(info, was.chip);
  order.splice(order.indexOf(tab), 1);
  order.splice(order.indexOf(was), 0, tab);
  was.button.before(tab.button);
  // Its pane: the same one, Watch only or typing as it was. (Resumed in another folder, it is that
  // project's tab: the old one leaves its pane, and the new one is shown as a fresh tab is.)
  const same = tab.project === was.project;
  if (same) {
    const at = paneOf(split, was);
    if (split && at !== null) split = swapIn(split, at, tab);
    for (const [p, s] of parked) {
      const i = paneOf(s, was);
      if (i !== null) parked.set(p, swapIn(s, i, tab));
    }
  }
  const keys = active === was ? tab : active;
  if (same && active === was) active = tab;
  beforeOf.set(info.session_id, { from, screen, brief: null });
  removeTab(was);
  // Its brief first (a Claude tab's: its transcript), then its session goes; else at once.
  if (was.view.info.program === 'claude') {
    briefFor.set(from, info.session_id);
    send(msg.brief(from));
  } else send(msg.kill(from));
  if (!same && (visible || onScreen)) {
    activate(tab);
    send(msg.attach(info.session_id));
    tab.view.stream();
  } else if (same && onScreen && keys) {
    show(keys, shownBefore.filter((t) => t !== was), performance.now(), 'kaava:switch');
    send(msg.attach(info.session_id));
    tab.view.stream();
  } else follow(tab);
  syncSessions();
}

/** The text on `term`'s screen, its rows top to bottom, the blank ones at the end left out. */
function lastScreen(term: Terminal): string[] {
  const b = term.buffer.active;
  const rows: string[] = [];
  for (let y = 0; y < term.rows; y++) rows.push(b.getLine(b.viewportY + y)?.translateToString(true) ?? '');
  while (rows.length > 0 && rows[rows.length - 1].trim() === '') rows.pop();
  return rows;
}

/** A tab not shown, followed as a hidden one: paused when the supervisor pauses, else streamed. */
function follow(tab: Tab): void {
  const id = tab.view.info.session_id;
  if (pausing()) {
    send(msg.pause(id));
    tab.view.pause();
  } else {
    send(msg.attach(id));
    tab.view.stream();
  }
}

/** Claude tabs' links, by session (the supervisor's `link` messages). */
const links = new Map<SessionId, 'pending' | 'linked' | 'not_linked'>();
/** `watch_links` sent on this connection. */
let watchingLinks = false;
/** `watch_spy` sent on this connection (the Spy plan, Task 5). */
let watchingSpy = false;
/** `watch_reviews` sent on this connection (the review cards plan, Task 7). */
let watchingReviews = false;
/** `watch_usage` sent on this connection (the quota forecaster). */
let watchingUsage = false;
/** `watch_collisions` sent on this connection (the radar plan, Task 8). */
let watchingCollisions = false;
/**
 * What a Resume left under Brief on the tab it reused (D9 as changed 2026-11-27), by the resumed
 * session: the old session, its last screen's text, and its brief once it comes. In memory only.
 */
const beforeOf = new Map<SessionId, { from: SessionId; screen: string[]; brief: BriefInfo | null }>();
/** Old sessions whose brief is on its way, to the resumed session that keeps it. */
const briefFor = new Map<SessionId, SessionId>();
const kittySupported = (): boolean => features.includes(FEATURE_KITTY);
/**
 * Whether hidden tabs can be paused (FEATURE_PAUSE): then a hidden tab receives its output only
 * while it is light (so its terminal answers the app's queries), and is caught up after a heavy
 * stretch. Hidden tabs otherwise cost the UI a parse of all their output (a hidden flood: about a
 * third of a core).
 */
const pausing = (): boolean => features.includes(FEATURE_PAUSE);
/** The page is hidden: the window is minimized (visibility.ts). */
const pageHidden = (): boolean => document.visibilityState === 'hidden';
/**
 * The Keyboard Map API's `code` -> unshifted character for the current layout (kitty's base key:
 * keys.ts `browserLayout`), refreshed whenever the window gets focus (the layout may have changed).
 */
let layoutMap: ReadonlyMap<string, string> | null = null;
const refreshLayoutMap = (): void => {
  const keyboard = (navigator as Navigator & { keyboard?: { getLayoutMap?: () => Promise<ReadonlyMap<string, string>> } }).keyboard;
  keyboard?.getLayoutMap?.().then(
    (m) => {
      layoutMap = m;
    },
    () => {},
  );
};
refreshLayoutMap();
window.addEventListener('focus', refreshLayoutMap);
/** connecting: an attempt is under way; open: welcomed; down: nothing is (re)trying. */
let link: 'connecting' | 'open' | 'down' = 'down';
/** The next `sessions` reply is the first since start (or since the sessions ended). */
let firstRestore = true;
/** Spawns asked for while there was no connection; made after the next restore. */
let pendingSpawns: Program[] = [];
/**
 * What a supervisor that keeps state kept (its `state`), until the first restore has used it; and
 * whether this connection still waits for it before it asks for the list (the list that follows it
 * has the sessions kept for its tabs).
 */
let kept: { tabs: SavedTabs; layout: LayoutRecord | null } | null = null;
let awaitingState = false;
/** The first restore of a supervisor that keeps state is done: the layout is saved from now on. */
let layoutRestored = false;
/** This supervisor keeps state, and has said what it kept. */
const keepsState = (): boolean => features.includes(FEATURE_PERSIST) && (kept !== null || layoutRestored);
const policy = new ConnectionPolicy();

const send = (m: ClientMsg): void => {
  if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify(m));
};

// Repo watching (FEATURE_REPO; repo.ts): the supervisor watches the tabs' folders; the status bar
// shows the shown tab's. Synced whenever the tabs, the tab shown or the page's visibility change.
const repoWatch = new RepoWatch(send, store);
function syncRepos(): void {
  const live = order.filter((t) => !t.orphan).map((t) => ({ id: t.view.info.session_id, cwd: t.view.info.cwd ?? null }));
  repoWatch.sync(live, active && !active.orphan ? active.view.info.session_id : null, pageHidden());
}
const setStatus = (text: string): void => {
  statusEl.textContent = text;
  store.connection.value = text;
};
/** Dims the panes while input is not sent (reconnect.ts: dropped, not buffered). */
const setOffline = (offline: boolean): void => {
  panesEl.classList.toggle('offline', offline);
};

/**
 * A terminal that is never shown (`visibility: hidden`) but laid out like a visible pane: its fit
 * says what size a new tab will be, before the tab exists (spawnSize).
 */
const measurer = (() => {
  const pane = document.createElement('div');
  pane.className = 'pane measure';
  pane.setAttribute('aria-hidden', 'true');
  panesEl.appendChild(pane);
  const term = new Terminal({ ...TERMINAL_OPTIONS, scrollback: 0, disableStdin: true });
  const fit = new FitAddon();
  term.loadAddon(fit);
  term.open(pane);
  return { term, size: () => spawnSize(fit.proposeDimensions()) };
})();
const measure = measurer.size;

/** The font every terminal has (or is given when next shown): Windows Terminal's, once read. */
let terminalFont: TerminalFont = FALLBACK_FONT;

function giveFont(tab: Tab): void {
  tab.font = terminalFont;
  tab.term.options = fontOptions(terminalFont);
}

/**
 * The font `terminal_font` replied with. A new one goes to new tabs and the measure terminal (so
 * spawns are sized for it), and to the shown terminal, which is fitted once (its new size goes to
 * the PTY as any resize); hidden tabs are resized to the shown one in idle time, as after a layout
 * switch, and given the font itself when shown. The same font again does nothing.
 */
function applyTerminalFont(reply: unknown): void {
  // The same reply carries the profile's colour scheme (wt_scheme.rs): Customize says it, and it is
  // the terminal's colours when Windows Terminal's scheme is chosen.
  const schemes = schemesOf(reply);
  if (schemes) {
    store.wtSchemes.value = schemes;
    applyColors();
  }
  if (!isTerminalFont(reply)) return;
  store.terminalFont.value = reply;
  if (sameFont(reply, terminalFont)) return;
  terminalFont = reply;
  Object.assign(TERMINAL_OPTIONS, fontOptions(reply));
  measurer.term.options = fontOptions(reply);
  for (const t of shownTabs()) {
    giveFont(t);
    fitTab(t);
  }
  scheduleHiddenRefit();
}
/**
 * The terminal panel in the terminal's colours: a dark or light island (k-dark, k-light: the chrome
 * in it, the strip and the pane headers, takes that theme's tokens), and a Windows Terminal
 * scheme's own background (on the panel and the panes, so there is no seam).
 */
function paintPanel(): void {
  const scheme = colors.key.startsWith('wt:'); // a Windows Terminal scheme (resolveColors' key)
  for (const el of [terminalEl, panesEl]) {
    if (!el) continue;
    el.classList.toggle('k-dark', !colors.light);
    el.classList.toggle('k-light', colors.light);
    if (scheme) el.style.setProperty('--k-surface-terminal', String(colors.theme.background));
    else el.style.removeProperty('--k-surface-terminal');
  }
  store.terminalLight.value = colors.light;
}

function giveColors(tab: Tab): void {
  tab.colorsKey = colors.key;
  tab.term.options.theme = colors.theme;
}

/**
 * The colours for the choice and the theme on screen now: a change goes to new tabs, the panel and
 * the shown terminals at once; hidden tabs take them when next shown. The same colours again do
 * nothing (no option set, no redraw).
 */
function applyColors(): void {
  const next = resolveColors(store.terminalColors.peek(), store.theme.peek(), store.osDark.peek(), store.wtSchemes.peek());
  if (next.key === colors.key) return;
  colors = next;
  TERMINAL_OPTIONS.theme = next.theme;
  paintPanel();
  for (const t of shownTabs()) giveColors(t);
}

/** <html data-theme> (the choice) and data-scheme (what it shows; Auto by Windows), then the terminal's colours. */
function paintTheme(): void {
  const html = document.documentElement.dataset;
  html.theme = store.theme.peek();
  html.scheme = shownTheme(store.theme.peek(), store.osDark.peek());
  applyColors();
}

const readTerminalFont = (): void => {
  invoke<unknown>('terminal_font').then(applyTerminalFont, (err: unknown) => console.warn('could not read the terminal font', err));
};
readTerminalFont();
// Re-read when the window gets focus (not on a timer, no watcher): a font changed in Windows
// Terminal applies when the user comes back to Kaava.
window.addEventListener('focus', readTerminalFont);

const webglOps: WebglOps<Tab> = {
  holds: (tab) => tab.webgl !== null,
  load: (tab) => {
    try {
      const before = new Set(tab.pane.querySelectorAll('canvas'));
      const addon = new WebglAddon();
      addon.onContextLoss(() => {
        // xterm.js falls back to its DOM renderer; the next activation tries WebGL again.
        if (tab.webgl?.addon !== addon) return;
        tab.webgl = null;
        addon.dispose();
      });
      tab.term.loadAddon(addon);
      tab.webgl = { addon, canvases: [...tab.pane.querySelectorAll('canvas')].filter((c) => !before.has(c)) };
      return true;
    } catch (err) {
      console.warn('WebGL unavailable; using the DOM renderer', err);
      return false;
    }
  },
  release: (tab) => {
    const gl = tab.webgl;
    if (!gl) return;
    tab.webgl = null;
    gl.addon.dispose();
    loseContexts(gl.canvases);
  },
};

function createTab(info: SessionInfo, chipAs?: number): Tab {
  const existing = tabs.get(info.session_id);
  if (existing) return existing;
  const id = info.session_id;
  const project = bindersChunk?.keyOf(info) ?? store.model.add(info.cwd);

  const pane = document.createElement('div');
  pane.className = 'pane';
  panesEl.appendChild(pane);

  const term = new Terminal(TERMINAL_OPTIONS);
  const fit = new FitAddon();
  term.loadAddon(fit);
  term.loadAddon(new Unicode11Addon());
  term.unicode.activeVersion = '11';
  term.loadAddon(new WebLinksAddon(openLink));
  term.open(pane);
  const size = measure();
  term.resize(size.cols, size.rows); // the replay is drawn at the width the tab will have

  const view = new SessionView(
    info,
    {
      reset: () => term.write(FULL_RESET),
      write: (data, done) => {
        // A hidden tab's large frame (a snapshot drawn in the background) is parsed in slices, so
        // that it yields to the tab shown (slices.ts).
        if (typeof data === 'string' || data.length <= SLICE_BYTES || pane.classList.contains('active')) {
          term.write(data, done);
          return;
        }
        const slices = sliceAtLineEnds(data);
        slices.forEach((slice, i) => term.write(slice, i === slices.length - 1 ? done : undefined));
      },
      resize: (cols, rows) => term.resize(cols, rows),
    },
    (data) => send(msg.input(id, data)),
  );
  const resize = new ResizeSender((cols, rows) => send(msg.resize(id, cols, rows)));

  // Kitty's flag query is answered here (xterm.js knows no kitty), in order with xterm.js's own
  // replies. Registered before the reply guard, which xterm.js therefore asks first (main.test.ts
  // checks a replayed one is swallowed).
  term.parser.registerCsiHandler({ prefix: '?', final: 'u' }, (params) => view.onKittyQuery(params, kittySupported()));
  // Queries in a replay are swallowed in the parser (replyguard.ts), so every onData is input
  // (typed, composed, pasted, clicked) or a reply to live output: all of it goes to the session.
  guardReplies(term.parser, () => view.isReplaying);
  // Watch only (split.ts): what the user types, pastes, drops or clicks into a Watch-only pane is
  // not sent; the terminal's replies to the program's queries still are. xterm.js tells user input
  // apart (its core's `onUserInput` fires just before such an `onData`, and never for a reply).
  let userInput = false;
  (term as unknown as XtermInternals)._core?.coreService?.onUserInput?.(() => {
    userInput = true;
  });
  term.onData((data) => {
    const typed = userInput;
    userInput = false;
    if (typed && watchOnly(split, tab)) return;
    view.onData(data);
  });
  // xterm.js refits live during a drag; the PTY follows once the size settles (resize.ts). An
  // exited session has no console to resize (the server would answer "session N has exited").
  term.onResize(({ cols, rows }) => {
    if (view.info.alive && view.isAttached) resize.request(cols, rows);
  });

  // ConPTY asks for win32-input-mode with `CSI ? 9001 h` and clears it with `l`. Returning false
  // lets xterm.js handle the rest of the sequence as usual.
  term.parser.registerCsiHandler({ prefix: '?', final: 'h' }, (params) => {
    view.onPrivateMode(params, true);
    return false;
  });
  term.parser.registerCsiHandler({ prefix: '?', final: 'l' }, (params) => {
    view.onPrivateMode(params, false);
    return false;
  });

  const copySelection = (): void => {
    const text = term.getSelection();
    if (text) void navigator.clipboard.writeText(text);
    term.clearSelection();
  };
  const paste = (clipboard: string | null | undefined): void => {
    const text = pasteText(clipboard);
    if (text !== null) term.paste(text);
  };

  term.attachCustomKeyEventHandler((ev) => {
    const kitty = kittySupported() ? { flags: view.kittyFlags, cursorKeys: term.modes.applicationCursorKeysMode, layoutMap } : null;
    const decision = decideKey(ev, term.hasSelection(), view.win32, kitty, { split: split !== null });
    if ((decision.do === 'send' || decision.do === 'xterm') && ev.type === 'keydown' && !watchOnly(split, tab)) answered(tab);
    switch (decision.do) {
      case 'os': // no preventDefault: Windows acts on Alt+F4 / Alt+Space
        return false;
      case 'paste': // no preventDefault: the browser fires its paste event (handled below)
        return false;
      case 'copy':
        copySelection();
        ev.preventDefault();
        return false;
      case 'send':
        term.input(decision.data); // through onData, so the view scrolls to the bottom
        ev.preventDefault();
        ev.stopPropagation();
        return false;
      case 'none':
        ev.preventDefault();
        ev.stopPropagation();
        return false;
      case 'xterm':
        return true;
      case 'app': // Kaava's own key (appkeys.ts): carried out on the press, nothing to the PTY
        ev.preventDefault();
        ev.stopPropagation();
        if (ev.type === 'keydown') appAction(decision.action);
        return false;
    }
  });

  // Every paste (keyboard, or the browser's own) is filtered as Windows Terminal does before it
  // reaches xterm.js, which would otherwise paste it unfiltered: capture it above xterm's listeners.
  pane.addEventListener(
    'paste',
    (ev) => {
      ev.preventDefault();
      ev.stopImmediatePropagation();
      if (watchOnly(split, tab)) return; // Watch only: nothing pasted is sent
      answered(tab);
      paste(ev.clipboardData?.getData('text/plain'));
    },
    { capture: true },
  );
  // Watch only: nothing dropped on the pane reaches the terminal.
  for (const type of ['dragover', 'drop'] as const) {
    pane.addEventListener(
      type,
      (ev) => {
        // A tab dragged onto the pane is not input: it is shown there (below, on #terminal).
        if (!watchOnly(split, tab) || isTabDrag(ev)) return;
        ev.preventDefault();
        ev.stopImmediatePropagation();
      },
      { capture: true },
    );
  }
  // In a split, a press on the pane that does not type moves the keyboard there; on a Watch-only
  // pane it is refused (it says so for 2.5 s), and the press never reaches the terminal.
  pane.addEventListener(
    'mousedown',
    (ev) => {
      const at = paneOf(split, tab);
      if (!split || at === null || at === split.typing) return;
      if (split.locked[at]) {
        ev.preventDefault();
        ev.stopImmediatePropagation();
        refuseWatchOnly(at);
        return;
      }
      typeInPane(at);
    },
    { capture: true },
  );
  // Right-click copies the selection, or pastes, as in Windows Terminal (clipboard.ts).
  pane.addEventListener(
    'contextmenu',
    (ev) => {
      ev.preventDefault();
      const action = rightClickAction(ev, term.hasSelection(), term.modes.mouseTrackingMode !== 'none');
      if (action === 'app') return; // xterm.js reports the click to the app
      ev.stopImmediatePropagation();
      if (action === 'copy') copySelection();
      else if (watchOnly(split, tab)) refuseWatchOnly(paneOf(split, tab)!); // nothing pasted is sent
      else {
        answered(tab);
        navigator.clipboard.readText().then(paste, (err: unknown) => console.warn('could not read the clipboard', err));
      }
      term.focus();
    },
    { capture: true },
  );

  const button = document.createElement('button');
  button.className = 'tab';
  button.type = 'button';
  button.setAttribute('role', 'tab');
  const label = document.createElement('span');
  label.className = 'label';
  label.textContent = info.title;
  const close = document.createElement('span');
  close.className = 'close';
  close.textContent = '×';
  close.title = 'Kill session (click again to close an exited tab)';
  // Its terminal's chip: the lowest number free in its project (or the one a relaunch kept for it).
  const chipNo = chipAs ?? chipFor(order.filter((t) => t.project === project).map((t) => t.chip), kept?.layout?.chips?.[info.key ?? '']);
  const chip = document.createElement('span');
  chip.className = `chip c${chipColour(chipNo)}`;
  chip.textContent = String(chipNo);
  chip.setAttribute('aria-hidden', 'true');
  button.append(label, close);
  // An isolated session: the worktree marker and its branch (the whole name in its title).
  if (info.worktree) {
    const wt = document.createElement('span');
    wt.className = 'wt';
    wt.title = `Own copy: its own worktree, on branch ${info.worktree.branch}`;
    wt.innerHTML = `<svg class="i" viewBox="0 0 24 24" aria-hidden="true"><path d="${BRANCH}"/></svg>`;
    wt.append(` ${info.worktree.branch}`);
    label.after(wt);
  }
  // Started from a phone (the phone companion plan, "Decided 2026-11-27: start from phone").
  if (info.started_from) {
    const ph = document.createElement('span');
    ph.className = 'wt';
    ph.dataset.fromPhone = '';
    ph.title = `Started from phone (${info.started_from.device})`;
    ph.setAttribute('aria-label', ph.title);
    ph.textContent = 'Phone';
    label.after(ph);
  }
  // Its launch profile, when not Your environment (the adapters plan, AP7).
  if (info.profile) {
    const pf = document.createElement('span');
    pf.className = 'wt';
    pf.title = `Launch profile: ${info.profile.name}`;
    pf.textContent = info.profile.name;
    label.after(pf);
  }
  button.hidden = store.current.peek() !== null && project !== store.current.peek();
  // Dragged onto a pane, it is shown there; a right-click offers Show in pane 1 to 4.
  button.draggable = true;
  button.addEventListener('dragstart', (ev) => {
    ev.dataTransfer?.setData(TAB_DRAG, String(id));
    if (ev.dataTransfer) ev.dataTransfer.effectAllowed = 'move';
  });
  button.addEventListener('contextmenu', (ev) => {
    ev.preventDefault();
    const { clientX: x, clientY: y } = ev;
    store.overlay.value = { kind: 'tab', anchor: { top: y, bottom: y, left: x, right: x }, session: id };
  });
  tabsEl.appendChild(button);
  // The state glyph and word, kept by one signals effect on this same button.
  const unbindState = bindTabState(tabParts(button, info.program), store, id);
  // Its Peek: a pointer resting on it, or Space (peek.ts).
  // Not the tab shown, nor a restored one (no process, so no screen to peek: the supervisor would
  // refuse it).
  const unpeek = bindTabPeek(button, id, peekUi, () => {
    const info = tabs.get(id)?.view.info;
    return store.shown.peek() === id || !info || (info.restored !== undefined && !info.alive);
  }, rectOf);
  const unbind = (): void => {
    unbindState();
    unpeek();
  };
  button.prepend(chip);

  const tab: Tab = { view, term, fit, pane, button, webgl: null, resize, orphan: false, project, activity: false, unbind, drewOutput: false, font: terminalFont, fittedTo: { w: -1, h: -1 }, colorsKey: colors.key, chip: chipNo, inset: '' };
  // A snapshot is drawn at the size it was taken at; once it is, the tab shown is fitted to its
  // pane (xterm.js reflows it; the supervisor's engine does the same when the resize reaches it),
  // and the PTY is told at once if that changed the size. A hidden tab is fitted when shown.
  view.onSnapshotDrawn = (size) => {
    if (prefetching === tab) endPrefetch(tab);
    if (!isShown(tab)) return;
    fitTab(tab);
    if (view.info.alive && view.isAttached && (term.cols !== size.cols || term.rows !== size.rows)) resize.sendNow(term.cols, term.rows);
  };
  tabs.set(id, tab);
  order.push(tab);
  button.addEventListener('click', () => activate(tab));
  close.addEventListener('click', (e) => {
    e.stopPropagation();
    closeTab(tab);
  });
  store.feed({
    type: 'spawned', at: Date.now(), session: id, project, program: kindOf(info), title: info.title,
    ...(info.alive ? {} : { ended: { code: info.exit_code, ...(info.restored?.lost ? { lost: true } : {}) } }),
  });
  syncSessions();
  syncStrips(); // a collision that came before its tab (nothing to do while there is none)
  syncHeld(tab); // the radar's Hold (Task 6): a tab held before a reload says so
  return tab;
}

/** The close button (and the strip's Close tab): kills a live session; removes an ended tab. */
function closeTab(tab: Tab): void {
  if (tab.orphan) {
    removeTab(tab);
    return;
  }
  // On a live session, `exited` follows. On an exited one it is removed, with no reply.
  if (tab.view.info.alive) store.feed({ type: 'killedByUser', at: Date.now(), session: tab.view.info.session_id });
  send(msg.kill(tab.view.info.session_id));
  if (!tab.view.info.alive) removeTab(tab);
}

/**
 * What a supervisor that keeps state is told of the tabs and the layout (`save_layout`), at most
 * once per LAYOUT_SAVE_MS and only when it changed: the tabs in order (by session key, with their
 * project's folder), the preset, the split and the tab shown (state/persist.ts `LayoutRecord`).
 */
const LAYOUT_SAVE_MS = 300;
let layoutTimer: ReturnType<typeof setTimeout> | null = null;
let layoutSent = '';
function scheduleLayoutSave(): void {
  if (!layoutRestored || !features.includes(FEATURE_PERSIST) || layoutTimer !== null) return;
  layoutTimer = setTimeout(() => {
    layoutTimer = null;
    if (link !== 'open') return;
    const keyOf = (t: Tab): string | null => (t.orphan ? null : (t.view.info.key ?? null));
    const tabsNow: TabRecord[] = [];
    for (const t of order) {
      const key = keyOf(t);
      if (key === null) continue;
      const folder = store.model.get(t.project)?.folder ?? t.view.info.cwd;
      tabsNow.push({ position: tabsNow.length, session_key: key, ...(folder ? { project: folder } : {}) });
    }
    const splitRecord = (s: Split<Tab> | null): SplitRecord | null => {
      const panes = s ? s.panes.map(keyOf) : [];
      return s && panes.every((k) => k !== null) ? { arrangement: s.arrangement, panes: panes as string[], typing: s.typing, locked: [...s.locked] } : null;
    };
    const chips: Record<string, number> = {};
    for (const t of order) {
      const key = keyOf(t);
      if (key !== null) chips[key] = t.chip;
    }
    const record: LayoutRecord = { v: 1, preset: store.layout.peek(), split: splitRecord(split), shown: active ? keyOf(active) : null, chips };
    // The other projects' own presets and splits (the current one's are the two above).
    const projects: Record<string, ProjectLayout> = {};
    const here = store.current.peek();
    for (const [p, preset] of presets) if (p !== here) projects[p] = { preset };
    for (const [p, s] of parked) {
      const r = splitRecord(s);
      if (r) projects[p] = { ...projects[p], split: r };
    }
    if (Object.keys(projects).length > 0) record.projects = projects;
    bindersChunk?.save(record); // PB10: explicit binders' under `binders`
    const m = msg.saveLayout(STATE_CLIENT, tabsNow, record);
    const text = JSON.stringify(m);
    if (text === layoutSent) return;
    layoutSent = text;
    send(m);
  }, LAYOUT_SAVE_MS);
}

/** The store's copy of the session facts, in tab order (the chrome reads it). */
function syncSessions(): void {
  scheduleLayoutSave();
  store.sessions.value = order.map(
    (t): SessionFacts => ({
      id: t.view.info.session_id, title: t.view.info.title, program: kindOf(t.view.info), folder: t.view.info.cwd ?? null, project: t.project,
      alive: t.view.info.alive && !t.orphan, exitCode: t.view.info.exit_code, orphan: t.orphan,
      saveScreen: t.view.info.save_screen !== false, chip: t.chip, link: links.get(t.view.info.session_id), before: beforeOf.has(t.view.info.session_id),
      ...(t.view.info.worktree ? { worktree: t.view.info.worktree.branch } : {}),
      ...(t.view.info.key ? { key: t.view.info.key } : {}),
      ...(t.view.info.restored?.screen === 'saved' && t.view.info.restored.saved_at != null ? { savedAt: t.view.info.restored.saved_at } : {}),
    }),
  );
  syncRepos();
}

/** The tab row shows the current project's tabs only (the others are `hidden`). */
function filterTabs(): void {
  const project = store.current.peek();
  for (const t of order) t.button.hidden = project !== null && t.project !== project;
}

function setActivity(tab: Tab, on: boolean): void {
  tab.activity = on;
  tab.button.classList.toggle('activity', on);
}

/** The user typed or pasted into `tab`: that answers a session that needs you (status.ts `inputSent`). */
function answered(tab: Tab): void {
  if (store.status.peek().sessions.get(tab.view.info.session_id)?.state === 'needsYou') {
    store.feed({ type: 'inputSent', at: Date.now(), session: tab.view.info.session_id });
  }
}

/** Fits `tab`'s terminal to its pane (counted for the perf harness, K5). */
function fitTab(tab: Tab): void {
  counters.fit++;
  tab.fit.fit();
  tab.fittedTo = { w: tab.pane.clientWidth, h: tab.pane.clientHeight };
}

/** Whether `tab`'s pane is not the size it was last fitted at. */
const paneResized = (tab: Tab): boolean => tab.pane.clientWidth !== tab.fittedTo.w || tab.pane.clientHeight !== tab.fittedTo.h;

function removeTab(tab: Tab): void {
  strips?.forget(tab);
  tab.unbind();
  beforeOf.delete(tab.view.info.session_id);
  webglOps.release(tab);
  tab.resize.cancel();
  tab.term.dispose();
  tab.pane.remove();
  tab.button.remove();
  if (tabs.get(tab.view.info.session_id) === tab) tabs.delete(tab.view.info.session_id);
  order.splice(order.indexOf(tab), 1);
  store.feed({ type: 'removed', at: Date.now(), session: tab.view.info.session_id });
  syncSessions();
  // Out of another project's split too: it comes back without it.
  for (const [project, s] of parked) {
    const at = paneOf(s, tab);
    if (at === null) continue;
    const rest = removePaneAt(s, at);
    if (rest) parked.set(project, rest);
    else parked.delete(project);
  }
  const pane = paneOf(split, tab);
  if (split && pane !== null) {
    // The other panes' sessions stay on screen.
    leavePane(pane, shownTabs().filter((t) => t !== tab));
    return;
  }
  if (active === tab) {
    active = null;
    // The next tab of the same project; with none left, the project stays current with none shown.
    const next = order.find((t) => t.project === tab.project);
    if (next) activate(next);
    else showNothing(tab.project);
  }
}

/** Its supervisor is gone: the tab stays, as ended, until it is closed. */
function orphanTab(tab: Tab): void {
  tabs.delete(tab.view.info.session_id);
  tab.orphan = true;
  tab.resize.cancel();
  tab.view.onEnded();
  tab.button.classList.add('exited');
  syncSessions();
}

/** Whether `tab` is one of the current supervisor's tabs (not ended with a supervisor gone). */
const current = (tab: Tab | null): tab is Tab => tab !== null && !tab.orphan && tabs.get(tab.view.info.session_id) === tab;

/**
 * Shows `tab` (and makes its project current), timed as `measure` from now: `kaava:switch` for a
 * tab click, `kaava:project` for a project row. In a split (DESIGN §7b): a tab already in a pane
 * takes the keyboard there; one of the same project that is not on screen goes into the typing
 * pane. One of another project leaves the split parked as it is (`parked`), and brings back that
 * project's own split, if it left one: the tab takes the keyboard there if it is in it (unless its
 * pane is Watch only), else it goes into the typing pane.
 */
function activate(tab: Tab, measure = 'kaava:switch'): void {
  const clicked = performance.now();
  acpLink.shown.value = null; // a terminal on screen: no ACP tab over it
  const before = shownTabs();
  if (split) {
    const pane = paneOf(split, tab);
    if (pane !== null) {
      typeInPane(pane);
      return;
    }
    if (tab.project === split.panes[0].project) split = replacePane(split, split.typing ?? 0, tab);
    else {
      parked.set(split.panes[0].project, split);
      split = null;
    }
  }
  const own = split ? undefined : parked.get(tab.project);
  if (own) {
    parked.delete(tab.project);
    const at = paneOf(own, tab);
    split = at === null ? replacePane(own, own.typing ?? 0, tab) : (typeIn(own, at) ?? own);
    if (split.typing !== null) tab = split.panes[split.typing];
  }
  show(tab, before, clicked, measure);
}

/**
 * Puts `tab` on screen with the keyboard (with the split's other pane, if split), after `before`
 * was: what left the screen is paused, what came on is resumed (timed from `clicked` as
 * `measure`), and every tab on screen is fitted and keeps a WebGL renderer.
 */
function show(tab: Tab, before: readonly Tab[], clicked: number, measure: string): void {
  active = tab;
  scheduleLayoutSave();
  const shown = shownTabs();
  for (const t of order) {
    const on = shown.includes(t);
    t.pane.classList.toggle('active', on);
    t.button.classList.toggle('active', on);
    t.button.setAttribute('aria-selected', String(t === tab));
  }
  layoutPanes();
  if (strips?.size) syncStrips(); // a banner that changed while its pane was hidden (collisionStrip.ts)
  for (const t of shown) setActivity(t, false);
  store.model.setShown(tab.project, tab.view.info.session_id);
  if (store.current.peek() !== tab.project) enterProject(tab.project);
  store.shown.value = tab.view.info.session_id;
  feedShown();
  if (prefetching && shown.includes(prefetching)) {
    // Shown while its snapshot is drawn in the background: it streams on, as any tab shown.
    prefetching = null;
    clearTimeout(prefetchTimer);
    schedulePrefetch();
  }
  // A switch still waiting for its catch-up is over (the catch-up may never come: a pause dropped it).
  for (const t of order) t.view.onCaughtUp = undefined;
  for (const t of shown) {
    // A font that changed while it was hidden: given now that it is laid out (a hidden pane cannot
    // measure its cells), before the fit.
    if (!sameFont(t.font, terminalFont)) giveFont(t);
    // Colours that changed while it was hidden.
    if (t.colorsKey !== colors.key) giveColors(t);
    // WebGL before the fit: its cells are whole device pixels and the DOM renderer's are not, so
    // the two fit a pane to different sizes.
    if (!webglOps.holds(t)) webglOps.load(t);
  }
  releaseHiddenWebgl();
  // What came on screen is fitted (and resumed, below) first; what stays on screen is fitted after
  // that, and only if its pane changed size (opening a split halves the pane already shown; a tab
  // put into the typing pane leaves the other pane as it is).
  const came = shown.filter((t) => !before.includes(t));
  const stayed = shown.filter((t) => before.includes(t));
  for (const t of came) fitTab(t);
  let resumed = false;
  if (pausing() && link === 'open') {
    // A tab that left the screen is hidden: the supervisor streams it while its output is light
    // and holds it (to be caught up) while it is heavy; the tabs on screen stream. An ended
    // session writes nothing more: pausing it would save nothing, and cost a replay when shown.
    for (const t of before) if (!shown.includes(t)) pauseLeft(t);
    for (const t of shown) {
      if (current(t) && t.view.isPaused) {
        resume(t, clicked, measure);
        resumed ||= t === tab;
      }
    }
  }
  for (const t of stayed) if (paneResized(t)) fitTab(t);
  // A project switch to a tab that streams already (or has ended) is drawn by the next frame.
  if (!resumed && measure === 'kaava:project') {
    const id = tab.view.info.session_id;
    afterFrames(1, () => performance.measure(measure, { start: clicked, end: performance.now(), detail: { session: id, bytes: 0 } }));
  }
  focusTyping();
  sendFocus();
}

/**
 * `project` becomes current: its tabs in the row, and its own preset if one was chosen there
 * (applied before the panes coming on screen are fitted: no fit more than the switch's own).
 */
function enterProject(project: ProjectKey): void {
  store.current.value = project;
  filterTabs();
  const preset = presets.get(project);
  if (preset !== undefined && preset !== store.layout.peek()) {
    store.layout.value = preset;
    applyLayout(preset);
  }
}

/** The status model is told what is on screen: the tab shown, and the split's other panes beside it. */
function feedShown(): void {
  syncRepos();
  if (!active) return;
  const beside = shownTabs().filter((t) => t !== active).map((t) => t.view.info.session_id);
  store.feed({ type: 'shown', at: Date.now(), session: active.view.info.session_id, ...(beside.length ? { beside } : {}) });
}

/** The keyboard to the typing pane's terminal; nowhere while every pane is Watch only. */
function focusTyping(): void {
  if (split && split.typing === null) {
    const focused = document.activeElement;
    if (focused instanceof HTMLElement && panesEl.contains(focused)) focused.blur();
    return;
  }
  active?.term.focus();
}

/** The split's panes on the page (#panes, each pane's place, and the pane headers' `store.split`). */
function layoutPanes(): void {
  scheduleLayoutSave();
  if (split) {
    panesEl.dataset.split = split.arrangement;
    if (terminalEl) terminalEl.dataset.split = split.arrangement;
  } else {
    delete panesEl.dataset.split;
    if (terminalEl) delete terminalEl.dataset.split;
  }
  for (const t of order) {
    const pane = paneOf(split, t);
    for (let i = 0; i < 4; i++) t.pane.classList.toggle(`split-${'abcd'[i]}`, pane === i);
    // Its place: a box of the arrangement's 6 x 2 grid, under its header (split.ts `boxInset`), set
    // only when it changes: a show that leaves a pane where it was restyles nothing in it (K3).
    const inset = pane === null ? '' : boxInset(BOXES[split!.arrangement][pane], 'var(--k-size-pane-head)');
    if (t.inset !== inset) t.pane.style.inset = t.inset = inset;
    // The panes that do not type: their screens dimmed (fx.paneDim, a static opacity).
    t.pane.classList.toggle('dim', pane !== null && pane !== split!.typing);
    t.pane.classList.toggle('watch-only', watchOnly(split, t));
  }
  const notice = store.split.peek()?.notice ?? null;
  store.split.value = split
    ? {
        arrangement: split.arrangement,
        panes: split.panes.map((t, i) => ({ session: t.view.info.session_id, locked: split!.locked[i] })),
        typing: split.typing,
        notice,
      }
    : null;
}

/** The keyboard to pane `pane` (a click, Alt+Arrow): refused, with the notice, on a Watch-only pane. */
function typeInPane(pane: PaneIndex): void {
  if (!split) return;
  const next = typeIn(split, pane);
  if (!next) {
    refuseWatchOnly(pane);
    return;
  }
  split = next;
  const tab = split.panes[pane];
  active = tab;
  for (const t of order) t.button.setAttribute('aria-selected', String(t === tab));
  layoutPanes();
  store.model.setShown(tab.project, tab.view.info.session_id);
  store.shown.value = tab.view.info.session_id;
  feedShown();
  focusTyping();
  sendFocus();
}

let noticeTimer: ReturnType<typeof setTimeout> | undefined;
/** A press, a paste or Alt+Arrow on Watch-only pane `pane`: it says so for 2.5 s, and the keyboard stays. */
function refuseWatchOnly(pane: PaneIndex): void {
  const view = store.split.peek();
  if (view) store.split.value = { ...view, notice: pane };
  clearTimeout(noticeTimer);
  noticeTimer = setTimeout(() => {
    const v = store.split.peek();
    if (v) store.split.value = { ...v, notice: null };
  }, WATCH_NOTICE_MS);
  focusTyping();
}

/** The current project's tabs that can go into a pane, from the one after `from` on, wrapping around. */
function tabsAfter(from: Tab): Tab[] {
  const here = order.filter((t) => t.project === from.project && !t.orphan);
  const at = here.indexOf(from);
  return [...here.slice(at + 1), ...here.slice(0, Math.max(0, at))];
}

/**
 * `next` on screen with the keyboard where it says (or, while every pane is Watch only, on `keep`
 * if it stays on screen), after `before` was: what left is paused, what came is resumed.
 */
function showSplit(next: Split<Tab> | null, keep: Tab, before: readonly Tab[]): void {
  split = next;
  const typing = next && next.typing !== null ? next.panes[next.typing] : next && !next.panes.includes(keep) ? next.panes[0] : keep;
  show(typing, before, performance.now(), 'kaava:switch');
}

/**
 * Split ▾ and Alt+Shift+Plus / Minus: two to four panes (split.ts); null: one session. A pane more
 * takes the next tab of the project not on screen; a pane fewer lets the last ones go (the typing
 * pane's session stays). The same sessions in another arrangement: nothing paused or resumed, and
 * only a pane whose size changed is fitted again.
 */
function setSplit(arrangement: Arrangement | null): void {
  if (!active) return;
  if (arrangement === null) {
    if (split) showSplit(null, active, shownTabs());
    return;
  }
  if (active.orphan || split?.arrangement === arrangement) return;
  const next = arrange(split ?? openSplit(arrangement, active), arrangement, tabsAfter(active));
  if (!next) return;
  if (split && next.panes.length === split.panes.length) {
    split = next;
    layoutPanes();
    for (const t of shownTabs()) if (paneResized(t)) fitTab(t);
    return;
  }
  showSplit(next, active, shownTabs());
}

/**
 * Shows `tab` in pane `pane` (store.ts `showIn`): one on screen swaps with the one there (split.ts
 * `replacePane`); a pane past the last makes the split as big (the panes between take the
 * project's next tabs not on screen); pane 0 with no split shows it alone. A tab of another project
 * is shown first (with that project's own split, if it left one; this one's is kept for it).
 */
function showIn(tab: Tab, pane: PaneIndex): void {
  if (tab.project !== active?.project || (!split && pane === 0)) activate(tab);
  if ((!split && pane === 0) || !active || tab.orphan) return;
  let next: Split<Tab> | null = split ?? openSplit('side', active);
  if (pane >= next.panes.length) next = arrange(next, ARRANGEMENT_FOR[pane + 1], [tab, ...tabsAfter(active)]);
  if (next) showSplit(replacePane(next, pane, tab), active, shownTabs());
}

/** Pane `pane` Watch only, or not (its lock button, its ⋯ menu). */
function lockPane(pane: PaneIndex, locked: boolean): void {
  if (!split) return;
  split = setLocked(split, pane, locked);
  if (split.typing !== null && split.panes[split.typing] !== active) {
    typeInPane(split.typing);
    return;
  }
  layoutPanes();
  focusTyping();
}

/** Pane `pane` leaves the split (Remove from split, or its tab closed): the others stay on screen. */
function leavePane(pane: PaneIndex, before = shownTabs()): void {
  if (!split) return;
  const next = removePaneAt(split, pane);
  showSplit(next, split.panes[pane === 0 ? 1 : 0], before);
}

/** The tab left is hidden: paused, unless it has ended or does not stream. */
function pauseLeft(left: Tab | null): void {
  if (current(left) && left.view.isStreaming && left.view.info.alive) {
    send(msg.pause(left.view.info.session_id));
    left.view.pause();
  }
}

/** `project` becomes current with no tab shown (it has none yet, or its last one closed). */
function showNothing(project: ProjectKey): void {
  const left = shownTabs();
  if (split && split.panes[0].project !== project) parked.set(split.panes[0].project, split);
  split = null;
  layoutPanes();
  active = null;
  for (const t of order) {
    t.pane.classList.remove('active');
    t.button.classList.remove('active');
    t.button.setAttribute('aria-selected', 'false');
    t.view.onCaughtUp = undefined;
  }
  if (pausing() && link === 'open') for (const t of left) pauseLeft(t);
  releaseHiddenWebgl();
  enterProject(project);
  store.shown.value = null;
  store.feed({ type: 'visited', at: Date.now(), project });
  sendFocus();
  syncRepos(); // no tab shown: no repository in the bar
}

/** A project row: its last shown tab (or its first), or the project with none shown. */
function openProject(project: ProjectKey): void {
  if (active && active.project === project) {
    active.term.focus();
    return;
  }
  const last = store.model.lastShown(project);
  const tab = order.find((t) => t.project === project && t.view.info.session_id === last) ?? order.find((t) => t.project === project);
  if (tab) activate(tab, 'kaava:project');
  else showNothing(project);
}

/** Resumes the paused `tab`, now shown, and times it from `start` as the measure `name`. */
function resume(tab: Tab, start: number, name: string): void {
  timeSwitch(tab, start, name);
  // The PTY is told the pane's size before the resume: a snapshot then comes at that size, and
  // xterm.js only parses it (a fit after it would reflow every line it holds).
  if (tab.view.info.alive) tab.resize.sync(tab.term.cols, tab.term.rows);
  send(msg.resume(tab.view.info.session_id));
  tab.view.stream();
}

/**
 * The page hidden (the window minimized) pauses the tab shown, and shown again resumes it
 * (visibility.ts), timed as `kaava:restore`: from the page shown to its catch-up drawn.
 */
document.addEventListener('visibilitychange', () => {
  syncRepos(); // minimized: the supervisor runs nothing for this window's watches
  peekHub.setHidden(pageHidden()); // and peeks nothing
  for (const tab of shownTabs()) {
    if (!current(tab)) continue;
    const shown = { streaming: tab.view.isStreaming, paused: tab.view.isPaused, alive: tab.view.info.alive };
    const step = visibilityStep(pageHidden(), shown, pausing() && link === 'open');
    if (step === 'pause') {
      send(msg.pause(tab.view.info.session_id));
      tab.view.pause();
    } else if (step === 'resume') {
      resume(tab, performance.now(), 'kaava:restore');
    }
  }
});

let releaseQueued = false;
/**
 * Releases the WebGL renderers of the tabs not shown, two frames from now: by then xterm.js has
 * paused the tab just hidden (webgl.ts `releaseHidden`; at once, its replacement DOM renderer drew
 * every row of the hidden pane first: about 8 ms a switch). The tab shown then keeps its own.
 */
function releaseHiddenWebgl(): void {
  if (releaseQueued) return;
  releaseQueued = true;
  afterFrames(2, () => {
    releaseQueued = false;
    releaseAllBut(shownTabs(), order, webglOps);
  });
}

function afterFrames(n: number, fn: () => void): void {
  if (n === 0 || typeof requestAnimationFrame !== 'function') fn();
  else requestAnimationFrame(() => afterFrames(n - 1, fn));
}

let firstOutputMarked = false;
/**
 * The page's `kaava:first-output` mark, once: the first output a shown tab received, parsed and the
 * next frame drawn. The UI perf harness's `startup` case times the launch to it (Phase 1, E4).
 */
function markFirstOutput(tab: Tab): void {
  firstOutputMarked = true;
  // Once that output is parsed (its write is queued already), at the next frame. Nothing is
  // written to the terminal for it.
  const parsed = tab.term.onWriteParsed(() => {
    parsed.dispose();
    afterFrames(1, () => performance.mark('kaava:first-output'));
  });
}

/**
 * Measures a tab switch: from the click to its catch-up (or replay) parsed and the next frame
 * drawn, as a performance measure `name` (`kaava:switch`, or `kaava:restore` for the page shown
 * again; read with devtools, or over CDP).
 */
function timeSwitch(tab: Tab, start: number, name: string): void {
  tab.view.onCaughtUp = (bytes) => {
    tab.view.onCaughtUp = undefined;
    const drawn = (): void => {
      performance.measure(name, { start, end: performance.now(), detail: { session: tab.view.info.session_id, bytes } });
    };
    if (typeof requestAnimationFrame === 'function') requestAnimationFrame(drawn);
    else drawn();
  };
}

/**
 * Tells the supervisor which session is shown: its output goes first (protocol.ts, `focus`). In a
 * split, the typing pane's (the supervisor tells a spinner title's turn only for this one).
 */
function sendFocus(): void {
  const m = focusMsg(features, active && !active.orphan ? active.view.info.session_id : null);
  if (m) send(m);
}

/**
 * A new session in the current project's folder (none: the supervisor's default, the profile
 * folder); `isolated`: "New isolated session" (`spawnIsolated`).
 */
function spawn(kind: string, isolated = false, folder?: string, profile?: string, command?: ShellCommand): void {
  const project = store.current.peek();
  const cwd = folder ?? (project !== null ? store.model.get(project)?.folder : null) ?? '';
  if (isolated) {
    spawnIsolated(cwd);
    return;
  }
  // A shell profile's command (FEATURE_SHELL_COMMAND): offered only while connected to a supervisor
  // that lists the feature, so never queued, and never sent to one without it (it would start
  // PowerShell instead); a Claude tab never takes one.
  if (command) {
    const go = shellSpawn(features, link === 'open', kind, command);
    if (!go) return;
    const { cols, rows } = measure();
    if (cwd) store.recent.value = pushRecent(storage, cwd);
    send(msg.spawn('shell', cwd || null, cols, rows, profile, go));
    return;
  }
  // Another agent CLI (FEATURE_AGENTS): offered only while connected, so never queued.
  if (kind !== 'claude' && kind !== 'shell') {
    const { cols, rows } = measure();
    if (link === 'open') send(msg.spawnAgent(kind, cwd || null, cols, rows));
    return;
  }
  const program: Program = kind;
  if (cwd) store.recent.value = pushRecent(storage, cwd);
  if (link !== 'open') {
    // Made after the next restore; with nothing (re)trying, this starts a supervisor again.
    pendingSpawns.push(program);
    if (link === 'down') void connect('launch');
    return;
  }
  const { cols, rows } = measure();
  send(msg.spawn(program, cwd || null, cols, rows, profile));
}

/**
 * "New isolated session" (docs/research/2026-11-24-repo-safety.md, the user's decision 1): Claude
 * Code in its own worktree of the project's repository, `claude --worktree <name>`, which the
 * supervisor builds (the one flag Kaava adds, for this action only). A short name is asked for
 * first (none is fine); a cancel starts nothing. A refusal comes back as an `error` naming why.
 */
function spawnIsolated(cwd: string): void {
  if (!cwd || link !== 'open' || !features.includes(FEATURE_WORKTREE)) return;
  ask(
    'New isolated session',
    'New isolated session: Claude Code works in its own worktree of this repository, on a branch of its own.\n\nA short name for it (optional):',
    (c, name) => {
      if (c !== 'ok' || link !== 'open') return;
      store.recent.value = pushRecent(storage, cwd);
      const { cols, rows } = measure();
      send(msg.spawnIsolated(cwd, name.trim(), cols, rows));
    },
    { input: '' },
  );
}

/**
 * Kaava's own keys (DESIGN §9): Ctrl+Tab / Ctrl+Shift+Tab step through the current project's
 * tabs; Ctrl+Shift+J opens the attention queue at its newest Needs you (in the queue, the same key
 * moves to the next item: ui/Alerts.tsx). The pane keys wait for the split (Task 15).
 */
function appAction(action: AppAction): void {
  if (action === 'nextTab' || action === 'prevTab') {
    const project = store.current.peek();
    const next = stepTab(order.filter((t) => t.project === project), active, action === 'nextTab' ? 1 : -1);
    if (next && next !== active) activate(next);
    return;
  }
  if (action === 'splitSide' || action === 'splitStacked') {
    const next = keyArrangement(split?.arrangement ?? null, action === 'splitSide' ? 'plus' : 'minus');
    if (next) setSplit(next);
    return;
  }
  if (action.startsWith('inPane')) {
    if (split && active) showIn(active, Number(action.slice(6)) - 1);
    return;
  }
  if (action === 'paneLeft' || action === 'paneRight' || action === 'paneUp' || action === 'paneDown') {
    if (!split) return;
    const dir = action.slice(4).toLowerCase() as Direction;
    const to = nearestPane(split, split.typing, dir);
    if (to !== null) typeInPane(to);
    return;
  }
  if (action === 'compose' || action === 'start') {
    store.composer.summon();
    if (action === 'start') store.composer.startOpen.value = true;
    return;
  }
  if (action === 'attention') {
    const bell = document.querySelector('#topbar .bell');
    const r = bell?.getBoundingClientRect();
    const first = store.status.peek().queue.needsYou[0];
    store.overlay.value = { kind: 'queue', anchor: r ? { top: r.top, bottom: r.bottom, left: r.left, right: r.right } : null, tab: 'needsYou', ...(first ? { at: first.session } : {}) };
  }
}

/** The `sessions` reply after a welcome: the supervisor's list is the truth (restore.ts). */
/**
 * A supervisor that keeps state said what it kept: the window is placed, what localStorage still
 * holds is moved (state/persist.ts `migrate`), the recent folders and the paint cache follow the
 * supervisor, and (the first time) the list is asked for, with the kept tabs to restore it by.
 */
function onState(m: StateMsg): void {
  placer.placeOnce(m.window ?? null);
  store.restoreMode.value = m.restore_mode;
  store.retentionDays.value = m.retention_days;
  const local = {
    keys: (): string[] => {
      try {
        return Object.keys(localStorage);
      } catch {
        return [];
      }
    },
    get: (k: string): string | null => {
      try {
        return localStorage.getItem(k);
      } catch {
        return null;
      }
    },
  };
  if (firstLaunch(m)) tour.soon();
  // Quit Kaava's note, once: the launch after the window was first closed with sessions running.
  quitNote = m.settings.quit_note ?? null;
  if (quitNote === 'due') {
    store.quitNote.value = true;
    rememberQuitNote('seen');
  }
  // The Windows notification's switch is the supervisor's; an older build's (this window's
  // storage) is moved once, and goes.
  store.osNotify.value = m.settings.os_notify === 'on';
  const oldOsNotify = features.includes(FEATURE_OS_NOTIFY) ? local.get(OLD_OS_NOTIFY_KEY) : null;
  if (oldOsNotify !== null) {
    if (oldOsNotify === 'on' && m.settings.os_notify === undefined) actions.setOsNotify?.(true);
    try {
      localStorage.removeItem(OLD_OS_NOTIFY_KEY);
    } catch {
      /* storage unavailable */
    }
  }
  const move = migrate(local, m);
  for (const [k, v] of move.settings) send(msg.setSetting(k, v));
  for (const k of move.remove) {
    try {
      localStorage.removeItem(k);
    } catch {
      /* storage unavailable */
    }
  }
  for (const [k, v] of move.paint) {
    remember(k, v);
    if (k === THEME_KEY) actions.setTheme(storedTheme(() => v));
    if (k === AMBIENT_KEY) actions.setAmbient(storedAmbient(() => v));
  }
  // The recent folders are the supervisor's from now on (or once it has what was just sent).
  phoneStartLink.allowed.value = m.settings.phone_start === 'on';
  phoneStartLink.phoneOn.value = m.settings.phone === 'on';
  const recent = m.settings.recent_folders ?? move.settings.find(([k]) => k === 'recent_folders')?.[1];
  if (recent !== undefined) {
    keptRecent = recent;
    store.recent.value = loadRecent(storage);
  }
  if (!awaitingState) return;
  awaitingState = false;
  const layout = parseLayout(m.layout);
  kept = { tabs: { mode: m.restore_mode, tabs: m.tabs }, layout: layout ?? (move.preset ? { v: 1, preset: move.preset, split: null, shown: null } : null) };
  send(msg.list());
}

/** The live tab of session key `key`. */
const byKey = (key: string | null): Tab | undefined => (key === null ? undefined : order.find((t) => !t.orphan && t.view.info.key === key));

/**
 * A kept split, with the panes whose tabs came back (all of one project: `project`, else the first
 * pane's); fewer panes if some did not. Null: fewer than two came back.
 */
function keptSplit(r: SplitRecord, project?: ProjectKey): Split<Tab> | null {
  const panes = r.panes.map(byKey);
  const of = project ?? panes.find(Boolean)?.project;
  const back = panes.flatMap((t, i) => (t && t.project === of ? [i] : []));
  if (back.length < 2) return null;
  const typing = r.typing !== null && back.includes(r.typing) ? back.indexOf(r.typing) : null;
  const next: Split<Tab> = { arrangement: back.length === r.panes.length ? r.arrangement : ARRANGEMENT_FOR[back.length], panes: back.map((i) => panes[i]!), typing, locked: back.map((i) => r.locked[i]) };
  return typing === null && next.locked.includes(false) ? setLocked(next, next.locked.indexOf(false), false) : next;
}

/** The kept layout, once its tabs exist: the preset, the tab shown, the split, and each other project's own. */
function restoreLayout(record: LayoutRecord | null): void {
  if (!record) return;
  if (record.preset !== store.layout.peek()) {
    store.layout.value = record.preset;
    applyLayout(record.preset);
  }
  const shown = byKey(record.shown);
  const back = record.split ? keptSplit(record.split) : null;
  if (back) showSplit(back, back.panes[0], shownTabs());
  else if (shown) show(shown, shownTabs(), performance.now(), 'kaava:switch');
  const here = store.current.peek();
  if (here !== null) presets.set(here, record.preset);
  for (const [project, own] of bindersChunk?.entries(record) ?? Object.entries(record.projects ?? {})) {
    if (own.preset) presets.set(project, own.preset);
    const s = own.split && project !== here ? keptSplit(own.split, project) : null;
    if (s) parked.set(project, s);
  }
}

/**
 * A restored shell is running again (`reopen` -> `spawned`, the same id): its tab follows it (no
 * longer ended), and it is attached (shown) or paused (hidden) as any tab; its next `attached`
 * brings the old screen, the marker and the new prompt.
 */
function revive(tab: Tab, info: SessionInfo): void {
  tab.view.info = info;
  tab.button.classList.remove('exited');
  store.feed({ type: 'removed', at: Date.now(), session: info.session_id });
  store.feed({ type: 'spawned', at: Date.now(), session: info.session_id, project: tab.project, program: kindOf(info), title: info.title });
  syncSessions();
  // The attachment to the ended session goes first: the connection would take a new one for the
  // live session as a second attach.
  send(msg.detach(info.session_id));
  if (isShown(tab) || !pausing()) {
    send(msg.attach(info.session_id));
    tab.view.stream();
  } else {
    send(msg.pause(info.session_id));
    tab.view.pause();
  }
}

function restore(all: SessionInfo[]): void {
  // A closed project binder's sessions are kept for its reopen: no tab, and never removed here.
  const sessions = bindersChunk?.open(all) ?? all;
  const saved = firstRestore && kept ? kept : null;
  const plan = planRestore({ first: firstRestore, tabIds: [...tabs.keys()], sessions, pending: pendingSpawns, saved: saved?.tabs ?? null });
  firstRestore = false;
  pendingSpawns = [];
  for (const id of plan.orphan) {
    const tab = tabs.get(id);
    if (tab) orphanTab(tab);
  }
  for (const s of plan.create) createTab(s);
  // Kept sessions no tab shows: removed (a `kill` of an ended session).
  for (const id of plan.drop ?? []) send(msg.kill(id));
  if (saved) {
    kept = null;
    restoreLayout(saved.layout);
    layoutRestored = true;
  }
  if (!active) {
    // The current project's first tab; before any project is current, the first tab.
    const project = store.current.peek();
    const tab = project === null ? order[0] : order.find((t) => t.project === project);
    if (tab) activate(tab);
  }
  // A restored shell is continued under its saved screen, in its own tab (`reopen`; its `spawned`
  // has the same id): the tab shown first, the rest 100 ms apart, so they do not all start at once.
  const fresh = [...(plan.fresh ?? [])].sort((a, b) => Number(tabs.get(b.replaces) === active) - Number(tabs.get(a.replaces) === active));
  fresh.forEach((f, i) => {
    if (i === 0) send(msg.reopen(f.replaces));
    else setTimeout(() => send(msg.reopen(f.replaces)), i * 100);
  });
  // While the page is hidden even the tab shown is paused: showing the page resumes it.
  const shown = current(active) && !pageHidden() ? active.view.info.session_id : null;
  for (const id of plan.attach) {
    const view = tabs.get(id)?.view;
    const tab = tabs.get(id);
    if (pausing() && id !== shown && !(tab && split && isShown(tab) && !pageHidden())) {
      // A hidden tab: told of new output and of its end, caught up only when shown.
      send(msg.pause(id));
      view?.pause();
    } else {
      send(msg.attach(id));
      view?.stream();
    }
  }
  sendFocus(); // a new connection knows no focus yet
  // Once the tabs exist: the supervisor starts with what it last said about each session.
  if (features.includes(FEATURE_SIGNALS) && !watching) {
    watching = true;
    send(msg.watchSignals());
  }
  if (features.includes(FEATURE_AGENT_LINK) && !watchingLinks) {
    watchingLinks = true;
    // A plain shell tab's link was a Claude started in it, which may have ended while the
    // connection was down (its `not_linked` lost with it): forgotten; one still there is told again.
    for (const [id, t] of tabs) {
      if (t.view.info.program === 'shell' && !t.view.info.agent) links.delete(id);
    }
    send(msg.watchLinks());
  }
  if (features.includes(FEATURE_SPY) && !watchingSpy) {
    watchingSpy = true;
    send(features.includes(FEATURE_SPY_BATCH) ? spyMsg.watchSpyBatched() : spyMsg.watchSpy());
  }
  if (features.includes(FEATURE_COLLISIONS) && !watchingCollisions) {
    watchingCollisions = true;
    send(collisionMsg.watch());
  }
  if (features.includes(FEATURE_REVIEW) && !watchingReviews) {
    watchingReviews = true;
    send(reviewMsg.watch());
  }
  // The quota forecaster: a `usage` at once, then on each change (none while nothing changes).
  if (features.includes(FEATURE_USAGE) && !watchingUsage) {
    watchingUsage = true;
    send({ type: 'watch_usage' });
  }
  for (const program of plan.spawn) spawn(program);
  schedulePrefetch();
}

/**
 * After a restore (a reconnect included), the hidden tabs' snapshots are drawn in idle time, one
 * tab at a time, so that showing one later is only a catch-up. Only a tab that would otherwise
 * draw its snapshot when shown: hidden, paused, not attached on this connection (the supervisor
 * attaches a hidden tab by itself once its session writes a little, with a snapshot), alive, and
 * quiet since (a held tab, one that floods, is told of output with `activity` and would get a new
 * snapshot when shown anyway). Each is resumed at the size the tab shown has (every pane fits to
 * it), and paused again once its snapshot is parsed: a cost of one snapshot per tab, once.
 */
function schedulePrefetch(): void {
  if (prefetchQueued) return;
  prefetchQueued = true;
  whenIdle(() => {
    prefetchQueued = false;
    prefetchNext();
  });
}

/** Runs `fn` in idle time (within a second at the latest). */
function whenIdle(fn: () => void): void {
  if (typeof requestIdleCallback === 'function') requestIdleCallback(fn, { timeout: 1000 });
  else setTimeout(fn, 50);
}

/**
 * After a layout switch, the hidden tabs are fitted in idle time, one tab per idle callback, as
 * the prefetch draws their snapshots after a reconnect: each is resized to the size the tab shown
 * now has (every pane has the same size), so that showing it later reflows nothing. A tab still
 * attached hears of it as any resize (its PTY follows, debounced); a paused one is told when shown.
 */
function scheduleHiddenRefit(): void {
  if (refitQueued) return;
  refitQueued = true;
  whenIdle(() => {
    refitQueued = false;
    if (!active) return; // nothing shown: the next tab shown is fitted then
    const { cols, rows } = active.term;
    const tab = order.find((t) => t !== active && (t.term.cols !== cols || t.term.rows !== rows));
    if (!tab) return;
    counters.fit++;
    tab.term.resize(cols, rows);
    scheduleHiddenRefit();
  });
}

function prefetchNext(): void {
  if (prefetching || link !== 'open' || !pausing() || !features.includes(FEATURE_SNAPSHOT)) return;
  const tab = order.find((t) => !isShown(t) && current(t) && !prefetched.has(t) && t.view.isPaused && !t.view.isAttached && t.view.info.alive && !t.activity);
  if (!tab) return;
  prefetching = tab;
  prefetched.add(tab);
  const id = tab.view.info.session_id;
  const size = current(active) ? { cols: active.term.cols, rows: active.term.rows } : measure();
  tab.resize.sync(size.cols, size.rows);
  send(msg.resume(id));
  tab.view.stream();
  prefetchTimer = setTimeout(() => endPrefetch(tab), PREFETCH_TIMEOUT_MS);
}

/** The background draw of `tab` is over (its snapshot is parsed, or never came): paused again. */
function endPrefetch(tab: Tab): void {
  if (prefetching !== tab) return;
  prefetching = null;
  clearTimeout(prefetchTimer);
  if (!isShown(tab) && current(tab) && tab.view.isStreaming && link === 'open') {
    send(msg.pause(tab.view.info.session_id));
    tab.view.pause();
  }
  schedulePrefetch();
}

function dropSocket(): void {
  prefetching = null;
  prefetched = new WeakSet();
  clearTimeout(prefetchTimer);
  const ws = socket;
  socket = null; // its close event is now ignored
  ws?.close();
  for (const t of tabs.values()) t.view.onDetached();
}

function apply(step: Step): void {
  switch (step.do) {
    case 'retry':
      dropSocket();
      setOffline(true);
      setStatus(step.status);
      setTimeout(() => void connect(step.via), step.afterMs);
      break;
    case 'give-up':
      dropSocket();
      link = 'down';
      setStatus(step.status);
      break;
    case 'find':
      dropSocket();
      setOffline(true);
      setStatus(step.status);
      setTimeout(() => void connect('find'), step.afterMs);
      break;
    case 'ended':
      dropSocket();
      store.feed({ type: 'supervisorGone', at: Date.now() });
      for (const t of [...tabs.values()]) orphanTab(t);
      link = 'down';
      firstRestore = true;
      setOffline(false);
      setStatus(step.status);
      // A tab asked for while reconnecting is made by a new supervisor.
      if (pendingSpawns.length > 0) void connect('launch');
      break;
    case 'show':
      setStatus(step.status);
      break;
    case 'connect':
    case 'ignore':
      break;
  }
}

/** The state, or the list, once a welcome is taken (and, with binders, their first answers). */
function afterWelcome(): void {
  if (features.includes(FEATURE_PERSIST)) {
    // What it kept first (it places the window, and has the tabs): the list asked for after
    // it has the sessions kept for those tabs (protocol.ts, `persist`).
    awaitingState = true;
    send(msg.loadState(STATE_CLIENT));
  } else {
    // A supervisor that keeps no state: the window where Windows puts it, the list at once.
    placer.placeOnce(null);
    send(msg.list());
  }
}

function onServer(m: ServerMsg): void {
  bindersChunk?.told(m); // a close's flush, Resume all's answers
  switch (m.type) {
    case 'welcome':
      features = m.features ?? [];
      {
        // What this desktop reads (the change-request plan, CM-A1), before any watch below: the
        // plans then come in the new shape, not sent twice.
        const reads = clientFeaturesMsg(features);
        if (reads) send(reads);
      }
      profilesLink.on = features.includes(FEATURE_PROFILES);
      profilesLink.shell = features.includes(FEATURE_SHELL_COMMAND);
      modelLink.on = features.includes(FEATURE_PROJECT_MODEL);
      // The chips' words (each project's model and effort): every project with a setting.
      if (modelLink.on) send({ type: 'project_models' } as unknown as ClientMsg);
      offered.value = [];
      if (features.includes('agents')) send({ type: 'agents' });
      acpWelcome(features);
      pushLink.on = features.includes('push');
      // The Windows notification: the supervisor is told this build's identifier, and answers the
      // switch and the shortcut (`os_notify`).
      store.osNotifyOk.value = features.includes(FEATURE_OS_NOTIFY);
      if (store.osNotifyOk.peek()) askOsNotify();
      phoneStartLink.on = features.includes(FEATURE_PHONE_START);
      phoneStartLink.pairOn = features.includes('phone_pair');
      phoneStartLink.serveOn = features.includes('phone_serve');
      phoneStartLink.pushOn = features.includes('phone_push');
      newProjectLink.on = features.includes(FEATURE_PROJECT_CREATE);
      walkLink.on = features.includes(FEATURE_PLAN_FIND);
      store.isolation.value = features.includes(FEATURE_WORKTREE);
      store.conversationsOk.value = features.includes(FEATURE_CONVERSATIONS);
      reviewFeatures();
      repoWatch.reset(features.includes(FEATURE_REPO));
      store.composer.connect(send, features);
      usageFeatures();
      store.plans.connect(send, features); // the Build Map (the controller plan, M1.6)
      store.cos.connect(send, features); // the Chief of Staff's views
      connectRuns((m) => send(m as unknown as ClientMsg), features);
      connectTeams((m) => send(m as unknown as ClientMsg), features);
      syncRepos(); // the tabs a reconnect kept
      link = 'open';
      peekHub.reset(features.includes(FEATURE_PEEK));
      timelineLink.on = features.includes(FEATURE_TIMELINE);
      setOffline(false);
      apply(policy.welcome(m.supervisor_version, socketToken ?? ''));
      // Project binders: the first `binders` and `membership` before the state and the list, so
      // each tab is made in its binder's project (binders/Binders.ts `start`, bounded).
      if (features.includes(FEATURE_BINDERS)) {
        const ws = socket;
        void loadBinders()
          .then((c) => c.start(bindersHost))
          .then(() => ws === socket && afterWelcome());
      } else {
        bindersChunk?.stop();
        afterWelcome();
      }
      break;
    case 'sessions':
      restore(m.sessions);
      openLaunched(); // a click on a Windows notification started this launch for one of them
      break;
    case 'os_notify':
      store.osNotify.value = m.on;
      store.osShortcut.value = { shortcut: m.shortcut, message: m.message ?? null };
      break;
    case 'notify_open':
      // A click on a Windows notification: the window comes up (as Windows allows) at that tab.
      invoke('bring_to_front').catch(warnWindow);
      actions.activate(m.session_id);
      break;
    case 'agents':
      offered.value = m.list.filter((a) => a.installed && a.id !== 'claude' && a.kind !== 'acp').map((a) => a.id);
      acpLink.agents.value = m.list.filter((a) => a.kind === 'acp');
      break;
    case 'spawned': {
      // A restored shell continued (`reopen`): its own tab, alive again.
      const existing = tabs.get(m.session.session_id);
      if (existing && !existing.view.info.alive) {
        revive(existing, m.session);
        break;
      }
      // Replies to concurrent spawns may arrive in any order: match by id.
      const tab = createTab(m.session);
      activate(tab);
      send(msg.attach(m.session.session_id));
      tab.view.stream();
      break;
    }
    case 'attached': {
      // The reply to an attach, or an unsolicited resync: start over, the replay comes next.
      const tab = tabs.get(m.session.session_id);
      if (!tab) break;
      // FEATURE_SNAPSHOT: a snapshot taken at this size follows (protocol.ts: never with catch_up).
      const size = m.cols !== undefined && m.rows !== undefined && !m.catch_up ? { cols: m.cols, rows: m.rows } : undefined;
      const wasAlive = tab.view.info.alive;
      tab.view.onAttached(m.session, m.kitty_flags ?? 0, m.catch_up ?? false, size);
      syncHeld(tab); // the radar's Hold (Task 6): the supervisor's word for it
      tab.button.classList.toggle('exited', !m.session.alive);
      if (wasAlive !== m.session.alive) syncSessions();
      // The PTY is at the snapshot's size: the fit once it is drawn says whether to change it
      // (view.onSnapshotDrawn). An older supervisor's replay is drawn at the terminal's own size,
      // so the PTY is given that one.
      if (m.session.alive) {
        if (size) tab.resize.markSent(size.cols, size.rows);
        else tab.resize.sendNow(tab.term.cols, tab.term.rows);
      }
      break;
    }
    case 'kitty':
      tabs.get(m.session_id)?.view.onKitty(m.flags);
      break;
    case 'activity': {
      // A hidden (paused) tab has new output: shown on its button until it is shown.
      const tab = tabs.get(m.session_id);
      if (tab && !isShown(tab)) {
        setActivity(tab, true);
        store.feed({ type: 'activity', at: Date.now(), session: m.session_id });
      }
      break;
    }
    case 'exited': {
      const tab = tabs.get(m.session_id);
      if (tab?.view.onExited(m.exit_code)) {
        tab.button.classList.add('exited');
        tab.resize.cancel();
        store.feed({ type: 'exited', at: Date.now(), session: m.session_id, code: m.exit_code });
        syncSessions();
      }
      break;
    }
    case 'error':
      // A reused tab's old brief could not be built: its session goes all the same (its screen is kept).
      if (m.message.startsWith('brief') && briefFor.size > 0) {
        for (const old of briefFor.keys()) send(msg.kill(old));
        briefFor.clear();
        break;
      }
      // "New isolated session" refused (no repository, a synced or network folder…): said, and
      // nothing about the connection changes.
      if (m.message.startsWith('not isolated:')) {
        ask('No isolated session', `No isolated session: ${m.message.slice(14)}.`, undefined, { cancel: null });
        break;
      }
      if (awaitingState) {
        // `load_state` failed: the tabs come back as from a supervisor that keeps nothing.
        awaitingState = false;
        placer.placeOnce(null);
        send(msg.list());
      }
      apply(policy.error(m.message));
      break;
    case 'signals':
      if (tabs.has(m.session_id)) store.feed({ type: 'signals', at: Date.now(), session: m.session_id, signals: sessionSignals(m) });
      break;
    case 'state':
      onState(m);
      break;
    case 'resume_ready':
      // One click in the tab's own folder; asked first when it resumes elsewhere.
      if (m.start_folder) send(msg.resumeAgent(m.session_id, 'resume'));
      else confirmed(`Resume in ${m.folder}?`, () => send(msg.resumeAgent(m.session_id, 'resume')), byResume());
      break;
    case 'resume_refused':
      refusedResume(m.session_id, m.reason, m.live_session, m.folder);
      break;
    case 'resumed':
      // A Chief of Staff lead link follows its Resume (E2E run 2: lost with the old id and key).
      store.cos.resumed(m.from, m.session.session_id, m.session.key);
      // The composer's To follows it too (E2E run 3: the receipt row named a stale "Session 2").
      store.composer.to.value = store.composer.to.peek().map((t) => (t === m.from ? m.session.session_id : t));
      resumedTab(m.from, m.session);
      break;
    case 'phone_started': {
      // Started or resumed from the phone: its tab made, never shown by itself (the user is away).
      if (tabs.has(m.session.session_id)) break;
      resumedTab(m.from ?? -1, m.session, false);
      syncSessions();
      break;
    }
    case 'worktree_ignore': {
      // Claude Code's worktrees show as `?? .claude/` until the repository ignores them. That is an
      // edit to the user's repository: asked, once per repository (the supervisor asks no more
      // after either answer), once the new tab is drawn. Never changed without a yes.
      const path = m.path;
      // Unanswered (a click elsewhere): nothing sent, so it can be asked again.
      afterFrames(2, () =>
        ask(
          'Isolated sessions in .gitignore',
          `Claude Code keeps isolated sessions in .claude/worktrees/ inside ${path}.\n\nAdd .claude/worktrees/ to that repository's .gitignore, so they don't show as untracked files?\n\nOK adds that one line. Cancel leaves .gitignore as it is; Kaava won't ask again for this repository.`,
          (c) => c !== 'dismiss' && link === 'open' && send(msg.ignoreWorktrees(path, c === 'ok')),
        ),
      );
      break;
    }
    case 'brief': {
      // A reused tab's old session: its brief kept under the tab's Brief, and the session goes.
      const to = briefFor.get(m.session_id);
      if (to !== undefined) {
        briefFor.delete(m.session_id);
        const kept = beforeOf.get(to);
        if (kept) kept.brief = m.brief;
        send(msg.kill(m.session_id));
        break;
      }
      store.brief.value = { session: m.session_id, brief: m.brief };
      break;
    }
    case 'conversations':
      // For the picker (and the empty project's "Resume a conversation…"): in memory only.
      store.conversations.value = { cwd: m.cwd, list: m.conversations };
      break;
    case 'spy':
    case 'spies':
    case 'spy_detail':
      spyIn(m);
      break;
    case 'peek':
      peekHub.take(m);
      break;
    case 'link': {
      const moved = repoWatch.noteLink(m.session_id, m.link.cwd);
      // A plain shell tab's link is a Claude started in it (the supervisor's `shell_claude`):
      // `not_linked` is that Claude's end, the tab a shell again: no link to show (never a
      // lasting "Not linked", which is about a Claude tab's own pid file).
      const info = tabs.get(m.session_id)?.view.info;
      const plainShell = info?.program === 'shell' && !info.agent;
      const state = plainShell && m.link.state === 'not_linked' ? undefined : m.link.state;
      if (links.get(m.session_id) !== state) {
        if (state === undefined) links.delete(m.session_id);
        else links.set(m.session_id, state);
        syncSessions();
      } else if (moved) syncRepos();
      break;
    }
    case 'repo':
      repoWatch.onRepo(m);
      break;
    // The collision radar (state/collisions.ts). `touched_files` has no reader yet (the Isolate
    // preview's and the review's).
    case 'collision':
    case 'collision_cleared':
      takeCollision(m);
      break;
    case 'touched_files':
      break;
    // The review cards (review.ts).
    case 'review_mark':
    case 'reviewed':
    case 'review':
      takeReview(store, m, (e) => store.feed(e));
      break;
    // The timeline (timeline.ts): to the shown strip's chunk, or dropped.
    case 'timeline':
    case 'timeline_event':
    case 'timeline_at':
      timelineLink.sink?.(m);
      break;
    // Customize's timelines line (RV10): to its chunk while it is shown, or dropped.
    case 'timeline_keeps':
      keepsLink.sink?.(m);
      break;
    // The composer (FEATURE_COMPOSE; the controller plan, M1.3).
    case 'receipt':
      store.composer.receipt(m);
      // Isolate's prompt (Task 7): its receipts to the popover too.
      if (m.id.startsWith('isolate-')) bannerChunk?.isolateTake(m);
      break;
    // The radar's Isolate (FEATURE_ISOLATE; its plan, Task 7): the popover's.
    case 'isolate_plan':
    case 'isolate_refused':
    case 'isolated':
    case 'isolate_pending':
      bannerChunk?.isolateTake(m);
      break;
    // The radar's Interrupt (FEATURE_INTERRUPT; its plan, Task 6): the screen says "Interrupted";
    // a refusal says why, nothing having been typed.
    case 'interrupted':
      break;
    case 'interrupt_refused': {
      // Its words are the radar's views' (in with the banner's chunk, which says them).
      const banner = bannerChunk;
      if (banner) void import('./state/collisionViews').then((v) => banner.showNote(v.refusedWords(sessionTitle(m.session_id), m.reason)));
      break;
    }
    // The quota forecaster (FEATURE_USAGE).
    // Its words come from the `usage` chunk, loaded with the first one (then kept), in order.
    case 'usage':
    case 'statusline_snippet':
      if (store.usage.on.peek()) void loadUsage().then((c) => store.usage.on.peek() && (m.type === 'usage' ? c.take(store.usage, m.usage) : c.takeSnippet(store.usage, m.snippet)));
      break;
    // The Build Map (FEATURE_PLAN; the controller plan, M1.6).
    case 'plan':
    case 'plan_version':
    case 'plan_history':
    case 'plan_task_files':
    case 'plan_survey':
      store.plans.take(m);
      break;
    case 'cos':
      store.cos.take(m);
      break;
    case 'flushed':
      if (flushAsked) {
        flushAsked = false;
        invoke('end_session_flushed').catch(warnWindow);
      }
      break;
  }
}

async function connect(via: Via): Promise<void> {
  link = 'connecting';
  setStatus(policy.connecting(via));
  let conn: Connection | null;
  try {
    conn = await invoke<Connection | null>(via === 'launch' ? 'ensure_supervisor' : 'find_supervisor');
  } catch (err) {
    apply(policy.launchFailed(String(err)));
    return;
  }
  if (via === 'find') {
    const step = policy.found(conn?.token ?? null);
    if (step.do !== 'connect') {
      apply(step);
      return;
    }
  }
  if (!conn) return; // ensure_supervisor always returns one
  const { port, token } = conn;
  const ws = new WebSocket(`ws://127.0.0.1:${port}`);
  ws.binaryType = 'arraybuffer';
  socket = ws;
  socketToken = token;
  features = []; // until this supervisor's welcome says otherwise
  repoWatch.reset(false);
  store.composer.connect(null, []);
  store.plans.connect(null, []);
  store.cos.connect(null, []);
  connectRuns(null, []);
  connectTeams(null, []);
  watching = false;
  watchingLinks = false;
  watchingSpy = false;
  watchingReviews = false;
  watchingUsage = false;
  usageFeatures(); // none until the welcome
  watchingCollisions = false;
  store.collisions.value = NO_COLLISIONS; // the supervisor sends them all again on `watch_collisions`
  reviewFeatures(); // none until the welcome: every card closes and its mark goes
  peekHub.reset(false);
  ws.addEventListener('open', () => send(msg.hello(token)));
  ws.addEventListener('message', (ev) => {
    if (socket !== ws) return;
    if (typeof ev.data === 'string') {
      const m = parseServerMsg(ev.data);
      if (m) onServer(m);
      // Project binders' messages are the chunk's (FEATURE_BINDERS; binders/proto.ts checks them).
      else if (!bindersChunk?.take(ev.data) && !profilesLink.take?.(ev.data) && !modelLink.take?.(ev.data) && !pushLink.take?.(ev.data) && !runsLink.take?.(ev.data) && !teamsLink.take?.(ev.data) && !phoneStartLink.take?.(ev.data) && !newProjectLink.take?.(ev.data) && !walkLink.take?.(ev.data) && !takeAcp(ev.data)) console.warn('ignoring a malformed control message');
      return;
    }
    // The payload is a view into the frame: no copy, no per-byte work. Frames for a session with
    // no tab, or one not attached, are dropped.
    const frame = decodeOutput(ev.data as ArrayBuffer);
    if (!frame) return;
    const tab = tabs.get(frame.sessionId);
    if (!tab) return;
    tab.view.onOutput(frame.data);
    if (!firstOutputMarked && frame.data.length > 0 && isShown(tab)) markFirstOutput(tab);
    // Its first output while shown: no longer Starting (status.ts `output`). Once per tab, so
    // output frames do not otherwise touch the store.
    if (!tab.drewOutput && isShown(tab)) {
      tab.drewOutput = true;
      store.feed({ type: 'output', at: Date.now(), session: frame.sessionId });
    }
  });
  ws.addEventListener('close', () => {
    if (socket !== ws) return; // superseded, or already acted on
    if (quitting) return closeNow(); // the supervisor has gone, as asked: no other is looked for
    store.composer.connect(null, []); // nothing can be sent until a welcome says so again
    store.plans.connect(null, []);
    store.cos.connect(null, []);
    connectRuns(null, []);
  connectTeams(null, []);
    apply(policy.closed());
  });
}

/** The layout preset, and whether the sidebar is collapsed, on #app (its grid reads both). */
function applyLayout(layout: Layout): void {
  if (!appEl) return;
  appEl.dataset.layout = layout;
  appEl.dataset.sidebar = store.collapsed.peek() ? 'collapsed' : 'full';
}

/**
 * The first-run tour (src/tour): its chunk imported only when it shows, on a first launch or from
 * Customize. Its dismissal writes `tour_seen`, once; a window gone (a test's) drops its timer.
 */
const tour = tourGate(
  store,
  focusTyping,
  loadTour,
  // Only a supervisor that keeps state starts the tour (its State) or offers it (Customize).
  () => (send(msg.setSetting(TOUR_SEEN, '1')), link === 'open'),
  (fn) => whenIdle(() => tabsEl.isConnected && fn()),
);

/** What this connection's supervisor offers the usage meter (none before its welcome). */
function usageFeatures(): void {
  const u = store.usage;
  u.on.value = features.includes(FEATURE_USAGE);
  u.interrupt.value = features.includes(FEATURE_INTERRUPT);
  if (!u.on.peek()) {
    u.state.value = null;
    u.view.value = null;
    u.snippet.value = null;
    u.toast.value = null;
  }
}

/** Sends a usage message, only to a supervisor that lists `feature`, while the link is open. */
const sendUsage = (feature: string, m: ClientMsg): void => {
  if (link === 'open' && features.includes(feature)) send(m);
};

/** What the binders' chunk is lent (binders/Binders.ts `Host`). */
const bindersHost = { store, send, order, parked, presets, activate, isShown, filterTabs, syncSessions, removePane: leavePane, createTab, removeTab, closeTab, restoreLayout, openProject };

const actions: Actions = {
  showTour: () => tour.run(),
  activate: (id) => {
    const tab = order.find((t) => t.view.info.session_id === id);
    if (tab) activate(tab);
  },
  spawn,
  kill: (id) => {
    const tab = tabs.get(id);
    if (!tab || !tab.view.info.alive) return;
    store.feed({ type: 'killedByUser', at: Date.now(), session: id });
    send(msg.kill(id));
  },
  close: (id) => {
    const tab = order.find((t) => t.view.info.session_id === id);
    if (tab) closeTab(tab);
  },
  openProject,
  openFolder: (folder) => {
    const f = folder.trim();
    if (!f) return;
    const project = store.model.add(f);
    store.recent.value = pushRecent(storage, f);
    // With binders, a project of its own that stays listed (binders/Binders.ts `adopt`): the next
    // + adds another rather than replacing this one.
    const to = bindersChunk?.adopt(f);
    if (to !== null) openProject(to ?? project);
  },
  pickFolder: () => invoke<string | null>('pick_folder', { start: store.recent.peek()[0] ?? null }).catch((err: unknown) => (warnWindow(err), null)),
  focusTerminal: () => focusTyping(),
  refit: () => {
    for (const t of shownTabs()) fitTab(t);
    scheduleHiddenRefit();
  },
  setLayout: (layout) => {
    // The current project's own preset from now on (DESIGN §4).
    const project = store.current.peek();
    if (project !== null && presets.get(project) !== layout) {
      presets.set(project, layout);
      scheduleLayoutSave();
    }
    if (store.layout.peek() === layout) return;
    store.layout.value = layout;
    if (layoutRestored) scheduleLayoutSave();
    else {
      try {
        localStorage.setItem(LAYOUT_KEY, layout);
      } catch {
        /* storage unavailable: the preset lasts for this run */
      }
    }
    // Instant (DESIGN §4): the grid changes now (every pane on screen changes size), and each
    // terminal on screen is fitted once.
    applyLayout(layout);
    for (const t of shownTabs()) fitTab(t);
    scheduleHiddenRefit();
  },
  setSplit,
  showIn: (id, pane) => {
    const tab = order.find((t) => t.view.info.session_id === id);
    if (tab) showIn(tab, pane);
  },
  typeIn: (pane) => typeInPane(pane),
  lockPane,
  removePane: (pane) => leavePane(pane),
  spyDetail: (session, child) => {
    store.spyDetail.value = null;
    if (link === 'open' && features.includes(FEATURE_SPY)) send(spyMsg.spyDetail(session, child));
  },
  // The theme and the ambient light are CSS (tokens.css by `data-scheme`, shell.css by
  // `data-ambient`): nothing is refitted. The terminal's colours follow the theme with Match theme.
  setTheme: (theme: Theme) => {
    store.theme.value = theme;
    remember(THEME_KEY, theme); // the paint cache
    if (keepsState() && link === 'open') send(msg.setSetting('theme', theme));
    paintTheme();
  },
  // Choose conversation…: Kaava's own picker where it can be, else Claude's (`claude --resume`).
  resume: (id: SessionId, choose: boolean, anchor?: Rect) => {
    if (!choose) send(msg.resumeCheck(id));
    else if (!pickFor(id, anchor)) send(msg.resumeAgent(id, 'choose'));
  },
  listConversations: (folder: string) => {
    if (link === 'open' && features.includes(FEATURE_CONVERSATIONS)) send(msg.conversations(folder));
  },
  resumeConversation: (folder: string, id: string, from?: SessionId) => {
    if (from !== undefined) {
      picked.set(from, id);
      send(msg.resumePicked(from, 'resume', id));
      return;
    }
    pickedIn = { cwd: folder, conversation: id };
    const size = measure();
    send(msg.resumeIn(folder, id, 'resume', size.cols, size.rows));
  },
  // A live tab a Resume reused: the old session's screen and brief (kept); else its own brief.
  openBrief: (id: SessionId) => {
    const kept = beforeOf.get(id);
    if (kept && tabs.get(id)?.view.info.alive) store.brief.value = { session: kept.from, brief: kept.brief ?? { saved: true }, screen: kept.screen, before: true };
    else send(msg.brief(id));
  },
  setTerminalColors: (choice: TerminalColors) => {
    store.terminalColors.value = choice;
    remember(TERMINAL_COLORS_KEY, choice);
    applyColors();
  },
  dismissClaudeHint: () => {
    store.claudeHintDismissed.value = true;
    remember(CLAUDE_HINT_KEY, 'off');
  },
  minimize: () => void appWindow?.minimize().catch(warnWindow),
  toggleMaximize: () => void appWindow?.toggleMaximize().catch(warnWindow),
  closeWindow: () => {
    // The first close while sessions run: the note is remembered, for the next launch to show
    // (the window is never held up for it: the setting goes with the flush, and it closes now).
    if (quitNote === null && liveSessions() > 0) rememberQuitNote('due');
    // The window goes (the sessions run on): their screens are saved first.
    flushScreens();
    void appWindow?.close().catch(warnWindow);
  },
  quit: (how) => {
    if (how === 'keep' || link !== 'open') {
      if (how === 'keep') {
        rememberQuitNote('seen'); // the sessions were left running knowingly: no note
        flushScreens();
      }
      closeNow();
      return;
    }
    quitting = true;
    store.quitting.value = true;
    send(msg.shutdown());
    setTimeout(closeNow, QUIT_WAIT_MS);
  },
  setAmbient: (on) => {
    store.ambient.value = on;
    document.documentElement.dataset.ambient = on ? 'on' : 'off';
    remember(AMBIENT_KEY, on ? 'on' : 'off'); // the paint cache
    if (keepsState() && link === 'open') send(msg.setSetting('ambient', on ? 'on' : 'off'));
  },
  setOsNotify: (on) => {
    if (!store.osNotifyOk.peek() || link !== 'open') return;
    store.osNotify.value = on;
    send(msg.setSetting('os_notify', on ? 'on' : 'off'));
  },
  osNotifyStatus: () => askOsNotify(),
  osNotifyShortcut: (create) => {
    const ws = socket;
    void launch.then((l) => {
      if (ws === socket && link === 'open' && typeof l?.identifier === 'string') send(msg.osNotifyShortcut(l.identifier, create));
    });
  },
  setRestoreMode: (mode) => {
    if (store.restoreMode.peek() === null || store.restoreMode.peek() === mode) return;
    store.restoreMode.value = mode;
    if (link !== 'open') return;
    send(msg.setSetting('restore_mode', mode));
    // A mode that restores no screens keeps none (as Windows Terminal's persistedLayout).
    if (mode !== 'tabs_and_screens') send(msg.clearSaved());
  },
  setSaveScreen: (id, on) => {
    const tab = tabs.get(id);
    if (!tab || link !== 'open') return;
    tab.view.info.save_screen = on ? undefined : false;
    send(msg.setSaveScreen(id, on));
    syncSessions();
  },
  clearSaved: (id) => {
    if (link !== 'open' || !keepsState()) return;
    if (id !== undefined) {
      send(msg.clearSaved(id));
      return;
    }
    const at = document.querySelector('[data-clear-saved]');
    confirmed('Clear every saved screen? The tabs stay; their last screens are deleted.', () => link === 'open' && send(msg.clearSaved()), at ? rectOf(at) : null);
  },
  feed: (event) => store.feed(event),
  // The collision radar (state/collisions.ts): Not now is the supervisor's to clear (it answers
  // `collision_cleared`, dismissed); Show both splits the two, the second Watch only.
  dismissCollision: (ids) => {
    if (link === 'open' && features.includes(FEATURE_COLLISIONS)) for (const id of ids) send(collisionMsg.dismiss(id));
  },
  showBoth: (a, b) => showBoth(a, b),
  // The review cards (review.ts): one card open at a time; Approve once (the card guards it too).
  // `review.on` only while this connection's supervisor offers them (`send` drops what a closed
  // socket can't take).
  reviewOpen: (id) => {
    const r = store.review;
    if (!r.on.peek()) return;
    const was = r.open.peek();
    if (was === id) return;
    const now = Date.now();
    const shown = r.current.peek();
    if (was !== null) {
      if (shown?.session === was) keepReview(was, shown.review, now);
      send(reviewMsg.close(was));
    }
    // A card seen within REVIEW_KEEP_MS draws its last review at once (V6), the new one when it comes.
    const kept = keptReview(id, now);
    r.current.value = kept ? { session: id, review: kept } : null;
    r.open.value = id;
    send(reviewMsg.open(id));
  },
  reviewClose: (id) => {
    const r = store.review;
    if (r.open.peek() !== id) return;
    const shown = r.current.peek();
    if (shown?.session === id) keepReview(id, shown.review, Date.now());
    r.open.value = null;
    r.current.value = null;
    send(reviewMsg.close(id));
  },
  reviewApprove: (id) => {
    const r = store.review;
    if (!r.on.peek() || r.approving.peek() === id) return;
    r.approving.value = id;
    send(reviewMsg.approve(id));
  },
  // The quota forecaster (usage.ts): each a click of the user's, never an action of Kaava's own.
  // The forecaster's Interrupt and Hold go the radar's way (its plan, Task 6): Interrupt asks once
  // per session (Q9), Hold shows the tab's Held chip. Both need FEATURE_INTERRUPT.
  usageSend: (m) => (m.type === 'interrupt' ? askThenInterrupt(m.session_id) : m.type === 'set_hold' ? setHold(m.session_id, m.on) : sendUsage(FEATURE_USAGE, m)),
  lowerEffort: (id) => {
    // The composer to this one Claude tab with `/effort low` in the field, shown and editable: the
    // user sends it (or not). Kaava never types it.
    if (!features.includes(FEATURE_COMPOSE) || tabs.get(id)?.view.info.program !== 'claude') return;
    suggestLowerEffort(store.composer, id);
  },
  // Team controls' Interrupt (the controller plan, M3.2): its two taps were the confirmation, so no
  // question here; each tab's Esc goes the radar's way (the supervisor types it into a Working one only).
  interruptMany: (ids) => {
    if (link !== 'open' || !features.includes(FEATURE_INTERRUPT)) return;
    for (const id of ids) send(radarActionMsg.interrupt(id));
  },
  copyText: (text) => void navigator.clipboard.writeText(text).catch((err: unknown) => console.warn('could not copy', err)),
  openUrl: (url) => void openUrl(url).catch((err: unknown) => console.warn('could not open the link', err)),
  askForChanges: (id, resume) => {
    // Never a shell: the card offers it on agent tabs only, and the composer's own checks (MC2) hold.
    if (store.review.ask.peek() && tabs.get(id)?.view.info.program === 'claude') openComposer?.(id, resume);
  },
};

// ---- Peek and the preview grid (the Spy plan, Task 6; peek.ts, ui/PeekLayer.tsx, ui/Peek.tsx) ----
// The hub asks the supervisor for the screens the chrome shows, and nothing while none is shown or
// the window is minimized. The popover is a layer of its own over the window; the grid sits under
// the stage. Both load their chunk on first use.
const peekHub = new PeekHub(send);
const peekUi = new PeekUi(peekHub, document, {
  read: () => {
    try {
      return localStorage.getItem('kaava.previews');
    } catch {
      return null;
    }
  },
  write: (v) => {
    try {
      localStorage.setItem('kaava.previews', v);
    } catch {
      // not remembered: the grid is still on for this run
    }
  },
});
actions.peek = peekUi;
{
  // A Peek never covers the shown terminal while it needs you (any pane of a split).
  const avoid = (): ReturnType<typeof rectOf> | null => {
    const ids = store.split.peek()?.panes.map((p) => p.session) ?? [store.shown.peek()];
    const needs = ids.some((id) => id !== null && store.status.peek().sessions.get(id)?.state === 'needsYou');
    const el = document.getElementById('terminal');
    return needs && el ? rectOf(el) : null;
  };
  const props = { store, actions, ui: peekUi, theme: () => colors.theme, avoid };
  // The timeline's popover is drawn as a Peek is: the same theme, the same terminal kept clear.
  timelineLink.send = send;
  profilesLink.send = (m) => send(m as unknown as ClientMsg);
  pushLink.send = profilesLink.send;
  phoneStartLink.send = (key, value) => send(msg.setSetting(key, value));
  phoneStartLink.raw = profilesLink.send;
  acpLink.send = (m) => send(m as unknown as ClientMsg);
  timelineLink.theme = props.theme;
  timelineLink.avoid = avoid;
  const layer = document.createElement('div');
  layer.id = 'peek-layer';
  document.body.append(layer);
  render(h(PeekLayer, props), layer);
  const grid = document.createElement('div');
  grid.id = 'previews';
  grid.className = 'previews';
  document.querySelector('.work')?.append(grid);
  render(h(GridLayer, props), grid);
}

// Under 960 px the sidebar collapses (DESIGN §3); the window's resize refits the terminal anyway.
const narrowQuery = typeof window.matchMedia === 'function' ? window.matchMedia('(max-width: 959.98px)') : null;
store.narrow.value = narrowQuery?.matches ?? false;
narrowQuery?.addEventListener?.('change', (e) => {
  store.narrow.value = e.matches;
  applyLayout(store.layout.peek());
});
applyLayout(store.layout.peek());
// The window has no native frame (plan Task 11): the caption's middle button follows whether it is
// maximized, asked once and again after each resize (a maximize and a restore each resize it).
const followMaximized = (): void => {
  appWindow?.isMaximized().then((m) => {
    store.maximized.value = m;
  }, warnWindow);
};
followMaximized();
appWindow?.onResized(followMaximized).catch(warnWindow);
// A right-click on the title bar's drag region opens the window's system menu at the cursor, as
// Windows Terminal does (lib.rs `system_menu`); a right-click on a control in it does nothing.
document.querySelector('#topbar')?.addEventListener('contextmenu', (ev) => {
  if (!isDragRegion(ev.target)) return;
  ev.preventDefault();
  invoke('system_menu').catch(warnWindow);
});
store.osDark.value = darkQuery?.matches ?? true;
paintPanel();
// The theme on <html> (tokens.css reads the one shown: Auto resolved here), before anything is drawn.
paintTheme();
darkQuery?.addEventListener?.('change', (e) => {
  store.osDark.value = e.matches;
  paintTheme();
});
window.addEventListener('focus', () => store.feed({ type: 'windowFocus', at: Date.now(), focused: true }));
window.addEventListener('blur', () => store.feed({ type: 'windowFocus', at: Date.now(), focused: false }));
mountChrome(store, actions);
// The one chunk preloaded (K7): the alerts' CSS (ui/alerts-css.ts: the toast's and the attention
// queue's), once, in the first idle time after startup. A toast must rise styled, and alerts are
// common; every other lazy chunk loads when its feature is first used.
whenIdle(() => void loadAlertsCss());
// The window or the chrome's grid changed the panes' size: each terminal on screen whose pane is
// not the size it was fitted at is fitted, once per size (a layout switch has fitted it already).
new ResizeObserver(() => {
  for (const t of shownTabs()) if (paneResized(t)) fitTab(t);
}).observe(panesEl);
// A tab dragged onto a pane (its header or its screen) is shown there (`showIn`); with no split,
// onto the terminal. The pane it would go to is outlined while it is over it.
/** The pane under `target` a dropped tab would be shown in, or null. */
function dropTarget(target: EventTarget | null): PaneIndex | null {
  const el = target instanceof Element ? target : null;
  const cell = el?.closest<HTMLElement>('[data-pane]');
  if (cell) return Number(cell.dataset.pane);
  const pane = el?.closest('.pane');
  const tab = pane ? order.find((t) => t.pane === pane) : undefined;
  return tab && isShown(tab) ? (paneOf(split, tab) ?? 0) : null;
}
let dropOn: HTMLElement | null = null;
const markDrop = (el: HTMLElement | null): void => {
  if (dropOn === el) return;
  dropOn?.classList.remove('drop');
  dropOn = el;
  el?.classList.add('drop');
};
terminalEl?.addEventListener('dragover', (ev) => {
  const at = isTabDrag(ev) ? dropTarget(ev.target) : null;
  markDrop(at === null ? null : ((split ? split.panes[at] : active)?.pane ?? null));
  if (at === null) return;
  ev.preventDefault();
  ev.dataTransfer!.dropEffect = 'move';
});
terminalEl?.addEventListener('dragleave', (ev) => {
  if (!terminalEl.contains(ev.relatedTarget as Node | null)) markDrop(null);
});
terminalEl?.addEventListener('drop', (ev) => {
  markDrop(null);
  const at = isTabDrag(ev) ? dropTarget(ev.target) : null;
  if (at === null) return;
  ev.preventDefault();
  actions.showIn(Number(ev.dataTransfer!.getData(TAB_DRAG)), at);
});
void connect('launch');

// ---- The Spy (the Spy plan, Task 5): what each linked Claude tab's agents are doing. ----
// spyFeed paces the store's updates: a state change within 250 ms, counts and calls once a second
// for every session together (each update repaints the rail). A child that did not change keeps
// its object, so the rail does not render it again. Its chunk loads with the first `spy` (each
// `spy` waits for it in order: one promise).
const takeSpy = import('./spyFeed').then((m) => m.spyFeed(store, (id) => tabs.has(id), undefined, batch));

function spyIn(m: SpyServerMsg): void {
  if (m.type === 'spy_detail') {
    store.spyDetail.value = { session: m.session_id, child: m.child, tools: m.tools };
    return;
  }
  // `spies` (SM1): one pass's states, each as its own `spy`.
  const each = m.type === 'spies' ? m.spies : [m];
  void takeSpy.then((take) => {
    for (const s of each) take(s.session_id, s.spy);
  });
}

// ---- The review cards (the review cards plan, Task 7; review.ts): a Done or ended agent card ----
// expands into its review in the rail. The supervisor assembles it (review_open), Approve is Kaava's
// own mark (review_approve), and the marks (watch_reviews) turn reviewed cards calm.
/**
 * **"Ask for changes" plugs in here.** The master controller's composer (its M1.3) sets this to open
 * the composer with `To:` the session and the field empty, and to go back to the card after the
 * send; `resume` (the tab has ended): "Resume and send", ResumeAgent and then Compose once the new
 * tab is linked and Idle (the controller plan's MC7). Then it calls `reviewFeatures()`. Until it is
 * set, the card offers no Ask for changes, whatever the supervisor lists.
 */
let openComposer: ((to: SessionId, resume: boolean) => void) | undefined;
// The composer (the controller plan, M1.3) takes it: To the session, the field empty; an ended
// tab resumed first (ResumeAgent, the card's "Resume and send"), its message held until the new tab
// is linked and Idle.
openComposer = (to, resume) => store.composer.askFor(to, resume ? () => actions.resume(to, false) : undefined);
/** What this connection's supervisor offers the cards (none before its welcome). */
function reviewFeatures(): void {
  const r = store.review;
  const on = features.includes(FEATURE_REVIEW);
  r.on.value = on;
  r.ask.value = on && features.includes(FEATURE_COMPOSE) && openComposer !== undefined;
  if (on) return;
  r.open.value = null;
  r.current.value = null;
  r.approving.value = null;
  r.marks.value = new Map();
}

// ---- The collision radar (the radar plan, Task 8; state/collisions.ts): a banner above each ----
// colliding terminal (ui/collisionStrip.ts places it; ui/Collision.tsx, its own lazy chunk, draws
// it), the tab's word, the rail's line, the queue. The messages are paced into the store
// (collisionFeed: one write per round, at most two a second, no timer while idle).
const takeCollision = collisionFeed(() => store.collisions.peek(), (c) => (store.collisions.value = c), {
  now: () => performance.now(),
  set: (fn, ms) => setTimeout(fn, ms),
  clear: (h) => clearTimeout(h as ReturnType<typeof setTimeout>),
});

/**
 * What the banner offers. **The hooks for the actions not built yet** go here, and each shows once
 * the supervisor lists its feature (state/collisions.ts `offered`):
 * - `isolate(session)`: the radar plan's Task 7 (FEATURE_ISOLATE). It opens the Isolate popover
 *   (ui/IsolatePopover.tsx, in the `collision` chunk), which sends `isolate_check` and then
 *   `isolate` with the prompt as the user left it.
 * - `interrupt(session)` and `hold(session, on)`: Task 6 (FEATURE_INTERRUPT), on the master
 *   controller's send primitive. They send `interrupt` (Esc, Working sessions only: the banner
 *   lists only those) and `set_hold`.
 */
const collisionActions: CollisionActions = {
  dismiss: (ids) => actions.dismissCollision?.(ids),
  open: (id) => {
    const t = tabs.get(id);
    if (t) activate(t);
  },
  showBoth: (a, b) => showBoth(a, b),
  // The radar's actions (Task 6; state/radarActions.ts). Each from a click only (CR6).
  interrupt: (id) => askThenInterrupt(id),
  hold: (id, on) => setHold(id, on),
  // Isolate (Task 7): the popover in the banner's chunk; nothing starts before its own click.
  isolate: (id) => openIsolatePopover(id),
};

/** Isolate this session (the radar plan, Task 7): the popover asks for the plan and shows it. */
function openIsolatePopover(id: SessionId): void {
  if (link !== 'open' || !features.includes(FEATURE_ISOLATE)) return;
  const from = document.activeElement instanceof HTMLElement && document.activeElement.closest('.collision-strip') ? rectOf(document.activeElement) : null;
  bannerChunk?.openIsolate(id, from, {
    send: (m) => send(m),
    name: sessionTitle,
    interrupt: features.includes(FEATURE_INTERRUPT) ? (s) => askThenInterrupt(s) : undefined,
    closeTab: (s) => {
      const t = tabs.get(s);
      if (t) closeTab(t);
    },
  });
}

// ---- The radar's Interrupt and Hold (its plan, Task 6; state/radarActions.ts) ----
/** Sessions whose Interrupt the user confirmed once (Q9: asked once per session). */
const interruptConfirmed = new Set<SessionId>();
function interruptNoAsk(): boolean {
  try {
    return localStorage.getItem(INTERRUPT_ASK_KEY) === '1';
  } catch {
    return false;
  }
}
/** Interrupt `id`: Esc, after the question the first time (unless the user said not to ask). */
function askThenInterrupt(id: SessionId): void {
  if (link !== 'open' || !features.includes(FEATURE_INTERRUPT)) return;
  const go = (): void => send(radarActionMsg.interrupt(id));
  if (!asksFirst(interruptConfirmed, interruptNoAsk(), id)) return go();
  const from = document.activeElement instanceof HTMLElement && document.activeElement.closest('.collision-strip, .pop') ? rectOf(document.activeElement) : null;
  // The question is in the banner's chunk: loaded now if nothing has collided yet (the forecaster's Interrupt).
  if (!bannerChunk) {
    void import('./ui/Collision').then((m) => {
      bannerChunk ??= m;
      askThenInterrupt(id);
    });
    return;
  }
  bannerChunk.askInterrupt(sessionTitle(id), from, (yes, noAsk) => {
    if (!yes) return;
    interruptConfirmed.add(id);
    if (noAsk) {
      try {
        localStorage.setItem(INTERRUPT_ASK_KEY, '1');
      } catch {
        // storage off: asked again next time, nothing lost
      }
    }
    go();
  });
}
/** Hold (`on`) or Release session `id`'s messages: the supervisor's, and the tab's chip at once. */
function setHold(id: SessionId, on: boolean): void {
  if (link !== 'open' || !features.includes(FEATURE_INTERRUPT)) return;
  send(radarActionMsg.setHold(id, on));
  const t = tabs.get(id);
  if (!t) return;
  t.view.info.held = on ? true : undefined;
  syncHeld(t);
}
/** Tab `t`'s Held chip, as its info says: "Held", whose click releases it. */
function syncHeld(t: Tab): void {
  const id = t.view.info.session_id;
  const on = t.view.info.held === true;
  const had = heldTabs.peek().has(id);
  let chip = t.button.querySelector<HTMLElement>('.held');
  if (on && !chip) {
    chip = document.createElement('span');
    chip.className = 'tword held';
    chip.textContent = 'Held';
    chip.title = "Held: Kaava won't send it more messages; its current turn continues. Click to release.";
    chip.addEventListener('click', (e) => {
      e.stopPropagation();
      setHold(id, false);
    });
    t.button.querySelector('.close')?.before(chip);
  } else if (!on && chip) chip.remove();
  if (on !== had) {
    const next = new Set(heldTabs.peek());
    if (on) next.add(id);
    else next.delete(id);
    heldTabs.value = next;
  }
}

/** Show both (the queue's, the banner's): `a` and `b` side by side, `b` Watch only. */
function showBoth(a: SessionId, b: SessionId): void {
  const ta = tabs.get(a);
  const tb = tabs.get(b);
  if (!ta || !tb || ta.orphan || tb.orphan) return;
  if (ta.project !== tb.project) return activate(ta);
  if (ta.project !== active?.project) activate(ta);
  showSplit(setLocked(openSplit('side', ta, tb), 1, true), ta, shownTabs());
}

const sessionTitle = (id: SessionId): string => store.sessions.peek().find((s) => s.id === id)?.title ?? `S${String(id).padStart(2, '0')}`;

// The banner's chunk (its words, its look, the strip's track): loaded the first time something
// collides, and before the first strip goes up, so the strip's one refit happens with its CSS in.
// The strips' placer is the radar's chunk's (ui/RadarLines.tsx), loaded with the first collision.
let bannerChunk: typeof import('./ui/Collision') | null = null;
let bannerLoading = false;
let strips: CollisionStrips<Tab> | null = null;
function drawBanner(el: HTMLElement, b: Banner | null): void {
  const env = {
    name: sessionTitle, time: clockTime, isWorking: (id: SessionId) => store.status.peek().sessions.get(id)?.state === 'working', features, actions: collisionActions,
    isWaiting: (id: SessionId) => store.status.peek().sessions.get(id)?.state === 'needsYou',
    isHeld: (id: SessionId) => heldTabs.peek().has(id),
  };
  bannerChunk?.renderBanner(el, b && bannerChunk.propsFor(b, env));
}

/** What a banner shows beyond its model (Task 6): the pair's states and this one's Hold. */
function bannerExtra(b: Banner): string {
  const st = store.status.peek().sessions;
  return [b.me, b.other ?? 0].map((s) => `${st.get(s)?.state ?? ''}`).join(',') + (heldTabs.peek().has(b.me) ? ',held' : '');
}
function* stripPanes(): Generator<readonly [Tab, { pane: HTMLElement; session: SessionId; shown: boolean }]> {
  for (const t of order) yield [t, { pane: t.pane, session: t.view.info.session_id, shown: isShown(t) }];
}
function syncStrips(): void {
  const book = store.collisions.peek();
  if (bannerChunk && strips) return strips.sync(book, stripPanes);
  // Nothing to show yet (a strip can only be up once both chunks are in): nothing at all to do.
  if (bannerLoading || !hasBanner(book)) return;
  bannerLoading = true;
  void Promise.all([import('./ui/Collision'), loadRadar()]).then(([m, radar]) => {
    bannerChunk ??= m;
    strips = new radar.CollisionStrips<Tab>({ refit: fitTab, render: drawBanner, extra: bannerExtra });
    syncStrips();
  });
}
effect(() => {
  // The rail's line, the queue's group and the pill's count: the radar's chunk, from the first
  // collision on (an L3 too: no banner, so no banner's chunk, but the chunk is small).
  if (store.collisions.value.size > 0) void loadRadar();
  syncStrips();
});

// The Build Map (the controller plan, M1.6): each shown project's plan file watched while the
// supervisor offers it (state/plans.ts `sync`; `connect` at each welcome and close).
store.projects.subscribe((projects) => store.plans.sync(projects));
// Task 6: a side turning Working or Needs you, or a Hold, redraws the banners up (never a refit).
effect(() => {
  void store.status.value;
  void heldTabs.value;
  if (strips && strips.size > 0) syncStrips();
});
