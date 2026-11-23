// The decisions prepare-supervisor.mjs makes, as pure functions (prepare-supervisor.test.mjs).
//
// A running supervisor locks its exe, so `cargo build` fails to replace it ("Access is denied").
// Stopping the supervisor ends every live session, so it is only done when it is needed and safe:
// the build actually failed on the locked exe, and the supervisor in this state directory runs
// that very exe. Anything else is left alone and reported.
import path from 'node:path';

/**
 * Whether cargo's output says it could not replace `exe` because the file is in use: cargo's
 * "failed to remove file `…\kaava-supervisor.exe`" / "failed to link or copy" caused by
 * "Access is denied. (os error 5)" (or a sharing violation, os error 32), or the linker's
 * LNK1104 "cannot open file '…\kaava-supervisor.exe'".
 */
export function lockedExe(output, exe) {
  const name = path.basename(exe).toLowerCase();
  const text = output.toLowerCase();
  if (!text.includes(name)) return false;
  return text.includes('os error 5') || text.includes('access is denied') || text.includes('os error 32') || text.includes('lnk1104');
}

/**
 * The cargo profile to build the supervisor with: the desktop exe's. `--release` or `--debug` among
 * the script's own arguments decides: `node scripts/prepare-supervisor.mjs --release`. (Not
 * `pnpm dev --release` or `pnpm build --release`: pnpm appends those to the script's last command,
 * vite, and this script never sees them.) Otherwise, when the Tauri CLI runs it (as
 * `beforeDevCommand` / `beforeBuildCommand`: Tauri 2.12 gives every hook TAURI_ENV_PLATFORM,
 * _ARCH, _FAMILY, _PLATFORM_VERSION and _TARGET_TRIPLE), release unless TAURI_ENV_DEBUG is "true":
 * Tauri 2 sets that only for `tauri dev` and `tauri build --debug`, and leaves it unset for a
 * release build (it never sets "false", so testing for "false" built a debug supervisor for every
 * release build). A hook is told by TAURI_ENV_PLATFORM, which Tauri always sets: stray TAURI_ENV_*
 * variables left in a shell do not make a hand run (`pnpm dev`, `pnpm build`) release; that is debug.
 * @returns {'release' | 'debug'}
 */
export function supervisorProfile(env, argv) {
  if (argv.includes('--release')) return 'release';
  if (argv.includes('--debug')) return 'debug';
  const byTauri = Boolean(env.TAURI_ENV_PLATFORM);
  return byTauri && env.TAURI_ENV_DEBUG !== 'true' ? 'release' : 'debug';
}

/**
 * Where cargo puts kaava-supervisor.exe: `<target>/<debug|release>/`, with `<target>` taken from
 * CARGO_TARGET_DIR as cargo takes it (relative to the directory cargo runs in, the repo root)
 * and `<root>/target` without it.
 */
export function supervisorExe(root, env, release) {
  const target = env.CARGO_TARGET_DIR ? path.win32.resolve(root, env.CARGO_TARGET_DIR) : path.win32.join(root, 'target');
  return path.win32.join(target, release ? 'release' : 'debug', 'kaava-supervisor.exe');
}

/**
 * The bundled ConPTY files (vendor/conpty, put there by crates/kaava-supervisor/build.rs) that are
 * not next to `exe`. Without them, sessions silently run under the inbox conhost.
 */
export function missingConpty(exe, exists) {
  const dir = path.win32.dirname(exe);
  return ['conpty.dll', 'OpenConsole.exe'].map((f) => path.win32.join(dir, f)).filter((f) => !exists(f));
}

/** Whether two Windows paths name the same file (case-insensitive, `/` or `\`, `.` / `..`). */
export function samePath(a, b) {
  const norm = (p) => path.win32.resolve(p).toLowerCase();
  return norm(a) === norm(b);
}

/**
 * What to do after a failed build.
 * @param {{ output: string, exe: string, stateDir: string, endpointPid: number | null, endpointImage: string | null }} failure
 *   `output`: cargo's stderr. `endpointPid`: the pid in the state directory's endpoint file, if
 *   any. `endpointImage`: that process's exe path, if it is running.
 * @returns {{ do: 'stop-and-retry', pid: number } | { do: 'fail', message: string }}
 */
export function afterFailedBuild({ output, exe, stateDir, endpointPid, endpointImage }) {
  if (!lockedExe(output, exe)) return { do: 'fail', message: 'cargo build failed (see above).' };
  const locked = `${exe} is in use, so cargo could not replace it.`;
  if (endpointPid === null || endpointImage === null) {
    return {
      do: 'fail',
      message: `${locked} No supervisor of ${stateDir} is running it (one started with another KAAVA_STATE_DIR, or another program?). Stop that process, then build again.`,
    };
  }
  if (!samePath(endpointImage, exe)) {
    return {
      do: 'fail',
      message: `${locked} The supervisor of ${stateDir} (pid ${endpointPid}) runs ${endpointImage}, not this exe, so it is left running. Stop whatever runs ${exe}, then build again.`,
    };
  }
  return { do: 'stop-and-retry', pid: endpointPid };
}

/** The warning printed before the supervisor is stopped: every live session ends with it. */
export function stopWarning(pid, sessions) {
  const what =
    sessions === null ? 'ALL of its sessions (count unknown)' : sessions === 1 ? 'its 1 session' : `its ${sessions} sessions`;
  const bar = '!'.repeat(78);
  return [
    bar,
    `!! STOPPING kaava-supervisor (pid ${pid}) so its exe can be rebuilt.`,
    `!! This ENDS ${what}: every Claude and shell tab it runs is closed.`,
    bar,
  ].join('\n');
}
