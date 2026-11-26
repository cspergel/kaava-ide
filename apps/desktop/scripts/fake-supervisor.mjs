// A stand-in supervisor for the comparison page (docs/design/tools/compare.py, plan Task 16): a
// WebSocket server on 127.0.0.1 speaking protocol-v1, with a fixed set of sessions in projects
// named as the prototype's, each drawn from the committed recordings and given scripted `signals`,
// so every screenshot is the same from run to run. Node's built-in modules only (no `ws`): the
// handshake and the frames (RFC 6455) are done here, text and binary, client frames masked.
//
//   node scripts/fake-supervisor.mjs [--port N] [--spy]   prints `port <N>` once it listens; --spy also
//   lists the Spy (the Spy plan, Task 5) and sends `SPY`: StreamSnag's agents, for its screenshots
//
// Not a supervisor: no process, no PTY, input is ignored; `resume` and `attach` answer with the
// session's screen again. Shared across connections: the scenario is fixed.
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const FIXTURES = path.resolve(here, '../../../crates/kaava-supervisor/tests/fixtures/claude-signals');
export const TOKEN = 'compare';

/**
 * A Claude Code screen: a committed recording (Task 3) replayed from its start up to `atMs` (its
 * `times.tsv`: ms, offset, length of each chunk as recorded).
 */
function claudeScreen(name, atMs) {
  const bytes = readFileSync(path.join(FIXTURES, `${name}.bin`));
  let end = 0;
  for (const line of readFileSync(path.join(FIXTURES, `${name}.times.tsv`), 'utf8').split(/\r?\n/)) {
    const [ms, offset, len] = line.split(/\t/).map(Number);
    if (line.trim() && ms <= atMs) end = offset + len;
  }
  return bytes.subarray(0, end);
}
/** A PowerShell prompt in `dir`, with a line of output above it. */
const shellScreen = (dir, line) => Buffer.from(`PowerShell 7.5.4\r\n\r\n${line ? `${line}\r\n\r\n` : ''}PS ${dir}> `);

const W = 'C:\\Users\\dev\\Work';
/**
 * The scenario, as the prototype's sidebar shows it: StreamSnag with sessions at work, Kaava and
 * DippMe needing you, Arcminute working, DotFlow done, Tessera failed, CertaCase idle.
 * `signals`: what the session's terminal says (the supervisor's settled facts); `exit`: it ends
 * with this code just after the client watches (an alert, as live).
 */
export const SESSIONS = [
  { id: 1, dir: `${W}\\StreamSnag`, program: 'claude', screen: ['kaava-env-turns', 84_000], signals: { title: '◐ Coordinate the offline reader', cursor_hidden: false } },
  { id: 2, dir: `${W}\\StreamSnag`, program: 'claude', screen: ['wt-env-long-turn', 85_000], signals: { title: '◐ Lint clean-up', cursor_hidden: false } },
  { id: 3, dir: `${W}\\StreamSnag`, program: 'claude', screen: ['kaava-env-turns', 161_000], signals: { title: '◐ Tests for the sync', cursor_hidden: false } },
  { id: 4, dir: `${W}\\StreamSnag`, program: 'shell', line: 'pnpm test   212 passed' },
  { id: 5, dir: `${W}\\Kaava`, program: 'claude', screen: ['kaava-env-turns', 130_000], signals: { title: '✳ Allow the write to hello.txt', cursor_hidden: true } },
  { id: 6, dir: `${W}\\DippMe`, program: 'claude', screen: ['kaava-env-turns', 175_000], signals: { title: '✳ Pick a migration', cursor_hidden: true } },
  { id: 7, dir: `${W}\\Arcminute`, program: 'claude', screen: ['wt-env-long-turn', 60_000], signals: { title: '◐ Profile the importer', cursor_hidden: false } },
  { id: 8, dir: `${W}\\DotFlow`, program: 'shell', line: 'build ok', exit: 0 },
  { id: 9, dir: `${W}\\Tessera`, program: 'shell', line: 'error: 3 tests failed', exit: 1 },
  { id: 10, dir: `${W}\\CertaCase`, program: 'shell', line: '' },
];

/**
 * Each project folder's repository, as the supervisor's watcher would say (FEATURE_REPO): fixed, so
 * the status bar is the same from run to run. A folder not here is in no repository.
 */
