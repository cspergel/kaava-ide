// The Kaava window: tabs of xterm.js terminals attached to supervisor sessions. The webview talks
// to the supervisor directly over WebSocket (JSON control frames, binary output frames); Tauri is
// used only to find or start the supervisor and to open links in the default browser. Every
// decision lives in a pure module with its own tests: session.ts (one tab's attach / replay /
// input), replyguard.ts (no replies to replayed queries), reconnect.ts and restore.ts (connection
// and reattach), keyhandler.ts (keys), clipboard.ts (paste, right-click), links.ts, webgl.ts and
// resize.ts. This file is the DOM and socket glue that carries them out.
import { invoke } from '@tauri-apps/api/core';
import { openUrl } from '@tauri-apps/plugin-opener';
import { Terminal, type ITheme, type ITerminalOptions } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import { WebglAddon } from '@xterm/addon-webgl';
import { Unicode11Addon } from '@xterm/addon-unicode11';
import { WebLinksAddon } from '@xterm/addon-web-links';
import '@xterm/xterm/css/xterm.css';
import './styles.css';
import { FEATURE_KITTY, FEATURE_PAUSE, FEATURE_SNAPSHOT, decodeOutput, focusMsg, msg, parseServerMsg, type ClientMsg, type Program, type ServerMsg, type SessionId, type SessionInfo } from './protocol';
import { pasteText, rightClickAction } from './clipboard';
import { decideKey } from './keyhandler';
import { linkToOpen } from './links';
import { ConnectionPolicy, type Step, type Via } from './reconnect';
import { guardReplies } from './replyguard';
import { ResizeSender, spawnSize } from './resize';
import { planRestore } from './restore';
import { FULL_RESET, SessionView } from './session';
import { SLICE_BYTES, sliceAtLineEnds } from './slices';
import { visibilityStep } from './visibility';
import { loseContexts, releaseHidden, type WebglOps } from './webgl';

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

const NAVY_GOLD: ITheme = {
  background: '#0b1120', foreground: '#e6dfcf', cursor: '#d6b25e', cursorAccent: '#0b1120', selectionBackground: '#d6b25e44',
  black: '#1b2233', red: '#e06c75', green: '#98c379', yellow: '#d6b25e', blue: '#61afef', magenta: '#c678dd', cyan: '#56b6c2', white: '#d7d2c4',
  brightBlack: '#5c6370', brightRed: '#ef8891', brightGreen: '#b5e08f', brightYellow: '#e8c97a', brightBlue: '#82c3ff', brightMagenta: '#dd9bf0', brightCyan: '#7fd3dc', brightWhite: '#ffffff',
};

/** Opens a link if it was a Ctrl+click on an http(s) URL (links.ts), in the default browser. */
function openLink(ev: MouseEvent, uri: string): void {
  const url = linkToOpen(ev, uri);
  if (url) openUrl(url).catch((err: unknown) => console.warn('could not open the link', err));
}

const TERMINAL_OPTIONS: ITerminalOptions = {
  allowProposedApi: true, cursorBlink: true, fontSize: 14, scrollback: 10_000, theme: NAVY_GOLD,
  fontFamily: '"Cascadia Mono", "Cascadia Code", Consolas, monospace', // canvas renderers can't read CSS vars
  // OSC 8 hyperlinks: xterm.js's default asks with confirm() and opens a popup window.
  linkHandler: { activate: openLink, allowNonHttpProtocols: false },
};

const tabsEl = document.querySelector<HTMLDivElement>('#tabs')!;
const panesEl = document.querySelector<HTMLDivElement>('#panes')!;
const statusEl = document.querySelector<HTMLSpanElement>('#status')!;
const cwdInput = document.querySelector<HTMLInputElement>('#cwd')!;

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
let active: Tab | null = null;
let socket: WebSocket | null = null;
/** The token of the endpoint the current socket was opened with. */
let socketToken: string | null = null;
/** `features` from this connection's `welcome` (none until then, and from older supervisors). */
let features: readonly string[] = [];
/** Whether this supervisor tracks kitty keyboard flags: only then are they answered and used. */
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
const policy = new ConnectionPolicy();

const send = (m: ClientMsg): void => {
  if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify(m));
};
const setStatus = (text: string): void => {
  statusEl.textContent = text;
};
/** Dims the panes while input is not sent (reconnect.ts: dropped, not buffered). */
const setOffline = (offline: boolean): void => {
  panesEl.classList.toggle('offline', offline);
};

/**
 * A terminal that is never shown (`visibility: hidden`) but laid out like a visible pane: its fit
 * says what size a new tab will be, before the tab exists (spawnSize).
 */
const measure = (() => {
  const pane = document.createElement('div');
  pane.className = 'pane measure';
  pane.setAttribute('aria-hidden', 'true');
  panesEl.appendChild(pane);
  const term = new Terminal({ ...TERMINAL_OPTIONS, scrollback: 0, disableStdin: true });
  const fit = new FitAddon();
  term.loadAddon(fit);
  term.open(pane);
  return () => spawnSize(fit.proposeDimensions());
})();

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

