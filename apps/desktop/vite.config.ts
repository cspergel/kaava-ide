import { defineConfig } from 'vitest/config';

export default defineConfig({
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: { target: 'es2022' },
  test: {
    environment: 'node',
    // The bundle the app ships (Vite takes xterm.js's `module`, lib/xterm.mjs), not the CommonJS
    // one Node would take: patches/@xterm__xterm@6.0.0.patch patches that one.
    alias: [{ find: /^@xterm\/xterm$/, replacement: '@xterm/xterm/lib/xterm.mjs' }],
  },
});