const T0 = Date.UTC(2026, 10, 26, 13, 2);
const clean = { changed: 0, staged: 0, modified: 0, untracked: 0, conflicted: 0 };
export const REPOS = {
  [`${W}\\StreamSnag`]: {
    root: `${W}\\StreamSnag`, branch: 'main', head: '9e6ccc4', upstream: 'origin/main', ahead: 2, behind: 1, fetched_at: T0,
    dirty: { changed: 3, staged: 1, modified: 2, untracked: 0, conflicted: 0 },
    checks: {
      build: { state: 'passed', runner: 'cargo build', command: 'cargo build --workspace', session_id: 3, at: T0 + 60_000, stale: false },
      tests: { state: 'passed', runner: 'vitest', command: 'pnpm test', passed: 212, total: 212, session_id: 4, at: T0 + 120_000, stale: false },
    },
    checked_at: T0 + 180_000,
  },
  [`${W}\\Kaava`]: {
    root: `${W}\\Kaava`, branch: 'main', head: '0b4b474', upstream: 'origin/main', ahead: 0, behind: 0, fetched_at: T0,
    dirty: { changed: 2, staged: 0, modified: 1, untracked: 0, conflicted: 1 }, op: 'merge', checked_at: T0 + 180_000,
  },
  [`${W}\\DippMe`]: {
    root: `${W}\\DippMe`, branch: 'worktree-kaava-s06-pick-a-migration', head: 'ab12cd3', dirty: clean,
    checks: { tests: { state: 'running', runner: 'cargo test', command: 'cargo test --workspace', session_id: 6, at: T0 + 150_000, stale: false } },
    checked_at: T0 + 180_000,
  },
  [`${W}\\Arcminute`]: {
    root: `${W}\\Arcminute`, branch: 'perf/importer', head: '77c60b1', upstream: 'origin/perf/importer', ahead: 0, behind: 0,
    dirty: { changed: 1, staged: 0, modified: 1, untracked: 0, conflicted: 0 },
    checks: { tests: { state: 'failed', runner: 'pytest', command: 'pytest -q', passed: 40, failed: 2, session_id: 7, at: T0 + 90_000, stale: true } },
    checked_at: T0 + 180_000,
  },
  [`${W}\\DotFlow`]: { root: `${W}\\DotFlow`, head: 'c2dc83a', dirty: clean, op: 'rebase', checked_at: T0 + 180_000 },
};

const info = (s, alive = true) => ({
  session_id: s.id, title: `S${String(s.id).padStart(2, '0')} · ${s.program === 'claude' ? 'Claude Code' : 'Shell'}`,
  program: s.program, alive, exit_code: null, cwd: s.dir,
});
const screenOf = (s) => (s.screen ? claudeScreen(...s.screen) : shellScreen(s.dir, s.line));

/** The Spy's scenario (`--spy`): what StreamSnag's and Kaava's agents are doing. Times are fixed. */
const T0 = Date.UTC(2026, 10, 26, 13, 2);
const kid = (id, name, state, extra = {}) => ({ id, kind: 'subagent', name, state, started_at: T0, tools: 0, depth: 1, ...extra });
const tool = (name, target, since = T0) => ({ name, target, since });
export const SPY = {
  1: {
    lead: { tool: tool('PowerShell', 'pnpm test'), tools: 41 },
    children: [
      kid('a1', 'Map the offline reader', 'working', { agent_type: 'Explore', tools: 14, last_tool: tool('Read', 'src/reader/progress.ts') }),
      kid('a2', 'Check the cache keys', 'working', { depth: 2, parent: 'a1', tools: 3, last_tool: tool('Grep', 'cacheKey') }),
      kid('a3', 'Write the sync tests', 'working', { tools: 9, started_at: T0 + 60_000, last_tool: tool('Edit', 'src/sync/queue.test.ts'), branch: 'worktree-agent-a3' }),
      kid('a4', 'Review the migration', 'failed', { tools: 6, finished_at: T0 + 240_000, last_tool: tool('Bash', 'cargo test -p sync') }),
      kid('a5', 'Find the flaky test', 'done', { tools: 22, finished_at: T0 + 300_000 }),
      kid('a6', 'Summarise the logs', 'done', { tools: 4, finished_at: T0 + 320_000 }),
      kid('a7', 'Old exploration', 'lost', { tools: 2 }),
    ],
    folded: { done: 2, failed: 0, lost: 0 },
  },
  2: { lead: { tools: 12 }, children: [kid('b1', 'Run the linter', 'working', { tools: 5, last_tool: tool('Bash', 'pnpm lint') })], folded: { done: 0, failed: 0, lost: 0 } },
  5: { lead: { tool: { ...tool('Write', 'hello.txt'), waiting: 'permission prompt' }, tools: 3 }, children: [], folded: { done: 0, failed: 0, lost: 0 } },
};
const SPY_ON = process.argv.includes('--spy');

// ---- RFC 6455, the little the app needs ----

function frame(opcode, payload) {
  const len = payload.length;
  const head = len < 126 ? Buffer.from([0x80 | opcode, len]) : len < 65536 ? Buffer.from([0x80 | opcode, 126, len >> 8, len & 255]) : Buffer.concat([Buffer.from([0x80 | opcode, 127, 0, 0, 0, 0]), (() => { const b = Buffer.alloc(4); b.writeUInt32BE(len); return b; })()]);
  return Buffer.concat([head, payload]);
}

