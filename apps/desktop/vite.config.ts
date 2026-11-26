import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vitest/config';

/** The comparison page's build (`vite build --mode compare`, plan Task 16): Tauri's APIs stood in for. */
const shim = fileURLToPath(new URL('./src/testing/tauri-shim.ts', import.meta.url));

/**
 * Vite's preload helper, made a plain call: the app's one dynamic import (the first-run tour's
 * chunk, src/tour/gate.ts) depends only on the main bundle, already loaded, and imports no CSS, so
 * there is nothing to preload; the helper alone would cost the main bundle about 0.7 KB gzip.
 */
const PRELOAD_HELPER = '\0vite/preload-helper.js';
const noPreload = {
  name: 'kaava:no-preload',
  enforce: 'pre' as const,
  load: (id: string) => (id === PRELOAD_HELPER ? 'export const __vitePreload = (load) => load();' : null),
};

export default defineConfig(({ mode }) => ({
  clearScreen: false,
  plugins: [noPreload],
  server: { port: 1420, strictPort: true },
  // No modulepreload polyfill: WebView2 (Chromium) preloads modules itself, and the polyfill's
  // 0.5 KB gzip ran in the main bundle at every start for nothing (K7; scripts/k7.mjs).
  build: { target: 'es2022', modulePreload: { polyfill: false } },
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
