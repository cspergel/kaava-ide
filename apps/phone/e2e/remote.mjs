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
  const errors = [];
  s.onmessage = (e) => {
    const m = JSON.parse(e.data);
    if (m.id) waits[m.id]?.(m.result ?? m.error);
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
    await ev(`const h = document.querySelector('.hhead h1'); if (h) h.textContent = 'Studio'`);
    fs.writeFileSync(path.join(shots, `${name}.png`), Buffer.from((await c('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
  };
  const shows = (t) => `document.querySelector('.grid')?.innerText.replace(/\\u00a0/g, ' ').includes(${JSON.stringify(t)})`;
  /** What is under 44 px or over the edge now, in words; '' for nothing. */
  const audit = () => ev(`const bad = []; for (const e of document.querySelectorAll('#remote button, #remote textarea, #remote input')) { if (!e.offsetParent) continue; const r = e.getBoundingClientRect(); if (r.width < 43.9 || r.height < 43.9) bad.push((e.getAttribute('aria-label') || e.innerText || e.id) + ' ' + Math.round(r.width) + 'x' + Math.round(r.height)); } const over = document.documentElement.scrollWidth - innerWidth; if (over > 0) bad.push('over the edge by ' + over); return bad.join('; ')`);
  /** A tab's row in its project, the project opened first when it is folded (nothing goes on in it). */
  const row = async (name) => {
    if (!(await ev(`return [...document.querySelectorAll('.proj .row')].some((e) => e.innerText.includes(${JSON.stringify(name)}))`))) {
      await tap('.phead', 'shop');
      taps -= 1;
    }
    return tap('.proj .row', name);
  };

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
  check('still_paired_when_opened_again', await until('home after a reload', `document.querySelector('.hbody')?.innerText.includes('dev server')`));

  // Home.
  check('home_has_the_pcs_names', await until('the names', `['shop', 'dev server', 'Checkout form', 'import'].every((x) => document.querySelector('.hbody')?.innerText.includes(x))`));
  check('what_asks_is_first', await until('Needs you', `document.querySelector('.asks')?.innerText.includes('Checkout form')`));
  // What asks is a shortcut above; every tab also stays under its project. Nothing else is there twice.
  const homes = (name) => ev(`const n = (s) => [...document.querySelectorAll(s)].filter((e) => e.innerText.includes(${JSON.stringify(name)})).length; return n('.asks .row') + ',' + n('.proj .row') + ',' + n('.hbody .row')`);
  const placed = `${await homes('Checkout form')} ${await homes('dev server')}`;
  check('what_asks_is_above_and_in_its_project_once_each', placed === '1,1,2 0,1,1', placed);
  await shot('04-home');
  // Home is drawn again each second: the list of tabs stays open over it.
  await tap('.home-actions .btn', 'All tabs');
  await wait(1600);
  check('home_keeps_all_tabs_open', await ev(`return document.querySelector('.sheet h2')?.innerText === 'Tabs'`));
  await tap('.sheet .ib');

  // (a) Answer a question: from Home here, one tap to the tab (as an alert's tap opens it) and one to answer.
  taps = 0;
  await tap('.asks .row', 'Checkout form');
  check('the_question_is_read', await until('the card', `document.querySelectorAll('.ch').length === 3 && document.querySelector('.qt').innerText.includes('npm install zod@4')`));
  check('what_would_run_has_its_own_box', await ev(`const b = [...document.querySelectorAll('.qcode')]; return b.length === 1 && b[0].innerText.includes('npm install zod@4') && !b[0].innerText.includes('proceed')`));
  await shot('05-question');
  await wait(600);
  await tap('.ch', "don't ask again");
  await until('the answer', `document.querySelector('.read').innerText.includes('picked')`, 8000);
  check('a_answered_with_the_choice_tapped', fs.existsSync(path.join(work, 'picked.txt')) && fs.readFileSync(path.join(work, 'picked.txt'), 'utf8').trim() === 'npm install zod@4 --save-exact=2', fs.existsSync(path.join(work, 'picked.txt')) ? fs.readFileSync(path.join(work, 'picked.txt'), 'utf8') : 'nothing picked');
  check('a_two_taps', taps === 2, String(taps));
  await shot('06-answered');

  // (c) A line to the right tab.
  await tap('.back');
  await until('Home', `document.querySelector('.hbody')`);
  taps = 0;
  await row('dev server');
  await until('its screen', shows('PS shop>'));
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
  await tap('.back.opt');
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
  taps = 0;
  await row('import');
  check('a_flood_is_said', await until('the flood', `document.querySelector('.noteat')?.innerText.includes('Printing fast')`));
  await shot('10-flood');
  await tap('.keys button', 'Ctrl C');
  check('d_the_flood_stops', await until('the prompt', `/PS shop>\\s*$/.test(document.querySelector('.grid').innerText.replace(/\\u00a0/g, ' ').trimEnd()) && !document.querySelector('.noteat').innerText`));
  check('d_two_taps', taps === 2, String(taps));

  // (e) A new shell in a project, and a command in it.
  await tap('.back');
  await until('Home', `document.querySelector('.hbody')`);
  taps = 0;
  await tap('.fab');
  await tap('.kind .btn', 'Shell');
  check('e_the_box_is_ready_in_the_tap', (await ev(`return document.activeElement?.id`)) === 'say');
  await type('echo from-the-phone');
  check('e_the_tab_started', await until('its prompt', `!document.querySelector('.send').disabled && document.querySelector('.grid').innerText.includes('>')`));
  const started = await hear((m) => m.type === 'remote_started');
  check('e_the_pc_hears_of_it', started.project === 'p1');
  await wait(1200);
  await tap('.send');
  check('e_its_command_ran', await until('the output', `document.querySelector('.cmdc.ok .printed')?.innerText.trim() === 'from-the-phone'`));
  check('e_three_taps', taps === 3, String(taps));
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
  await tap('.back.opt');
  await tap('.btn', 'Close tab');
  await tap('.btn.bad', 'Close');
  check('closed_and_back_home', await until('Home', `document.querySelector('.hbody')`));
  await hear((m) => m.type === 'remote_closed');

  // An agent at work, then finished, stands in its section on Home until it is opened; its project keeps it.
  const job = await shell("$r = { param($s) [Console]::Write([char]27 + ']7501;state=' + $s + ':app=codex' + [char]7) }; & $r working; [void][Console]::ReadKey($true); & $r idle; Start-Sleep 600");
  say({ type: 'workspace', projects: [{ id: 'p1', name: 'shop', folder: work, tabs: [...names, [job, 'Night job']].map(([session_id, name]) => ({ session_id, name })) }] });
  const inPart = (part) => `[...document.querySelectorAll('.${part} .row')].some((e) => e.innerText.includes('Night job'))`;
  check('home_lists_what_works', await until('it under Working', `${inPart('running')} && !${inPart('fresh')}`));
  await shot('11d-working');
  say({ type: 'input', session_id: job, data: 'x' });
  check('home_lists_what_finished', await until('it under Finished', `${inPart('fresh')} && !${inPart('running')}`));
  await shot('11e-finished');
  await tap('.fresh .row', 'Night job');
  await until('its tab', `document.querySelector('.title .n')?.innerText.includes('Night job')`);
  await tap('.back');
  await until('Home', `document.querySelector('.hbody')`);
  await row('dev server');
  await tap('.back');
  await until('Home', `document.querySelector('.hbody')`);
  check('once_opened_it_is_only_in_its_project', await until('it gone from Finished', `!${inPart('fresh')} && ${inPart('proj')}`));

  // A PC's shell seen as cards is never narrowed, even when tabs always fit the phone; its terminal is.
  const setSize = async (words) => {
    await tap('.hhead .ib');
    await tap('.opts button', words);
    await tap('.back');
    await until('Home', `document.querySelector('.hbody')`);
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
  await tap('.swap');
  check('h_its_terminal_fits_when_asked_for', await until('the phone width', `!document.querySelector('.pill.l') && document.querySelector('.grid').getBoundingClientRect().width <= 390`) && width() !== '', width());
  await tap('.back');
  await until('Home', `document.querySelector('.hbody')`);
  await setSize('Auto');
  say({ type: 'workspace', projects: [{ id: 'p1', name: 'shop', folder: work, tabs: names.map(([session_id, name]) => ({ session_id, name })) }] });

  // (g) An agent's tab opened from its project is its conversation, live: what was said, what it did.
  say({ type: 'spawn_agent', agent: 'codex', cwd: work, cols: 120, rows: 30 });
  const agentTab = (await hear((m) => m.type === 'spawned')).session.session_id;
  const tabsNow = (l) => say({ type: 'workspace', projects: [{ id: 'p1', name: 'shop', folder: work, tabs: l.map(([session_id, name]) => ({ session_id, name })) }] });
  tabsNow([...names, [agentTab, 'Lint fixes']]);
  await until('its row', `[...document.querySelectorAll('.proj .row')].some((e) => e.innerText.includes('Lint fixes')) || document.querySelector('.hbody').innerText.includes('4 tabs')`);
  await wait(1500);
  say({ type: 'input', session_id: agentTab, data: 'prompt fix the lint\r' });
  await row('Lint fixes');
  check('g_an_agents_tab_opens_as_a_chat', await until('the chat', `document.querySelector('.bit.you')?.innerText.includes('fix the lint') && !document.querySelector('.grid')?.offsetParent`));
  check('g_its_head_says_which_agent', await until('Codex in its head', `document.querySelector('.title .d')?.innerText.startsWith('Codex · ')`));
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
  check('g_quick_replies_wait_under_a_finished_answer', await until('the replies', `document.querySelector('.quick')?.offsetParent && document.querySelector('.quick').innerText.includes('Continue')`));
  const sends = await ev(`return [...document.querySelectorAll('.quick button')].map((e) => [e.innerText, e.getAttribute('aria-label'), !!e.querySelector('svg')].join('|')).join()`);
  check('g_a_quick_reply_says_whether_it_sends', sends === 'Yes|Send Yes now|true,Continue|Send Continue now|true,/compact|Insert /compact into draft|false,/clear|Insert /clear into draft|false', sends);
  for (const [w, hgt] of [[320, 568], [375, 667], [430, 932], [844, 390], [390, 797]]) {
    await metrics(w, hgt);
    await wait(700);
    const a = await audit();
    check(`targets_and_edges_replies_${w}`, a === '', a);
    await shot(`11a-replies-${w}`);
  }
  await tap('.title');
  check('g_the_title_opens_the_tabs_and_says_so', (await ev(`return !!document.querySelector('.title .n svg') && document.querySelector('.title').getAttribute('aria-label').startsWith('Switch tabs, current tab Lint fixes, ')`)) && (await until('the tabs', `document.querySelector('.sheet h2')?.innerText === 'Tabs'`)));
  await tap('.sheet .ib');
  await tap('.quick button', '/clear');
  check('g_a_command_is_written_not_sent', (await until('it written', `document.querySelector('#say').value === '/clear' && !document.querySelector('.quick').offsetParent`)) && !(await text()).includes('Sent'));
  await ev(`(() => { const b = document.querySelector('#say'); b.value = ''; b.dispatchEvent(new Event('input')); })()`);
  await tap('#say');
  await type('prompt and the docs');
  await wait(500);
  await tap('.send');
  check('g_what_you_send_joins_the_chat', await until('the message', `[...document.querySelectorAll('.bit.you')].some((e) => e.innerText.includes('and the docs'))`));
  await shot('11b-chat');
  await tap('[data-seg=screen]');
  check('g_the_terminal_is_one_tap_away', await until('its screen', shows('fake-codex prompt')));
  await tap('.back');
  await until('Home', `document.querySelector('.hbody')`);
  if (!(await ev(`return !!document.querySelector('.proj.open')`))) await tap('.phead', 'shop');
  const tagOf = (n) => `[...document.querySelectorAll('.proj .row')].find((e) => e.innerText.includes('${n}'))?.querySelector('.tag')?.innerText`;
  check('g_its_row_is_tagged_codex_and_a_shells_is_not', (await until('its tag', `${tagOf('Lint fixes')} === 'Codex'`)) && (await ev(`return [...document.querySelectorAll('.proj .row')].some((e) => e.innerText.includes('dev server')) && ${tagOf('dev server')} === undefined`)));
  await shot('11c-tags');
  say({ type: 'kill', session_id: agentTab });
  tabsNow(names);
  await until('its row gone', `![...document.querySelectorAll('.row')].some((e) => e.innerText.includes('Lint fixes'))`);

  // (i) An Enter the agent lost goes again by itself, and the text is taken once.
  const forgetful = await shell('.\\drop.ps1');
  tabsNow([...names, [forgetful, 'Forgetful']]);
  await until('its row', `[...document.querySelectorAll('.proj .row')].some((e) => e.innerText.includes('Forgetful')) || document.querySelector('.hbody').innerText.includes('4 tabs')`);
  await wait(1500);
  await row('Forgetful');
  await until('its text box', `document.querySelector('#say')?.placeholder.includes('Forgetful')`);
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
  await until('its row gone', `![...document.querySelectorAll('.row')].some((e) => e.innerText.includes('Forgetful'))`);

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
  check('j_home_says_how_the_tasks_stand', await until('the tasks', `document.querySelector('.tasksrow')?.innerText.replace(/\\s+/g, ' ').includes('2 tasks 1 ready · 1 working')`));
  await shot('17-home-tasks');
  taps = 0;
  await tap('.tasksrow .row');
  const rowsNow = async () => (await text('.tbody .card .row')).replace(/\s+/g, ' ');
  check('j_each_has_its_title_agent_state_and_tab', await until('the list', `document.querySelectorAll('.tbody .row').length === 2`) && /^Show seconds on the clock Ready to look at · Codex · from Clock face .*\+2 −1.*Read the time zone Working · Codex · from Clock face$/.test(await rowsNow()), await rowsNow());
  check('j_the_same_files_are_said_in_the_list', (await rowsNow()).includes('Same files as “Read the time zone”'), await rowsNow());
  await shot('18-tasks');
  await tap('.tbody .row', 'Show seconds');
  check('j_what_it_changed_is_read_from_its_copy', await until('its files', `document.querySelectorAll('.tfile').length === 2 && document.querySelector('.tbody').innerText.includes('2 files changed')`));
  check('j_two_taps', taps === 2, String(taps));
  check('j_the_file_both_changed_says_so', await ev(`const f = [...document.querySelectorAll('.tfile')]; const of = (n) => f.find((e) => e.innerText.includes(n)).innerText; return of('time.rs').includes('Also changed by “Read the time zone”') && !of('seconds.rs').includes('Also')`));
  check('j_the_pc_keeps_the_rest', await ev(`return document.querySelector('.tbody').innerText.includes('use Kaava on the PC') && ![...document.querySelectorAll('button')].some((e) => /bring|remove/i.test(e.innerText))`));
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
  await tap('.home-actions .btn', 'Open its chat');
  check('j_its_chat_is_one_tap_away', await until('its chat', `document.querySelector('.title .n')?.innerText.includes('Show seconds') && document.querySelector('.tstrip')?.innerText.includes('Ready to look at · 2 files')`));
  await shot('21-task-chat');
  await tap('.back');
  check('j_back_is_the_task_as_it_was', await until('the task', `document.querySelectorAll('.tfile').length === 2 && document.querySelector('.tfile[open] .diff')`));
  await tap('.back');
  await until('the list', `document.querySelectorAll('.tbody .row').length === 2`);
  await tap('.tbody .row .n', 'Read the time zone');
  check('j_one_at_work_opens_as_its_chat', await until('its chat', `document.querySelector('.title .n')?.innerText.includes('Read the time zone') && document.querySelector('#say')`));
  // It ends its turn; what stands on the page follows.
  await tap('.back');
  list[1] = { ...list[1], stage: 'needs_you' };
  window_(list);
  check('j_what_needs_you_comes_first', await until('it first', `document.querySelector('.tbody .row')?.innerText.includes('Read the time zone') && document.querySelector('.tbody .row').innerText.includes('Needs you')`));

  // Given from the phone: the window opens it, and it is in the list.
  heard.length = 0;
  await tap('.home-actions .btn', 'Give a task');
  check('j_give_waits_for_words', await until('the sheet', `document.querySelector('#gift')`) && (await ev(`return document.querySelector('.sheet .btn.gold').disabled`)));
  await tap('#gift');
  await type('--help me');
  check('j_a_flag_is_no_task', (await ev(`return document.querySelector('.sheet .btn.gold').disabled`)) && (await text('.gnote')).includes('dash'));
  await ev(`const b = document.querySelector('#gift'); b.value = ''; b.dispatchEvent(new Event('input'))`);
  await type('Round the corners of the clock');
  await tap('.sheet .opts button', 'Claude');
  // The keyboard takes the lower part of the screen: all that is needed is still in sight.
  for (const [w, hgt, kb] of [[375, 667, 375], [390, 844, 500], [390, 797, 797]]) {
    await metrics(w, hgt);
    await wait(300);
    await shot(`22-give-${w}x${hgt}`);
    await metrics(w, kb);
    await wait(500);
    const a = await audit();
    const seenAll = await ev(`return ['#gift', '.sheet .opts', '.sheet .btn.gold'].every((s) => { const r = document.querySelector(s).getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight; })`);
    check(`targets_and_edges_give_${w}x${kb}`, a === '' && seenAll, `${a} all in sight: ${seenAll}`);
    if (kb < hgt) await shot(`22-give-keyboard-${w}x${hgt}`);
  }
  await tap('.sheet .btn.gold', 'Give the task');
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
  await tap('.home-actions .btn', 'Give a task');
  await tap('#gift');
  await type('Add an alarm');
  await tap('.sheet .btn.gold', 'Give the task');
  const lost = await hear((m) => m.type === 'task_asked');
  check('j_no_answer_is_said', await until('the doubt', `document.querySelector('.gnote')?.innerText.includes('has not answered') && document.querySelector('#gift').value === 'Add an alarm'`, 13000));
  await tap('.sheet .btn.gold', 'Give the task');
  await wait(800);
  check('j_given_again_it_is_still_one', !heard.some((m) => m.type === 'task_asked'));
  say({ type: 'task_taken', ask: lost.ask, task: null });
  check('j_the_pcs_no_is_said', await until('why not', `document.querySelector('.gnote')?.innerText.includes("can't be given a task")`), await text('.sheet'));

  // Kaava's window closed on the PC: said, nothing waits for it, and what is there can still be looked at.
  pc.close();
  check('j_the_closed_window_is_said', await until('it said', `document.querySelector('.gnote')?.innerText.includes('window is closed') && document.querySelector('.sheet .btn.gold').disabled`));
  await tap('.sheet .ib');
  check('j_and_no_task_can_be_given', await ev(`return document.querySelector('.tnote').innerText.includes('window is closed') && document.querySelector('.home-actions .btn').disabled`));
  await shot('24-window-closed');
  await tap('.tbody .row', 'Show seconds');
  check('j_but_what_changed_is_still_read', await until('its files', `document.querySelectorAll('.tfile').length === 2`));
  await connect();
  say({ type: 'hello', token: ep.token });
  await hear((m) => m.type === 'welcome');
  // A copy taken away on the PC.
  window_(list.slice(1));
  check('j_a_task_removed_on_the_pc_is_said', await until('it gone', `document.querySelector('.tbody')?.innerText.includes('no longer open on the PC') && !document.querySelector('.tnote')`));
  await tap('.back');
  await until('the list', `document.querySelectorAll('.tbody .row').length === 2`);
  await tap('.back');
  await until('Home', `document.querySelector('.hbody')`);

  // From the lead's own chat: its tasks, and one more.
  await tap('.home-actions .btn', 'All tabs');
  await tap('.sheet .row', 'Clock face');
  check('j_a_leads_chat_says_its_tasks', await until('the strip', `document.querySelector('.tstrip')?.innerText.includes('2 tasks · 1 needs you · 1 working')`));
  await shot('25-lead-chat');
  await tap('.back.opt');
  await tap('.sheet .btn', 'Give a task');
  check('j_a_task_from_this_tab', await until('the sheet', `document.querySelector('.gfrom')?.innerText === 'From Clock face, in its own copy of clock.'`));
  window_([2, 3, 4, 5, 6, 7].map((n) => ({ id: 70 + n, lead, title: `Part ${n}`, agent: 'codex', stage: 'working' })), []);
  check('j_six_is_the_most_and_said', await until('the most', `document.querySelector('.gnote')?.innerText.includes('6 tasks open') && document.querySelector('.sheet .btn.gold').disabled`));
  await tap('.sheet .ib');
  await tap('.tstrip');
  await until('its tasks', `document.querySelectorAll('.tbody .row').length === 6`);
  await tap('.back');
  check('j_back_is_the_chat_it_was_opened_from', await until('the chat', `document.querySelector('.title .n')?.innerText.includes('Clock face') && document.querySelector('#say')`));
  await tap('.back');
  await until('Home', `document.querySelector('.hbody')`);
  for (const id of [lead, one.session, two.session]) say({ type: 'kill', session_id: id });
  tabsNow(names);
  await until('the tasks gone', `!document.querySelector('.tasksrow')`);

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
  check('then_it_loads_and_comes_back_to_the_tab', await until('the tab again', `!window.oldPage && document.querySelector('.title .n')?.innerText === 'dev server' && ${shows('newer')}`, 20000));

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
  await tap('.plain', 'Use terminal keys');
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
  await wait(700);
  await tap('.back');
  await until('Home', `document.querySelector('.hbody')`);
  await tap('.hhead .ib');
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
  for (let k = 0; k < 2; k += 1) {
    for (const d of '481516') await tap('.pad button', d);
    await wait(300);
  }
  check('the_pin_is_set', await until('Settings again', `[...document.querySelectorAll('[role=switch]')].some((e) => e.innerText.includes('PIN') && e.getAttribute('aria-checked') === 'true')`));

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
