// Kaava Remote, whole (docs/design/phone-remote/DESIGN.md, 15.2 and 15.3): the real supervisor, the real
// bridge serving the built page, and headless Chrome as the phone, over the encrypted channel only. It
// pairs with the typed code, then walks the six tasks, taps counted, with real PowerShell tabs and a
// script that asks as Codex does (its state report and a numbered menu that reads keys).
//
//   node e2e/remote.mjs <folder with kaava-supervisor.exe and kaava-bridge.exe built with KAAVA_PHONE_WEB> [shots folder]
//
// It uses a scratch state folder and stops only what it started. Chrome can't show how iOS behaves.
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const [bin, shots] = process.argv.slice(2);
const CHROME = process.env.CHROME ?? 'C:/Program Files/Google/Chrome/Application/chrome.exe';
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'kaava-remote-e2e-'));
const state = path.join(dir, 'state');
const work = path.join(dir, 'shop');
fs.mkdirSync(state);
fs.mkdirSync(work);
if (shots) fs.mkdirSync(shots, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const checks = {};
let failed = 0;
const check = (name, ok, more = '') => {
  checks[name] = !!ok;
  if (!ok) failed += 1;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !more ? '' : `: ${more}`}`);
};

// Asks as Codex does: its own state report (OSC 7501), a numbered menu, arrows and Enter.
fs.writeFileSync(
  path.join(work, 'ask.ps1'),
  `param([string]$what = 'npm install zod@4 --save-exact')
$e = [char]27; $m = [string][char]0x203A; $at = 0
$opts = 'Yes, proceed (y)', "Yes, and don't ask again for commands that start with this one (p)", 'No, and tell Codex what to do differently (esc)'
[Console]::Write("$e]7501;state=working:app=codex$e\\")
Start-Sleep -Milliseconds 400
[Console]::Write("$e[2J$e[H")
function draw { [Console]::Write("$e[H  Would you like to run the following command?$e[K\`r\`n$e[K\`r\`n  $ $what$e[K\`r\`n$e[K\`r\`n"); for ($i = 0; $i -lt 3; $i++) { $p = if ($i -eq $script:at) { $m } else { ' ' }; [Console]::Write("$p $($i + 1). $($opts[$i])$e[K\`r\`n") }; [Console]::Write("$e[K\`r\`n  Press enter to confirm or esc to cancel$e[K") }
draw
[Console]::Write("$e]7501;state=blocked:app=codex$e\\")
while ($true) { $k = [Console]::ReadKey($true); if ($k.Key -eq 'DownArrow') { $script:at = [Math]::Min(2, $script:at + 1) } elseif ($k.Key -eq 'UpArrow') { $script:at = [Math]::Max(0, $script:at - 1) } elseif ($k.Key -eq 'Enter') { break }; draw }
Add-Content (Join-Path $PSScriptRoot 'picked.txt') "$what=$($at + 1)"
[Console]::Write("$e[2J$e[Hpicked $($at + 1)\`r\`n$e]7501;state=working:app=codex$e\\")
Start-Sleep -Milliseconds 700
[Console]::Write("$e]7501;state=idle:app=codex$e\\")
Start-Sleep -Seconds 600
`,
);

// A full screen program: 200 lines of its own on the alternate screen, moved by the arrows; q leaves.
fs.writeFileSync(
  path.join(work, 'pager.ps1'),
  `$e = [char]27; $top = 100
[Console]::Write("$e[?1049h")
function draw { $o = "$e[H"; for ($i = 0; $i -lt 12; $i++) { $o += "line $($script:top + $i)$e[K\`r\`n" }; [Console]::Write($o) }
draw
while ($true) { $k = [Console]::ReadKey($true); if ($k.Key -eq 'UpArrow') { $top = [Math]::Max(0, $top - 1) } elseif ($k.Key -eq 'DownArrow') { $top = [Math]::Min(188, $top + 1) } elseif ($k.Key -eq 'Q') { break }; if (-not [Console]::KeyAvailable) { draw } }
[Console]::Write("$e[?1049l")
`,
);

// An agent's text box that loses the first two Enters, as Codex 0.180 now and then loses one.
fs.writeFileSync(
  path.join(work, 'drop.ps1'),
  `$e = [char]27; $m = [string][char]0x203A; $said = ''; $own = ''; $lost = 0
function draw { $w = if ($script:own) { $script:own } else { 'Ask Codex to do anything' }; [Console]::Write("$e[2J$e[H$($script:said)\`r\`n\`r\`n$m $w") }
[Console]::Write("$e]7501;state=idle:app=codex$e\\"); draw
while ($true) { $k = [Console]::ReadKey($true); if ($k.Key -eq 'Enter') { if ($lost -lt 2) { $lost++ } else { Add-Content (Join-Path $PSScriptRoot 'taken.txt') "[$own]"; $said = "$m $own"; $own = '' } } else { $own += $k.KeyChar }; if (-not [Console]::KeyAvailable) { draw } }
`,
);

const env = { ...process.env, KAAVA_STATE_DIR: state, KAAVA_TEST: '1' };
for (const k of ['KAAVA_HOOK_PORT', 'KAAVA_HOOK_TOKEN', 'KAAVA_SESSION_ID']) delete env[k];
// Codex's stand-in (no real Codex runs), with a scratch home: its conversation is a real rollout file.
const codexHome = path.join(dir, 'codex');
fs.mkdirSync(codexHome);
env.KAAVA_CODEX_PATH = path.join(dir, 'codex.exe');
env.KAAVA_CODEX_HOME = codexHome;
fs.copyFileSync(path.join(bin, 'kaava-test-fake-codex.exe'), env.KAAVA_CODEX_PATH);
fs.writeFileSync(`${env.KAAVA_CODEX_PATH}.codex-home`, codexHome);
// Grok's stand-in the same way (no real Grok runs).
const grokHome = path.join(dir, 'grok');
fs.mkdirSync(grokHome);
env.KAAVA_GROK_PATH = path.join(dir, 'grok.exe');
env.KAAVA_GROK_HOME = grokHome;
fs.copyFileSync(path.join(bin, 'kaava-test-fake-grok.exe'), env.KAAVA_GROK_PATH);
fs.writeFileSync(`${env.KAAVA_GROK_PATH}.grok-home`, grokHome);
// Claude Code's stand-in the same way (no real Claude runs), each prompt a line of its transcript.
const claudeHome = path.join(dir, 'claude');
fs.mkdirSync(path.join(claudeHome, 'sessions'), { recursive: true });
env.KAAVA_CLAUDE_PATH = path.join(dir, 'claude.exe');
env.KAAVA_CLAUDE_CONFIG_DIR = claudeHome;
fs.copyFileSync(path.join(bin, 'kaava-test-fake-claude.exe'), env.KAAVA_CLAUDE_PATH);
fs.writeFileSync(`${env.KAAVA_CLAUDE_PATH}.claude-dir`, claudeHome);
fs.writeFileSync(`${env.KAAVA_CLAUDE_PATH}.transcript-prompts`, '');
const exe = path.join(bin, 'kaava-supervisor.exe');
// A shell started from the phone gets PowerShell's prompt hook, which kaava-native ships beside the programs.
if (!fs.existsSync(path.join(bin, 'kaava-shell-integration.ps1'))) {
  console.log(`FAIL kaava-shell-integration.ps1 (kaava-native, apps/kaava-native/shell) is not in ${bin}`);
  process.exit(1);
}
fs.writeFileSync(path.join(work, 'slow.ps1'), "1..60 | % { \"step $_\" }; Write-Host 'a red word' -ForegroundColor Red; Start-Sleep 4; 'z' * 150; exit 3\n");
const sup = spawn(exe, ['run'], { env, stdio: 'ignore' });
let chrome = null;
const prof = path.join(dir, 'chrome');

async function main() {
  // ---- the PC's client ----
  let ep = null;
  for (let i = 0; i < 200 && !ep; i += 1) {
    await wait(50);
    try {
      const e = JSON.parse(fs.readFileSync(path.join(state, 'supervisor.json'), 'utf8'));
      if (e.pid === sup.pid) ep = e;
    } catch {
      /* not yet */
    }
  }
  if (!ep) throw new Error('the supervisor did not start');
  let pc = null;
  const heard = [];
  const connect = async () => {
    pc = new WebSocket(`ws://127.0.0.1:${ep.port}`);
    pc.binaryType = 'arraybuffer';
    pc.onmessage = (e) => typeof e.data === 'string' && heard.push(JSON.parse(e.data));
    await new Promise((r) => (pc.onopen = r));
  };
  await connect();
  const say = (m) => pc.send(JSON.stringify(m));
  const hear = async (f, ms = 15000) => {
    for (let t = 0; t < ms; t += 25) {
      const i = heard.findIndex(f);
      if (i >= 0) return heard.splice(i, 1)[0];
      await wait(25);
    }
    throw new Error(`the PC never heard ${f}`);
  };
  say({ type: 'hello', token: ep.token });
  await hear((m) => m.type === 'welcome');
  const shell = async (run) => {
    say({ type: 'spawn', program: 'shell', cwd: work, cols: 120, rows: 30 });
    const id = (await hear((m) => m.type === 'spawned')).session.session_id;
    await wait(1500);
    say({ type: 'input', session_id: id, data: "function prompt { 'PS shop> ' }; cls\r" });
    if (run) {
      await wait(400);
      say({ type: 'input', session_id: id, data: `${run}\r` });
    }
    return id;
  };
  const [plainTab, asking, other] = [await shell(), await shell('.\\ask.ps1'), await shell()];
  const names = [[plainTab, 'dev server'], [asking, 'Checkout form'], [other, 'import']];
  say({ type: 'workspace', projects: [{ id: 'p1', name: 'shop', folder: work, tabs: names.map(([session_id, name]) => ({ session_id, name })) }] });
  say({ type: 'set_setting', key: 'phone_remote', value: 'on' });
  say({ type: 'set_setting', key: 'phone', value: 'on' });
  let offer = null;
  for (let i = 0; i < 60 && !offer; i += 1) {
    say({ type: 'pair_start' });
    const m = await hear((x) => x.type === 'pair_offer' || x.type === 'pair_refused');
    if (m.type === 'pair_offer' && m.port) offer = m;
    else await wait(250);
  }
  if (!offer) throw new Error('no pairing offer');

  // ---- the phone ----
  chrome = spawn(CHROME, ['--headless=new', '--remote-debugging-port=0', `--user-data-dir=${prof}`, 'about:blank'], { stdio: ['ignore', 'ignore', 'pipe'] });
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
  let chooser = () => {};
  const errors = [];
  s.onmessage = (e) => {
    const m = JSON.parse(e.data);
    if (m.id) waits[m.id]?.(m.result ?? m.error);
    if (m.method === 'Page.fileChooserOpened') chooser(m.params);
    if (m.method === 'Runtime.exceptionThrown') errors.push(m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text);
    if (m.method === 'Log.entryAdded' && m.params.entry.level === 'error') errors.push(`${m.params.entry.text} ${m.params.entry.url ?? ''}`);
  };
  const c = (method, params = {}) =>
    new Promise((r) => {
      n += 1;
      waits[n] = r;
      s.send(JSON.stringify({ id: n, method, params }));
    });
  for (const d of ['Runtime.enable', 'Page.enable', 'Log.enable', 'Network.enable']) await c(d);
  await c('Emulation.setUserAgentOverride', { userAgent: 'Mozilla/5.0 (iPhone; CPU iPhone OS 26_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.1 Mobile/15E148 Safari/604.1' });
  const metrics = (width, height) => c('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 2, mobile: true });
  await metrics(390, 797);
  await c('Emulation.setTouchEmulationEnabled', { enabled: true });
  // Safari's fault on an iPhone (WebKit bugs 312279, 328001): what holds an X25519 key is kept, then read
  // back as null.
  await c('Page.addScriptToEvaluateOnNewDocument', { source: `{ const d = Object.getOwnPropertyDescriptor(IDBRequest.prototype, 'result'); Object.defineProperty(IDBRequest.prototype, 'result', { ...d, get() { const v = d.get.call(this); return v?.key?.privateKey?.algorithm?.name === 'X25519' ? null : v; } }); }` });
  await c('Page.navigate', { url: `http://127.0.0.1:${offer.port}/` });
  const ev = async (x) => {
    const r = await c('Runtime.evaluate', { expression: `(() => { ${x} })()`, returnByValue: true });
    if (r.exceptionDetails) throw new Error(`${x}: ${r.exceptionDetails.exception?.description}`);
    return r.result?.value;
  };
  const text = (sel = '#remote') => ev(`return [...document.querySelectorAll(${JSON.stringify(sel)})].filter((e) => e.offsetParent || e.id === 'remote').map((e) => e.innerText).join('\\n')`);
  const until = async (what, x, ms = 15000) => {
    for (let t = 0; t < ms; t += 50) {
      if (await ev(`return !!(${x})`)) return true;
      await wait(50);
    }
    console.log(`     never ${what}; the page says:\n${(await text()).split('\n').map((l) => `       ${l}`).join('\n')}`);
    return false;
  };
  let taps = 0;
  /** A touch on the visible element `sel` whose words include `words`. */
  const tap = async (sel, words = '') => {
    const p = await ev(`const e = [...document.querySelectorAll(${JSON.stringify(sel)})].find((e) => e.offsetParent && !e.disabled && e.innerText.includes(${JSON.stringify(words)})); if (!e) return null; e.scrollIntoView({ block: 'nearest' }); const r = e.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]`);
    if (!p) throw new Error(`nothing to tap: ${sel} ${words}\n${await text()}`);
    taps += 1;
    await c('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: p[0], y: p[1] }] });
    await c('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    await wait(80);
  };
  const type = (t) => c('Input.insertText', { text: t });
  const shot = async (name) => {
    if (!shots) return;
    await wait(250);
    // No picture names the PC it was taken on.
    await ev(`const t = [...document.querySelectorAll('.set .li .t')].pop(); if (t) t.firstChild.textContent = 'Studio'`);
    fs.writeFileSync(path.join(shots, `${name}.png`), Buffer.from((await c('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
  };
  const shows = (t) => `document.querySelector('.grid')?.innerText.replace(/\\u00a0/g, ' ').includes(${JSON.stringify(t)})`;
  /** What is under 44 px or over the edge now, in words; '' for nothing. */
  const audit = () => ev(`const bad = []; for (const e of document.querySelectorAll('#remote button, #remote textarea, #remote input, #remote summary')) { if (!e.offsetParent || !e.checkVisibility({ contentVisibilityAuto: true })) continue; if (!(e.getAttribute('aria-label') || e.innerText.trim() || e.placeholder)) bad.push('no name: ' + e.className); if (e.id === 'say') continue; const r = e.getBoundingClientRect(); if (r.width < 43.9 || r.height < 43.9) bad.push((e.getAttribute('aria-label') || e.innerText || e.id) + ' ' + Math.round(r.width) + 'x' + Math.round(r.height)); } const over = document.documentElement.scrollWidth - innerWidth; if (over > 0) bad.push('over the edge by ' + over); return bad.join('; ')`);
  /** From Home into a project, and there to one of its chats by the list under its name. */
  const project = async (name = 'shop') => {
    await until(`${name} on Home`, line(name));
    await tap('.list .row', name);
  };
  const row = async (name, of = 'shop') => {
    await project(of);
    await until('the project', `document.querySelector('.name')`);
    if ((await text('.name .sub')) === name) return;
    await tap('button.name');
    await tap('.sheet .o', name);
    await until(name, `document.querySelector('.name .sub')?.innerText === ${JSON.stringify(name)}`);
  };
  const toHome = async () => {
    for (let k = 0; k < 5 && !(await ev(`return !!document.querySelector('.hbody')`)); k += 1) {
      await tap('.back, .head [aria-label=Back]');
      await wait(300);
    }
    if (!(await ev(`return !!document.querySelector('.hbody')`))) throw new Error(`no way back to Home\n${await text()}`);
  };
  /** A line of the + or the ... sheet. */
  const pick = async (from, words) => {
    await tap(from);
    await tap('.sheet .o', words);
  };
  /** What a project's row on Home says. */
  const line = (name) => `[...document.querySelectorAll('.list .row')].find((e) => e.querySelector('.n').innerText === '${name}')?.querySelector('.d').innerText`;

  // First run: an iPhone's Safari is told to install first; it may go on without alerts.
  check('safari_is_told_to_install_first', await until('the install step', `document.body.innerText.includes('Put Kaava on your Home Screen first')`));
  await shot('01-install');
  await tap('button', 'Use it here');
  await until('the code step', `document.querySelector('#pcode')`);
  await tap('#pcode');
  await type(offer.code.toLowerCase());
  await tap('button', 'Pair');
  const pending = await hear((m) => m.type === 'pair_pending');
  check('the_same_six_digits', await until('the digits', `document.body.innerText.replace(/\\s/g, '').includes('${pending.sas}')`));
  await shot('02-digits');
  say({ type: 'pair_confirm', offer_id: pending.offer_id, name: 'Test iPhone' });
  check('the_pin_is_offered', await until('the PIN step', `document.body.innerText.includes('Choose a PIN')`));
  await shot('03-pin');
  await tap('button', 'Not now');
  const phones = await hear((m) => m.type === 'remote_phones' && m.names.length === 1);
  check('the_pc_is_told_who_is_there', phones.names[0] === 'Test iPhone', JSON.stringify(phones));

  // Closed and opened again, it is still paired: its key came back.
  await c('Page.reload');
  check('still_paired_when_opened_again', await until('home after a reload', `document.querySelector('.hbody')?.innerText.includes('shop')`));

  // Home.
  check('home_is_a_row_a_project', await until('its row', `document.querySelectorAll('.list .row').length === 1 && document.querySelector('.list .n').innerText === 'shop'`));
  // A project that asks stands first, whatever the PC's own order.
  const threeTabs = names.map(([session_id, name]) => ({ session_id, name }));
  say({ type: 'workspace', projects: [{ id: 'p0', name: 'attic', folder: dir, tabs: [threeTabs[2]] }, { id: 'p1', name: 'shop', folder: work, tabs: threeTabs.slice(0, 2) }] });
  check('what_asks_is_first', await until('Needs you', `document.querySelectorAll('.list .row').length === 2 && document.querySelector('.list .row').classList.contains('need') && ${line('shop')}?.startsWith('Codex ')`));
  // Search: a project by its name, a chat by its own.
  await tap('.seek');
  check('search_is_ready_in_the_tap', (await ev(`return document.activeElement?.className`)) === 'find');
  await type('import');
  check('search_finds_a_chat', await until('the chat', `document.querySelectorAll('.list .row').length === 1 && document.querySelector('.list .row').innerText.includes('attic') && document.querySelector('.list .row').innerText.includes('import')`));
  await type('zzz');
  check('search_says_when_there_is_nothing', await until('it said', `document.querySelector('.list').innerText.trim() === 'Nothing found.'`));
  await tap('.seek');
  say({ type: 'workspace', projects: [{ id: 'p1', name: 'shop', folder: work, tabs: threeTabs }] });
  await until('the one row', `document.querySelectorAll('.list .row').length === 1`);
  await shot('04-home');
  const a0 = await audit();
  check('targets_and_edges_home', a0 === '', a0);
  // Home is drawn again each second: a sheet stays open over it.
  await tap('.new');
  await wait(1600);
  check('home_keeps_a_sheet_open', await ev(`return document.querySelector('.sheet h2')?.innerText === 'New chat'`));
  await tap('.sheet .ib');

  // (a) Answer a question: from Home here, one tap to the tab (as an alert's tap opens it) and one to answer.
  taps = 0;
  await project();
  // One agent in it: its own chat, no both.
  check('a_project_with_one_agent_opens_on_it', await until('its chat', `document.querySelector('.name .sub')?.innerText === 'Checkout form' && document.querySelector('.side [data-side=codex]').getAttribute('aria-pressed') === 'true' && document.querySelector('.side [data-side=both]').disabled`));
  check('the_question_is_read', await until('the card', `document.querySelectorAll('.ch').length === 3 && document.querySelector('.qt').innerText.includes('npm install zod@4')`));
  check('the_question_has_the_message_boxs_place', await ev(`return !document.querySelector('#say').offsetParent && !!document.querySelector('.ask').offsetParent`));
  check('what_would_run_has_its_own_box', await ev(`const b = [...document.querySelectorAll('.qcode')]; return b.length === 1 && b[0].innerText.includes('npm install zod@4') && !b[0].innerText.includes('proceed')`));
  await shot('05-question');
  await wait(600);
  await tap('.ch', "don't ask again");
  await until('the answer', `!document.querySelector('.ask')`, 8000);
  await wait(600);
  check('a_answered_with_the_choice_tapped', fs.existsSync(path.join(work, 'picked.txt')) && fs.readFileSync(path.join(work, 'picked.txt'), 'utf8').trim() === 'npm install zod@4 --save-exact=2', fs.existsSync(path.join(work, 'picked.txt')) ? fs.readFileSync(path.join(work, 'picked.txt'), 'utf8') : 'nothing picked');
  check('a_two_taps', taps === 2, String(taps));
  await shot('06-answered');

  // (c) A line to the right tab.
  await tap('.back');
  await until('Home', `document.querySelector('.hbody')`);
  await row('dev server');
  await until('its screen', shows('PS shop>'));
  taps = 1; // its project
  await tap('#say');
  await type('echo (“phone” + "-one")');
  await wait(500); // Send counts only half a second after a tab opens
  await tap('.send');
  check('c_the_line_ran_with_plain_quotes', await until('the output', shows('phone-one')), await text('.grid'));
  check('c_three_taps', taps === 3, String(taps));
  check('the_box_is_empty_again', (await ev(`return document.querySelector('#say').value`)) === '');

  // A full screen program has no history here: a finger drawn down its screen goes back in it.
  await tap('#say');
  await type('.\\pager.ps1');
  await wait(500);
  await tap('.send');
  check('a_full_screen_program_is_shown', await until('its lines', shows('line 100')), await text('.grid'));
  const topLine = () => ev(`return Number(/line (\\d+)/.exec(document.querySelector('.grid').innerText)?.[1] ?? -1)`);
  const swipe = async (dy) => {
    const b = await ev(`const r = document.querySelector('.term').getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]`);
    const at = (k) => [{ x: b[0], y: b[1] - dy / 2 + (dy * k) / 10 }];
    await c('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: at(0) });
    for (let k = 1; k <= 10; k += 1) {
      await c('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: at(k) });
      await wait(16);
    }
    await wait(150); // held still: no glide, so the distance is known
    await c('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    await wait(700);
  };
  await swipe(180);
  const back = await topLine();
  check('a_swipe_scrolls_it_back', back >= 86 && back <= 94, String(back));
  await swipe(-180);
  const again = await topLine();
  check('and_forward_again', again >= 98 && again <= 102, String(again));
  await tap('#say');
  await type('q');
  await wait(100);
  await tap('.send');
  check('and_it_ends', await until('the prompt', `${shows('PS shop>')} && !${shows('line 100')}`), await text('.grid'));
  await shot('07-shell');

  // Its size: the phone's, and the PC told; then the PC's again when it is used there.
  heard.length = 0;
  await tap('.opt');
  await tap('.opts button', 'Fit phone');
  const sized = await hear((m) => m.type === 'sized' || (m.type === 'error'), 3000).catch(() => null);
  check('the_phone_fits_the_tab', await until('the phone width', `!document.querySelector('.pill.l') && document.querySelector('.grid').getBoundingClientRect().width <= 390`), JSON.stringify(sized));
  await shot('08-fitted');
  say({ type: 'size_release', session_id: plainTab });
  check('used_at_the_pc_it_is_wide_again', await until('the PC width', `document.querySelector('.pill.l')?.innerText === 'Fit phone'`));
  await shot('09-pc-width');

  // (d) A flood, stopped.
  say({ type: 'input', session_id: other, data: '$i = 0; while ($true) { $i++; "flood $i " + ("x" * 60) }\r' });
  await tap('.back');
  await until('Home', `document.querySelector('.hbody')`);
  await row('import');
  taps = 1;
  check('a_flood_is_said', await until('the flood', `document.querySelector('.noteat')?.innerText.includes('Printing fast')`));
  await shot('10-flood');
  await tap('.keys button', 'Ctrl C');
  check('d_the_flood_stops', await until('the prompt', `/PS shop>\\s*$/.test(document.querySelector('.grid').innerText.replace(/\\u00a0/g, ' ').trimEnd()) && !document.querySelector('.noteat').innerText`));
  check('d_two_taps', taps === 2, String(taps));

  // (e) A new shell in a project, and a command in it.
  await tap('.back');
  await until('Home', `document.querySelector('.hbody')`);
  taps = 0;
  await tap('.new');
  await tap('.seg button', 'Terminal');
  await tap('.sheet .o', 'In shop');
  check('e_the_box_is_ready_in_the_tap', (await ev(`return document.activeElement?.id`)) === 'say');
  await type('echo from-the-phone');
  check('e_the_tab_started', await until('its prompt', `!document.querySelector('.send').disabled && document.querySelector('.grid').innerText.includes('>')`));
  const started = await hear((m) => m.type === 'remote_started');
  check('e_the_pc_hears_of_it', started.project === 'p1');
  await wait(1200);
  await tap('.send');
  check('e_its_command_ran', await until('the output', `document.querySelector('.cmdc.ok .printed')?.innerText.trim() === 'from-the-phone'`));
  check('e_four_taps', taps === 4, String(taps));
  check('e_a_command_is_a_card', (await text('.cmdc .ch1 code')) === 'echo from-the-phone' && !(await ev(`return document.querySelector('.term').offsetParent`)));
  const run = async (line) => {
    await tap('#say');
    await type(line);
    await until('Send', `!document.querySelector('.send').disabled`);
    await tap('.send');
  };
  const last = `[...document.querySelectorAll('.cmdc')].pop()`;
  await run('.\\slow.ps1');
  check('h_it_says_it_runs_and_shows_what_came_so_far', await until('it running', `${last}.classList.contains('run') && ${last}.innerText.includes('Running') && ${last}.querySelector('.printed')?.innerText.includes('a red word')`));
  check('h_long_output_is_folded_to_its_end', await ev(`return ${last}.querySelector('.unfold')?.innerText === 'Show all 61 lines' && !${last}.innerText.includes('step 9\\n')`));
  check('h_colours_are_kept', await ev(`return [...${last}.querySelectorAll('.printed span')].some((e) => e.innerText.includes('a red word') && e.style.color)`));
  check('h_a_failure_is_said_with_its_code', await until('it failed', `${last}.classList.contains('fail') && ${last}.innerText.includes('Failed · code 3')`));
  check('h_a_line_the_terminal_wrapped_is_whole', await ev(`return [...${last}.querySelectorAll('.printed>div')].some((e) => e.textContent === 'z'.repeat(150))`));
  await shot('09b-commands');
  await tap('.unfold');
  check('h_all_of_it_is_one_tap_away', await ev(`return ${last}.innerText.includes('step 1\\n') && !${last}.querySelector('.unfold')`));
  await run('Get-ChildItem | Format-Table Name, Length, LastWriteTime');
  check('h_a_listing_moves_sideways_and_the_page_does_not', await until('the listing', `${last}.querySelector('.printed.cols') && document.documentElement.scrollWidth <= innerWidth && document.querySelector('.read').scrollWidth <= document.querySelector('.read').clientWidth`));
  await shot('09c-listing');
  check('h_what_you_run_comes_into_view', await until('its end', `(() => { const r = document.querySelector('.read'); return r.scrollTop + r.clientHeight >= r.scrollHeight - 60; })()`));
  await tap('.keys button', '↑');
  check('h_the_arrows_show_what_they_bring_back', await until('the prompt', `document.querySelector('.atp')?.innerText.includes('Format-Table')`));
  await tap('.keys button', 'Ctrl C');
  await until('an empty prompt', `/>$/.test(document.querySelector('.atp')?.innerText.trim() ?? '')`);
  const cards = await ev(`return document.querySelectorAll('.cmdc').length`);
  await tap('.keys button', 'Enter');
  await wait(1500);
  check('h_an_empty_line_makes_no_card', (await ev(`return document.querySelectorAll('.cmdc').length`)) === cards);
  await run('.\\pager.ps1');
  check('h_a_full_screen_program_gets_the_terminal', await until('the terminal', `document.querySelector('.term').offsetParent && ${shows('line 105')}`));
  await tap('#say');
  await type('q');
  await tap('.send');
  check('h_and_the_commands_come_back', await until('the cards', `document.querySelector('.cmds')?.offsetParent && ${last}.innerText.includes('It used the whole screen')`));
  await run('cd ..');
  await run('Read-Host color');
  await until('it asking', `${last}.classList.contains('run') && ${last}.innerText.includes('color:')`);
  await run('blue');
  check('h_a_program_that_asks_is_answered_from_the_box', await until('the answer', `${last}.classList.contains('ok') && ${last}.querySelector('.printed')?.innerText.includes('blue')`));
  check('h_another_folder_is_named', await ev(`return !!${last}.querySelector('.where')`));
  await tap('.cmdc .plain', 'Use again');
  check('h_a_line_can_be_used_again', await until('it in the box', `document.querySelector('#say').value.length > 3`));
  await ev(`const b = document.querySelector('#say'); b.value = ''; b.dispatchEvent(new Event('input'));`);
  await shot('11-new-shell');
  await pick('.opt', 'Close this terminal');
  await tap('.btn.bad', 'Close');
  check('closed_and_back_home', await until('Home', `document.querySelector('.hbody')`));
  await hear((m) => m.type === 'remote_closed');

  const tabsOf = (l) => say({ type: 'workspace', projects: [{ id: 'p1', name: 'shop', folder: work, tabs: l.map(([session_id, name]) => ({ session_id, name })) }] });
  // An agent at work, then finished, is its project's line on Home; the gold dot stays until it is opened.
  const job = await shell("$r = { param($s) [Console]::Write([char]27 + ']7501;state=' + $s + ':app=codex' + [char]7) }; & $r working; [void][Console]::ReadKey($true); & $r idle; [void][Console]::ReadKey($true); & $r working; [void][Console]::ReadKey($true); & $r idle; Start-Sleep 600");
  say({ type: 'workspace', projects: [{ id: 'p1', name: 'shop', folder: work, tabs: [...names, [job, 'Night job']].map(([session_id, name]) => ({ session_id, name })) }] });
  const dot = `!!document.querySelector('.list .row.unread .dot')`;
  check('home_lists_what_works', await until('it working', `${line('shop')} === 'Codex is working…' && !${dot}`));
  await shot('11d-working');
  say({ type: 'input', session_id: job, data: 'x' });
  check('home_lists_what_finished', await until('it finished', `${line('shop')} === 'Codex is done' && ${dot}`));
  const green = 'rgb(95, 211, 154)';
  check('home_finished_is_green', await ev(`const r = document.querySelector('.list .row.unread'); return getComputedStyle(r.querySelector('.d')).color === '${green}' && getComputedStyle(r.querySelector('.dot')).backgroundColor === '${green}'`));
  // Worked on last, it is first, though the PC lists another project before it.
  say({ type: 'workspace', projects: [{ id: 'p0', name: 'attic', folder: dir, tabs: [threeTabs[2]] }, { id: 'p1', name: 'shop', folder: work, tabs: [...names.slice(0, 2), [job, 'Night job']].map(([session_id, name]) => ({ session_id, name })) }] });
  const order = `[...document.querySelectorAll('.list .row .n')].map((e) => e.innerText).join()`;
  check('home_the_last_worked_on_is_first', await until('both projects', `${order} === 'shop,attic'`));
  await shot('11e-finished');
  await project();
  check('opened_it_is_what_home_told_of', await until('its chat', `document.querySelector('.name .sub')?.innerText === 'Night job'`));
  await tap('.back');
  await until('Home', `document.querySelector('.hbody')`);
  check('once_opened_the_dot_is_gone', await until('no dot', `!${dot}`));
  // Done while another chat is on the screen: said once there, in green, and a tap opens it.
  await project('attic');
  await until('the other project', `document.querySelector('.name')`);
  say({ type: 'input', session_id: job, data: 'x' });
  await wait(1500);
  check('at_work_nothing_is_said', await ev(`return !document.querySelector('.toast.done')`));
  say({ type: 'input', session_id: job, data: 'x' });
  check('done_elsewhere_is_said_in_green', await until('the word', `document.querySelector('.toast.done span')?.innerText === 'Codex is done in shop' && getComputedStyle(document.querySelector('.toast.done')).backgroundColor === '${green}'`));
  await shot('11e2-done-elsewhere');
  await tap('.toast.done button', 'Open');
  check('and_a_tap_opens_it', await until('its chat', `document.querySelector('.name .sub')?.innerText === 'Night job'`));
  await toHome();
  // One that failed is said on the row too, in words.
  const bad = await shell('exit 3');
  tabsOf([...names, [job, 'Night job'], [bad, 'Broken build']]);
  check('home_says_what_failed', await until('the failure', `${line('shop')} === 'Broken build failed with code 3' && document.querySelector('.list .row').classList.contains('fail')`));
  await shot('11f-failed');
  say({ type: 'kill', session_id: bad });

  // A PC's shell seen as cards is never narrowed, even when tabs always fit the phone; its terminal is.
  const setSize = async (words) => {
    await tap('[aria-label=Settings]');
    await tap('.opts button', words);
    await toHome();
  };
  await setSize('Fit phone');
  const hooked = await shell(`. ([scriptblock]::Create([IO.File]::ReadAllText('${path.join(bin, 'kaava-shell-integration.ps1')}')))`);
  say({ type: 'workspace', projects: [{ id: 'p1', name: 'shop', folder: work, tabs: [...names, [hooked, 'hooked']].map(([session_id, name]) => ({ session_id, name })) }] });
  // The PC is told of a tab's size in that tab's stream.
  say({ type: 'attach', session_id: hooked });
  await wait(1500);
  heard.length = 0;
  await row('hooked');
  await until('its cards', `document.querySelector('.cmds')?.offsetParent`);
  await wait(2000);
  const width = () => heard.filter((m) => m.type === 'sized' && m.session_id === hooked && m.phone).map((m) => m.cols).join();
  check('h_a_shell_seen_as_cards_keeps_the_pcs_width', width() === '', width());
  await pick('.add', 'Show the terminal');
  check('h_its_terminal_fits_when_asked_for', await until('the phone width', `!document.querySelector('.pill.l') && document.querySelector('.grid').getBoundingClientRect().width <= 390`) && width() !== '', width());
  await tap('.back');
  await until('Home', `document.querySelector('.hbody')`);
  await setSize('Auto');
  say({ type: 'workspace', projects: [{ id: 'p1', name: 'shop', folder: work, tabs: names.map(([session_id, name]) => ({ session_id, name })) }] });

  // (l) Grok: a chat with its own name, whose button is there only while it has one.
  say({ type: 'spawn_agent', agent: 'grok', cwd: work, cols: 120, rows: 30 });
  const grokTab = (await hear((m) => m.type === 'spawned')).session.session_id;
  tabsOf([...names, [grokTab, 'Score table']]);
  await wait(1500);
  say({ type: 'input', session_id: grokTab, data: 'prompt check the score table\r' });
  await row('Score table');
  check('l_groks_tab_is_a_chat_of_its_own', await until('the chat', `document.querySelector('.bit.you')?.innerText.includes('check the score table') && document.querySelector('.name .sub').innerText === 'Score table' && document.querySelector('.side [data-side=grok]').getAttribute('aria-pressed') === 'true' && document.querySelector('#say').placeholder === 'Message Grok'`));
  say({ type: 'input', session_id: grokTab, data: 'answer Two equal scores swap places.\r' });
  check('l_groks_answer_comes_by_itself', await until('the answer', `document.querySelector('.said-by')?.innerText.includes('Two equal scores')`));
  const wide = await audit();
  check('l_the_switch_fits_with_three_agents', wide === '' && (await ev(`return [...document.querySelectorAll('.side button')].filter((b) => b.offsetParent).length`)) === 4, wide);
  await shot('12-grok-chat');
  await tap('.back');
  await until('Home', `document.querySelector('.hbody')`);
  say({ type: 'kill', session_id: grokTab });

  // (g) An agent's tab opened from its project is its conversation, live: what was said, what it did.
  say({ type: 'spawn_agent', agent: 'codex', cwd: work, cols: 120, rows: 30 });
  const agentTab = (await hear((m) => m.type === 'spawned')).session.session_id;
  const tabsNow = tabsOf;
  tabsNow([...names, [agentTab, 'Lint fixes']]);
  await wait(1500);
  say({ type: 'input', session_id: agentTab, data: 'prompt fix the lint\r' });
  await row('Lint fixes');
  check('g_an_agents_tab_opens_as_a_chat', await until('the chat', `document.querySelector('.bit.you')?.innerText.includes('fix the lint') && !document.querySelector('.grid')?.offsetParent`));
  check('l_no_button_for_an_agent_without_a_chat', await ev(`return !document.querySelector('.side [data-side=grok]').offsetParent`));
  check('g_its_head_says_which_agent', await until('Codex in its head', `document.querySelector('.name .sub').innerText === 'Lint fixes' && document.querySelector('.side [data-side=codex]').getAttribute('aria-pressed') === 'true' && document.querySelector('#say').placeholder === 'Message Codex'`));
  const rollout = fs.readdirSync(codexHome, { recursive: true }).map(String).find((f) => f.endsWith('.jsonl'));
  const add = (type, payload) => fs.appendFileSync(path.join(codexHome, rollout), `${JSON.stringify({ timestamp: new Date().toISOString(), type, payload })}\n`);
  add('response_item', { type: 'function_call', name: 'exec_command', arguments: JSON.stringify({ cmd: 'cargo clippy\ncargo test' }), call_id: 'c1' });
  add('response_item', { type: 'function_call_output', call_id: 'c1', output: 'two warnings printed' });
  add('response_item', { type: 'custom_tool_call', name: 'apply_patch', call_id: 'c2', input: '*** Begin Patch\n*** Update File: src/lint.rs\n@@\n-let x = 1;\n+let _x = 1;\n*** End Patch\n' });
  add('response_item', { type: 'custom_tool_call_output', call_id: 'c2', output: 'Success. Updated the following files:\nM src/lint.rs\n' });
  add('event_msg', { type: 'agent_message', message: 'Two warnings are **gone**.' });
  check('g_what_it_did_and_said_comes_by_itself', await until('the answer', `document.querySelector('.bit.did')?.innerText.includes('Ran a command, edited lint.rs') && document.querySelector('.said-by strong, .said-by b')?.innerText === 'gone'`));
  await tap('.call.many summary');
  await tap('.calls .call summary');
  check('g_the_whole_command_is_one_tap_away', (await text('.calls .call pre')).includes('cargo test'));
  check('g_what_it_printed_comes_when_opened', await until('the output', `document.querySelector('.printed')?.innerText === 'two warnings printed'`));
  await tap('.calls .call:last-child summary');
  check('g_an_edit_shows_what_went_and_came', await until('the change', `document.querySelector('.diff .m')?.innerText.includes('let x = 1;') && document.querySelector('.diff .p')?.innerText.includes('let _x = 1;')`));
  add('event_msg', { type: 'task_complete', last_agent_message: 'Two warnings are **gone**.' });
  await until('it at rest', `document.querySelector('.cpa') || !document.querySelector('.now')`);
  for (const [w, hgt] of [[320, 568], [375, 667], [430, 932], [844, 390], [390, 797]]) {
    await metrics(w, hgt);
    await wait(700);
    const a = await audit();
    check(`targets_and_edges_chat_${w}`, a === '', a);
  }
  await tap('.add');
  check('g_quick_replies_wait_behind_the_plus', await until('the replies', `document.querySelector('.sheet .quick')?.offsetParent && document.querySelector('.quick').innerText.includes('Continue')`));
  const sends = await ev(`return [...document.querySelectorAll('.quick button')].map((e) => [e.innerText, e.getAttribute('aria-label'), !!e.querySelector('svg')].join('|')).join()`);
  check('g_a_quick_reply_says_that_it_sends', sends === 'Yes|Send Yes to Codex now|true,Continue|Send Continue to Codex now|true', sends);
  for (const [w, hgt] of [[320, 568], [375, 667], [430, 932], [844, 390], [390, 797]]) {
    await metrics(w, hgt);
    await wait(700);
    const a = await audit();
    check(`targets_and_edges_replies_${w}`, a === '', a);
    await shot(`11a-replies-${w}`);
  }
  await tap('.sheet .ib');
  await tap('button.name');
  check('g_the_name_opens_the_chats_and_says_so', (await ev(`return !!document.querySelector('.name b svg') && document.querySelector('.name').getAttribute('aria-label') === 'shop, Lint fixes. All chats'`)) && (await until('the chats', `document.querySelector('.sheet h2')?.innerText.trim() === 'Chats in shop'`)));
  const subOf = (n) => `[...document.querySelectorAll('.sheet .o')].find((e) => e.innerText.includes('${n}'))?.querySelector('small')?.innerText`;
  check('g_each_chat_says_whose_it_is_and_a_terminal_that_it_is_one', await until('whose', `/^Codex/.test(${subOf('Lint fixes')}) && ${subOf('dev server')} === 'Terminal'`));
  check('g_the_one_shown_is_marked', (await text('.sheet [aria-current=true]')).startsWith('Lint fixes'));
  await shot('11c-chats');
  await tap('.sheet .ib');
  await pick('.add', 'Clear the conversation');
  check('g_a_command_is_written_not_sent', (await until('it written', `document.querySelector('#say').value === '/clear' && !document.querySelector('.sheet')`)) && !(await text()).includes('Sent'));
  await tap('.add');
  check('g_no_quick_reply_over_what_is_written', await ev(`return !!document.querySelector('.sheet') && !document.querySelector('.quick')`));
  await tap('.sheet .ib');
  await ev(`(() => { const b = document.querySelector('#say'); b.value = ''; b.dispatchEvent(new Event('input')); })()`);
  await tap('#say');
  await type('prompt and the docs');
  await wait(500);
  await tap('.send');
  check('g_what_you_send_joins_the_chat', await until('the message', `[...document.querySelectorAll('.bit.you')].some((e) => e.innerText.includes('and the docs'))`));
  await shot('11b-chat');
  await pick('.add', 'Show the terminal');
  check('g_the_terminal_is_behind_the_plus', await until('its screen', shows('fake-codex prompt')));
  await tap('.back');
  check('g_back_from_it_is_the_chat', await until('the chat', `document.querySelector('.bit.you')?.offsetParent && document.querySelector('.name .sub').innerText === 'Lint fixes'`));
  await toHome();
  say({ type: 'kill', session_id: agentTab });
  tabsNow(names);
  await wait(800);

  // (i) An Enter the agent lost goes again by itself, and the text is taken once.
  const forgetful = await shell('.\\drop.ps1');
  tabsNow([...names, [forgetful, 'Forgetful']]);
  await wait(1500);
  await row('Forgetful');
  await until('its text box', `document.querySelector('#say')?.placeholder === 'Message Codex'`);
  await tap('#say');
  await type('look at the checkout form');
  await wait(500);
  await tap('.send');
  const taken = () => (fs.existsSync(path.join(work, 'taken.txt')) ? fs.readFileSync(path.join(work, 'taken.txt'), 'utf8').trim() : '');
  for (let k = 0; k < 100 && !taken(); k += 1) await wait(100);
  await wait(2500);
  check('i_a_lost_enter_goes_again_and_the_text_once', taken() === '[look at the checkout form]', taken());
  await tap('.back');
  await until('Home', `document.querySelector('.hbody')`);
  say({ type: 'kill', session_id: forgetful });
  tabsNow(names);
  await wait(800);

  // (k) Claude and Codex in one project, told as one.
  heard.length = 0;
  const spawnAgent = async (agent) => {
    say({ type: 'spawn_agent', agent, cwd: work, cols: 120, rows: 30 });
    return (await hear((m) => m.type === 'spawned')).session.session_id;
  };
  const claudeTab = await spawnAgent('claude');
  const codexTab = await spawnAgent('codex');
  const two_ = (tabs) => say({ type: 'workspace', projects: [{ id: 'p1', name: 'shop', folder: work, tabs: names.map(([session_id, name]) => ({ session_id, name })) }, { id: 'p3', name: 'website', folder: work, tabs }] });
  two_([{ session_id: claudeTab, name: 'Pricing page' }, { session_id: codexTab, name: 'Second look' }]);
  await wait(2000);
  // One to each, and their answers the other way round: the order they came in, not one chat after the other.
  say({ type: 'input', session_id: claudeTab, data: 'read the prices\r' });
  await wait(700);
  say({ type: 'input', session_id: codexTab, data: 'prompt check the footer\r' });
  await wait(700);
  const newest = (root) => path.join(root, fs.readdirSync(root, { recursive: true }).map(String).filter((f) => f.endsWith('.jsonl')).sort((x, y) => fs.statSync(path.join(root, y)).mtimeMs - fs.statSync(path.join(root, x)).mtimeMs)[0]);
  const [claudeLog, codexLog] = [newest(path.join(claudeHome, 'projects')), newest(codexHome)];
  const codexSays = (type, payload) => fs.appendFileSync(codexLog, `${JSON.stringify({ timestamp: new Date().toISOString(), type: 'event_msg', payload: { type, ...payload } })}\n`);
  const claudeSays = (words) => fs.appendFileSync(claudeLog, `${JSON.stringify({ type: 'assistant', uuid: `a${Date.now()}`, sessionId: path.basename(claudeLog, '.jsonl'), timestamp: new Date().toISOString(), message: { role: 'assistant', content: [{ type: 'text', text: words }] } })}\n`);
  codexSays('agent_message', { message: 'The footer is fine.' });
  await wait(300);
  claudeSays('The yearly price is hidden.');
  await project('website');
  check('k_a_project_with_both_opens_together', await until('both', `document.querySelector('.side [data-side=both]')?.getAttribute('aria-pressed') === 'true' && document.querySelectorAll('.bit').length >= 4`));
  const told = () => ev(`return [...document.querySelectorAll('.chat .bit:not(.now)')].map((e) => (e.querySelector('.bub, .md, p') ?? e).innerText.replace(/^You:\\s*/, '').trim() + (e.querySelector('small') ? ' > ' + e.querySelector('small').innerText : '') + (e.querySelector('.who') ? ' < ' + e.querySelector('.who').innerText : '')).join('; ')`);
  const inOrder = await told();
  check('k_told_in_the_order_it_happened_each_named', inOrder === 'read the prices > To Claude; check the footer > To Codex; The footer is fine. < Codex; The yearly price is hidden. < Claude', inOrder);
  await shot('26-together');
  for (const [w, hgt] of [[320, 568], [844, 390], [390, 797]]) {
    await metrics(w, hgt);
    await wait(500);
    const a = await audit();
    check(`targets_and_edges_together_${w}`, a === '', a);
  }
  // To both: each session gets it, and it stands there once.
  const claudeHas = (words) => fs.readFileSync(claudeLog, 'utf8').split('\n').filter((l) => l.includes('"type":"user"') && l.includes(words)).length;
  const sendIt = async (words) => {
    await tap('#say');
    await type(words);
    await wait(500);
    await tap('.send');
  };
  // Two agents never get the same work by default: both is a choice.
  check('k_it_starts_with_one_of_them', (await text('.to')).trim() === 'To Claude' && (await ev(`return document.querySelector('#say').placeholder`)) === 'Message Claude');
  await tap('.to');
  await tap('.sheet .o', 'Both');
  check('k_it_says_whom_it_goes_to', (await text('.to')).trim() === 'To both' && (await ev(`return document.querySelector('#say').placeholder`)) === 'Message both');
  await sendIt('is the total right');
  for (let k = 0; k < 60 && claudeHas('is the total right') === 0; k += 1) await wait(100);
  codexSays('user_message', { message: 'is the total right' });
  await wait(1500);
  const mine = `[...document.querySelectorAll('.bit.you')].filter((e) => e.innerText.includes('is the total right'))`;
  check('k_sent_to_both_it_is_shown_once', (await until('it once', `${mine}.length === 1 && ${mine}[0].querySelector('small').innerText === 'To both'`)) && claudeHas('is the total right') === 1, await told());
  await pick('.add', "Show Codex's terminal");
  check('k_codex_has_it_too', await until('it on its screen', shows('is the total right')), await text('.grid'));
  await tap('.back');
  check('k_back_from_its_terminal_is_both', await until('both', `document.querySelector('.side [data-side=both]')?.getAttribute('aria-pressed') === 'true' && ${mine}.length === 1`));
  // Two lines: Claude takes them whole, this Codex would run each. The one that has it is never sent it again.
  await tap('#say');
  await ev(`const b = document.querySelector('#say'); b.value = 'first line\\nsecond line'; b.dispatchEvent(new Event('input'))`);
  await wait(500);
  await tap('.send');
  check('k_one_of_two_failing_says_which', await until('the note', `document.querySelector('.noteat')?.innerText.startsWith("Claude has it. Codex doesn't: it would run each line by itself")`), await text('.noteat'));
  check('k_the_text_stays_for_that_one_only', (await ev(`return document.querySelector('#say').value`)) === 'first line\nsecond line' && (await text('.to')).trim() === 'To Codex');
  await shot('27-one-of-two');
  await ev(`const b = document.querySelector('#say'); b.value = ''; b.dispatchEvent(new Event('input'))`);
  await tap('.noteat button', 'OK');
  // To one of them: the other hears nothing.
  await tap('.to');
  await tap('.sheet .o', 'Claude');
  await sendIt('only you');
  await wait(1500);
  check('k_to_one_it_goes_to_that_one', claudeHas('only you') === 1 && (await until('its name', `[...document.querySelectorAll('.bit.you')].some((e) => e.innerText.includes('only you') && e.querySelector('small').innerText.startsWith('To Claude'))`)));
  // (p) Photos and a video, picked as the phone's own picker gives them. Claude's stand-in attaches a pasted
  // picture's path a moment later, and loses it if Enter comes first.
  const files = {};
  for (const [name, w, hgt, colour] of [['receipt', 4000, 3000, '#c22'], ['screen', 1290, 2796, '#26c']]) {
    const png = await ev(`const k = document.createElement('canvas'); k.width = ${w}; k.height = ${hgt}; const g = k.getContext('2d'); g.fillStyle = '${colour}'; g.fillRect(0, 0, ${w}, ${hgt}); g.fillStyle = '#fff'; g.font = '200px sans-serif'; g.fillText('${name}', 80, 400); return k.toDataURL('image/png').split(',')[1]`);
    files[name] = path.join(dir, `${name}.png`);
    fs.writeFileSync(files[name], Buffer.from(png, 'base64'));
  }
  await c('Page.setInterceptFileChooserDialog', { enabled: true });
  const choose = async (...paths) => {
    const asked = new Promise((r) => (chooser = r));
    await tap('.pic');
    const { backendNodeId, mode } = await Promise.race([asked, wait(5000).then(() => ({}))]);
    if (!backendNodeId) throw new Error('no picker opened');
    await c('DOM.setFileInputFiles', { files: paths, backendNodeId });
    return mode;
  };
  const kept = () => (fs.existsSync(path.join(state, 'photos')) ? fs.readdirSync(path.join(state, 'photos')) : []);
  check('p_several_can_be_picked_at_once', (await choose(files.receipt, files.screen)) === 'selectMultiple');
  await until('both on the PC', `document.querySelectorAll('.tray .shot:not(.wait)').length === 2`);
  const sizes = kept().map((f) => { const b = fs.readFileSync(path.join(state, 'photos', f)); for (let i = 2; i < b.length; i += 2 + b.readUInt16BE(i + 2)) if (b[i + 1] >= 0xc0 && b[i + 1] <= 0xc2) return `${b.readUInt16BE(i + 7)}x${b.readUInt16BE(i + 5)}`; return '?'; }).sort();
  check('p_they_are_made_smaller_on_the_phone', sizes.join() === '2000x1500,923x2000', sizes.join());
  check('p_a_photo_alone_can_be_sent', await ev(`return !document.querySelector('.send').disabled`));
  await shot('28-photos');
  for (const [w, hgt] of [[320, 568], [844, 390], [390, 797]]) {
    await metrics(w, hgt);
    await wait(400);
    const a = await audit();
    check(`targets_and_edges_photos_${w}`, a === '', a);
    const tray = await ev(`const t = document.querySelector('.tray'), r = t.getBoundingClientRect(), b = t.closest('.box').getBoundingClientRect(); return [t.scrollHeight - t.clientHeight, t.offsetHeight - t.clientHeight, Math.min(r.top - b.top, b.bottom - r.bottom, r.left - b.left)]`);
    check(`p_the_row_only_goes_sideways_and_keeps_clear_of_the_edge_${w}`, tray[0] === 0 && tray[1] === 0 && tray[2] >= 8, tray.join());
    if (w !== 390) await shot(`28-photos-${w}`);
  }
  await sendIt('which total is right');
  for (let k = 0; k < 80 && claudeHas('which total is right') === 0; k += 1) await wait(100);
  check('p_the_agent_has_both_before_the_words', claudeHas('[Image #1] [Image #2] which total is right') === 1);
  const withPics = `[...document.querySelectorAll('.bit.you')].filter((e) => e.innerText.includes('which total is right'))`;
  check('p_the_chat_says_two_photos_and_no_path', await until('it once', `${withPics}.length === 1 && ${withPics}[0].querySelector('.pics')?.innerText === '2 photos' && !/Image|photos\\\\/.test(${withPics}[0].innerText.replace('2 photos', ''))`), await ev(`return ${withPics}.map((e) => e.innerText).join(' | ')`));
  check('p_the_tray_is_empty_again', await ev(`return document.querySelector('.tray').hidden && !document.querySelector('.tray .shot')`));
  const before = kept().length;
  await choose(fileURLToPath(new URL('./clip.mp4', import.meta.url)));
  check('p_a_video_is_a_few_stills', (await until('the video read', `document.querySelectorAll('.tray .shot:not(.wait)').length === 1`, 30000)) && kept().length === before + 4 && (await text('.tray .shot span')) === '0:04', `${kept().length - before} ${await text('.tray')}`);
  await shot('29-video');
  await tap('.tray .shot button');
  check('p_it_can_be_taken_off', await until('an empty tray', `document.querySelector('.tray').hidden`));
  await shot('30-sent');

  await pick('.add', "Show Codex's terminal");
  await until('its screen', shows('is the total right'));
  check('k_and_not_to_the_other', !(await ev(`return ${shows('only you')}`)));
  await tap('.back');

  // (l) Two agents on one thing. This script is the PC's window: it is asked, begins it and tells of it.
  const lines_ = () => ev(`return [...document.querySelectorAll('.sheet .o')].map((e) => e.innerText.replace(/\\s+/g, ' ').trim())`);
  await tap('.add');
  check('l_an_older_window_offers_nothing', !(await lines_()).some((l) => /critique|discuss/.test(l)), (await lines_()).join('; '));
  await tap('.sheet .ib');
  let duo_ = [];
  const pair_ = (o = {}) => say({ type: 'workspace', projects: [{ id: 'p1', name: 'shop', folder: work, tabs: names.map(([session_id, name]) => ({ session_id, name })) }, { id: 'p3', name: 'website', folder: work, tabs: [{ session_id: claudeTab, name: 'Pricing page', critic: 'codex' }, { session_id: codexTab, name: 'Second look', critic: 'claude' }] }], duo: true, duos: duo_, ...o });
  pair_();
  await wait(500);
  await tap('#say');
  await type('Show the yearly price next to the monthly one');
  await tap('.add');
  check('l_two_lines_under_the_plus', (await lines_()).slice(0, 2).join('; ') === 'Build, then critique Claude builds, Codex looks for problems; Let them discuss it They answer each other, up to 3 rounds', (await lines_()).join('; '));
  await shot('30-duo-lines');
  const al = await audit();
  check('targets_and_edges_duo_lines', al === '', al);
  await tap('.sheet .o', 'Build, then critique');
  check('l_what_was_written_is_taken_along', await until('the sheet', `document.querySelector('#duo')?.value === 'Show the yearly price next to the monthly one' && !document.querySelector('.sheet .btn.gold').disabled`));
  await shot('31-duo-sheet');
  for (const [w, kb] of [[320, 330], [390, 500], [390, 797]]) {
    await metrics(w, kb);
    await wait(400);
    const x = await audit();
    const all = await ev(`return ['#duo', '.sheet .btn.gold'].every((s) => { const r = document.querySelector(s).getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight; })`);
    check(`targets_and_edges_duo_${w}x${kb}`, x === '' && all, `${x} all in sight: ${all}`);
  }
  // A double tap is one.
  heard.length = 0;
  await ev(`const b = document.querySelector('.sheet .btn.gold'); b.click(); b.click()`);
  const wish = await hear((m) => m.type === 'duo_asked');
  check('l_the_window_is_asked_for_just_that', wish.session_id === claudeTab && wish.with === codexTab && wish.kind === 'critique' && wish.text === 'Show the yearly price next to the monthly one', JSON.stringify(wish));
  await wait(500);
  check('l_a_double_tap_is_one', !heard.some((m) => m.type === 'duo_asked'));
  // The PC says no, in its own words; the text stays.
  say({ type: 'duo_taken', ask: wish.ask, why: 'Codex is still working. Start this once it is done.' });
  check('l_the_pcs_reason_is_said', await until('why not', `document.querySelector('.gnote')?.innerText === 'Codex is still working. Start this once it is done.' && document.querySelector('#duo').value.startsWith('Show the yearly')`));
  await shot('32-duo-refused');
  // No answer: in doubt, and the same again is the same one.
  await tap('.sheet .btn.gold', 'Start');
  const doubt = await hear((m) => m.type === 'duo_asked');
  check('l_no_answer_is_in_doubt_not_failed', await until('the doubt', `document.querySelector('.gnote')?.innerText === 'The PC has not answered, so it may have started. Look at the chat before you start it again.'`, 13000));
  await tap('.sheet .btn.gold', 'Start');
  await wait(800);
  check('l_started_again_it_is_still_one', !heard.some((m) => m.type === 'duo_asked'));
  duo_ = [{ run: 41, tabs: [claudeTab, codexTab], on: true, words: 'Claude builds, then Codex looks for problems' }];
  pair_();
  say({ type: 'duo_taken', ask: doubt.ask });
  const duoNow = () => ev(`return [...document.querySelectorAll('.bit.duo')].map((e) => e.innerText.replace(/\\s+/g, ' ').trim()).join('; ')`);
  check('l_it_runs_in_the_pcs_words_with_stop', (await until('its line', `!document.querySelector('.sheet') && document.querySelector('.bit.duo')`)) && (await duoNow()) === 'Claude builds, then Codex looks for problems Stop' && (await ev(`return document.querySelector('#say').value`)) === '', await duoNow());
  await shot('33-duo-running');
  const ar = await audit();
  check('targets_and_edges_duo_running', ar === '', ar);
  const begun = await hear((m) => m.type === 'remote_did' && m.act === 'started');
  check('l_the_pcs_record_has_it_without_its_words', begun.tab === 'a critique in Pricing page' && !JSON.stringify(begun).includes('yearly'), JSON.stringify(begun));
  // The window closes: it is not said to go on, and nothing can be started.
  pc.close();
  check('l_a_closed_window_is_said_in_its_line', (await until('it said', `document.querySelector('.bit.duo')?.innerText.includes('so it goes no further') && !document.querySelector('.bit.duo button')`)), await duoNow());
  await tap('.add');
  const shutLines = await ev(`return [...document.querySelectorAll('.sheet .o')].slice(0, 2).map((e) => [e.disabled, e.innerText.includes('Kaava must be open on the PC')].join()).join(' ')`);
  check('l_and_in_both_lines', shutLines === 'true,true true,true', shutLines);
  await tap('.sheet .ib');
  await connect();
  say({ type: 'hello', token: ep.token });
  await hear((m) => m.type === 'welcome');
  duo_[0].words = "Claude goes through Codex's points";
  pair_();
  await until('Stop again', `document.querySelector('.bit.duo button')`);
  await tap('.bit.duo button', 'Stop');
  const stopped = await hear((m) => m.type === 'duo_stop_asked');
  check('l_stop_names_the_one_it_stops', stopped.run === 41, JSON.stringify(stopped));
  // Its end stands where it ended; what is said after comes after.
  duo_ = [{ run: 41, tabs: [claudeTab, codexTab], words: '2 problems found, 1 fixed, 1 still disputed', more: 'Claude says above why it left one as it is.', at: Date.now() }];
  pair_();
  check('l_its_end_is_one_line', (await until('the end', `document.querySelector('.bit.duo.over')`)) && (await duoNow()) === '2 problems found, 1 fixed, 1 still disputed. Claude says above why it left one as it is.', await duoNow());
  await shot('34-duo-result');
  await wait(1100);
  claudeSays('The yearly price is there now.');
  check('l_it_stands_where_it_ended', await until('the next answer after it', `(() => { const b = [...document.querySelectorAll('.chat .bit')]; const k = b.findIndex((e) => e.matches('.duo')); return k > 0 && b.slice(k + 1).some((e) => e.innerText.includes('there now')); })()`));
  // Let them discuss it, from the same place.
  await pick('.add', 'Let them discuss it');
  await tap('#duo');
  await type('Is a table better here?');
  await tap('.sheet .btn.gold', 'Start');
  const talk = await hear((m) => m.type === 'duo_asked');
  check('l_a_discussion_is_asked_for_the_two_shown', talk.kind === 'discuss' && talk.session_id === claudeTab && talk.with === codexTab && talk.text === 'Is a table better here?', JSON.stringify(talk));
  duo_ = [{ run: 42, tabs: [claudeTab, codexTab], on: true, words: 'Claude and Codex discuss · round 1 of 3' }];
  pair_();
  say({ type: 'duo_taken', ask: talk.ask });
  check('l_it_runs_the_same_way', (await until('its line', `!document.querySelector('.sheet') && document.querySelectorAll('.bit.duo').length === 1`)) && (await duoNow()) === 'Claude and Codex discuss · round 1 of 3 Stop', await duoNow());
  await shot('35-duo-discuss');
  duo_ = [];
  pair_();
  await until('it gone', `!document.querySelector('.bit.duo')`);

  await tap('.side button', 'Claude');
  check('k_the_switch_shows_one_alone', await until('Claude alone', `document.querySelector('.name .sub').innerText === 'Pricing page' && !document.querySelector('.who') && !document.querySelector('.chat').innerText.includes('footer') && document.querySelector('#say').placeholder === 'Message Claude'`));
  await tap('.add');
  check('l_alone_only_the_critique', (await lines_()).filter((l) => /critique|discuss/.test(l)).join() === 'Build, then critique Claude builds, Codex looks for problems', (await lines_()).join('; '));
  await tap('.sheet .ib');
  await toHome();

  // Both ask at once: one question is shown, the other is said and one tap away.
  const askTab = await shell('.\\ask.ps1 "npm run build"');
  two_([{ session_id: claudeTab, name: 'Pricing page' }, { session_id: askTab, name: 'Build' }]);
  say({ type: 'input', session_id: claudeTab, data: 'waiting\r' });
  await until('it asking', `${line('website')}?.includes('+1') || document.querySelector('.list .row.need')`);
  await wait(1500);
  await project('website');
  check('k_two_questions_one_shown', await until('one and the word', `document.querySelectorAll('.ask').length === 1 && /^(Claude|Codex) is asking too\\. Show it$/.test(document.querySelector('.second')?.innerText)`));
  await shot('28-two-questions');
  if ((await text('.second')).startsWith('Codex')) await tap('.second');
  check('k_codexs_question_has_its_own_choices', await until('its choices', `document.querySelectorAll('.ch').length === 3 && document.querySelector('.ask h2').innerText.startsWith('Codex') && document.querySelector('.qt').innerText.includes('npm run build') && document.querySelector('.second').innerText.startsWith('Claude')`));
  await tap('.second');
  check('k_the_other_is_one_tap_away', await until("Claude's", `document.querySelector('.ask h2').innerText.startsWith('Claude') && document.querySelectorAll('.ch').length === 0 && document.querySelector('.second').innerText.startsWith('Codex')`));
  await tap('.second');
  await until('its choices', `document.querySelectorAll('.ch').length === 3`);
  await wait(700);
  await tap('.ch', 'Yes, proceed');
  check('k_the_answer_goes_to_the_one_shown', (await until("Claude's left", `document.querySelector('.ask h2')?.innerText.startsWith('Claude') && !document.querySelector('.second')`)) && fs.readFileSync(path.join(work, 'picked.txt'), 'utf8').includes('npm run build=1'));
  await toHome();
  for (const id of [claudeTab, codexTab, askTab]) say({ type: 'kill', session_id: id });
  tabsNow(names);
  await wait(800);

  // (j) Tasks: real copies in a real repository, two stand-ins for Codex at work in them; this script is
  // the PC's window, which tells how each stands and opens the ones the phone gives.
  const repo = path.join(dir, 'clock');
  fs.mkdirSync(path.join(repo, 'src'), { recursive: true });
  fs.writeFileSync(path.join(repo, 'src', 'time.rs'), 'fn now() {\n    0\n}\n');
  for (const args of [['init', '-q', '-b', 'main'], ['config', 'user.name', 'Test'], ['config', 'user.email', 'test@example.com'], ['config', 'core.autocrlf', 'false'], ['add', '.'], ['commit', '-q', '-m', 'first']]) spawnSync('git', args, { cwd: repo, stdio: 'ignore' });
  heard.length = 0;
  say({ type: 'spawn_agent', agent: 'codex', cwd: repo, cols: 120, rows: 30 });
  const lead = (await hear((m) => m.type === 'spawned')).session.session_id;
  const task = async (text, writes) => {
    say({ type: 'spawn_task', agent: 'codex', cwd: repo, cols: 120, rows: 30, text });
    const m = await hear((x) => x.type === 'task_started' || x.type === 'error');
    if (m.type === 'error') throw new Error(m.message);
    await wait(1200);
    for (const w of writes) {
      say({ type: 'input', session_id: m.session_id, data: `write ${w}\r` });
      await wait(400);
    }
    return { session: m.session_id, copy: m.task.copy };
  };
  const one = await task('Show seconds on the clock', ['src/time.rs|fn now() {\\n    1000\\n}\\n', 'src/seconds.rs|pub fn seconds() {}\\n']);
  const two = await task('Read the time zone', ['src/time.rs|fn now() {\\n    zone()\\n}\\n']);
  const both = (title) => [{ title, files: ['src/time.rs'] }];
  const list = [
    { id: 71, session_id: one.session, lead, title: 'Show seconds on the clock', agent: 'codex', stage: 'ready', files: 2, added: 2, removed: 1, same: both('Read the time zone'), copy: one.copy },
    { id: 72, session_id: two.session, lead, title: 'Read the time zone', agent: 'codex', stage: 'working', copy: two.copy },
  ];
  const window_ = (tasks, gives = ['codex', 'claude']) =>
    say({ type: 'workspace', projects: [{ id: 'p1', name: 'shop', folder: work, tabs: names.map(([session_id, name]) => ({ session_id, name })) }, { id: 'p2', name: 'clock', folder: repo, tabs: [{ session_id: lead, name: 'Clock face', gives }, ...tasks.filter((t) => t.session_id).map((t) => ({ session_id: t.session_id, name: t.title }))] }], tasks });
  window_(list);
  taps = 0;
  await project('clock');
  const cardsNow = async () => (await text('.go')).replace(/\s+/g, ' ');
  check('j_a_leads_chat_has_its_tasks_as_cards', (await until('the cards', `document.querySelectorAll('.go').length === 2 && document.querySelector('.name .sub').innerText === 'Clock face'`)) && (await cardsNow()) === 'Show seconds on the clock Codex finished · 2 files Read the time zone Codex is working on it, in its own copy', await cardsNow());
  await shot('17-lead-chat');
  await tap('.go', 'Show seconds');
  check('j_what_it_changed_is_read_from_its_copy', await until('its files', `document.querySelectorAll('.tfile').length === 2 && document.querySelector('.tbody h2').textContent === '2 files changed'`));
  check('j_two_taps', taps === 2, String(taps));
  check('j_the_file_both_changed_says_so', await ev(`const f = [...document.querySelectorAll('.tfile')]; const of = (n) => f.find((e) => e.innerText.includes(n)).innerText; return !!of('time.rs') && !!of('seconds.rs') && document.querySelector('.warn').innerText.startsWith('“Read the time zone” also changed time.rs.')`));
  check('j_the_pc_keeps_the_rest', await ev(`return document.querySelector('.foot').innerText === 'Bring this into your folder at the PC.' && ![...document.querySelectorAll('button')].some((e) => /bring|remove/i.test(e.innerText))`));
  await shot('19-task');
  await tap('.tfile summary', 'time.rs');
  check('j_a_file_opens_to_its_lines', await until('its lines', `document.querySelector('.diff .m')?.innerText.includes('0') && document.querySelector('.diff .p')?.innerText.includes('1000')`));
  await shot('20-task-diff');
  check('j_no_folder_is_told', !(await ev(`return document.documentElement.innerHTML`)).includes('copies'));
  for (const [w, hgt] of [[320, 568], [375, 667], [390, 844], [844, 390], [390, 797]]) {
    await metrics(w, hgt);
    await wait(500);
    const a = await audit();
    check(`targets_and_edges_task_${w}x${hgt}`, a === '', a);
  }
  await tap('.sum button', 'Open its chat');
  check('j_its_chat_is_one_tap_away', await until('its chat', `document.querySelector('.name .sub')?.innerText === 'Show seconds on the clock' && document.querySelector('.go')?.innerText.replace(/\\s+/g, ' ') === 'What this task changed Codex finished · 2 files'`));
  await shot('21-task-chat');
  await tap('.back');
  check('j_back_is_the_task_as_it_was', await until('the task', `document.querySelectorAll('.tfile').length === 2 && document.querySelector('.tfile[open] .diff')`));
  await tap('.head .ib');
  await until('the chat', `document.querySelectorAll('.go').length === 2`);
  // All of the project's tasks, in a list of their own.
  await tap('.opt');
  check('j_more_says_how_the_tasks_stand', await until('the line', `[...document.querySelectorAll('.sheet .o')].some((e) => e.innerText.replace(/\\s+/g, ' ') === 'The 2 tasks here 1 ready · 1 working')`));
  await tap('.sheet .o', 'The 2 tasks here');
  const rowsNow = async () => (await text('.tbody .trow')).replace(/\s+/g, ' ');
  check('j_each_has_its_title_agent_state_and_tab', await until('the list', `document.querySelectorAll('.tbody .row').length === 2`) && /^Show seconds on the clock \+2 −1 Ready to look at · Codex · from Clock face .*Read the time zone Working · Codex · from Clock face$/.test(await rowsNow()), await rowsNow());
  check('j_the_same_files_are_said_in_the_list', (await rowsNow()).includes('Same files as “Read the time zone”'), await rowsNow());
  await shot('18-tasks');
  const at = await audit();
  check('targets_and_edges_tasks', at === '', at);
  await tap('.tbody .row .n', 'Read the time zone');
  check('j_one_at_work_opens_as_its_chat', await until('its chat', `document.querySelector('.name .sub')?.innerText === 'Read the time zone' && document.querySelector('#say')`));
  // It ends its turn; what stands on the page follows.
  await tap('.back');
  list[1] = { ...list[1], stage: 'needs_you' };
  window_(list);
  check('j_what_needs_you_comes_first', await until('it first', `document.querySelector('.tbody .row')?.innerText.includes('Read the time zone') && document.querySelector('.tbody .row').innerText.includes('Needs you')`));

  // Given from the phone: the window opens it, and it is in the list.
  heard.length = 0;
  await tap('.foot .btn', 'Give a task');
  check('j_give_waits_for_words', await until('the sheet', `document.querySelector('#gift')`) && (await ev(`return document.querySelector('.sheet .btn.gold').disabled`)));
  await tap('#gift');
  await type('--help me');
  check('j_a_flag_is_no_task', (await ev(`return document.querySelector('.sheet .btn.gold').disabled`)) && (await text('.gnote')).includes('dash'));
  await ev(`const b = document.querySelector('#gift'); b.value = ''; b.dispatchEvent(new Event('input'))`);
  await type('Round the corners of the clock');
  await tap('.sheet .seg button', 'Claude');
  // The keyboard takes the lower part of the screen: all that is needed is still in sight.
  for (const [w, hgt, kb] of [[375, 667, 375], [390, 844, 500], [390, 797, 797]]) {
    await metrics(w, hgt);
    await wait(300);
    await shot(`22-give-${w}x${hgt}`);
    await metrics(w, kb);
    await wait(500);
    const a = await audit();
    const seenAll = await ev(`return ['#gift', '.sheet .seg', '.sheet .btn.gold'].every((s) => { const r = document.querySelector(s).getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight; })`);
    check(`targets_and_edges_give_${w}x${kb}`, a === '' && seenAll, `${a} all in sight: ${seenAll}`);
    if (kb < hgt) await shot(`22-give-keyboard-${w}x${hgt}`);
  }
  await tap('.sheet .btn.gold', 'Start');
  const asked = await hear((m) => m.type === 'task_asked');
  check('j_the_window_is_asked_for_just_that', asked.session_id === lead && asked.agent === 'claude' && asked.text === 'Round the corners of the clock', JSON.stringify(asked));
  check('j_it_says_it_is_being_given', (await text('.sheet .btn.gold')) === 'Giving it…');
  list.push({ id: 73, lead, title: 'Round the corners', agent: 'claude', stage: 'making' });
  window_(list);
  say({ type: 'task_taken', ask: asked.ask, task: 73 });
  check('j_then_it_is_in_the_list', await until('the new one', `!document.querySelector('.sheet') && [...document.querySelectorAll('.tbody .row')].some((e) => e.innerText.includes('Round the corners') && e.innerText.includes('Making its copy'))`));
  const did = await hear((m) => m.type === 'remote_did');
  check('j_the_pcs_record_has_it_without_its_words', did.act === 'started' && did.phone === 'Test iPhone' && did.tab === 'a task from Clock face' && !JSON.stringify(did).includes('corners'), JSON.stringify(did));
  await shot('23-given');

  // No answer: said in ten seconds, the words kept, and the same task when it is given again.
  await tap('.foot .btn', 'Give a task');
  await tap('#gift');
  await type('Add an alarm');
  await tap('.sheet .btn.gold', 'Start');
  const lost = await hear((m) => m.type === 'task_asked');
  check('j_no_answer_is_said', await until('the doubt', `document.querySelector('.gnote')?.innerText.includes('has not answered') && document.querySelector('#gift').value === 'Add an alarm'`, 13000));
  await tap('.sheet .btn.gold', 'Start');
  await wait(800);
  check('j_given_again_it_is_still_one', !heard.some((m) => m.type === 'task_asked'));
  say({ type: 'task_taken', ask: lost.ask, task: null });
  check('j_the_pcs_no_is_said', await until('why not', `document.querySelector('.gnote')?.innerText.includes("can't be given a task")`), await text('.sheet'));

  // Kaava's window closed on the PC: said, nothing waits for it, and what is there can still be looked at.
  pc.close();
  check('j_the_closed_window_is_said', await until('it said', `document.querySelector('.gnote')?.innerText.includes('window is closed') && document.querySelector('.sheet .btn.gold').disabled`));
  await tap('.sheet .ib');
  check('j_and_no_task_can_be_given', await ev(`return document.querySelector('.tnote').innerText.includes('window is closed') && document.querySelector('.foot .btn').disabled`));
  await shot('24-window-closed');
  await tap('.tbody .row', 'Show seconds');
  check('j_but_what_changed_is_still_read', await until('its files', `document.querySelectorAll('.tfile').length === 2`));
  await connect();
  say({ type: 'hello', token: ep.token });
  await hear((m) => m.type === 'welcome');
  // A copy taken away on the PC.
  window_(list.slice(1));
  check('j_a_task_removed_on_the_pc_is_said', await until('it gone', `document.querySelector('.tbody')?.innerText.includes('no longer open on the PC') && !document.querySelector('.tnote')`));
  await tap('.head .ib');
  await until('the list', `document.querySelectorAll('.tbody .row').length === 2`);
  await tap('.head .ib');

  // From the lead's own chat: its tasks, and one more.
  check('j_the_cards_follow_the_pc', (await until('the cards', `document.querySelectorAll('.go').length === 2 && document.querySelector('.go').innerText.includes('Codex needs you')`)) && (await cardsNow()).includes('Round the corners'), await cardsNow());
  await shot('25-lead-chat');
  await pick('.add', 'Give a task');
  check('j_a_task_from_this_tab', await until('the sheet', `document.querySelector('.gfrom')?.innerText === 'From Clock face, in its own copy of clock.'`));
  window_([2, 3, 4, 5, 6, 7].map((n) => ({ id: 70 + n, lead, title: `Part ${n}`, agent: 'codex', stage: 'working' })), []);
  check('j_six_is_the_most_and_said', await until('the most', `document.querySelector('.gnote')?.innerText.includes('6 tasks open') && document.querySelector('.sheet .btn.gold').disabled`));
  await tap('.sheet .ib');
  check('j_many_tasks_are_one_card', (await until('the card', `document.querySelectorAll('.go').length === 1`)) && (await cardsNow()) === '6 tasks 6 working', await cardsNow());
  await tap('.go');
  await until('its tasks', `document.querySelectorAll('.tbody .row').length === 6`);
  await tap('.head .ib');
  check('j_back_is_the_chat_it_was_opened_from', await until('the chat', `document.querySelector('.name .sub')?.innerText === 'Clock face' && document.querySelector('#say')`));
  await toHome();
  for (const id of [lead, one.session, two.session]) say({ type: 'kill', session_id: id });
  tabsNow(names);
  await until('the project gone', `!${line('clock')}`);

  // (f) The connection drops mid-typing: the text stays, nothing is sent by itself, then Send works.
  await row('dev server');
  await until('its screen', shows('PS shop>'));
  await tap('#say');
  await type('echo after-the-drop');
  await c('Network.emulateNetworkConditions', { offline: true, latency: 0, downloadThroughput: 0, uploadThroughput: 0 });
  // The PC restarts its bridge: every phone's connection ends.
  say({ type: 'set_setting', key: 'phone', value: 'off' });
  check('f_the_drop_is_said', await until('the strip', `document.querySelector('.strip')?.innerText.replace(/\\s+/g, ' ')`+`.match(/^Disconnected since \\d{1,2}:\\d\\d( [AP]M)?\\. Retrying\\. Connection help$/)`, 45000), await text('.strip'));
  check('f_send_is_off_and_the_text_kept', await ev(`return document.querySelector('.send').disabled && document.querySelector('#say').value === 'echo after-the-drop'`));
  await shot('12-lost');
  say({ type: 'set_setting', key: 'phone', value: 'on' });
  await c('Network.emulateNetworkConditions', { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
  check('f_back_by_itself', await until('the connection', `!document.querySelector('.strip') && !document.querySelector('.send').disabled`, 45000));
  await wait(500);
  check('f_nothing_went_by_itself', !(await ev(`return ${shows('after-the-drop')}`)));
  taps = 0;
  await tap('.send');
  check('f_then_send_works', (await until('the output', shows('after-the-drop'))) && taps === 1);

  // A newer page on the PC (its worker takes over): not while a text is being written, then at once, and
  // back at the same tab.
  await ev(`window.oldPage = true; const b = document.querySelector('#say'); b.value = 'half a tho'; b.dispatchEvent(new InputEvent('input')); navigator.serviceWorker.dispatchEvent(new Event('controllerchange'))`);
  await wait(1500);
  check('a_new_version_waits_for_your_text', await ev(`return window.oldPage === true && document.querySelector('#say').value === 'half a tho'`));
  await ev(`document.activeElement?.blur(); const b = document.querySelector('#say'); b.value = ''; b.dispatchEvent(new InputEvent('input'))`);
  say({ type: 'input', session_id: plainTab, data: 'echo newer\r' });
  check('then_it_loads_and_comes_back_to_the_tab', await until('the tab again', `!window.oldPage && document.querySelector('.name .sub')?.innerText === 'dev server' && ${shows('newer')}`, 20000));

  // The question changes under the finger: nothing is answered.
  say({ type: 'input', session_id: plainTab, data: '.\\ask.ps1 "rm -r build"\r' });
  check('a_question_opens_its_card_where_you_are', await until('the card', `document.querySelector('.qt')?.innerText.includes('rm -r build')`));
  await wait(600);

  // The question and its keys, on each phone and turned sideways.
  for (const [w, hgt, name] of [[375, 667, 'small'], [430, 932, 'large'], [844, 390, 'sideways'], [390, 797, 'usual']]) {
    await metrics(w, hgt);
    await wait(700);
    const a = await audit();
    check(`targets_and_edges_question_${name}`, a === '', a);
    await shot(`13-question-${name}`);
  }
  check('a_terminal_that_became_an_agents_is_a_chat', await ev(`return document.querySelector('.side [data-side=codex]').getAttribute('aria-pressed') === 'true'`));
  await pick('.opt', 'Show the terminal');
  await tap('.keys .all');
  await wait(500);
  for (const [w, hgt, name] of [[375, 667, 'small'], [844, 390, 'sideways'], [390, 797, 'usual']]) {
    await metrics(w, hgt);
    await wait(700);
    const a = await audit();
    check(`targets_and_edges_keys_${name}`, a === '', a);
    await shot(`14-keys-${name}`);
  }
  check('send_is_off_while_it_asks', await ev(`return document.querySelector('.send').disabled`));
  check('the_pause_is_said', (await text('.noteat')).replace(/\s+/g, ' ') === 'Enter selects the highlighted answer. Message sending is paused. Show choices', await text('.noteat'));
  await tap('.noteat button', 'Show choices');
  check('show_choices_is_the_question_again', await until('the card', `document.querySelectorAll('.ch').length === 3 && document.querySelector('.ask').offsetParent`));
  await wait(700);
  await toHome();
  await tap('[aria-label=Settings]');
  await until('Settings', `document.body.innerText.includes('Ask for a PIN')`);
  const a = await audit();
  check('targets_and_edges_settings', a === '', a);
  await shot('15-settings');
  const nowSize = () => text('.opts .now');
  const small = await nowSize();
  await tap('.opts .big');
  check('the_text_size_is_said', small.replace(/\s+/g, ' ') === 'Text 17 Terminal 13' && (await nowSize()).replace(/\s+/g, ' ') === 'Text 19 Terminal 15', `${small} ${await nowSize()}`);
  await metrics(320, 568);
  await wait(700);
  const narrow = await audit();
  check('targets_and_edges_settings_320', narrow === '', narrow);
  await shot('15-settings-320');
  await metrics(390, 797);

  // The PIN: set, then asked of the phone once it has been away... by a supervisor that never saw it.
  await tap('.li', 'Ask for a PIN');
  // Real fingers: each key counts as it lands, so two thumbs at once and one that slides lose nothing.
  const keyAt = (d) => ev(`const e = [...document.querySelectorAll('.pad button')].find((e) => (e.getAttribute('aria-label') ?? e.innerText) === ${JSON.stringify(d)}); const r = e.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }`);
  const fingers = (type, ...touchPoints) => c('Input.dispatchTouchEvent', { type, touchPoints });
  const filled = () => ev(`return document.querySelectorAll('.pin .dots .f').length`);
  await until('the pad', `document.querySelectorAll('.pad button').length === 12`);
  const [k4, k8, k1] = [await keyAt('4'), await keyAt('8'), await keyAt('1')];
  await fingers('touchStart', { ...k4, id: 1 });
  const landed = await filled();
  await fingers('touchStart', { ...k4, id: 1 }, { ...k8, id: 2 });
  await fingers('touchEnd', { ...k8, id: 2 });
  await fingers('touchEnd');
  const twoUp = await filled();
  await fingers('touchStart', { ...k1, id: 1 });
  await fingers('touchMove', { x: k1.x + 30, y: k1.y + 34, id: 1 });
  await fingers('touchEnd');
  await wait(80);
  check('a_pin_key_counts_as_it_lands', landed === 1 && twoUp === 2 && (await filled()) === 3, `${landed} ${twoUp} ${await filled()}`);
  await shot('15-pin');
  const pinAudit = await audit();
  check('targets_and_edges_pin', pinAudit === '', pinAudit);
  await ev(`document.querySelector('.pad .del').click()`);
  const fewer = await filled();
  await ev(`[...document.querySelectorAll('.pad button')].find((e) => e.innerText === '1').click()`);
  check('a_pin_key_clicked_without_a_finger_counts_once', fewer === 2 && (await filled()) === 3, `${fewer} ${await filled()}`);
  for (const [w, t] of [[320, 568], [844, 390]]) {
    await metrics(w, t);
    await wait(400);
    const cut = await ev(`const m = document.querySelector('.pin'), out = [...m.querySelectorAll('h1,p,.dots,.pad button:not(.none),.btn')].filter((e) => { const r = e.getBoundingClientRect(); return r.top < 0 || r.left < 0 || r.right > innerWidth + 0.5 || r.bottom > innerHeight + 0.5; }); return out.map((e) => e.outerHTML.slice(0, 60)).join(' ')`);
    check(`the_pin_fits_${w}`, cut === '', cut);
    await shot(`15-pin-${w}`);
  }
  await metrics(390, 797);
  await wait(300);
  // The six, and one more before the screen goes on: no part of the next.
  for (const d of '5167') await fingers('touchStart', { ...(await keyAt(d)), id: 1 }).then(() => fingers('touchEnd'));
  await until('the PIN again', `document.body.innerText.includes('The same PIN again')`);
  check('a_seventh_key_is_no_part_of_the_next_pin', (await filled()) === 0, `${await filled()}`);
  for (const d of '481516') await tap('.pad button', d);
  await wait(300);
  check('the_pin_is_set', await until('Settings again', `[...document.querySelectorAll('[role=switch]')].some((e) => e.innerText.includes('PIN') && e.getAttribute('aria-checked') === 'true')`));

  // Only whoever knows it takes it away again.
  await tap('.li', 'Ask for a PIN');
  await until('the PIN there is', `document.querySelector('.pin h1')?.innerText === 'Enter your PIN'`);
  await shot('15-pin-old');
  for (const d of '000000') await tap('.pad button', d);
  check('a_wrong_old_pin_changes_nothing', await until('the refusal', `document.querySelector('.pin p.bad')?.innerText === 'Wrong PIN. 4 tries left.'`), await text('.pin'));
  await shot('15-pin-old-wrong');
  for (const d of '481516') await tap('.pad button', d);
  check('the_pin_goes_with_the_right_one', await until('Settings again', `[...document.querySelectorAll('[role=switch]')].some((e) => e.innerText.includes('PIN') && e.getAttribute('aria-checked') === 'false')`));

  // Switched off at the PC: the phone says so.
  // As the PC's switch sends it: refused from now on, then the bridge stops.
  say({ type: 'set_setting', key: 'phone_remote', value: 'off' });
  say({ type: 'set_setting', key: 'phone', value: 'off' });
  check('off_is_said', await until('the word', `document.body.innerText.includes('Kaava Remote is off on')`));
  await wait(3000);
  const word = await ev('return document.body.innerText');
  check('off_stays_said', word.includes('Kaava Remote is off on'), word);
  await shot('16-off');
  check('no_errors_on_the_page', errors.filter((e) => !/ERR_INTERNET_DISCONNECTED|WebSocket|ERR_CONNECTION/.test(e)).length === 0, errors.join('\n'));
  pc.close();
  s.close();
}

try {
  await main();
} catch (e) {
  failed += 1;
  console.log(`FAIL ${e.stack}`);
}
chrome?.kill();
spawnSync(exe, ['stop'], { env, stdio: 'ignore', timeout: 15000 });
await wait(800);
if (sup.exitCode === null) sup.kill();
await wait(500);
try {
  fs.rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
} catch (e) {
  console.log(`left behind: ${dir} (${e.code})`);
}
console.log(`${Object.values(checks).filter(Boolean).length} of ${Object.keys(checks).length} checks passed`);
process.exit(failed === 0 ? 0 : 1);
