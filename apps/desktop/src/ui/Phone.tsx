// Customize → Phone (the phone companion plan; a lazy chunk, loaded the first time it opens):
// - **Phone**, the companion's switch (off by default): `kaava-bridge` runs only while it is on;
// - **Tailscale** (Task 7): the read-only Serve check, in words ("Tailscale not installed", "Serve not
//   set up: run …" with Copy, "Ready at https://<pc>.<tailnet>.ts.net"), asked for when the panel
//   opens, when Phone turns on and on Check again, never on a timer. Kaava never runs a command that
//   changes Tailscale: it shows the one to run. Once Serve is ready, the QR's address is filled in
//   (a typed one stays as the fallback);
// - **Pair a phone** (Task 6, §2.2, CP5): the QR (its own chunk) and the typed code, with the time
//   left; then the six digits the phone shows too, the name, and **Pair** or **Cancel**. Nothing is
//   paired before Pair. The secret and the code are shown only here, only while the offer lives;
//   closing the sheet cancels it;
// - **the paired phones**, each with when it last connected and **Revoke** (two taps; it is
//   disconnected at once), and **Unpair all** (new PC keys: every earlier QR is void); each says
//   whether its alerts are on (Web Push, Task 10: the phone turns them on in its installed app) and
//   their last send, with **Send test** while they are on;
// - "Allow starting sessions from my phone" (start from phone), off by default.
// The phone's bridge can't change any of this: the supervisor refuses these messages from its role.
import type { JSX } from 'preact';
import { signal } from '@preact/signals';
import { useEffect, useState } from 'preact/hooks';
import css from './phone.css?inline';
import { adoptCss } from './adopt-css';
import { Popover, type CloseReason } from './Popover';
import type { Actions, Rect, Store } from '../state/store';
import { PHONE_SETTING, PHONE_START_SETTING, phoneStartLink } from '../phoneStart';
import { countdown, endWords, formatCode, formatSas, originOk, pairUrl, phonePair, pushWords, readyUrl, take, type Device } from './phonePair';

adoptCss('phone', css);
/** The Tailscale row's chunk, once loaded (its messages are read only then: it is loaded before the first check is asked for). */
let serveChunk: typeof import('./PhoneServe') | null = null;
const serveLoaded = signal(false);
phoneStartLink.take = (raw) => take(raw) || (serveChunk?.takeServe(raw) ?? false);

/** Loads the Tailscale row's chunk, then asks for the check. */
function loadServe(then: () => void): void {
  if (serveChunk) return then();
  void import('./PhoneServe').then((m) => {
    serveChunk = m;
    serveLoaded.value = true;
    then();
  });
}

/** The address the phone opens (Tailscale Serve's), remembered in this window only. */
const ORIGIN_KEY = 'kaava.phone.origin';
const loadOrigin = (): string => {
  try {
    return localStorage.getItem(ORIGIN_KEY) ?? '';
  } catch {
    return '';
  }
};
const saveOrigin = (o: string): void => {
  try {
    localStorage.setItem(ORIGIN_KEY, o);
  } catch {
    // Not kept: typed again next time.
  }
};

const send = (m: Record<string, unknown> & { type: string }): void => phoneStartLink.raw?.(m);

/** Turns the start setting on or off (sent to the supervisor, which tells a connected phone at once). */
export function setAllowed(on: boolean): void {
  phoneStartLink.allowed.value = on;
  phoneStartLink.send?.(PHONE_START_SETTING, on ? 'on' : 'off');
}

/** Asks for the Tailscale check now (read-only; the bridge runs it). */
export function checkServe(): void {
  if (!phoneStartLink.serveOn) return;
  phonePair.serve.value = 'checking';
  loadServe(() => send({ type: 'phone_serve' }));
}

/** Turns Phone on or off: the bridge starts or stops. On, Tailscale is checked once it is up. */
export function setPhone(on: boolean): void {
  phoneStartLink.phoneOn.value = on;
  phoneStartLink.send?.(PHONE_SETTING, on ? 'on' : 'off');
  if (on) checkServe();
  else phonePair.serve.value = null;
}

