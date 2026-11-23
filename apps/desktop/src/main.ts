// The Kaava window: tabs of xterm.js terminals attached to supervisor sessions. The webview talks
// to the supervisor directly over WebSocket (JSON control frames, binary output frames); Tauri is
// used only to find or start the supervisor. Session state, reconnects and key handling live in
// pure modules (session.ts, reconnect.ts, keyhandler.ts) with their own tests.
import { invoke } from '@tauri-apps/api/core';
import { Terminal, type ITheme } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import { WebglAddon } from '@xterm/addon-webgl';
import { Unicode11Addon } from '@xterm/addon-unicode11';
import '@xterm/xterm/css/xterm.css';
import './styles.css';
import { decodeOutput, msg, parseServerMsg, type ClientMsg, type Program, type ServerMsg, type SessionInfo } from './protocol';
import { filterPaste } from './keys';
import { decideKey } from './keyhandler';
import { SessionView } from './session';
import { ConnectionPolicy, type Step } from './reconnect';

/** What `ensure_supervisor` returns: the endpoint's port and token, nothing else. */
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
  webgl: WebglAddon | null;
}

const NAVY_GOLD: ITheme = {
  background: '#0b1120', foreground: '#e6dfcf', cursor: '#d6b25e', cursorAccent: '#0b1120', selectionBackground: '#d6b25e44',
  black: '#1b2233', red: '#e06c75', green: '#98c379', yellow: '#d6b25e', blue: '#61afef', magenta: '#c678dd', cyan: '#56b6c2', white: '#d7d2c4',
  brightBlack: '#5c6370', brightRed: '#ef8891', brightGreen: '#b5e08f', brightYellow: '#e8c97a', brightBlue: '#82c3ff', brightMagenta: '#dd9bf0', brightCyan: '#7fd3dc', brightWhite: '#ffffff',
};
const DEFAULT_SIZE = { cols: 120, rows: 32 };
/** RIS: a full reset that xterm.js applies in order with the output already queued. */
const FULL_RESET = '\x1bc';

const tabsEl = document.querySelector<HTMLDivElement>('#tabs')!;
const panesEl = document.querySelector<HTMLDivElement>('#panes')!;
const statusEl = document.querySelector<HTMLSpanElement>('#status')!;
const cwdInput = document.querySelector<HTMLInputElement>('#cwd')!;

const tabs = new Map<number, Tab>();
let activeId: number | null = null;
let socket: WebSocket | null = null;
let restored = false;
const policy = new ConnectionPolicy();

const send = (m: ClientMsg): void => {
  if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify(m));
};
const setStatus = (text: string): void => {
  statusEl.textContent = text;
};
const activeTab = (): Tab | undefined => (activeId === null ? undefined : tabs.get(activeId));

