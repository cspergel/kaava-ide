// The dev page (`pnpm dev`, then /dev.html): the real views over the in-memory channel and the
// pretend bridge (devBridge.ts), with buttons that play what the PC would send. Never built into
// the app (vite builds index.html only).
import { render } from 'preact';
import '../../../docs/design/tokens.css';
import './styles.css';
import planMsgs from '../../../crates/kaava-ipc/fixtures/plan_msgs.json';
import { answer, APP, idle, PEEK, SESSIONS, SITE, waiting, working } from './devBridge';
import { FakeTransport, welcomePhone } from './fake';
import { createPhone, documentVisibility } from './phone';
import { App } from './ui/App';

// Start from phone, played: the PC's options (App and Site, Site's S01 resumable once it failed),
// and each act answered as the PC would, with a new tab "from" the test device.
let next = 10;
let rev = 0;
const PLAN = (planMsgs.server as Array<{ name: string; json: Record<string, unknown> }>).find((f) => f.name === 'plan_full')!.json;
const startOptions = (on: boolean): object => ({
  type: 'start_options', on,
  binders: on ? [{ id: '7c9e6679-7425-40de-944b-e07fc1f90ae7', name: 'App', folder: APP, isolate: true }, { id: '1f0e2d3c-4b5a-4968-8776-655443322110', name: 'Site', folder: SITE }] : [],
  profiles: on ? [{ id: '9b2d6c1e-3f4a-4b5c-8d6e-7f8091a2b3c4', name: 'DeepSeek' }] : [],
  resumable: on ? [{ session_id: 4, conversation_id: '475f712f-ca6b-429a-b5e9-acf779222fa9', folder: SITE }] : [],
});

class DevTransport extends FakeTransport {
  override send(text: string): void {
    super.send(text);
    const from = this.sent.length - 1;
    const m = this.sent[from];
    queueMicrotask(() => {
      // The actions and the Build Map's summary (Tasks 8 and 9), played: every feature, each
      // session's rev, a plan for App, and each act answered as the PC would.
      if (m.type === 'hello_phone') {
        this.deliver(welcomePhone(['signals', 'review', 'collisions', 'usage', 'peek', 'compose', 'interrupt', 'bridge_role', 'remote_link', 'phone_start', 'plan']));
        return;
      }
      answer(this, from);
      if (m.type === 'list') for (const s of SESSIONS) this.deliver({ type: 'rev', session_id: s.session_id, rev: ++rev });
      if (m.type === 'watch_plan' && m.path === APP) this.deliver({ ...PLAN, path: APP, commits: [], versions: [] });
      const act = m.msg as { type?: string; session_id?: number; id?: string; to?: number[] } | undefined;
      if (m.type === 'act' && act?.type === 'interrupt') this.deliver({ type: 'interrupted', session_id: act.session_id });
      if (m.type === 'act' && act?.type === 'review_approve') this.deliver({ type: 'reviewed', session_id: act.session_id, at: Date.now() });
      if (m.type === 'act' && act?.type === 'compose') this.deliver({ type: 'receipt', id: act.id, session_id: act.to![0], state: 'held', reason: 'working' });
      if (m.type === 'act' && act?.type === 'cancel_held') this.deliver({ type: 'receipt', id: act.id, session_id: act.session_id, state: 'cancelled' });
      const msg = m.msg as { type?: string; session_id?: number } | undefined;
      if (m.type !== 'act' || (msg?.type !== 'start_session' && msg?.type !== 'resume_session')) return;
      const id = next++;
      const session = { session_id: id, title: `S${id} · Claude Code`, program: 'claude', alive: true, exit_code: null, cwd: msg.type === 'resume_session' ? SITE : APP, started_from: { device: 'Test phone', at: Date.now() } };
      this.deliver({ type: 'phone_started', session, ...(msg.type === 'resume_session' ? { from: msg.session_id } : {}) });
    });
  }
}

const phone = createPhone({ storage: window.localStorage, visibility: documentVisibility(document) });
let t = new DevTransport();
phone.attach(t);

let tick = 0;
setInterval(() => {
  const id = phone.peeking.peek();
  if (id === null) return;
  tick++;
  const screen = structuredClone((PEEK as { screen: { lines: unknown[][] } }).screen);
  screen.lines[0] = [[0, 8, 0, `tick ${String(tick % 1000).padStart(3, '0')}`]];
  t.deliver({ type: 'peek', session_id: id, screen });
}, 500);

const controls: Array<[string, () => void]> = [
  ['S03 answered', () => t.deliver(working(3, 'Running the tests'))],
  ['S03 needs you', () => t.deliver(waiting(3, 'Running the tests'))],
  ['S01 turn ends', () => t.deliver(idle(1, 'Leading the build'))],
  ['S01 works', () => t.deliver(working(1, 'Leading the build'))],
  ['Site S01 fails', () => t.deliver({ type: 'exited', session_id: 4, exit_code: 1 })],
  ['PC asleep', () => {
    t.deliver({ type: 'pc', state: 'asleep', at: Date.now() });
    t.drop();
  }],
  ['Starts on', () => t.deliver(startOptions(true))],
  ['Starts off', () => t.deliver(startOptions(false))],
  ['Drop', () => t.drop()],
  ['Reconnect', () => {
    t = new DevTransport();
    phone.attach(t);
  }],
];

function Dev() {
  return (
    <details style="padding:8px;font:13px system-ui">
      <summary>Dev: play the PC</summary>
      {controls.map(([label, fn]) => (
        <button key={label} type="button" onClick={fn} style="margin:4px;min-height:36px">
          {label}
        </button>
      ))}
    </details>
  );
}

render(<Dev />, document.getElementById('dev')!);
render(<App phone={phone} />, document.getElementById('app')!);

// `dev.html#s=2&review&peek`: opens session 2's screen with its review and Peek (headless checks).
const hash = new URLSearchParams(location.hash.slice(1));
const open = Number(hash.get('s'));
if (open > 0) {
  setTimeout(() => {
    phone.openSession(open);
    if (hash.has('review')) phone.showReview(open);
    if (hash.has('peek')) phone.startPeek(open);
  }, 50);
}