export function Phone({ actions, anchor, onClose }: { store: Store; actions: Actions; anchor: Rect; onClose: (r: CloseReason) => void }): JSX.Element {
  const on = phoneStartLink.allowed.value;
  const phoneOn = phoneStartLink.phoneOn.value;
  const pair = phoneStartLink.pairOn;
  useEffect(() => {
    if (pair) send({ type: 'phone_devices' });
    if (pair && phoneOn) checkServe();
    return () => {
      // The sheet's offer goes with it.
      const s = phonePair.step.peek();
      if (s && 'offerId' in s) send({ type: 'pair_cancel', offer_id: s.offerId });
      phonePair.step.value = null;
    };
  }, []);
  return (
    <Popover anchor={anchor} align="end" role="dialog" label="Phone" class="menu phone" trigger="customize" onClose={onClose}>
      <div class="menu-title">Phone</div>
      {pair ? (
        <>
          <button type="button" role="menuitemcheckbox" class="menu-row" aria-checked={phoneOn} data-phone-on="" onClick={() => setPhone(!phoneOn)}>
            <span class="lbl">Phone companion</span>
            <span class="hint">{phoneOn ? 'On' : 'Off'}</span>
            <span class="mark">{phoneOn ? '✓' : ''}</span>
          </button>
          {phoneOn ? (
            <>
              {phoneStartLink.serveOn && serveLoaded.value && serveChunk ? <serveChunk.ServeRow actions={actions} onCheck={checkServe} /> : null}
              <Pairing />
            </>
          ) : (
            <div class="menu-note">Off: nothing runs and nothing listens. Turn it on to pair a phone.</div>
          )}
          <Devices />
        </>
      ) : null}
      {phoneStartLink.on ? (
        <>
          <button type="button" role="menuitemcheckbox" class="menu-row" aria-checked={on} data-phone-start="" onClick={() => setAllowed(!on)}>
            <span class="lbl">Allow starting sessions from my phone</span>
            <span class="hint">{on ? 'On' : 'Off'}</span>
            <span class="mark">{on ? '✓' : ''}</span>
          </button>
          <div class="menu-note" data-phone-start-note="">
            Off unless you turn it on. Then a paired phone can do two things, each confirmed on the phone: start <code>claude</code> in one of your
            projects (or <code>claude --worktree</code> with a name Kaava picks), and resume an ended Claude session with <code>claude --resume</code>.
            The phone sends no folder, command or argument. At most 3 starts per phone every 10 minutes; each is recorded, and its tab says
            “Started from phone”. The PC must be awake; this window needn’t be open.
          </div>
        </>
      ) : null}
    </Popover>
  );
}