function createTab(info: SessionInfo, spawnedHere: boolean): Tab {
  const existing = tabs.get(info.session_id);
  if (existing) return existing;
  const id = info.session_id;

  const pane = document.createElement('div');
  pane.className = 'pane';
  panesEl.appendChild(pane);

  const term = new Terminal({
    allowProposedApi: true, cursorBlink: true, fontSize: 14, scrollback: 10_000, theme: NAVY_GOLD,
    fontFamily: '"Cascadia Mono", "Cascadia Code", Consolas, monospace', // canvas renderers can't read CSS vars
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  term.loadAddon(new Unicode11Addon());
  term.unicode.activeVersion = '11';
  term.open(pane);
  const current = activeTab();
  if (current) term.resize(current.term.cols, current.term.rows); // replay into the right width

  const view = new SessionView(
    info,
    { reset: () => term.write(FULL_RESET), write: (data, done) => term.write(data, done) },
    (data) => send(msg.input(id, data)),
    spawnedHere,
  );

  // Whether the next onData comes from the user (a key xterm.js translated, or input and pastes
  // made here) rather than from xterm.js answering a query in the output. Both are synchronous:
  // onKey fires just before xterm.js emits the key's data, and input()/paste() emit at once.
  let userData = false;
  const asUser = (emit: () => void): void => {
    userData = true;
    try {
      emit();
    } finally {
      userData = false;
    }
  };
  term.onKey(() => {
    userData = true;
  });
  term.onData((data) => {
    const fromUser = userData;
    userData = false;
    view.onData(data, fromUser);
  });
  // An exited session has no console to resize (the server would answer "session N has exited").
  term.onResize(({ cols, rows }) => {
    if (view.info.alive) send(msg.resize(id, cols, rows));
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

  term.attachCustomKeyEventHandler((ev) => {
    const decision = decideKey(ev, term.hasSelection(), view.win32);
    switch (decision.do) {
      case 'os': // no preventDefault: Windows acts on Alt+F4 / Alt+Space
        return false;
      case 'paste': // no preventDefault: the browser fires its paste event (handled below)
        return false;
      case 'copy': {
        const text = term.getSelection();
        if (text) void navigator.clipboard.writeText(text);
        term.clearSelection();
        ev.preventDefault();
        return false;
      }
      case 'send':
        asUser(() => term.input(decision.data)); // through onData, so the view scrolls to the bottom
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
      const text = ev.clipboardData?.getData('text/plain') ?? '';
      if (text) asUser(() => term.paste(filterPaste(text)));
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

  const tab: Tab = { view, term, fit, pane, button, webgl: null };
  tabs.set(id, tab);
  button.addEventListener('click', () => activate(id));
  close.addEventListener('click', (e) => {
    e.stopPropagation();
    // On a live session, `exited` follows. On an exited one it is removed, with no reply.
    send(msg.kill(id));
    if (!tab.view.info.alive) removeTab(id);
  });
  return tab;
}

function removeTab(id: number): void {
  const tab = tabs.get(id);
  if (!tab) return;
  tab.webgl?.dispose();
  tab.term.dispose();
  tab.pane.remove();
  tab.button.remove();
  tabs.delete(id);
  if (activeId === id) {
    activeId = null;
    const next = tabs.keys().next();
    if (!next.done) activate(next.value);
  }
}

/** Browsers cap WebGL contexts (~16 per page), so only the visible terminal holds one. Hidden
 * terminals are paused by xterm.js (no rendering) and keep parsing their output. */
function loadWebgl(tab: Tab): void {
  if (tab.webgl) return;
  try {
    const gl = new WebglAddon();
    gl.onContextLoss(() => {
      // xterm.js falls back to its DOM renderer; the next activation tries WebGL again.
      if (tab.webgl === gl) tab.webgl = null;
      gl.dispose();
    });
    tab.term.loadAddon(gl);
    tab.webgl = gl;
  } catch (err) {
    console.warn('WebGL unavailable; using the DOM renderer', err);
  }
}

function activate(id: number): void {
  const tab = tabs.get(id);
  if (!tab) return;
  activeId = id;
  for (const t of tabs.values()) {
    const shown = t === tab;
    t.pane.classList.toggle('active', shown);
    t.button.classList.toggle('active', shown);
    t.button.setAttribute('aria-selected', String(shown));
    if (!shown && t.webgl) {
      t.webgl.dispose();
      t.webgl = null;
    }
  }
  loadWebgl(tab);
  tab.fit.fit();
  tab.term.focus();
}

function spawn(program: Program): void {
  const cwd = cwdInput.value.trim();
  try {
    localStorage.setItem('kaava.cwd', cwd);
  } catch {
    /* storage unavailable */
  }
  const size = activeTab()?.term ?? DEFAULT_SIZE;
  send(msg.spawn(program, cwd || null, size.cols, size.rows));
}

function restore(sessions: SessionInfo[]): void {
  if (sessions.length === 0) {
    spawn('claude');
    return;
  }
  for (const s of sessions) createTab(s, false);
  activate(sessions[0].session_id);
  const { cols, rows } = activeTab()!.term;
  for (const t of tabs.values()) t.term.resize(cols, rows);
  for (const s of sessions) send(msg.attach(s.session_id));
}

function apply(step: Step): void {
  switch (step.do) {
    case 'retry':
    case 'give-up': {
      const ws = socket;
      socket = null; // its close event is now ignored
      ws?.close();
      for (const t of tabs.values()) t.view.onDetached();
      setStatus(step.status);
      if (step.do === 'retry') setTimeout(() => void connect(), step.afterMs);
      break;
    }
    case 'show':
      setStatus(step.status);
      break;
    case 'ignore':
      break;
  }
}

function onServer(m: ServerMsg): void {
  switch (m.type) {
    case 'welcome':
      apply(policy.welcome(m.supervisor_version));
      send(msg.list());
      break;
    case 'sessions':
      if (!restored) {
        restored = true;
        restore(m.sessions);
      }
      break;
    case 'spawned': // replies to concurrent spawns may arrive in any order: match by id
      createTab(m.session, true);
      activate(m.session.session_id);
      send(msg.attach(m.session.session_id));
      break;
    case 'attached': {
      // The reply to an attach, or an unsolicited resync: start over, the replay comes next.
      const tab = tabs.get(m.session.session_id);
      if (!tab) break;
      tab.view.onAttached(m.session);
      tab.button.classList.toggle('exited', !m.session.alive);
      if (m.session.alive) send(msg.resize(m.session.session_id, tab.term.cols, tab.term.rows));
      break;
    }
    case 'exited': {
      const tab = tabs.get(m.session_id);
      if (tab?.view.onExited(m.exit_code)) tab.button.classList.add('exited');
      break;
    }
    case 'error':
      apply(policy.error(m.message));
      break;
  }
}

async function connect(): Promise<void> {
  setStatus(policy.connecting());
  let conn: Connection;
  try {
    conn = await invoke<Connection>('ensure_supervisor');
  } catch (err) {
    apply(policy.launchFailed(String(err)));
    return;
  }
  const ws = new WebSocket(`ws://127.0.0.1:${conn.port}`);
  ws.binaryType = 'arraybuffer';
  socket = ws;
  ws.addEventListener('open', () => send(msg.hello(conn.token)));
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
    const step = policy.closed();
    if (step.do === 'show') {
      socket = null;
      for (const t of tabs.values()) t.view.onDetached();
    }
    apply(step);
  });
}

try {
  cwdInput.value = localStorage.getItem('kaava.cwd') ?? '';
} catch {
  /* storage unavailable */
}
document.querySelector('#new-claude')!.addEventListener('click', () => spawn('claude'));
document.querySelector('#new-shell')!.addEventListener('click', () => spawn('shell'));
new ResizeObserver(() => activeTab()?.fit.fit()).observe(panesEl);
void connect();
