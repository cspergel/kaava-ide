// The page updates itself: two real builds served one after the other from one origin, a real service
// worker, headless Chrome. The page is opened, the build is replaced, the app is brought back; it must
// load the new one by itself, though not while a code is half typed.
//
//   node e2e/update.mjs            (from apps/phone; about 15 s)
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { build } from 'vite';

const CHROME = process.env.CHROME ?? 'C:/Program Files/Google/Chrome/Application/chrome.exe';
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'kaava-update-e2e-'));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let failed = 0;
const check = (name, ok) => {
  if (!ok) failed += 1;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}`);
};
const make = async (name, plugins) => {
  await build({ logLevel: 'error', plugins, build: { outDir: path.join(dir, name), emptyOutDir: true } });
  return path.join(dir, name);
};
const older = await make('older', []);
const newer = await make('newer', [{ name: 'newer', transform: (code, id) => (id.endsWith('/src/main.tsx') ? `${code}\ndocument.documentElement.dataset.version = 'newer';` : null) }]);
let root = older;
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.png': 'image/png', '.webmanifest': 'application/manifest+json' };
const server = http.createServer((req, res) => {
  const f = path.join(root, req.url === '/' ? 'index.html' : path.normalize(req.url.split('?')[0]));
  if (!f.startsWith(root) || !fs.existsSync(f)) return res.writeHead(404).end();
  res.writeHead(200, { 'content-type': TYPES[path.extname(f)] ?? 'application/octet-stream' }).end(fs.readFileSync(f));
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const chrome = spawn(CHROME, ['--headless=new', '--remote-debugging-port=0', `--user-data-dir=${path.join(dir, 'chrome')}`, 'about:blank'], { stdio: ['ignore', 'ignore', 'pipe'] });
try {
  const ws = await new Promise((r) => {
    let b = '';
    chrome.stderr.on('data', (d) => {
      b += d;
      const m = /ws:\/\/\S+/.exec(b);
      if (m) r(m[0]);
    });
  });
  const page = (await (await fetch(`http://${new URL(ws).host}/json`)).json()).find((x) => x.type === 'page');
  const s = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((r) => (s.onopen = r));
  let n = 0;
  const waits = {};
  s.onmessage = (e) => {
    const m = JSON.parse(e.data);
    if (m.id) waits[m.id]?.(m.result ?? m.error);
  };
  const c = (method, params = {}) =>
    new Promise((r) => {
      waits[(n += 1)] = r;
      s.send(JSON.stringify({ id: n, method, params }));
    });
  const ev = async (x) => (await c('Runtime.evaluate', { expression: `(() => { ${x} })()`, returnByValue: true })).result?.value;
  const until = async (x, ms = 10000) => {
    for (let t = 0; t < ms; t += 50) {
      if (await ev(`return !!(${x})`)) return true;
      await wait(50);
    }
    return false;
  };
  await c('Page.enable');
  await c('Page.navigate', { url: `http://127.0.0.1:${server.address().port}/` });
  check('the_older_page_opens', await until(`document.querySelector('#pcode') && navigator.serviceWorker.controller`));
  await ev(`window.first = true`);
  await wait(1500);
  check('its_first_worker_is_no_update', await ev(`return window.first === true`));
  await c('Page.reload');
  await until(`!window.first && document.querySelector('#pcode') && navigator.serviceWorker.controller`);
  const back = () => ev(`document.dispatchEvent(new Event('visibilitychange'))`);
  await wait(300);
  await ev(`window.kept = true`);
  await back();
  await wait(1500);
  check('nothing_new_loads_nothing', await ev(`return window.kept === true`));
  await ev(`const i = document.querySelector('#pcode'); i.value = 'ABC'; i.dispatchEvent(new InputEvent('input'))`);
  root = newer;
  await back();
  await wait(2500);
  check('not_while_a_code_is_typed', await ev(`return window.kept === true && document.querySelector('#pcode').value === 'ABC'`));
  await ev(`const i = document.querySelector('#pcode'); i.value = ''; i.dispatchEvent(new InputEvent('input'))`);
  await back();
  check('then_the_newer_page_loads_by_itself', await until(`document.documentElement.dataset.version === 'newer' && document.querySelector('#pcode')`));
  await ev(`window.once = true`);
  await wait(1500);
  check('once', await ev(`return window.once === true`));
  s.close();
} finally {
  chrome.kill();
  server.close();
  await wait(800);
  fs.rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
}
process.exit(failed === 0 ? 0 : 1);
