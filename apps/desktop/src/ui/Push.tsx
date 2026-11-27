// Customize → Phone and push (the phone companion plan, Part 1; the review cards plan, §B2 and
// §B4): ntfy and a webhook, one lazy chunk loaded the first time it opens. The channels themselves
// live in the supervisor; this only shows them and sends the user's changes.
// - **Off by default, one at a time:** each channel has its own switch; nothing is sent while it is
//   off, and Send test needs it on.
// - **What leaves the PC is shown:** the preview is the supervisor's own bytes for a Done at the
//   chosen level (Minimal by default), the exact body a message sends.
// - **Keys are write-only:** ntfy's access token, the webhook's URL and its secret header value
//   are typed once into a password field, sent once (`push_key`), the field cleared at once; from
//   then on they show as "set". A webhook shows its host only.
import type { JSX } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { signal } from '@preact/signals';
import css from './push.css?inline';
import { adoptCss } from './adopt-css';
import { Popover, type CloseReason } from './Popover';
import type { Actions, Rect, Store } from '../state/store';
import { pushLink } from '../push';

export type Kind = 'ntfy' | 'webhook';
export type Level = 'minimal' | 'summary' | 'detailed';
export interface Channel {
  kind: Kind;
  on: boolean;
  level: Level;
  url?: string;
  topic?: string;
  header?: string;
  key_set?: boolean;
  url_set?: boolean;
  paused?: boolean;
  last?: { state: 'sent' | 'failed'; at: number; detail?: string };
  /** Quiet hours, local minutes from midnight [from, to). */
  quiet?: [number, number];
  preview: string;
}

/** What the supervisor last said. */
export const known = { channels: signal<Channel[]>([]), refused: signal<string | null>(null) };

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);
const opt = (v: unknown, t: string): boolean => v === undefined || typeof v === t;
const isChannel = (c: unknown): c is Channel =>
  isObj(c) && (c.kind === 'ntfy' || c.kind === 'webhook') && typeof c.on === 'boolean' && ['minimal', 'summary', 'detailed'].includes(c.level as string) && typeof c.preview === 'string' && opt(c.url, 'string') && opt(c.topic, 'string') && opt(c.header, 'string') && (c.last === undefined || (isObj(c.last) && typeof c.last.at === 'number')) && (c.quiet === undefined || (Array.isArray(c.quiet) && c.quiet.length === 2 && c.quiet.every(Number.isInteger)));

/** A push message, checked whole and taken in (false: not one, or not well formed). */
export function take(raw: string): boolean {
  let m: unknown;
  try {
    m = JSON.parse(raw);
  } catch {
    return false;
  }
  if (!isObj(m)) return false;
  if (m.type === 'push_channels' && Array.isArray(m.channels) && m.channels.every(isChannel)) {
    known.channels.value = m.channels;
    return true;
  }
  if (m.type === 'push_refused' && typeof m.message === 'string') {
    known.refused.value = m.message;
    return true;
  }
  return false;
}
pushLink.take = take;

const send = (m: Obj & { type: string }): void => pushLink.send?.(m);

const LEVELS: Array<{ level: Level; label: string; hint: string }> = [
  { level: 'minimal', label: 'Minimal', hint: 'project, tab and state' },
  { level: 'summary', label: 'Summary', hint: 'adds counts: files, tests' },
  { level: 'detailed', label: 'Detailed', hint: 'adds file names: they can say what you are working on' },
];

/** Minutes from midnight ↔ an `<input type="time">`'s `HH:MM`. */
export const hhmm = (m: number): string => `${String(Math.floor(m / 60)).padStart(2, '0')}:${String(m % 60).padStart(2, '0')}`;
export const minutes = (t: string): number => Number(t.slice(0, 2)) * 60 + Number(t.slice(3, 5));

const time = (at: number): string => new Date(at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });

/** Its last status in words. */
export function status(c: Channel): string {
  if (!c.on) return 'Off';
  if (c.last?.state === 'failed') return `Failed at ${time(c.last.at)}: ${c.last.detail ?? 'not sent'}. Paused until you save, switch it on again or a test goes through.`;
  if (c.last) return `Sent at ${time(c.last.at)}`;
  return 'On · nothing sent yet';
}

function KeyField({ kind, slot, set, label, placeholder }: { kind: Kind; slot: 'token' | 'url'; set: boolean; label: string; placeholder: string }): JSX.Element {
  const [v, setV] = useState('');
  const go = (): void => {
    if (!v) return;
    send({ type: 'push_key', kind, slot, value: v });
    setV('');
  };
  return (
    <div class="ph-row">
      <span class="lbl">{label}</span>
      <input type="password" autocomplete="off" placeholder={set ? 'set · type to replace' : placeholder} value={v} onInput={(e) => setV(e.currentTarget.value)} onKeyDown={(e) => e.key === 'Enter' && go()} data-key={`${kind}-${slot}`} />
      <button type="button" class="btn btn-quiet" onClick={go} disabled={!v}>
        Set
      </button>
      {set && (
        <button type="button" class="btn btn-quiet" onClick={() => send({ type: 'push_key', kind, slot })} data-remove={`${kind}-${slot}`}>
          Remove
        </button>
      )}
    </div>
  );
}

