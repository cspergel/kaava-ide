import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import {
  INSTALLED,
  RELEASE_PROFILE,
  afterFailedBuild,
  afterLockedExe,
  buildArgs,
  builtExe,
  commandBuildArgs,
  commandEnv,
  phoneBuildArgs,
  phoneWebDir,
  SIDE_COMMANDS,
  installSupervisor,
  STATUSLINE_INSTALLED,
  statuslineBuildArgs,
  lockedExe,
  missingConpty,
  samePath,
  stopWarning,
  supervisorExe,
  supervisorProfile,
} from './prepare-supervisor-lib.mjs';

const EXE = 'C:\\repo\\target\\debug\\kaava-supervisor.exe';
const STATE = 'C:\\Users\\me\\AppData\\Local\\Kaava';
// What cargo printed when target\debug\kaava-supervisor.exe was running (2026-11-22).
const LOCKED = [
  '   Compiling kaava-supervisor v0.0.1 (C:\\repo\\crates\\kaava-supervisor)',
  'error: failed to remove file `C:\\repo\\target\\debug\\kaava-supervisor.exe`',
  '',
  'Caused by:',
  '  Access is denied. (os error 5)',
].join('\n');
const COMPILE_ERROR = 'error[E0425]: cannot find value `x` in this scope\n --> crates\\kaava-supervisor\\src\\main.rs:3:5';

describe('lockedExe', () => {
  it('recognises cargo failing to replace the running exe', () => {
    expect(lockedExe(LOCKED, EXE)).toBe(true);
  });

  it('recognises the linker failing to open it', () => {
    expect(lockedExe("LINK : fatal error LNK1104: cannot open file 'C:\\repo\\target\\debug\\kaava-supervisor.exe'", EXE)).toBe(true);
  });

  it('is false for a compile error, or an access error about some other file', () => {
    expect(lockedExe(COMPILE_ERROR, EXE)).toBe(false);
    expect(lockedExe('error: failed to remove file `C:\\repo\\target\\debug\\deps\\foo.pdb`\nCaused by:\n  Access is denied. (os error 5)', EXE)).toBe(false);
  });
});

describe('samePath', () => {
  it('ignores case and slash direction', () => {
    expect(samePath('c:/Repo/TARGET/debug/kaava-supervisor.exe', EXE)).toBe(true);
  });

  it('tells the release exe from the debug one', () => {
    expect(samePath('C:\\repo\\target\\release\\kaava-supervisor.exe', EXE)).toBe(false);
  });
});

describe('afterFailedBuild', () => {
  const failure = { output: LOCKED, exe: EXE, stateDir: STATE, endpointPid: 4242, endpointImage: 'c:\\repo\\target\\debug\\KAAVA-SUPERVISOR.EXE' };

  it('stops the supervisor and retries only when it runs the very exe that is locked', () => {
    expect(afterFailedBuild(failure)).toEqual({ do: 'stop-and-retry', pid: 4242 });
  });

  it('never stops anything for a build that failed for another reason', () => {
    expect(afterFailedBuild({ ...failure, output: COMPILE_ERROR })).toEqual({ do: 'fail', message: 'cargo build failed (see above).' });
  });

  it('leaves a supervisor that runs another exe alone, and says so', () => {
    const step = afterFailedBuild({ ...failure, endpointImage: 'C:\\Program Files\\Kaava\\kaava-supervisor.exe' });
    expect(step.do).toBe('fail');
    expect(step.message).toBe(
      'C:\\repo\\target\\debug\\kaava-supervisor.exe is in use, so cargo could not replace it. The supervisor of C:\\Users\\me\\AppData\\Local\\Kaava (pid 4242) runs C:\\Program Files\\Kaava\\kaava-supervisor.exe, not this exe, so it is left running. Stop whatever runs C:\\repo\\target\\debug\\kaava-supervisor.exe, then build again.',
    );
  });

  it('stops nothing when the state directory names no running supervisor', () => {
    for (const missing of [{ endpointPid: null, endpointImage: null }, { endpointPid: 4242, endpointImage: null }]) {
      const step = afterFailedBuild({ ...failure, ...missing });
      expect(step.do).toBe('fail');
      expect(step.message).toContain('No supervisor of C:\\Users\\me\\AppData\\Local\\Kaava is running it');
    }
  });
});