function createTab(info: SessionInfo): Tab {
  const existing = tabs.get(info.session_id);
  if (existing) return existing;
  const id = info.session_id;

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
  term.onData((data) => view.onData(data));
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
    const decision = decideKey(ev, term.hasSelection(), view.win32, kitty);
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
    }
  });

  // Every paste (keyboard, or the browser's own) is filtered as Windows Terminal does before it
  // reaches xterm.js, which would otherwise paste it unfiltered: capture it above xterm's listeners.
  pane.addEventListener(
    'paste',
    (ev) => {
      ev.preventDefault();
      ev.stopImmediatePropagation();
      paste(ev.clipboardData?.getData('text/plain'));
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
      else navigator.clipboard.readText().then(paste, (err: unknown) => console.warn('could not read the clipboard', err));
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
  button.append(label, close);
  tabsEl.appendChild(button);

  const tab: Tab = { view, term, fit, pane, button, webgl: null, resize, orphan: false };
  // A snapshot is drawn at the size it was taken at; once it is, the tab shown is fitted to its
  // pane (xterm.js reflows it; the supervisor's engine does the same when the resize reaches it),
  // and the PTY is told at once if that changed the size. A hidden tab is fitted when shown.
  view.onSnapshotDrawn = (size) => {
    if (prefetching === tab) endPrefetch(tab);
    if (active !== tab) return;
    fit.fit();
    if (view.info.alive && view.isAttached && (term.cols !== size.cols || term.rows !== size.rows)) resize.sendNow(term.cols, term.rows);
  };
  tabs.set(id, tab);
  order.push(tab);
  button.addEventListener('click', () => activate(tab));
  close.addEventListener('click', (e) => {
    e.stopPropagation();
    if (tab.orphan) {
      removeTab(tab);
      return;
    }
    // On a live session, `exited` follows. On an exited one it is removed, with no reply.
    send(msg.kill(id));
    if (!tab.view.info.alive) removeTab(tab);
  });
  return tab;
}

function removeTab(tab: Tab): void {
  webglOps.release(tab);
  tab.resize.cancel();
  tab.term.dispose();
  tab.pane.remove();
  tab.button.remove();
  if (tabs.get(tab.view.info.session_id) === tab) tabs.delete(tab.view.info.session_id);
  order.splice(order.indexOf(tab), 1);
  if (active === tab) {
    active = null;
    if (order.length > 0) activate(order[0]);
  }
}

/** Its supervisor is gone: the tab stays, as ended, until it is closed. */
function orphanTab(tab: Tab): void {
  tabs.delete(tab.view.info.session_id);
  tab.orphan = true;
  tab.resize.cancel();
  tab.view.onEnded();
  tab.button.classList.add('exited');
}

/** Whether `tab` is one of the current supervisor's tabs (not ended with a supervisor gone). */
const current = (tab: Tab | null): tab is Tab => tab !== null && !tab.orphan && tabs.get(tab.view.info.session_id) === tab;

function activate(tab: Tab): void {
  const clicked = performance.now();
  const left = active;
  active = tab;
  for (const t of order) {
    const shown = t === tab;
    t.pane.classList.toggle('active', shown);
    t.button.classList.toggle('active', shown);
    t.button.setAttribute('aria-selected', String(shown));
  }
  tab.button.classList.remove('activity');
  if (prefetching === tab) {
    // Shown while its snapshot is drawn in the background: it streams on, as any tab shown.
    prefetching = null;
    clearTimeout(prefetchTimer);
    schedulePrefetch();
  }
  // A switch still waiting for its catch-up is over (the catch-up may never come: a pause dropped it).
  for (const t of order) t.view.onCaughtUp = undefined;
  // WebGL before the fit: its cells are whole device pixels and the DOM renderer's are not, so the
  // two fit a pane to different sizes.
  if (!webglOps.holds(tab)) webglOps.load(tab);
  releaseHiddenWebgl();
  tab.fit.fit();
  if (pausing() && link === 'open') {
    // The tab left is hidden: the supervisor streams it while its output is light and holds it
    // (to be caught up) while it is heavy; the tab shown streams. An ended
    // session writes nothing more: pausing it would save nothing, and cost a replay when shown.
    if (left !== tab && current(left) && left.view.isStreaming && left.view.info.alive) {
      send(msg.pause(left.view.info.session_id));
      left.view.pause();
    }
    if (current(tab) && tab.view.isPaused) resume(tab, clicked, 'kaava:switch');
  }
  tab.term.focus();
  sendFocus();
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
  const tab = active;
  if (!current(tab)) return;
  const shown = { streaming: tab.view.isStreaming, paused: tab.view.isPaused, alive: tab.view.info.alive };
  const step = visibilityStep(pageHidden(), shown, pausing() && link === 'open');
  if (step === 'pause') {
    send(msg.pause(tab.view.info.session_id));
    tab.view.pause();
  } else if (step === 'resume') {
    resume(tab, performance.now(), 'kaava:restore');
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
    releaseHidden(active, order, webglOps);
  });
}

