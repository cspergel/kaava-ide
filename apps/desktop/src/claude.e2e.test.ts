// @vitest-environment jsdom
// @vitest-environment-options {"url": "http://tauri.localhost/"}
// End to end, opt-in: real Claude Code in a real supervisor (with its bundled OpenConsole), driven
// through the real protocol by the real frontend modules (SessionView, replyguard, the key
// handler) on a real xterm.js, exactly as main.ts wires them. Only the keyboard is simulated: key
// events go through `decideKey`, and what it leaves to xterm.js (text) is typed as xterm.js would.
//
// Off unless KAAVA_E2E_SUPERVISOR (a kaava-supervisor.exe, with conpty.dll and OpenConsole.exe
// beside it) and KAAVA_E2E_STATE (a scratch state directory, never %LOCALAPPDATA%\Kaava) are set.
// It starts its own supervisor there and stops it at the end. Claude runs with `--safe-mode` (no
// customizations) in KAAVA_E2E_CWD, logged in as it already is; nothing is sent to the model: the
// only submitted input is `/help`.
import { spawn, type ChildProcess } from 'node:child_process';
import { existsSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import { decideKey, type KeyDecision } from './keyhandler';
import type { KeyLike } from './keys';
import { FEATURE_KITTY, decodeOutput, msg, parseServerMsg, type ClientMsg, type ServerMsg } from './protocol';
import { guardReplies } from './replyguard';
import { SessionView } from './session';
import { openTerminal } from './testing/dom-terminal';

const SUPERVISOR = process.env.KAAVA_E2E_SUPERVISOR;
const STATE = process.env.KAAVA_E2E_STATE;
const CWD = process.env.KAAVA_E2E_CWD ?? process.cwd();
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

let sup: ChildProcess | null = null;
afterAll(async () => {
  if (!sup || sup.exitCode !== null) return;
  await new Promise<void>((done) => {
    const t = setTimeout(() => {
      sup?.kill();
      done();
    }, 15_000);
    sup!.once('exit', () => {
      clearTimeout(t);
      done();
    });
    spawn(SUPERVISOR!, ['stop'], { env: { ...process.env, KAAVA_STATE_DIR: STATE }, stdio: 'ignore' });
  });
});

describe.skipIf(!SUPERVISOR || !STATE)('end to end: Claude Code keys under the bundled OpenConsole', () => {
  it('Shift+Enter is a newline, Enter submits, Esc and Ctrl+C act as in Windows Terminal', async () => {
    const log: string[] = [];
    const note = (s: string) => log.push(`${new Date().toISOString().slice(11, 23)} ${s}`);
    const endpoint = path.join(STATE!, 'supervisor.json');
    rmSync(endpoint, { force: true });
    sup = spawn(SUPERVISOR!, ['run'], { env: { ...process.env, KAAVA_STATE_DIR: STATE }, stdio: 'ignore' });
    let ep: { port: number; token: string } | null = null;
    for (let i = 0; i < 200 && !ep; i++) {
      await sleep(100);
      if (existsSync(endpoint)) ep = JSON.parse(readFileSync(endpoint, 'utf8'));
    }
    expect(ep, 'the supervisor wrote no endpoint').not.toBeNull();

    const { term } = openTerminal({ cols: 120, rows: 30 });
    const ws = new WebSocket(`ws://127.0.0.1:${ep!.port}`);
    ws.binaryType = 'arraybuffer';
    const send = (m: ClientMsg) => ws.send(JSON.stringify(m));
    let features: readonly string[] = [];
    let sid: number | null = null;
    const sent: string[] = [];
    let view: SessionView | null = null;
    const onServer = (m: ServerMsg) => {
      if (m.type === 'welcome') {
        features = m.features ?? [];
        send(msg.spawn('shell', CWD, term.cols, term.rows));
      }
      if (m.type === 'spawned') {
        sid = m.session.session_id;
        view = new SessionView(m.session, { reset: () => term.write('\x1bc\x1b[?25h'), write: (d, done) => term.write(d, done), resize: (c, r) => term.resize(c, r) }, (d) => {
          sent.push(d);
          send(msg.input(sid!, d));
        });
        const v = view;
        term.parser.registerCsiHandler({ prefix: '?', final: 'u' }, (params) => v.onKittyQuery(params, features.includes(FEATURE_KITTY)));
        guardReplies(term.parser, () => v.isReplaying);
        term.onData((d) => v.onData(d));
        term.parser.registerCsiHandler({ prefix: '?', final: 'h' }, (p) => (v.onPrivateMode(p, true), false));
        term.parser.registerCsiHandler({ prefix: '?', final: 'l' }, (p) => (v.onPrivateMode(p, false), false));
        send(msg.attach(sid));
      }
      if (m.type === 'attached') view?.onAttached(m.session, m.kitty_flags ?? 0);
      if (m.type === 'kitty') {
        note(`kitty flags -> ${m.flags}`);
        view?.onKitty(m.flags);
      }
      if (m.type === 'error') note(`error ${m.message}`);
    };
    ws.addEventListener('message', (ev) => {
      if (typeof ev.data === 'string') {
        const m = parseServerMsg(ev.data);
        if (m) onServer(m);
        return;
      }
      const f = decodeOutput(ev.data as ArrayBuffer);
      if (f && f.sessionId === sid) view?.onOutput(f.data);
    });
    // The page's origin is the webview's (http://tauri.localhost): the supervisor refuses others.
    await new Promise((ok, fail) => {
      ws.addEventListener('open', ok);
      ws.addEventListener('error', () => fail(new Error('the WebSocket did not open')));
    });
    send(msg.hello(ep!.token));

    const screen = () => {
      const b = term.buffer.active;
      const rows: string[] = [];
      for (let y = 0; y < term.rows; y++) rows.push(b.getLine(b.viewportY + y)?.translateToString(true) ?? '');
      return rows.join('\n');
    };
    const until = async (what: string, ok: () => boolean, ms = 30_000) => {
      const t0 = Date.now();
      while (!ok()) {
        if (Date.now() - t0 > ms) {
          writeFileSync(path.join(STATE!, 'e2e-fail-screen.txt'), `${log.join('\n')}\n----\n${screen()}`);
          throw new Error(`timed out waiting for ${what}; screen:\n${screen()}`);
        }
        await sleep(50);
      }
      note(`${what} after ${Date.now() - t0} ms`);
      return Date.now() - t0;
    };

    // A key press as the browser delivers it: keydown, then keyup.
    const key = (k: string, code: string, keyCode: number, mods: Partial<KeyLike> = {}): KeyLike => ({
      type: 'keydown', key: k, code, keyCode, ctrlKey: false, shiftKey: false, altKey: false, metaKey: false, ...mods,
    });
    const press = (ev: KeyLike): KeyDecision => {
      const decide = (e: KeyLike) =>
        decideKey(e, term.hasSelection(), view!.win32, features.includes(FEATURE_KITTY) ? { flags: view!.kittyFlags, cursorKeys: term.modes.applicationCursorKeysMode } : null);
      const down = decide(ev);
      if (down.do === 'send') term.input(down.data);
      else if (down.do === 'xterm' && ev.key.length === 1) term.input(ev.key); // xterm.js types it
      const up = decide({ ...ev, type: 'keyup' });
      if (up.do === 'send') term.input(up.data);
      return down;
    };
    const type = async (text: string) => {
      for (const c of text) {
        const code = /[a-z]/i.test(c) ? `Key${c.toUpperCase()}` : c === ' ' ? 'Space' : c === '-' ? 'Minus' : c === '/' ? 'Slash' : 'Unknown';
        const vk = /[a-z]/i.test(c) ? c.toUpperCase().charCodeAt(0) : c === ' ' ? 0x20 : c === '-' ? 0xbd : c === '/' ? 0xbf : 0;
        press(key(c, code, vk));
        await sleep(15);
      }
    };
    const ENTER = key('Enter', 'Enter', 0x0d);

    await until('the shell session', () => view !== null && view.isAttached);
    expect(features).toContain(FEATURE_KITTY);
    await until('the PowerShell prompt', () => /PS [A-Z]:\\/.test(screen()));
    expect(view!.kittyFlags).toBe(0);

    // Start Claude: with the flags at 0, Enter is a win32-input-mode key record, as in WT.
    await type('claude --safe-mode');
    expect(press(ENTER)).toEqual({ do: 'send', data: '\x1b[13;28;13;1;0;1_\x1b[13;28;13;0;0;1_' });
    const kittyOn = await until('Claude enables the kitty protocol (flags 5)', () => view!.kittyFlags === 5);
    // It took kitty to be supported: our CSI ? u reply came before the DA1 reply.
    const kittyReply = sent.indexOf('\x1b[?0u');
    expect(kittyReply, `replies sent: ${JSON.stringify(sent)}`).toBeGreaterThanOrEqual(0);
    expect(sent.indexOf('\x1b[?1;2c', kittyReply)).toBeGreaterThan(kittyReply);
    await until("Claude's prompt", () => /^[>❯]\s/m.test(screen()));
    await sleep(1500); // let it settle (it redraws a few times at startup)

    // Shift+Enter: CSI 13;2u, and a second line in the prompt; nothing is submitted.
    await type('xx');
    expect(press(key('Enter', 'Enter', 0x0d, { shiftKey: true }))).toEqual({ do: 'send', data: '\x1b[13;2u' });
    await type('yy');
    await until('a two-line prompt (xx, then yy below it)', () => {
      const rows = screen().split('\n');
      const at = rows.findIndex((r) => /^[>❯]\sxx\s*$/.test(r));
      return at >= 0 && /^\s*yy\s*$/.test(rows[at + 1] ?? '');
    }, 10_000);
    const twoLines = screen();

    // Ctrl+C with input: CSI 99;5u (no CTRL_C_EVENT), and Claude clears the prompt.
    expect(press(key('c', 'KeyC', 0x43, { ctrlKey: true }))).toEqual({ do: 'send', data: '\x1b[99;5u' });
    await until('the prompt cleared by Ctrl+C', () => !/^[>❯]\sxx/m.test(screen()) && !/^\s*yy\s*$/m.test(screen()), 10_000);

    // Enter submits: /help (no model call) opens Claude's help; Esc (CSI 27u) closes it.
    await sleep(500);
    await type('/help');
    await sleep(500);
    expect(press(ENTER)).toEqual({ do: 'send', data: '\r' });
    await until('the help shown (Enter submitted /help)', () => /shortcuts|commands/i.test(screen()) && !/^[>❯]\s\/help/m.test(screen()), 15_000);
    const help = screen();
    expect(press(key('Escape', 'Escape', 0x1b))).toEqual({ do: 'send', data: '\x1b[27u' });
    await until('the help closed by Esc', () => !/shortcuts/i.test(screen()) || screen() !== help, 10_000);
    const afterEsc = screen();

    // Ctrl+C twice on an empty prompt exits Claude, which pops its flags: back to win32 keys.
    await sleep(500);
    press(key('c', 'KeyC', 0x43, { ctrlKey: true }));
    await sleep(400);
    press(key('c', 'KeyC', 0x43, { ctrlKey: true }));
    await until('Claude gone and the flags back to 0', () => view!.kittyFlags === 0, 15_000);
    await until('the PowerShell prompt again', () => /PS [A-Z]:\\[^\n]*>\s*$/m.test(screen()), 15_000);

    writeFileSync(
      path.join(STATE!, 'e2e-claude.txt'),
      [log.join('\n'), `kitty flags 5 ${kittyOn} ms after Enter`, '---- two lines', twoLines, '---- help', help, '---- after Esc', afterEsc, '---- end', screen()].join('\n'),
    );
    send(msg.kill(sid!));
    ws.close();
  }, 180_000);
});
