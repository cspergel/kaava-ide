// Builds kaava-supervisor.exe next to the desktop exe, for the same profile (`pnpm dev` / `build`;
// `--release` / `--debug` to choose by hand, as this script's own arguments:
// `node scripts/prepare-supervisor.mjs --release`, not `pnpm dev --release`, which hands them to vite),
// in the target directory cargo uses (CARGO_TARGET_DIR, else <repo>/target), and checks that the
// bundled ConPTY (conpty.dll + OpenConsole.exe, which the supervisor's build script puts there)
// sits next to it. A release supervisor is built with its own profile, `release-supervisor` (fat
// LTO: the workspace Cargo.toml), into target/release-supervisor/, and installed from there, with
// its ConPTY, into target/release/ beside the desktop exe.
//
// A running supervisor locks its exe, and stopping it ends every live session, so it is never
// stopped up front. The build runs first; a build with nothing to do succeeds even while the exe
// runs, and so does an install with nothing new. Only if cargo (or the install) then fails because
// the exe is in use, and the supervisor of this state directory (KAAVA_STATE_DIR, else
// %LOCALAPPDATA%\Kaava) runs that very exe, is it stopped, with a loud warning and the number of
// sessions that end, and the build retried. The decisions are in prepare-supervisor-lib.mjs.
import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, readFileSync, unlinkSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  afterFailedBuild,
  afterLockedExe,
  buildArgs,
  builtExe,
  installSupervisor,
  missingConpty,
  commandBuildArgs,
  commandEnv,
  phoneBuildArgs,
  phoneWebDir,
  SIDE_COMMANDS,
  stopWarning,
  supervisorExe,
  supervisorProfile,
} from './prepare-supervisor-lib.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
// The desktop exe's profile (see supervisorProfile: Tauri sets no TAURI_ENV_DEBUG for a release build).
const release = supervisorProfile(process.env, process.argv.slice(2)) === 'release';
const exe = supervisorExe(root, process.env, release);
const built = builtExe(root, process.env, release);
const stateDir = process.env.KAAVA_STATE_DIR || path.join(process.env.LOCALAPPDATA ?? '', 'Kaava');

/** Runs cargo; its stderr is shown as it comes and also returned, to look for the lock error. */
function build() {
  const args = [...buildArgs(release), ...(process.stderr.isTTY ? ['--color', 'always'] : [])];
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

/** A release build's install next to the desktop exe (a debug one is built there): see installSupervisor. */
function install() {
  if (!release) return { ok: true, copied: [] };
  const r = installSupervisor(path.dirname(built), path.dirname(exe), {
    readFile: (p) => readFileSync(p),
    makeDir: (p) => mkdirSync(p, { recursive: true }),
    removeFile: (p) => unlinkSync(p),
    copyFile: (s, d) => copyFileSync(s, d),
  });
  if (r.ok && r.copied.length > 0) console.error(`prepare-supervisor: installed ${r.copied.join(', ')} in ${path.dirname(exe)}`);
  if (!r.ok) console.error(`prepare-supervisor: could not install ${r.file}: ${r.error}`);
  return r;
}

/**
 * Builds one of the side commands (SIDE_COMMANDS: the status-line command, crates/kaava-statusline,
 * and the phone bridge, crates/kaava-bridge) for the same profile and, for a release build,
 * installs it beside the desktop exe, where the supervisor looks for the bridge. Neither is needed
 * to run sessions (Claude Code runs the status line only for a user who added it to their own
 * settings; the supervisor starts the bridge only while Phone is on), but a failure is reported
 * and fails the script: run it again.
 */
function prepareCommand(name) {
  const webDir = name === 'kaava-bridge' ? buildPhoneWeb() : null;
  const r = spawnSync('cargo', [...commandBuildArgs(name, release), ...(process.stderr.isTTY ? ['--color', 'always'] : [])], { cwd: root, stdio: 'inherit', env: commandEnv(name, process.env, webDir) });
  if (r.error || r.status !== 0) {
    console.error(`prepare-supervisor: could not build ${name} (see above).`);
    return false;
  }
  if (!release) return true;
  const fs = {
    readFile: (p) => readFileSync(p),
    makeDir: (p) => mkdirSync(p, { recursive: true }),
    removeFile: (p) => unlinkSync(p),
    copyFile: (s, d) => copyFileSync(s, d),
  };
  const i = installSupervisor(path.dirname(built), path.dirname(exe), fs, [`${name}.exe`]);
  if (i.ok && i.copied.length > 0) console.error(`prepare-supervisor: installed ${i.copied.join(', ')} in ${path.dirname(exe)}`);
  if (!i.ok) console.error(`prepare-supervisor: could not install ${i.file}: ${i.error}`);
  return i.ok;
}

/**
 * Builds the phone app (apps/phone, its own vite) into phoneWebDir, for kaava-bridge to embed (the
 * phone companion plan, Task 7). Its folder, or null if it can't be built (no `pnpm install` in
 * apps/phone yet, or the build failed): the bridge is then built with its placeholder page, and
 * this says so. Sessions don't need it.
 */
function buildPhoneWeb() {
  const phone = path.join(root, 'apps', 'phone');
  const vite = path.join(phone, 'node_modules', 'vite', 'bin', 'vite.js');
  if (!existsSync(vite)) {
    console.error('prepare-supervisor: the phone app is not installed (run `pnpm install` in apps/phone): kaava-bridge is built without it.');
    return null;
  }
  const out = phoneWebDir(root, process.env);
  const r = spawnSync(process.execPath, phoneBuildArgs(vite, out), { cwd: phone, stdio: 'inherit', env: { ...process.env, NODE_ENV: 'production' } });
  if (r.error || r.status !== 0) {
    console.error('prepare-supervisor: could not build the phone app (see above): kaava-bridge is built without it.');
    return null;
  }
  return out;
}

/** Every side command, in order, stopping at the first that fails. */
function prepareCommands() {
  return SIDE_COMMANDS.every((name) => prepareCommand(name));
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

console.error(`prepare-supervisor: building the ${release ? 'release' : 'debug'} kaava-supervisor (${built})`);
const first = build();
const installed = first.ok ? install() : null;
if (installed?.ok) finish(prepareCommands());
if (installed && !installed.locked) process.exit(1);

const ep = readEndpoint();
const running = { stateDir, endpointPid: ep?.pid ?? null, endpointImage: ep ? imageOf(ep.pid) : null };
const step = installed ? afterLockedExe({ exe: installed.file, ...running, by: 'install' }) : afterFailedBuild({ output: first.output, exe: built, ...running });
if (step.do === 'fail') {
  console.error(`\nprepare-supervisor: ${step.message}`);
  process.exit(1);
}
console.error(`\n${stopWarning(step.pid, await countSessions(ep))}\n`);
// The exe that is locked is the one the supervisor runs (afterLockedExe checked).
const stopped = spawnSync(installed ? installed.file : built, ['stop'], { stdio: 'inherit' });
if (stopped.status !== 0) process.exit(stopped.status ?? 1);
finish(build().ok && install().ok && prepareCommands());