function afterFrames(n: number, fn: () => void): void {
  if (n === 0 || typeof requestAnimationFrame !== 'function') fn();
  else requestAnimationFrame(() => afterFrames(n - 1, fn));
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

/** Tells the supervisor which session is shown: its output goes first (protocol.ts, `focus`). */
function sendFocus(): void {
  const m = focusMsg(features, active && !active.orphan ? active.view.info.session_id : null);
  if (m) send(m);
}

function spawn(program: Program): void {
  const cwd = cwdInput.value.trim();
  try {
    localStorage.setItem('kaava.cwd', cwd);
  } catch {
    /* storage unavailable */
  }
  if (link !== 'open') {
    // Made after the next restore; with nothing (re)trying, this starts a supervisor again.
    pendingSpawns.push(program);
    if (link === 'down') void connect('launch');
    return;
  }
  const { cols, rows } = measure();
  send(msg.spawn(program, cwd || null, cols, rows));
}

/** The `sessions` reply after a welcome: the supervisor's list is the truth (restore.ts). */
function restore(sessions: SessionInfo[]): void {
  const plan = planRestore({ first: firstRestore, tabIds: [...tabs.keys()], sessions, pending: pendingSpawns });
  firstRestore = false;
  pendingSpawns = [];
  for (const id of plan.orphan) {
    const tab = tabs.get(id);
    if (tab) orphanTab(tab);
  }
  for (const s of plan.create) createTab(s);
  if (!active && order.length > 0) activate(order[0]);
  // While the page is hidden even the tab shown is paused: showing the page resumes it.
  const shown = current(active) && !pageHidden() ? active.view.info.session_id : null;
  for (const id of plan.attach) {
    const view = tabs.get(id)?.view;
    if (pausing() && id !== shown) {
      // A hidden tab: told of new output and of its end, caught up only when shown.
      send(msg.pause(id));
      view?.pause();
    } else {
      send(msg.attach(id));
      view?.stream();
    }
  }
  sendFocus(); // a new connection knows no focus yet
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
  const run = (): void => {
    prefetchQueued = false;
    prefetchNext();
  };
  if (typeof requestIdleCallback === 'function') requestIdleCallback(run, { timeout: 1000 });
  else setTimeout(run, 50);
}

function prefetchNext(): void {
  if (prefetching || link !== 'open' || !pausing() || !features.includes(FEATURE_SNAPSHOT)) return;
  const tab = order.find(
    (t) => t !== active && current(t) && !prefetched.has(t) && t.view.isPaused && !t.view.isAttached && t.view.info.alive && !t.button.classList.contains('activity'),
  );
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
  if (tab !== active && current(tab) && tab.view.isStreaming && link === 'open') {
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

function onServer(m: ServerMsg): void {
  switch (m.type) {
    case 'welcome':
      features = m.features ?? [];
      link = 'open';
      setOffline(false);
      apply(policy.welcome(m.supervisor_version, socketToken ?? ''));
      send(msg.list());
      break;
    case 'sessions':
      restore(m.sessions);
      break;
    case 'spawned': {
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
      tab.view.onAttached(m.session, m.kitty_flags ?? 0, m.catch_up ?? false, size);
      tab.button.classList.toggle('exited', !m.session.alive);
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
      if (tab && tab !== active) tab.button.classList.add('activity');
      break;
    }
    case 'exited': {
      const tab = tabs.get(m.session_id);
      if (tab?.view.onExited(m.exit_code)) {
        tab.button.classList.add('exited');
        tab.resize.cancel();
      }
      break;
    }
    case 'error':
      apply(policy.error(m.message));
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
  ws.addEventListener('open', () => send(msg.hello(token)));
  ws.addEventListener('message', (ev) => {
    if (socket !== ws) return;
    if (typeof ev.data === 'string') {
      const m = parseServerMsg(ev.data);
      if (m) onServer(m);
      else console.warn('ignoring a malformed control message');
      return;
    }
    // The payload is a view into the frame: no copy, no per-byte work. Frames for a session with
    // no tab, or one not attached, are dropped.
    const frame = decodeOutput(ev.data as ArrayBuffer);
    if (frame) tabs.get(frame.sessionId)?.view.onOutput(frame.data);
  });
  ws.addEventListener('close', () => {
    if (socket !== ws) return; // superseded, or already acted on
    apply(policy.closed());
  });
}

try {
  cwdInput.value = localStorage.getItem('kaava.cwd') ?? '';
} catch {
  /* storage unavailable */
}
document.querySelector('#new-claude')!.addEventListener('click', () => spawn('claude'));
document.querySelector('#new-shell')!.addEventListener('click', () => spawn('shell'));
new ResizeObserver(() => active?.fit.fit()).observe(panesEl);
void connect('launch');
