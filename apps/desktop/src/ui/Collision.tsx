// The collision banner (the radar plan, Task 8; DESIGN §7c), in its own lazy chunk `collision`:
// loaded the first time a collision is shown, never before. It's a strip above the terminal (the
// decided answer to question 7), in the pane's own track (`.pane.has-collision`, styles.css), at a
// fixed height whatever it says, so it changes no layout while it's up. The attention tint, a coral
// edge and no motion. It warns and offers, it never acts (CR6): every action is a click.
//
// The actions: Not now (dismisses every collision merged into the banner), Open the other
// session, Show both. Isolate this session (Task 7), and Interrupt and Hold (Task 6), shown only
// when `caps` says their feature and their action exist (state/collisions.ts `offered`):
// - Interrupt: one Working side is named on its button; two are "Interrupt one ▾", a menu. A side
//   that waits for the user is never offered: "S03 is waiting for you: answer it first".
// - Hold holds this session's messages; once held it reads Release. The tab's Held chip says so too.
// Its popovers (the menu, Interrupt's question, a refusal's note) are drawn in #overlays, so the
// strip's fixed height never clips them.
import { render, type ComponentChildren, type JSX } from 'preact';
import { useRef } from 'preact/hooks';
import { Popover, rectOf, type CloseReason } from './Popover';
import type { Rect } from '../state/store';
import type { Banner, CollisionActions } from '../state/collisions';
import { offered } from '../state/collisionViews';
import { bannerWords, type BannerWords, type Namer } from '../state/collisionWords';
import type { SessionId } from '../state/status';
import { adoptCss } from './adopt-css';
import css from './collision.css?inline';
// The Isolate popover (Task 7) lives in this chunk too.
export { isolateTake, openIsolate } from './IsolatePopover';

// A lazy chunk: its CSS as text, added once (./adopt-css.ts; a plain CSS import is dropped from the build).
adoptCss('collision', css);

export interface BannerProps {
  banner: Banner;
  words: BannerWords;
  /** A session's name in words ("S02 · Lint"). */
  name: (id: SessionId) => string;
  /** The pair's sessions that are Working (Interrupt is offered for those only, X8). */
  working: readonly SessionId[];
  /** The pair's sessions that wait for the user (never interrupted: "answer it first"). */
  waiting?: readonly SessionId[];
  /** Kaava holds this session's messages (Hold shows as Release). */
  held?: boolean;
  /** The optional actions shown (each needs its feature and its action). */
  caps: { isolate: boolean; interrupt: boolean; hold: boolean };
  actions: CollisionActions;
}

/** How often a banner rendered (tests: an update renders the banner, never the terminal's layout). */
export const bannerCounters = { render: 0 };

/** Hold's promise, word for word on the banner's button and the tab's chip (§2.5). */
export const HOLD_WORDS = "Kaava won't send it more messages; its current turn continues.";

export function CollisionBanner({ banner: b, words, name, working, waiting = [], held = false, caps, actions }: BannerProps): JSX.Element {
  bannerCounters.render++;
  const other = b.other;
  return (
    <div class={`coll lvl-${b.level}`} role="status" aria-label={`${words.title} ${words.lines[0]}`} title={words.tooltip} data-level={b.level}>
      <span class="coll-mark" aria-hidden="true">◎</span>
      <p class="coll-line">
        <b>{words.title}</b> {words.lines[0]}
      </p>
      <p class="coll-line">{words.lines[1]}</p>
      <p class="coll-line coll-limit">{words.lines[2]}</p>
      <div class="coll-acts">
        {caps.isolate && actions.isolate && (
          <button type="button" class="btn" onClick={() => actions.isolate!(b.me)}>
            Isolate this session
          </button>
        )}
        {caps.interrupt && actions.interrupt && working.length === 1 && (
          <button type="button" class="btn btn-quiet" title="Esc into it: stops its current turn" onClick={() => actions.interrupt!(working[0])}>
            {`Interrupt ${name(working[0])}`}
          </button>
        )}
        {caps.interrupt && actions.interrupt && working.length > 1 && (
          <button type="button" class="btn btn-quiet" data-opens="interrupt-one" aria-haspopup="menu" onClick={(e) => openInterruptMenu(rectOf(e.currentTarget), working, name, actions.interrupt!)}>
            Interrupt one ▾
          </button>
        )}
        {caps.interrupt && waiting.length > 0 && <span class="coll-note">{`${name(waiting[0])} is waiting for you: answer it first.`}</span>}
        {caps.hold && actions.hold && (
          <button type="button" class="btn btn-quiet" title={held ? `Held. ${HOLD_WORDS} Release lets Kaava's messages go again.` : HOLD_WORDS} aria-pressed={held} onClick={() => actions.hold!(b.me, !held)}>
            {held ? 'Release' : 'Hold'}
          </button>
        )}
        {other !== null && (
          <button type="button" class="btn btn-quiet" onClick={() => actions.open(other)}>
            {`Open ${name(other)}`}
          </button>
        )}
        {other !== null && (
          <button type="button" class="btn btn-quiet" onClick={() => actions.showBoth(b.me, other)}>
            Show both
          </button>
        )}
        <button type="button" class="btn btn-ghost" onClick={() => actions.dismiss(b.ids)}>
          Not now
        </button>
      </div>
    </div>
  );
}