describe('stopWarning', () => {
  it('says how many sessions end', () => {
    expect(stopWarning(4242, 3)).toContain('This ENDS its 3 sessions');
    expect(stopWarning(4242, 1)).toContain('This ENDS its 1 session:');
    expect(stopWarning(4242, 0)).toContain('This ENDS its 0 sessions');
  });

  it('still warns when the count is unknown', () => {
    expect(stopWarning(4242, null)).toContain('This ENDS ALL of its sessions (count unknown)');
    expect(stopWarning(4242, null)).toContain('STOPPING kaava-supervisor (pid 4242)');
  });
});

describe('supervisorExe', () => {
  const root = 'C:\\repo';
  it('is in the repo target directory by default', () => {
    expect(supervisorExe(root, {}, false)).toBe('C:\\repo\\target\\debug\\kaava-supervisor.exe');
    expect(supervisorExe(root, {}, true)).toBe('C:\\repo\\target\\release\\kaava-supervisor.exe');
  });
  it('follows CARGO_TARGET_DIR, absolute or relative to the repo (where cargo runs)', () => {
    expect(supervisorExe(root, { CARGO_TARGET_DIR: 'D:\\scratch\\t' }, false)).toBe('D:\\scratch\\t\\debug\\kaava-supervisor.exe');
    expect(supervisorExe(root, { CARGO_TARGET_DIR: 'out' }, true)).toBe('C:\\repo\\out\\release\\kaava-supervisor.exe');
    expect(supervisorExe(root, { CARGO_TARGET_DIR: '' }, false)).toBe('C:\\repo\\target\\debug\\kaava-supervisor.exe');
  });
});

describe('the phone app in the bridge (the phone companion plan, Task 7)', () => {
  const root = 'C:\\repo';
  it('is built beside cargo\'s output, never in the repo, and named to kaava-bridge alone', () => {
    expect(phoneWebDir(root, {})).toBe('C:\\repo\\target\\kaava-phone-web');
    expect(phoneWebDir(root, { CARGO_TARGET_DIR: 'D:\\t' })).toBe('D:\\t\\kaava-phone-web');
    expect(phoneBuildArgs('C:\\repo\\apps\\phone\\node_modules\\vite\\bin\\vite.js', 'D:\\t\\kaava-phone-web')).toEqual([
      'C:\\repo\\apps\\phone\\node_modules\\vite\\bin\\vite.js',
      'build',
      '--outDir',
      'D:\\t\\kaava-phone-web',
      '--emptyOutDir',
      '--logLevel',
      'warn',
    ]);
    expect(commandEnv('kaava-bridge', { A: '1' }, 'D:\\t\\kaava-phone-web')).toEqual({ A: '1', KAAVA_PHONE_WEB: 'D:\\t\\kaava-phone-web' });
    expect(commandEnv('kaava-statusline', { A: '1' }, 'D:\\t\\kaava-phone-web')).toEqual({ A: '1' });
    // Not built (no install yet): the bridge's placeholder, nothing named.
    expect(commandEnv('kaava-bridge', { A: '1' }, null)).toEqual({ A: '1' });
  });
  it('is what the bridge\'s build.rs reads', () => {
    const build = readFileSync(new URL('../../../crates/kaava-bridge/build.rs', import.meta.url), 'utf8');
    expect(build).toContain('env::var_os("KAAVA_PHONE_WEB")');
  });
});

