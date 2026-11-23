// Builds kaava-supervisor.exe next to the desktop exe, for the same profile (`pnpm dev` / `build`;
// `--release` / `--debug` to choose by hand, as this script's own arguments:
// `node scripts/prepare-supervisor.mjs --release`, not `pnpm dev --release`, which hands them to vite),
// in the target directory cargo uses (CARGO_TARGET_DIR, else <repo>/target), and checks that the
// bundled ConPTY (conpty.dll + OpenConsole.exe, which the supervisor's build script puts there)
// sits next to it.
//
// A running supervisor locks its exe, and stopping it ends every live session, so it is never
// stopped up front. The build runs first; a build with nothing to do succeeds even while the exe
// runs. Only if cargo then fails because the exe is in use, and the supervisor of this state
// directory (KAAVA_STATE_DIR, else %LOCALAPPDATA%\Kaava) runs that very exe, is it stopped, with
// a loud warning and the number of sessions that end, and the build retried. The decisions are in
// prepare-supervisor-lib.mjs.
import { spawnSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterFailedBuild, missingConpty, stopWarning, supervisorExe, supervisorProfile } from './prepare-supervisor-lib.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
// The desktop exe's profile (see supervisorProfile: Tauri sets no TAURI_ENV_DEBUG for a release build).
const release = supervisorProfile(process.env, process.argv.slice(2)) === 'release';
const exe = supervisorExe(root, process.env, release);
const stateDir = process.env.KAAVA_STATE_DIR || path.join(process.env.LOCALAPPDATA ?? '', 'Kaava');

/** Runs cargo; its stderr is shown as it comes and also returned, to look for the lock error. */
function build() {
  const args = ['build', '-p', 'kaava-supervisor', ...(release ? ['--release'] : []), ...(process.stderr.isTTY ? ['--color', 'always'] : [])];
  const r = spawnSync('cargo', args, { cwd: root, stdio: ['inherit', 'inherit', 'pipe'], encoding: 'utf8' });
  if (r.error) throw r.error;
  process.stderr.write(r.stderr);
  return { ok: r.status === 0, output: r.stderr };
}

function readEndpoint() {
  try {
    return JSON.parse(readFileSync(path.join(stateDir, 'supervisor.json'), 'utf8'));
  } catch {
    return null;
  }
}

/** The exe path of a running process, or null. */
function imageOf(pid) {
  const r = spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', `(Get-Process -Id ${Number(pid)} -ErrorAction Stop).Path`], {
    encoding: 'utf8',
  });
  const out = r.status === 0 ? r.stdout.trim() : '';
  return out || null;
}

/** The supervisor's session count, asked over its endpoint (`list`); null if it does not answer. */
function countSessions(ep) {
  return new Promise((resolve) => {
    let ws;
    const done = (n) => {
      clearTimeout(timer);
      try {
        ws?.close();
      } catch {
        /* already closed */
      }
      resolve(n);
    };
    const timer = setTimeout(() => done(null), 3000);
    try {
      ws = new WebSocket(`ws://127.0.0.1:${ep.port}`);
    } catch {
      done(null);
      return;
    }
    ws.onopen = () => ws.send(JSON.stringify({ type: 'hello', token: ep.token }));
    ws.onmessage = (ev) => {
      const m = JSON.parse(String(ev.data));
      if (m.type === 'welcome') ws.send(JSON.stringify({ type: 'list' }));
      else done(m.type === 'sessions' ? m.sessions.filter((s) => s.alive).length : null);
    };
    ws.onerror = () => done(null);
    ws.onclose = () => done(null);
  });
}

/** Exits: 0 if the supervisor and its bundled ConPTY are in place. */
function finish(ok) {
  if (!ok) process.exit(1);
  const missing = missingConpty(exe, existsSync);
  if (missing.length > 0) {
    console.error(`\nprepare-supervisor: missing next to ${exe}: ${missing.join(', ')}. Sessions would run under the inbox conhost (see vendor/conpty).`);
    process.exit(1);
  }
  process.exit(0);
}

console.error(`prepare-supervisor: building the ${release ? 'release' : 'debug'} kaava-supervisor (${exe})`);
const first = build();
if (first.ok) finish(true);

const ep = readEndpoint();
const step = afterFailedBuild({
  output: first.output,
  exe,
  stateDir,
  endpointPid: ep?.pid ?? null,
  endpointImage: ep ? imageOf(ep.pid) : null,
});
if (step.do === 'fail') {
  console.error(`\nprepare-supervisor: ${step.message}`);
  process.exit(1);
}
console.error(`\n${stopWarning(step.pid, await countSessions(ep))}\n`);
const stopped = spawnSync(exe, ['stop'], { stdio: 'inherit' });
if (stopped.status !== 0) process.exit(stopped.status ?? 1);
finish(build().ok);