function ChannelBlock({ c }: { c: Channel }): JSX.Element {
  const [server, setServer] = useState(c.url ?? '');
  const [header, setHeader] = useState(c.header ?? 'Authorization');
  const [from, setFrom] = useState(c.quiet ? hhmm(c.quiet[0]) : '');
  const [to, setTo] = useState(c.quiet ? hhmm(c.quiet[1]) : '');
  // What the supervisor says wins over what was typed and not saved.
  useEffect(() => {
    setFrom(c.quiet ? hhmm(c.quiet[0]) : '');
    setTo(c.quiet ? hhmm(c.quiet[1]) : '');
  }, [c.quiet?.[0], c.quiet?.[1]]);
  const save = (over: Obj): void => send({ type: 'push_save', channel: { kind: c.kind, on: c.on, level: c.level, ...over } });
  const ntfy = c.kind === 'ntfy';
  return (
    <div class="ph-channel" data-channel={c.kind}>
      <div class="menu-sep" />
      <button type="button" role="menuitemcheckbox" class="menu-row" aria-checked={c.on} data-switch={c.kind} onClick={() => save({ on: !c.on })}>
        <span class="lbl">{ntfy ? 'ntfy' : 'Webhook'}</span>
        <span class="hint">{c.on ? 'On' : 'Off'}</span>
        <span class="mark">{c.on ? '✓' : ''}</span>
      </button>
      {ntfy ? (
        <>
          <div class="ph-row">
            <span class="lbl">Server</span>
            <input value={server} onInput={(e) => setServer(e.currentTarget.value)} data-server />
            <button type="button" class="btn btn-quiet" onClick={() => save({ url: server })}>
              Save
            </button>
          </div>
          {c.topic ? (
            <div class="ph-note">
              {/^https:\/\/ntfy\.sh\/?$/.test(c.url ?? '') && 'Messages go through ntfy.sh, whose servers can read them; a server of your own keeps them yours. '}
              Topic <span class="ph-topic" data-topic>{c.topic}</span>: subscribe to it in the ntfy app. Anyone who knows it can read it.{' '}
              <button type="button" class="btn btn-quiet" onClick={() => save({ new_topic: true })}>
                New topic
              </button>
            </div>
          ) : (
            <div class="ph-note">A random topic is made when you first save or switch it on.</div>
          )}
          <KeyField kind="ntfy" slot="token" set={!!c.key_set} label="Access token" placeholder="optional" />
        </>
      ) : (
        <>
          <KeyField kind="webhook" slot="url" set={!!c.url_set} label={c.url_set ? `URL · ${c.url}` : 'URL'} placeholder="https://…" />
          <div class="ph-row">
            <span class="lbl">Secret header</span>
            <input value={header} onInput={(e) => setHeader(e.currentTarget.value)} data-header />
            <button type="button" class="btn btn-quiet" onClick={() => save({ header })}>
              Save
            </button>
          </div>
          <KeyField kind="webhook" slot="token" set={!!c.key_set} label="Its value" placeholder="optional" />
        </>
      )}
      <div role="group" aria-label={`${c.kind} content`}>
        {LEVELS.map((l) => (
          <button type="button" role="menuitemradio" class="menu-row" key={l.level} aria-checked={c.level === l.level} data-level={`${c.kind}-${l.level}`} onClick={() => save({ level: l.level })}>
            <span class="lbl">{l.label}</span>
            <span class="hint">{l.hint}</span>
          </button>
        ))}
      </div>
      <div class="ph-row">
        <span class="lbl">Quiet hours</span>
        <input type="time" value={from} onInput={(e) => setFrom(e.currentTarget.value)} data-quiet-from={c.kind} />
        <span class="hint">to</span>
        <input type="time" value={to} onInput={(e) => setTo(e.currentTarget.value)} data-quiet-to={c.kind} />
        <button type="button" class="btn btn-quiet" onClick={() => save({ quiet: from && to ? [minutes(from), minutes(to)] : [0, 0] })} data-quiet-save={c.kind}>
          Save
        </button>
      </div>
      <div class="ph-row">
        <button type="button" class="btn" disabled={!c.on} onClick={() => send({ type: 'push_test', kind: c.kind })} data-test={c.kind}>
          Send test
        </button>
        <span class={c.last?.state === 'failed' ? 'ph-failed' : 'hint'} data-status={c.kind}>
          {status(c)}
        </span>
      </div>
      <div class="ph-note">What a Done sends at this level:</div>
      <pre data-preview={c.kind}>{c.preview}</pre>
    </div>
  );
}

export function Push({ anchor, onClose }: { store: Store; actions: Actions; anchor: Rect; onClose: (r: CloseReason) => void }): JSX.Element {
  adoptCss('push', css);
  useEffect(() => send({ type: 'push_channels' }), []);
  return (
    <Popover anchor={anchor} align="end" role="dialog" label="Phone and push" class="menu push" trigger="customize" onClose={onClose}>
      <div class="menu-title">Phone and push</div>
      <div class="ph-note">Off unless you turn a channel on. Minimal sends the project, the tab and its state only: never a prompt, a reply, screen text or a path. Kaava sends nothing else, anywhere.</div>
      {known.refused.value && (
        <div class="ph-note ph-failed" role="alert">
          {known.refused.value}
        </div>
      )}
      {known.channels.value.map((c) => (
        <ChannelBlock c={c} key={c.kind} />
      ))}
    </Popover>
  );
}
