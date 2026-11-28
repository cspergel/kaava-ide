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
 * The cargo profile a release supervisor is built with (fat LTO, one codegen unit: the workspace
 * Cargo.toml). Its output lands in `<target>/release-supervisor/`, and is installed from there
 * next to the release desktop exe (`installSupervisor`).
 */
export const RELEASE_PROFILE = 'release-supervisor';

/** The cargo arguments that build the supervisor (`release`: with RELEASE_PROFILE, its exe alone). */
export function buildArgs(release) {
  return ['build', '-p', 'kaava-supervisor', ...(release ? ['--bin', 'kaava-supervisor', '--profile', RELEASE_PROFILE] : [])];
}

/** The target directory cargo uses: CARGO_TARGET_DIR as cargo takes it (relative to the repo root, where cargo runs), else `<root>/target`. */
function targetDir(root, env) {
  return env.CARGO_TARGET_DIR ? path.win32.resolve(root, env.CARGO_TARGET_DIR) : path.win32.join(root, 'target');
}

/**
 * Where the desktop exe looks for kaava-supervisor.exe (next to itself): `<target>/<debug|release>/`.
 * A debug build is put there by cargo; a release one is installed there from `builtExe`.
 */
export function supervisorExe(root, env, release) {
  return path.win32.join(targetDir(root, env), release ? 'release' : 'debug', 'kaava-supervisor.exe');
}

/** Where cargo puts kaava-supervisor.exe: `supervisorExe`'s for debug, `<target>/release-supervisor/` for release. */
export function builtExe(root, env, release) {
  return path.win32.join(targetDir(root, env), release ? RELEASE_PROFILE : 'debug', 'kaava-supervisor.exe');
}

/** The files a release build installs next to the desktop exe: the supervisor and its ConPTY. */
export const INSTALLED = ['kaava-supervisor.exe', 'conpty.dll', 'OpenConsole.exe'];

/**
 * The cargo arguments that build the status-line command (crates/kaava-statusline: the quota
 * forecaster's opt-in exact limits), which sits next to the desktop exe like the supervisor: its
 * exe alone (not its test stand-in), with the supervisor's profile for a release build.
 */
export function statuslineBuildArgs(release) {
  return commandBuildArgs('kaava-statusline', release);
}

/** What a release build installs of the status-line command (`installSupervisor`'s `names`). */
export const STATUSLINE_INSTALLED = ['kaava-statusline.exe'];

/**
 * The commands built with the supervisor, each its crate's own exe (not a test stand-in), and for
 * a release build installed beside it: the status-line command, and `kaava-bridge` (the phone
 * companion's PC side, which the supervisor starts from beside its own exe while Phone is on;
 * without it Phone pauses with "kaava-bridge could not start").
 */
export const SIDE_COMMANDS = ['kaava-statusline', 'kaava-bridge'];

/** The cargo arguments that build one of SIDE_COMMANDS, with the supervisor's profile for a release build. */
export function commandBuildArgs(name, release) {
  return ['build', '-p', name, '--bin', name, ...(release ? ['--profile', RELEASE_PROFILE] : [])];
}

/**
 * Where the phone app (apps/phone) is built before it is built into kaava-bridge (the phone
 * companion plan, Task 7: the bridge serves the app itself through Tailscale Serve):
 * `<target>/kaava-phone-web`, beside cargo's own output, never in the repo.
 */
export function phoneWebDir(root, env) {
  return path.win32.join(targetDir(root, env), 'kaava-phone-web');
}

/** The node arguments that build the phone app into `out` with its own vite (`viteBin`), run in apps/phone. */
export function phoneBuildArgs(viteBin, out) {
  return [viteBin, 'build', '--outDir', out, '--emptyOutDir', '--logLevel', 'warn'];
}

/**
 * The environment a side command is built with: kaava-bridge gets KAAVA_PHONE_WEB (its build.rs
 * embeds every file there; without it, a placeholder page), the others the environment as it is.
 */
export function commandEnv(name, env, webDir) {
  return name === 'kaava-bridge' && webDir ? { ...env, KAAVA_PHONE_WEB: webDir } : env;
}

/**
 * Copies each of `names` (INSTALLED unless given) from `fromDir` to `toDir`, skipping a file already there byte for byte
 * (a running supervisor locks its exe, and its sessions their OpenConsole.exe: an install with
 * nothing new succeeds while they run). A file that differs is removed, then copied: replaced, not
 * written into, because cargo hard-links its outputs and writing into a link changes every name
 * it has. `toDir` is made if it is missing (a target directory with no release desktop built yet).
 * `fs`: `makeDir(path)` (recursive), `readFile(path)` (a Buffer, or throws ENOENT),
 * `removeFile(path)` and `copyFile(src, dest)`.
 * @returns {{ ok: true, copied: string[] } | { ok: false, file: string, locked: boolean, error: string }}
 *   `locked`: the copy failed because the destination is in use (EBUSY, EPERM, EACCES).
 */
export function installSupervisor(fromDir, toDir, fs, names = INSTALLED) {
  const copied = [];
  try {
    fs.makeDir(toDir);
  } catch (e) {
    return { ok: false, file: toDir, locked: false, error: String(e?.message ?? e) };
  }
  for (const name of names) {
    const src = path.win32.join(fromDir, name);
    const dest = path.win32.join(toDir, name);
    let have = null;
    try {
      have = fs.readFile(dest);
    } catch {
      /* not there yet */
    }
    try {
      if (have !== null && have.equals(fs.readFile(src))) continue;
      if (have !== null) fs.removeFile(dest);
      fs.copyFile(src, dest);
      copied.push(name);
    } catch (e) {
      const code = e?.code ?? '';
      return { ok: false, file: dest, locked: ['EBUSY', 'EPERM', 'EACCES'].includes(code), error: String(e?.message ?? e) };
    }
  }
  return { ok: true, copied };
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
  return afterLockedExe({ exe, stateDir, endpointPid, endpointImage, by: 'cargo' });
}

/**
 * What to do once `exe` could not be replaced because it is in use (by cargo, or by the install of
 * a release build: `by`), as afterFailedBuild decides it.
 */
export function afterLockedExe({ exe, stateDir, endpointPid, endpointImage, by = 'cargo' }) {
  const locked = `${exe} is in use, so ${by === 'cargo' ? 'cargo' : 'the install'} could not replace it.`;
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
