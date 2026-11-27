// A pretend bridge over the in-memory channel, for the dev page and the views' tests: it answers
// the phone's asks with the desktop's own fixtures (crates/kaava-ipc/fixtures) and plays a small
// workspace. No socket, no timer of its own (the dev page drives it).
import peekMsgs from '../../../crates/kaava-ipc/fixtures/peek_msgs.json';
import radarMsgs from '../../../crates/kaava-ipc/fixtures/radar_msgs.json';
import reviewMsgs from '../../../crates/kaava-ipc/fixtures/review_msgs.json';
import usageMsgs from '../../../crates/kaava-ipc/fixtures/usage_msgs.json';
import { FakeTransport, welcomePhone } from './fake';

type Fixture = { name: string; json: Record<string, unknown> };
const server = (f: { server: Fixture[] }, name: string): Record<string, unknown> => {
  const hit = f.server.find((x) => x.name === name);
  if (!hit) throw new Error(`no fixture ${name}`);
  return hit.json;
};

export const APP = 'C:\\Work\\App';
export const SITE = 'C:\\Work\\Site';
const KEYS = ['0f0e0d0c-0b0a-4908-8706-050403020100', '1f1e1d1c-1b1a-4918-9716-151413121110', '2f2e2d2c-2b2a-4928-a726-252423222120', '3f3e3d3c-3b3a-4938-b736-353433323130'];

/** The workspace the dev page shows: App's S01 to S03 (claude), Site's S01 (claude) and S02 (a shell). */
export const SESSIONS = [
  { session_id: 1, title: 'S01 · Claude Code', program: 'claude', alive: true, exit_code: null, cwd: APP, key: KEYS[0] },
  { session_id: 2, title: 'S02 · Claude Code', program: 'claude', alive: true, exit_code: null, cwd: APP, key: KEYS[1] },
  { session_id: 3, title: 'S03 · Claude Code', program: 'claude', alive: true, exit_code: null, cwd: APP, key: KEYS[2] },
  { session_id: 4, title: 'S01 · Claude Code', program: 'claude', alive: true, exit_code: null, cwd: SITE, key: KEYS[3] },
  { session_id: 5, title: 'S02 · Shell', program: 'shell', alive: true, exit_code: null, cwd: SITE },
];

/** The desktop's saved layout: its chips by session key (App's S03 kept as 3, Site's as 1). */
export const STATE = {
  type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, tabs: [], settings: {},
  layout: { v: 1, preset: 'agents', split: null, shown: null, chips: { [KEYS[0]]: 1, [KEYS[1]]: 2, [KEYS[2]]: 3, [KEYS[3]]: 1 } },
};

export const working = (id: number, topic = 'Fixing the lint errors'): object => ({ type: 'signals', session_id: id, title: `◐ ${topic}`, cursor_hidden: false });
export const waiting = (id: number, topic = 'Fixing the lint errors'): object => ({ type: 'signals', session_id: id, title: `✳ ${topic}`, cursor_hidden: true });
export const idle = (id: number, topic = 'Fixing the lint errors'): object => ({ type: 'signals', session_id: id, title: `✳ ${topic}`, cursor_hidden: false });

export const REVIEW = server(reviewMsgs, 'review_shared');
export const COLLISION = server(radarMsgs, 'collision_both_edited');
export const USAGE = server(usageMsgs, 'usage_exact_soon');
export const PEEK = server(peekMsgs, 'peek');

/** Answers the phone's asks as the bridge would; returns what it sent. */
export function answer(t: FakeTransport, from: number): void {
  for (const m of t.sent.slice(from)) {
    switch (m.type) {
      case 'hello_phone':
        t.deliver(welcomePhone());
        break;
      case 'load_state':
        t.deliver(STATE);
        break;
      case 'list':
        t.deliver({ type: 'sessions', sessions: SESSIONS });
        break;
      case 'watch_signals':
        for (const s of [working(1, 'Leading the build'), waiting(3, 'Running the tests'), idle(2), working(4, 'Site copy'), { type: 'signals', session_id: 5, title: 'pwsh' }]) t.deliver(s);
        // S02's turn ends while nobody looks at the PC: Done.
        t.deliver(working(2));
        t.deliver(idle(2));
        break;
      case 'watch_collisions':
        t.deliver(COLLISION);
        break;
      case 'watch_usage':
        t.deliver(USAGE);
        break;
      case 'review_open':
        t.deliver({ ...REVIEW, session_id: m.session_id });
        break;
      case 'peek_start':
        t.deliver({ ...PEEK, session_id: m.session_id });
        break;
      default:
        break;
    }
  }
}