/** Reads whole client frames out of `buf`; returns [frames, rest]. */
function readFrames(buf) {
  const out = [];
  for (;;) {
    if (buf.length < 2) break;
    const opcode = buf[0] & 15;
    let len = buf[1] & 127;
    let at = 2;
    if (len === 126) {
      if (buf.length < 4) break;
      len = buf.readUInt16BE(2);
      at = 4;
    } else if (len === 127) {
      if (buf.length < 10) break;
      len = Number(buf.readBigUInt64BE(2));
      at = 10;
    }
    const masked = (buf[1] & 128) !== 0;
    const need = at + (masked ? 4 : 0) + len;
    if (buf.length < need) break;
    const mask = masked ? buf.subarray(at, at + 4) : null;
    const data = Buffer.from(buf.subarray(at + (masked ? 4 : 0), need));
    if (mask) for (let i = 0; i < data.length; i++) data[i] ^= mask[i & 3];
    out.push({ opcode, data });
    buf = buf.subarray(need);
  }
  return [out, buf];
}

function serve(socket) {
  const sendJson = (m) => socket.write(frame(1, Buffer.from(JSON.stringify(m))));
  const sendOutput = (id, bytes) => {
    const head = Buffer.alloc(4);
    head.writeUInt32LE(id);
    socket.write(frame(2, Buffer.concat([head, bytes])));
  };
  const ended = new Map();
  const screen = (id) => {
    const s = SESSIONS.find((x) => x.id === id);
    if (!s) return;
    // A recording is drawn at the size it was recorded at (120 x 30, its README), as a snapshot, and
    // then fitted to its pane; a shell's screen is plain lines.
    const size = s.screen ? { cols: 120, rows: 30 } : {};
    sendJson({ type: 'attached', session: info(s, !ended.has(id)), kitty_flags: 0, ...size });
    sendOutput(id, screenOf(s));
  };
  let rest = Buffer.alloc(0);
  socket.on('data', (chunk) => {
    let frames;
    [frames, rest] = readFrames(Buffer.concat([rest, chunk]));
    for (const f of frames) {
      if (f.opcode === 8) {
        socket.end(frame(8, Buffer.alloc(0)));
        return;
      }
      if (f.opcode === 9) socket.write(frame(10, f.data));
      if (f.opcode !== 1) continue;
      const m = JSON.parse(f.data.toString('utf8'));
      if (m.type === 'hello') sendJson({ type: 'welcome', supervisor_version: '0.0.1', features: ['focus', 'pause', 'snapshot', 'signals', ...(SPY_ON ? ['spy'] : []), 'repo'] });
      else if (m.type === 'watch_repo') sendJson({ type: 'repo', path: m.path, repo: REPOS[m.path] ?? null });
      else if (m.type === 'watch_spy') for (const [id, spy] of Object.entries(SPY)) sendJson({ type: 'spy', session_id: Number(id), spy });
      else if (m.type === 'spy_detail') {
        const k = SPY[m.session_id]?.children.find((c) => c.id === m.child);
        const tools = k ? [tool('Read', 'src/reader/index.ts', T0 + 5_000), tool('Grep', 'progress', T0 + 9_000), k.last_tool ?? tool('Read', 'README.md')].filter(Boolean) : [];
        sendJson({ type: 'spy_detail', session_id: m.session_id, child: m.child, tools });
      }
      else if (m.type === 'list') sendJson({ type: 'sessions', sessions: SESSIONS.map((s) => info(s)) });
      else if (m.type === 'attach' || m.type === 'resume') screen(m.session_id);
      else if (m.type === 'watch_signals') {
        for (const s of SESSIONS) if (s.signals) sendJson({ type: 'signals', session_id: s.id, ...s.signals });
        // The ends come a moment later, as live: Done and Failed alerts.
        setTimeout(() => {
          for (const s of SESSIONS) {
            if (s.exit === undefined) continue;
            ended.set(s.id, s.exit);
            sendJson({ type: 'exited', session_id: s.id, exit_code: s.exit });
          }
        }, 200);
      }
    }
  });
  socket.on('error', () => {});
}

const port = Number(process.argv[process.argv.indexOf('--port') + 1]) || 0;
const server = createServer((_req, res) => res.writeHead(426).end());
server.on('upgrade', (req, socket) => {
  const key = req.headers['sec-websocket-key'];
  if (!key) return socket.destroy();
  const accept = createHash('sha1').update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`).digest('base64');
  socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
  serve(socket);
});
server.listen(port, '127.0.0.1', () => {
  console.log(`port ${server.address().port}`);
});
