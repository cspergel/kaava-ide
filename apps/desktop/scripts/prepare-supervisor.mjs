import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
const release = process.env.TAURI_ENV_DEBUG === 'false';
const exe = path.join(root, 'target', release ? 'release' : 'debug', 'kaava-supervisor.exe');

if (existsSync(exe)) spawnSync(exe, ['stop'], { stdio: 'inherit' });
execFileSync('cargo', ['build', '-p', 'kaava-supervisor', ...(release ? ['--release'] : [])], { cwd: root, stdio: 'inherit' });
