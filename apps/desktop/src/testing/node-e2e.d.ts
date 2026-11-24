// The few Node.js APIs the tests that run in Node use (claude.e2e, replay.bench, widths, snapshot.fidelity, snapshot.differential, reflow.fixtures, design/tokens, styles.lint; under Vitest). The project has no
// @types/node; these declarations cover exactly those calls, so the tests are typechecked too.
declare const process: { env: Record<string, string | undefined>; cwd(): string; execPath: string };

declare module 'node:child_process' {
  export interface ChildProcess {
    exitCode: number | null;
    kill(): boolean;
    once(event: 'exit', listener: () => void): this;
  }
  export function spawn(command: string, args: string[], options: { env?: Record<string, string | undefined>; stdio?: 'ignore' }): ChildProcess;
  export function execFileSync(command: string, args: string[], options: { encoding: 'utf8'; maxBuffer?: number }): string;
}

declare module 'node:crypto' {
  export function createHash(algorithm: 'sha256'): { update(data: string, encoding: 'utf8'): { digest(encoding: 'hex'): string } };
}

declare module 'node:fs' {
  export function existsSync(path: string): boolean;
  export function readdirSync(path: string): string[];
  export function readdirSync(path: string, options: { withFileTypes: true }): Array<{ name: string; isDirectory(): boolean }>;
  export function readFileSync(path: string, encoding: 'utf8'): string;
  export function readFileSync(path: string): Uint8Array;
  export function rmSync(path: string, options?: { force?: boolean }): void;
  export function writeFileSync(path: string, data: string): void;
}

declare module 'node:path' {
  const path: {
    join(...parts: string[]): string;
    dirname(p: string): string;
    resolve(...parts: string[]): string;
    relative(from: string, to: string): string;
  };
  export default path;
}

declare module 'node:url' {
  export function fileURLToPath(url: URL | string): string;
}
