// First run (docs/design/phone-remote/DESIGN.md, section 8). An iPhone's Home Screen app keeps its own
// storage, apart from Safari, and only it can have alerts: so install first, then pair there, then
// alerts, then the PIN. Someone may still pair in Safari, told what that costs.
import type { Link } from '../channel/run';
import { normalizeCode } from '../channel/pairing';
import type { Client } from './client';
import { alertsOn, alertsPossible } from './alerts';
import { fill, h } from './dom';
import type { Env } from './app';

export function pairViews(view: HTMLElement, link: Link, c: Client, env: Env, paired: () => void): { draw(fresh: boolean): boolean } {
  let here = false;
  let typed = '';
  let scanning = false;
  /** This run paired: the alerts, then the PIN, are offered once. */
  let was = false;
  let step: 'none' | 'alerts' = 'none';
  let words: string | null = null;
  const full = (key: string, ...kids: Array<HTMLElement | null>): boolean => {
    if (view.dataset.k !== key) fill(view, key, () => [h('main.full', null, ...kids)]);
    return true;
  };
  const btn = (w: string, f: () => void, cls = '', disabled = false): HTMLButtonElement => h(`button.btn${cls}`, { type: 'button', disabled, onclick: f }, w) as HTMLButtonElement;
  const again = (): void => c.onChange();

  function code(): boolean {
    const s = link.state.peek();
    const why = s.kind === 'unpaired' ? s.words : null;
    const key = `code${why}${scanning}`;
    if (view.dataset.k === key) return true;
    const go = btn('Pair', () => pair(), '.gold', !normalizeCode(typed));
    const pair = (): void => {
      const n = normalizeCode(typed);
      if (n) void link.pairWith('code', new TextEncoder().encode(n));
    };
    const input = h('input', { id: 'pcode', placeholder: 'ABCDE-FGHJK', autocapitalize: 'characters', autocorrect: 'off', autocomplete: 'off', spellcheck: 'false', maxlength: 13, oninput: (e: Event) => ((typed = (e.target as HTMLInputElement).value), (go.disabled = !normalizeCode(typed))) }) as HTMLInputElement;
    input.value = typed;
    const slot = h('div');
    if (scanning) void scan(slot);
    return full(
      key,
      h('h1', null, 'Pair with your PC'),
      h('p', null, "On the PC, open Kaava's Settings, then Kaava Remote, then Pair a phone. Type the code it shows, or scan it."),
      why ? h('p.bad', { role: 'alert' }, why) : null,
      h('form', { onsubmit: (e: Event) => (e.preventDefault(), pair()) }, h('label.sr', { for: 'pcode' }, 'Code from the PC'), input, h('div.stack', null, go, env.camera && !scanning ? btn('Scan the code', () => ((scanning = true), again())) : null)),
      slot,
      h('div.sp'),
      env.ios ? h('p', null, 'Scan with this button, not with the Camera app. The Camera app would open Safari.') : null,
    );
  }
  async function scan(slot: HTMLElement): Promise<void> {
    const [{ render, h: vnode }, { QrScan }] = await Promise.all([import('preact'), import('../ui/QrScan')]);
    const stop = (): void => {
      render(null, slot);
      scanning = false;
      again();
    };
    render(vnode(QrScan, { onClose: stop, onResult: (t: string) => (stop(), void link.pairWithUrl(t)) }), slot);
  }

  return {
    draw: () => {
      const s = link.state.peek();
      if (s.kind === 'loading') return full('loading', h('p', { role: 'status' }, 'Opening…'));
      if (s.kind === 'pairing') {
        was = true;
        return s.sas
          ? full(`sas${s.sas}`, h('h1', null, 'Same six digits on the PC?'), h('p', null, "If they match, press Pair on the PC. If they don't, press Cancel there."), h('div.sas', { role: 'text', 'aria-label': s.sas.split('').join(' ') }, `${s.sas.slice(0, 3)} ${s.sas.slice(3)}`))
          : full('checking', h('h1', null, 'Pairing'), h('p', { role: 'status' }, 'Checking the code with the PC…'));
      }
      if (s.kind === 'unpaired') {
        was = false;
        step = 'none';
        if (env.ios && !env.installed && !here)
          return full(
            'install',
            h('h1', null, 'Put Kaava on your Home Screen first'),
            h('p', null, 'Alerts work only from there. It also keeps its own storage, apart from Safari, so if you pair here you would have to pair again.'),
            h('ol', null, h('li', null, 'Tap ', h('b', null, 'Share'), ' in Safari. It may be behind the ', h('b', null, '⋯'), ' button.'), h('li', null, 'Tap ', h('b', null, 'Add to Home Screen'), '.'), h('li', null, 'Leave ', h('b', null, 'Open as Web App'), ' on and tap ', h('b', null, 'Add'), '.'), h('li', null, 'Open ', h('b', null, 'Kaava'), ' from your Home Screen.')),
            h('div.sp'),
            btn('Use it here, without alerts', () => ((here = true), again())),
          );
        return code();
      }
      // Paired. Just now: alerts, then the PIN, once each.
      if (was) {
        was = false;
        step = 'alerts';
      }
      if (step !== 'alerts') return false;
      if (c.conn !== 'live' || (alertsPossible(env) && !c.push)) return c.conn === 'off' || c.conn === 'old' ? ((step = 'none'), false) : full(`wait${c.conn}`, h('h1', null, 'Paired'), h('p', { role: 'status' }, c.conn === 'lost' || c.conn === 'asleep' ? "The PC isn't answering yet. Check that Tailscale says Connected on this iPhone. Kaava keeps trying." : 'Connecting to the PC…'), h('div.sp'), btn('Try again', () => location.reload()));
      const next = (): void => {
        step = 'none';
        paired();
      };
      if (!alertsPossible(env)) {
        next();
        return true;
      }
      return full(
        `alerts${words}`,
        h('h1', null, 'Get told when a tab needs you'),
        h('p', null, 'Your phone asks once. An alert names the project and what is wanted, never a command:'),
        h('div.ntf', null, h('span.ic', null, 'K'), h('span', null, h('b', null, 'Kaava'), h('span', null, 'shop · a tab needs you'))),
        words ? h('p.bad', { role: 'alert' }, words) : null,
        h('div.sp'),
        h('div.stack', null, btn('Turn on alerts', () => void alertsOn(c).then((w) => (w === null ? next() : ((words = w), again()))), '.gold'), btn('Not now', next)),
      );
    },
  };
}
