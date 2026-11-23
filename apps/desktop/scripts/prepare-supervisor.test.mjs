import { describe, expect, it } from 'vitest';
import { afterFailedBuild, lockedExe, missingConpty, samePath, stopWarning, supervisorExe, supervisorProfile } from './prepare-supervisor-lib.mjs';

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