/** The pairing sheet's one step at a time. */
function Pairing(): JSX.Element {
  const step = phonePair.step.value;
  const [now, setNow] = useState(Date.now());
  const ticking = step?.step === 'offer' || step?.step === 'pending';
  useEffect(() => {
    if (!ticking) return;
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, [ticking]);
  if (!step || step.step === 'ended') {
    return (
      <>
        {step?.step === 'ended' ? (
          <div class="menu-note ph-said" role="status" data-pair-ended={step.reason}>
            {endWords(step.reason)}
          </div>
        ) : null}
        <button
          type="button"
          class="menu-row"
          data-pair-start=""
          onClick={() => {
            phonePair.step.value = { step: 'asking' };
            send({ type: 'pair_start' });
          }}
        >
          <span class="lbl">Pair a phone…</span>
        </button>
      </>
    );
  }
  if (step.step === 'asking') return <div class="menu-note">Making a code…</div>;
  if (step.step === 'offer') return <Offer secret={step.secret} code={step.code} offerId={step.offerId} left={countdown(step.expiresAt, now)} />;
  return <Pending offerId={step.offerId} sas={step.sas} suggested={step.name} left={countdown(step.until, now)} />;
}

function Offer({ secret, code, offerId, left }: { secret: string; code: string; offerId: string; left: string }): JSX.Element {
  const ready = readyUrl(phonePair.serve.value);
  const [typed, setTyped] = useState(loadOrigin());
  const [manual, setManual] = useState(false);
  // The address Serve is ready at, filled in; a typed one only as the fallback.
  const origin = ready && !manual ? ready : typed;
  const [qr, setQr] = useState<{ size: number; d: string } | null>(null);
  const ok = originOk(origin);
  useEffect(() => {
    if (!ok) return setQr(null);
    let live = true;
    void import('./phoneQr').then((m) => live && setQr(m.qrPath(pairUrl(origin, secret))));
    return () => {
      live = false;
    };
  }, [ok, origin, secret]);
  return (
    <div class="ph-pair" data-pair-offer="">
      {ready && !manual ? (
        <div class="ph-row">
          <span>The phone opens</span>
          <code data-pair-origin="">{ready}</code>
          <button type="button" class="ph-cancel" data-pair-manual="" onClick={() => setManual(true)}>
            Another address…
          </button>
        </div>
      ) : (
        <label class="ph-row">
          <span>The address the phone opens</span>
          <input
            type="url"
            value={typed}
            placeholder="https://your-pc.your-tailnet.ts.net"
            spellcheck={false}
            onInput={(e) => {
              setTyped(e.currentTarget.value);
              if (originOk(e.currentTarget.value)) saveOrigin(e.currentTarget.value);
            }}
          />
        </label>
      )}
      {qr ? (
        <svg class="ph-qr" viewBox={`0 0 ${qr.size} ${qr.size}`} role="img" aria-label="The pairing QR: scan it with the phone's camera" shape-rendering="crispEdges">
          <rect width={qr.size} height={qr.size} fill="#fff" />
          <path d={qr.d} fill="#000" />
        </svg>
      ) : (
        <div class="menu-note">{ok || !origin ? 'Set up Tailscale Serve above (or type its address) for a QR, or type the code on the phone.' : 'An https address, with nothing after the host.'}</div>
      )}
      <div class="ph-code-row">
        <span class="ph-code-label">Or type on the phone</span>
        <span class="ph-code" data-pair-code="">
          {formatCode(code)}
        </span>
      </div>
      <div class="menu-note">
        Expires in <span data-pair-left="">{left}</span>. One phone, one use, 5 tries. Tailscale's certificates name this PC in public logs: keep sensitive words out of its name.
      </div>
      <button type="button" class="menu-row" onClick={() => send({ type: 'pair_cancel', offer_id: offerId })}>
        <span class="lbl">Cancel</span>
      </button>
    </div>
  );
}

function Pending({ offerId, sas, suggested, left }: { offerId: string; sas: string; suggested: string; left: string }): JSX.Element {
  const [name, setName] = useState(suggested);
  return (
    <div class="ph-pair" data-pair-pending="">
      <div class="ph-sas-q">
        Pair “{name.trim() || suggested}”? Code <strong class="ph-sas" data-pair-sas="">{formatSas(sas)}</strong> is on your phone too.
      </div>
      <label class="ph-row">
        <span>Name</span>
        <input value={name} maxLength={64} onInput={(e) => setName(e.currentTarget.value)} />
      </label>
      <div class="menu-note">If the phone shows other digits, press Cancel: something else answered. Waits {left}.</div>
      <div class="ph-buttons">
        <button type="button" class="ph-go" data-pair-confirm="" disabled={!name.trim()} onClick={() => send({ type: 'pair_confirm', offer_id: offerId, name: name.trim() })}>
          Pair
        </button>
        <button type="button" class="ph-cancel" onClick={() => send({ type: 'pair_cancel', offer_id: offerId })}>
          Cancel
        </button>
      </div>
    </div>
  );
}

const clock = (t: number): string => new Date(t).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });
const when = (t: number | undefined): string => (t === undefined ? 'never' : new Date(t).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' }));

function Devices(): JSX.Element | null {
  const list = phonePair.devices.value;
  const [asking, setAsking] = useState<string | null>(null);
  if (!list) return null;
  return (
    <div class="ph-devices" data-phone-devices="">
      <div class="menu-title">Paired phones</div>
      {list.length === 0 ? <div class="menu-note">None yet.</div> : null}
      {list.map((d: Device) => (
        <div class="ph-device" key={d.id} data-device={d.id}>
          <span class="lbl">{d.name}</span>
          <span class="hint">last connected {when(d.last_seen)}</span>
          {phoneStartLink.pushOn ? (
            <span class="hint" data-push={d.id}>
              {pushWords(d, clock)}
              {phonePair.testing.value?.device === d.id && phonePair.testing.value.words ? ` · ${phonePair.testing.value.words}` : ''}
            </span>
          ) : null}
          {phoneStartLink.pushOn && d.push ? (
            <button
              type="button"
              class="ph-cancel"
              data-push-test={d.id}
              disabled={phonePair.testing.value?.device === d.id && phonePair.testing.value.words === null}
              onClick={() => ((phonePair.testing.value = { device: d.id, words: null }), send({ type: 'phone_push_test', device_id: d.id }))}
            >
              Send test
            </button>
          ) : null}
          {asking === d.id ? (
            <>
              <button type="button" class="ph-go" data-revoke-confirm={d.id} onClick={() => (setAsking(null), send({ type: 'phone_revoke', device_id: d.id }))}>
                Revoke
              </button>
              <button type="button" class="ph-cancel" onClick={() => setAsking(null)}>
                Keep
              </button>
            </>
          ) : (
            <button type="button" class="ph-cancel" data-revoke={d.id} onClick={() => setAsking(d.id)}>
              Revoke…
            </button>
          )}
        </div>
      ))}
      {list.length > 0 ? (
        asking === '*' ? (
          <div class="ph-buttons">
            <span class="menu-note">Unpair every phone and make new PC keys?</span>
            <button type="button" class="ph-go" data-unpair-all-confirm="" onClick={() => (setAsking(null), send({ type: 'phone_unpair_all' }))}>
              Unpair all
            </button>
            <button type="button" class="ph-cancel" onClick={() => setAsking(null)}>
              Keep
            </button>
          </div>
        ) : (
          <button type="button" class="menu-row" data-unpair-all="" onClick={() => setAsking('*')}>
            <span class="lbl">Unpair all…</span>
          </button>
        )
      ) : null}
    </div>
  );
}
