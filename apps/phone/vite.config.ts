import { fileURLToPath } from 'node:url';
import { defineConfig, type Plugin } from 'vitest/config';

/**
 * The page's Content-Security-Policy, built pages only (the dev server injects styles and its own
 * socket). Nothing but this origin: the bridge serves the app and carries the channel (§2.4), so
 * `connect-src 'self'` is the whole of the app's network. The bridge sends the same as a header
 * (Task 7's serve.rs); a meta tag can't say `frame-ancestors`, which the header does.
 */
export const CSP = [
  "default-src 'none'",
  "script-src 'self'",
  "style-src 'self'",
  "img-src 'self' data:",
  "font-src 'self'",
  "connect-src 'self'",
  "manifest-src 'self'",
  "worker-src 'self'",
  "base-uri 'none'",
  "form-action 'none'",
].join('; ');

const csp: Plugin = {
  name: 'kaava-phone:csp',
  apply: 'build',
  transformIndexHtml: (html) => html.replace('<meta charset="UTF-8" />', `<meta charset="UTF-8" />\n    <meta http-equiv="Content-Security-Policy" content="${CSP}" />`),
};

const repo = fileURLToPath(new URL('../..', import.meta.url));

export default defineConfig({
  clearScreen: false,
  base: './',
  plugins: [csp],
  // The desktop's shared modules import Preact and signals from the desktop's own node_modules:
  // one copy of each, the phone's.
  resolve: { dedupe: ['preact', '@preact/signals', '@preact/signals-core'] },
  server: { port: 1430, strictPort: true, host: '127.0.0.1', fs: { allow: [repo] } },
  build: { target: 'es2022', modulePreload: { polyfill: false }, assetsInlineLimit: 0 },
  oxc: { jsx: { runtime: 'automatic', importSource: 'preact' } },
  test: { environment: 'node' },
});
