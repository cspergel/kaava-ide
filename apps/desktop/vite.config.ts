import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vitest/config';

/** The comparison page's build (`vite build --mode compare`, plan Task 16): Tauri's APIs stood in for. */
const shim = fileURLToPath(new URL('./src/testing/tauri-shim.ts', import.meta.url));

export default defineConfig(({ mode }) => ({
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: { target: 'es2022' },
  // The chrome's TSX (src/ui): Vite's own transform, the automatic runtime from Preact. No plugin.
  oxc: { jsx: { runtime: 'automatic', importSource: 'preact' } },
  // Only under `--mode compare`: the app's own build never sees the shim.
  resolve:
    mode === 'compare'
      ? { alias: [{ find: /^@tauri-apps\/api\/(core|window)$/, replacement: shim }, { find: /^@tauri-apps\/plugin-opener$/, replacement: shim }] }
      : {},
  test: {
    environment: 'node',
    // The bundle the app ships (Vite takes xterm.js's `module`, lib/xterm.mjs), not the CommonJS
    // one Node would take: patches/@xterm__xterm@6.0.0.patch patches that one.
    alias: [{ find: /^@xterm\/xterm$/, replacement: '@xterm/xterm/lib/xterm.mjs' }],
  },
}));
