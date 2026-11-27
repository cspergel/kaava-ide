// The dev page (`pnpm dev`, then /dev.html): the real views over the in-memory channel and the
// pretend bridge (devBridge.ts), with buttons that play what the PC would send. Never built into
// the app (vite builds index.html only).
import { render } from 'preact';
import '../../../docs/design/tokens.css';
import './styles.css';
import { answer, idle, PEEK, waiting, working } from './devBridge';
import { FakeTransport } from './fake';
import { createPhone, documentVisibility } from './phone';
import { App } from './ui/App';

class DevTransport extends FakeTransport {
  override send(text: string): void {
    super.send(text);
    const from = this.sent.length - 1;
    queueMicrotask(() => answer(this, from));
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
