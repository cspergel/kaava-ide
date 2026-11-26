// The collision banner (the radar plan, Task 8; DESIGN §7c), in its own lazy chunk `collision`:
// loaded the first time a collision is shown, never before. It's a strip above the terminal (the
// decided answer to question 7), in the pane's own track (`.pane.has-collision`, styles.css), at a
// fixed height whatever it says, so it changes no layout while it's up. The attention tint, a coral
// edge and no motion. It warns and offers, it never acts (CR6): every action is a click.
//
// The actions: Not now (dismisses every collision merged into the banner), Open the other
// session, Show both. Isolate this session, Interrupt and Hold are the radar plan's Tasks 7 and 6,
// not built yet: shown only when `caps` says their feature and their action exist
// (state/collisions.ts `offered`).
import { render, type JSX } from 'preact';
import { offered, type Banner, type CollisionActions } from '../state/collisions';
import { bannerWords, type BannerWords, type Namer } from '../state/collisionWords';
import type { SessionId } from '../state/status';
import { adoptCss } from './adopt-css';
import css from './collision.css?inline';

// A lazy chunk: its CSS as text, added once (./adopt-css.ts; a plain CSS import is dropped from the build).
adoptCss('collision', css);

export interface BannerProps {
  banner: Banner;
  words: BannerWords;
  /** A session's name in words ("S02 · Lint"). */
  name: (id: SessionId) => string;
  /** The pair's sessions that are Working (Interrupt is offered for those only, X8). */
  working: readonly SessionId[];
  /** The optional actions shown (each needs its feature and its action). */
  caps: { isolate: boolean; interrupt: boolean; hold: boolean };
  actions: CollisionActions;
}

/** How often a banner rendered (tests: an update renders the banner, never the terminal's layout). */
export const bannerCounters = { render: 0 };

export function CollisionBanner({ banner: b, words, name, working, caps, actions }: BannerProps): JSX.Element {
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
        {caps.interrupt && actions.interrupt && working.map((s) => (
          <button type="button" class="btn btn-quiet" key={`i${s}`} onClick={() => actions.interrupt!(s)}>
            {`Interrupt ${name(s)}`}
          </button>
        ))}
        {caps.hold && actions.hold && (
          <button type="button" class="btn btn-quiet" onClick={() => actions.hold!(b.me, true)}>
            Hold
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
    caps: offered(env.features, env.actions),
    actions: env.actions,
  };
}
