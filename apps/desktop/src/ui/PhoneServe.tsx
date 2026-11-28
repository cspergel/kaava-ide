// Customize → Phone's Tailscale row (the phone companion plan, Task 7; its own chunk, loaded when
// the panel opens with Phone on): the read-only Serve check's answer (crates/kaava-ipc/src/
// phone_serve.rs; strict: a message not exactly of its shape is not taken), in words, with the one
// command to run and Copy. Kaava never runs a command that changes Tailscale. Asked for when the
// panel opens, when Phone turns on and on Check again (Phone.tsx's checkServe), never on a timer.
import type { JSX } from 'preact';
import type { Actions } from '../state/store';
import { phonePair } from './phonePair';

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);

export type ServeFailure = 'timeout' | 'exit' | 'unreadable';
export type ServeState =
  | { state: 'off' }
  | { state: 'not_installed' }
  | { state: 'not_running'; backend?: string }
  | { state: 'no_name'; name?: string }
  | { state: 'not_set_up'; host: string; command: string; serving?: string; https: boolean }
  | { state: 'ready'; url: string; foreground: boolean }
  | { state: 'failed'; reason: ServeFailure };
export interface Serve {
  serve: ServeState;
  port: number | null;
  movedFrom: number | null;
}

/** Where Tailscale is got (shown as a link, never fetched). */
export const TAILSCALE_DOWNLOAD = 'https://tailscale.com/download';

const isPort = (v: unknown): v is number => Number.isInteger(v) && (v as number) > 0 && (v as number) < 65536;
const optPort = (v: unknown): boolean => v === undefined || isPort(v);
const optText = (v: unknown): boolean => v === undefined || (typeof v === 'string' && v.length <= 256);
/** A PC's own `ts.net` name: lowercase labels, the PC and the tailnet before `.ts.net`. */
const isTailnetHost = (h: unknown): h is string => typeof h === 'string' && h.length <= 253 && /^([a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?\.){2,}ts\.net$/.test(h);

function parseServeState(s: unknown): ServeState | null {
  if (!isObj(s)) return null;
  switch (s.state) {
    case 'off':
    case 'not_installed':
      return { state: s.state };
    case 'not_running':
      return optText(s.backend) ? { state: 'not_running', ...(s.backend === undefined ? {} : { backend: s.backend as string }) } : null;
    case 'no_name':
      return optText(s.name) ? { state: 'no_name', ...(s.name === undefined ? {} : { name: s.name as string }) } : null;
    case 'not_set_up':
      return isTailnetHost(s.host) && typeof s.command === 'string' && /^tailscale serve --bg \d{1,5}$/.test(s.command) && optText(s.serving) && typeof s.https === 'boolean'
        ? { state: 'not_set_up', host: s.host, command: s.command, ...(s.serving === undefined ? {} : { serving: s.serving as string }), https: s.https }
        : null;
    case 'ready': {
      if (typeof s.url !== 'string' || typeof s.foreground !== 'boolean' || !s.url.startsWith('https://') || !isTailnetHost(s.url.slice('https://'.length))) return null;
      return { state: 'ready', url: s.url, foreground: s.foreground };
    }
    case 'failed':
      return s.reason === 'timeout' || s.reason === 'exit' || s.reason === 'unreadable' ? { state: 'failed', reason: s.reason } : null;
    default:
      return null;
  }
}

/** A `phone_serve` message, or null (strict: anything not of its shape is not taken). */
export function parseServeMsg(raw: string): Serve | null {
  let m: unknown;
  try {
    m = JSON.parse(raw);
  } catch {
    return null;
  }
  if (!isObj(m) || m.type !== 'phone_serve' || !optPort(m.port) || !optPort(m.moved_from)) return null;
  const serve = parseServeState(m.serve);
  return serve ? { serve, port: (m.port as number | undefined) ?? null, movedFrom: (m.moved_from as number | undefined) ?? null } : null;
}

/** What the check found, in words: the line, and the command to run (with Copy) when there is one. */
export function serveWords(s: Serve): { text: string; command?: string } {
  const moved = s.movedFrom !== null && s.port !== null ? ` Port ${s.movedFrom} was taken, so Kaava now uses ${s.port}: point Serve at it again.` : '';
  const v = s.serve;
  switch (v.state) {
    case 'off':
      return { text: 'Turn the phone companion on to check Tailscale.' };
    case 'not_installed':
      return { text: 'Tailscale not installed. Install it on this PC and on your phone, sign in to the same tailnet on both, then Check again.' };
    case 'not_running':
      return { text: `Tailscale isn’t connected on this PC${v.backend ? ` (${v.backend})` : ''}: open Tailscale and sign in, then Check again.` };
    case 'no_name':
      return { text: 'This PC has no Tailscale name: turn on MagicDNS for your tailnet in Tailscale’s admin console, then Check again.' };
    case 'not_set_up': {
      const now = v.serving ? ` Serve sends https://${v.host} to ${v.serving} now; this points it at Kaava instead.` : '';
      const certs = v.https ? '' : ' Tailscale may first ask you to turn on HTTPS certificates: follow the link it prints.';
      return { text: `Serve not set up: run this once in a terminal on this PC, then Check again.${moved}${now}${certs}`, command: v.command };
    }
    case 'ready':
      return { text: `Ready at ${v.url}${v.foreground ? ' (only while that tailscale serve command runs: add --bg to keep it)' : ''}.` };
    case 'failed':
      return { text: `Couldn’t read Tailscale’s status (${v.reason === 'timeout' ? 'it didn’t answer in time' : v.reason === 'exit' ? 'it said no' : 'it printed something unexpected'}). Check again.` };
  }
}


/** Takes a `phone_serve` message into the state; whether it was one. */
export function takeServe(raw: string): boolean {
  const serve = parseServeMsg(raw);
  if (serve) phonePair.serve.value = serve;
  return serve !== null;
}

/** Tailscale Serve, in words, with the one command to run and Copy (Kaava never runs it). */
export function ServeRow({ actions, onCheck }: { actions: Actions; onCheck: () => void }): JSX.Element {
  const s = phonePair.serve.value;
  const said = s === null || s === 'checking' ? null : serveWords(s);
  const command = said?.command;
  return (
    <div class="ph-serve" data-serve={s === null ? '' : s === 'checking' ? 'checking' : s.serve.state}>
      <div class="menu-title">Tailscale</div>
      <div class="menu-note ph-said" role="status">
        {said ? said.text : s === 'checking' ? 'Checking Tailscale…' : 'Not checked yet.'}
      </div>
      {command ? (
        <div class="ph-cmd">
          <code data-serve-command="">{command}</code>
          <button type="button" class="ph-go" data-serve-copy="" onClick={() => actions.copyText?.(command)}>
            Copy
          </button>
        </div>
      ) : null}
      <div class="ph-buttons">
        {s !== null && s !== 'checking' && s.serve.state === 'not_installed' ? (
          <button type="button" class="ph-cancel" data-serve-download="" onClick={() => actions.openUrl?.(TAILSCALE_DOWNLOAD)}>
            tailscale.com/download
          </button>
        ) : null}
        <button type="button" class="ph-cancel" data-serve-check="" disabled={s === 'checking'} onClick={onCheck}>
          Check again
        </button>
      </div>
    </div>
  );
}