/** Draws `props`' banner into `el` (null: takes it away). */
export function renderBanner(el: HTMLElement, props: BannerProps | null): void {
  render(props ? <CollisionBanner {...props} /> : null, el);
}

/** What main.ts knows of the app for a banner: names, times, who works, the features, the actions. */
export interface BannerEnv extends Namer {
  /** Whether the session is Working now (Interrupt is offered for those only). */
  isWorking(id: SessionId): boolean;
  /** Whether the session waits for the user (Needs you). */
  isWaiting?(id: SessionId): boolean;
  /** Whether Kaava holds the session's messages. */
  isHeld?(id: SessionId): boolean;
  features: readonly string[];
  actions: CollisionActions;
}

/** The banner's props, from its model and the app. */
export function propsFor(b: Banner, env: BannerEnv): BannerProps {
  const pair = b.other === null ? [b.me] : [b.me, b.other];
  return {
    banner: b,
    words: bannerWords(b, env),
    name: env.name,
    working: pair.filter((s) => env.isWorking(s)),
    waiting: pair.filter((s) => env.isWaiting?.(s) ?? false),
    held: env.isHeld?.(b.me) ?? false,
    caps: offered(env.features, env.actions),
    actions: env.actions,
  };
}

// ---- The banner's popovers (the radar plan, Task 6), in #overlays: one at a time. ----

let popHost: HTMLElement | null = null;
/** Draws `node` as the chunk's one open popover (null: closes it). */
function showPop(node: ComponentChildren | null): void {
  if (!popHost || !popHost.isConnected) {
    popHost = document.createElement('div');
    popHost.className = 'coll-pops';
    (document.getElementById('overlays') ?? document.body).append(popHost);
  }
  render(node as JSX.Element | null, popHost);
}
const closePop = (_r?: CloseReason): void => showPop(null);

/** "Interrupt one ▾": the pair's Working sessions; a click on one interrupts it (after Q9's question, main.ts's). */
export function openInterruptMenu(anchor: Rect, working: readonly SessionId[], name: (id: SessionId) => string, interrupt: (id: SessionId) => void): void {
  showPop(
    <Popover anchor={anchor} role="menu" label="Interrupt one" class="menu" trigger="interrupt-one" onClose={closePop}>
      {working.map((s) => (
        <button type="button" role="menuitem" class="menu-row" key={s} onClick={() => (closePop(), interrupt(s))}>
          <span class="lbl">{`Interrupt ${name(s)}`}</span>
        </button>
      ))}
      <div class="menu-foot">Esc into it, as you would press it there: it stops its current turn. Its conversation stays.</div>
    </Popover>,
  );
}

function AskInterrupt({ who, anchor, answer }: { who: string; anchor: Rect | null; answer: (yes: boolean, noAsk: boolean) => void }): JSX.Element {
  // The box is read as it is at the click (a state update could still be on its way).
  const box = useRef<HTMLInputElement>(null);
  const done = (yes: boolean): void => {
    const noAsk = box.current?.checked ?? false;
    closePop();
    answer(yes, yes && noAsk);
  };
  return (
    <Popover anchor={anchor} role="dialog" label={`Interrupt ${who}?`} class="menu coll-ask" trigger="interrupt-ask" onClose={() => done(false)}>
      <div class="menu-title">{`Interrupt ${who}?`}</div>
      <div class="menu-note">{`Kaava presses Esc in ${who}'s terminal, once. Claude stops its current turn; its conversation stays, and you can tell it what to do next.`}</div>
      <label class="menu-note">
        <input type="checkbox" ref={box} /> Don't ask again
      </label>
      <div class="coll-ask-acts">
        <button type="button" class="btn btn-ghost" onClick={() => done(false)}>
          Cancel
        </button>
        <button type="button" class="btn" data-autofocus onClick={() => done(true)}>
          Interrupt
        </button>
      </div>
    </Popover>
  );
}

/** Q9: asks before the first Interrupt of a session; `answer(yes, noAsk)` once, and it closes. */
export function askInterrupt(who: string, anchor: Rect | null, answer: (yes: boolean, noAsk: boolean) => void): void {
  showPop(null); // a fresh question each time (its checkbox unticked)
  showPop(<AskInterrupt who={who} anchor={anchor} answer={answer} />);
}

/** A short note in the toast's corner (a refusal's words), until it's closed. */
export function showNote(text: string): void {
  showPop(
    <Popover anchor={null} role="dialog" label="Collision radar" class="menu" trigger="coll-note" onClose={closePop}>
      <div class="menu-note">{text}</div>
      <div class="coll-ask-acts">
        <button type="button" class="btn btn-ghost" data-autofocus onClick={() => closePop()}>
          OK
        </button>
      </div>
    </Popover>,
  );
}