describe('the release build (RELEASE_PROFILE)', () => {
  const root = 'C:\\repo';

  it('builds the supervisor alone with the LTO profile; debug builds as before', () => {
    expect(buildArgs(true)).toEqual(['build', '-p', 'kaava-supervisor', '--bin', 'kaava-supervisor', '--profile', 'release-supervisor']);
    expect(buildArgs(false)).toEqual(['build', '-p', 'kaava-supervisor']);
  });

  it("is built in the profile's own directory and installed beside the release desktop exe", () => {
    expect(builtExe(root, {}, true)).toBe('C:\\repo\\target\\release-supervisor\\kaava-supervisor.exe');
    expect(supervisorExe(root, {}, true)).toBe('C:\\repo\\target\\release\\kaava-supervisor.exe');
    expect(builtExe(root, { CARGO_TARGET_DIR: 'D:\\t' }, true)).toBe('D:\\t\\release-supervisor\\kaava-supervisor.exe');
    expect(builtExe(root, {}, false)).toBe(supervisorExe(root, {}, false));
  });

  it('is the profile the workspace defines: fat LTO, one codegen unit, panics unwinding', () => {
    const toml = readFileSync(new URL('../../../Cargo.toml', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
    const section = toml.split(`\n[profile.${RELEASE_PROFILE}]\n`)[1]?.split('\n[')[0] ?? '';
    const settings = Object.fromEntries(
      section
        .split('\n')
        .filter((l) => /^[a-z-]+ = /.test(l))
        .map((l) => l.split(' = ')),
    );
    expect(settings).toEqual({ inherits: '"release"', lto: '"fat"', 'codegen-units': '1', panic: '"unwind"' });
  });
});

describe('installSupervisor', () => {
  const FROM = 'C:\\t\\release-supervisor';
  const TO = 'C:\\t\\release';
  /**
   * A fake file system: `files` by path; `locked` paths refuse to be replaced, as a running exe
   * does; `dirs` are the directories that exist (a copy into another fails, as copyFileSync does).
   */
  function fakeFs(files, locked = new Set(), dirs = new Set([FROM, TO])) {
    const copies = [];
    const removed = [];
    return {
      copies,
      removed,
      dirs,
      makeDir: (p) => dirs.add(p),
      removeFile: (p) => {
        if (locked.has(p)) throw Object.assign(new Error(`EPERM: operation not permitted, unlink '${p}'`), { code: 'EPERM' });
        files.delete(p);
        removed.push(p);
      },
      readFile: (p) => {
        if (!files.has(p)) throw Object.assign(new Error(`ENOENT: ${p}`), { code: 'ENOENT' });
        return Buffer.from(files.get(p));
      },
      copyFile: (src, dest) => {
        if (!files.has(src)) throw Object.assign(new Error(`ENOENT: ${src}`), { code: 'ENOENT' });
        if (!dirs.has(dest.slice(0, dest.lastIndexOf('\\')))) throw Object.assign(new Error(`ENOENT: no such file or directory, copyfile '${src}' -> '${dest}'`), { code: 'ENOENT' });
        if (files.has(dest)) throw new Error(`${dest} was written into, not replaced`);
        if (locked.has(dest)) throw Object.assign(new Error(`EBUSY: resource busy or locked, copyfile '${src}' -> '${dest}'`), { code: 'EBUSY' });
        files.set(dest, files.get(src));
        copies.push(dest);
      },
    };
  }
  const built = () => new Map(INSTALLED.map((n) => [`${FROM}\\${n}`, `new ${n}`]));

  it('copies the supervisor and its ConPTY next to the desktop exe', () => {
    const fs = fakeFs(built());
    expect(installSupervisor(FROM, TO, fs)).toEqual({ ok: true, copied: ['kaava-supervisor.exe', 'conpty.dll', 'OpenConsole.exe'] });
    expect(fs.copies).toEqual(INSTALLED.map((n) => `${TO}\\${n}`));
  });

  it('makes the directory in a target where no release desktop was built yet', () => {
    const fs = fakeFs(built(), new Set(), new Set([FROM]));
    expect(installSupervisor(FROM, TO, fs)).toEqual({ ok: true, copied: ['kaava-supervisor.exe', 'conpty.dll', 'OpenConsole.exe'] });
    expect(fs.dirs.has(TO)).toBe(true);
  });

  it('skips what is already there byte for byte, so a running supervisor (locked) is no obstacle', () => {
    const files = built();
    for (const n of INSTALLED) files.set(`${TO}\\${n}`, `new ${n}`);
    const fs = fakeFs(files, new Set(INSTALLED.map((n) => `${TO}\\${n}`)));
    expect(installSupervisor(FROM, TO, fs)).toEqual({ ok: true, copied: [] });
  });

  it('replaces an older copy, and says when the one to replace is in use', () => {
    const files = built();
    files.set(`${TO}\\conpty.dll`, 'new conpty.dll');
    files.set(`${TO}\\kaava-supervisor.exe`, 'old');
    const fresh = fakeFs(new Map(files));
    expect(installSupervisor(FROM, TO, fresh)).toEqual({ ok: true, copied: ['kaava-supervisor.exe', 'OpenConsole.exe'] });
    expect(fresh.removed).toEqual([`${TO}\\kaava-supervisor.exe`]); // replaced (cargo's outputs are hard links), not written into
    const r = installSupervisor(FROM, TO, fakeFs(files, new Set([`${TO}\\kaava-supervisor.exe`])));
    expect(r).toMatchObject({ ok: false, file: `${TO}\\kaava-supervisor.exe`, locked: true });
  });

  it('a build that produced nothing to install is a failure, not a lock', () => {
    const r = installSupervisor(FROM, TO, fakeFs(new Map()));
    expect(r).toMatchObject({ ok: false, file: `${TO}\\kaava-supervisor.exe`, locked: false });
  });

  it('an install blocked by the running supervisor of this state directory stops it, as a locked build does', () => {
    const exe = `${TO}\\kaava-supervisor.exe`;
    expect(afterLockedExe({ exe, stateDir: STATE, endpointPid: 7, endpointImage: exe, by: 'install' })).toEqual({ do: 'stop-and-retry', pid: 7 });
    const other = afterLockedExe({ exe, stateDir: STATE, endpointPid: 7, endpointImage: 'C:\\elsewhere\\kaava-supervisor.exe', by: 'install' });
    expect(other.do).toBe('fail');
    expect(other.message).toContain('is in use, so the install could not replace it.');
  });
});

describe('missingConpty', () => {
  const exe = 'C:\\t\\debug\\kaava-supervisor.exe';
  it('names the bundled ConPTY files that are not next to the supervisor', () => {
    const have = new Set(['C:\\t\\debug\\conpty.dll']);
    expect(missingConpty(exe, (p) => have.has(p))).toEqual(['C:\\t\\debug\\OpenConsole.exe']);
    expect(missingConpty(exe, () => true)).toEqual([]);
    expect(missingConpty(exe, () => false)).toEqual(['C:\\t\\debug\\conpty.dll', 'C:\\t\\debug\\OpenConsole.exe']);
  });
});

describe('supervisorProfile', () => {
  // What @tauri-apps/cli 2.12.6 passes its hooks (captured 2026-11-23, and again for `tauri build`,
  // `tauri build --debug` and `tauri dev`, with a beforeBuildCommand / beforeDevCommand that wrote
  // its environment and exited 1): every hook gets TAURI_ENV_PLATFORM, _ARCH, _FAMILY,
  // _PLATFORM_VERSION and _TARGET_TRIPLE (and TAURI_CONFIG, TAURI_CLI_VERBOSITY); TAURI_ENV_DEBUG
  // is "true" for `tauri dev` and `tauri build --debug`, and not set at all for a release
  // `tauri build` (never "false").
  const TAURI = { TAURI_ENV_ARCH: 'x86_64', TAURI_ENV_FAMILY: 'windows', TAURI_ENV_PLATFORM: 'windows', TAURI_ENV_PLATFORM_VERSION: '10.0.26200', TAURI_ENV_TARGET_TRIPLE: 'x86_64-pc-windows-msvc' };

  it('is release for a release `tauri build`, which sets no TAURI_ENV_DEBUG', () => {
    expect(supervisorProfile(TAURI, [])).toBe('release');
  });

  it('is debug for `tauri dev` and `tauri build --debug`', () => {
    expect(supervisorProfile({ ...TAURI, TAURI_ENV_DEBUG: 'true' }, [])).toBe('debug');
  });

  it('is debug when run by hand (`pnpm dev`, `pnpm build`: no Tauri variables)', () => {
    expect(supervisorProfile({}, [])).toBe('debug');
    expect(supervisorProfile({ TAURI_ENV_DEBUG: 'false' }, [])).toBe('debug');
  });

  it('is debug when run by hand with stray TAURI_ENV_* variables but none Tauri always sets', () => {
    // Left in a shell by an earlier experiment, or set by hand: not a Tauri hook.
    expect(supervisorProfile({ TAURI_ENV_ARCH: 'x86_64' }, [])).toBe('debug');
    expect(supervisorProfile({ TAURI_ENV_TARGET_TRIPLE: 'x86_64-pc-windows-msvc', TAURI_ENV_FAMILY: 'windows' }, [])).toBe('debug');
    expect(supervisorProfile({ TAURI_ENV_PLATFORM: '' }, [])).toBe('debug');
  });

  it('is release for a Tauri hook, which always has TAURI_ENV_PLATFORM, whatever else it lacks', () => {
    expect(supervisorProfile({ TAURI_ENV_PLATFORM: 'windows' }, [])).toBe('release');
  });

  it('is what --release or --debug says, whatever the environment', () => {
    expect(supervisorProfile({}, ['--release'])).toBe('release');
    expect(supervisorProfile({ ...TAURI, TAURI_ENV_DEBUG: 'true' }, ['--release'])).toBe('release');
    expect(supervisorProfile(TAURI, ['--debug'])).toBe('debug');
  });
});

describe('the status-line command (kaava-statusline)', () => {
  it('builds its own exe, not its test stand-in, with the supervisor profile for a release', () => {
    expect(statuslineBuildArgs(true)).toEqual(['build', '-p', 'kaava-statusline', '--bin', 'kaava-statusline', '--profile', 'release-supervisor']);
    expect(statuslineBuildArgs(false)).toEqual(['build', '-p', 'kaava-statusline', '--bin', 'kaava-statusline']);
  });

  it('is installed beside the desktop exe by the same copy, alone', () => {
    const files = new Map([
      ['C:\\from\\kaava-statusline.exe', Buffer.from('new')],
      ['C:\\from\\kaava-supervisor.exe', Buffer.from('sup')],
    ]);
    const copies = [];
    const fs = {
      makeDir: () => {},
      readFile: (p) => {
        if (!files.has(p)) throw Object.assign(new Error('ENOENT'), { code: 'ENOENT' });
        return files.get(p);
      },
      removeFile: (p) => files.delete(p),
      copyFile: (s, d) => {
        copies.push(d);
        files.set(d, files.get(s));
      },
    };
    expect(installSupervisor('C:\\from', 'C:\\to', fs, STATUSLINE_INSTALLED)).toEqual({ ok: true, copied: ['kaava-statusline.exe'] });
    expect(copies).toEqual(['C:\\to\\kaava-statusline.exe']);
    expect(installSupervisor('C:\\from', 'C:\\to', fs, STATUSLINE_INSTALLED)).toEqual({ ok: true, copied: [] });
  });
});

// The supervisor starts kaava-bridge.exe from beside its own exe while Phone is on
// (crates/kaava-supervisor/src/bridge_host.rs); a built app without it paused Phone with "could not start".
describe('the phone bridge (kaava-bridge), built and installed beside the supervisor', () => {
  it('is a side command, after the status line, built as its own exe with the supervisor profile for a release', () => {
    expect(SIDE_COMMANDS).toEqual(['kaava-statusline', 'kaava-bridge']);
    expect(commandBuildArgs('kaava-bridge', true)).toEqual(['build', '-p', 'kaava-bridge', '--bin', 'kaava-bridge', '--profile', 'release-supervisor']);
    expect(commandBuildArgs('kaava-bridge', false)).toEqual(['build', '-p', 'kaava-bridge', '--bin', 'kaava-bridge']);
  });

  it('the script builds and installs every side command, on both of its paths', () => {
    const script = readFileSync(new URL('./prepare-supervisor.mjs', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
    expect(script).toContain('SIDE_COMMANDS.every((name) => prepareCommand(name))');
    expect(script).toContain("spawnSync('cargo', [...commandBuildArgs(name, release),");
    expect(script).toContain('installSupervisor(path.dirname(built), path.dirname(exe), fs, [`${name}.exe`])');
    expect(script).toContain('if (installed?.ok) finish(prepareCommands());');
    expect(script).toContain('finish(build().ok && install().ok && prepareCommands());');
  });

  it("the perf harness's -BuildOnly copy takes it beside the supervisor, as it does the status line", () => {
    const ps1 = readFileSync(new URL('../../../scripts/ui-perf.ps1', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
    expect(ps1).toContain("$bridge = Join-Path $target 'release-supervisor\\kaava-bridge.exe'");
    expect(ps1).toContain('if (Test-Path -LiteralPath $bridge) { Copy-Item -LiteralPath $bridge -Destination $dest -Force }');
  });
});
