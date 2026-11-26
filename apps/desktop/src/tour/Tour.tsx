// The first-run tour's callout (plan Task O2), in the tour's own chunk: main.ts imports this module
// only when the tour shows (tour/gate.ts), and nothing of it stays once it ends: its element, its
// style and its ResizeObserver go with it.
//
// - One small callout beside its stop's target, with a pointer toward it. No scrim, ever.
// - role="dialog" with aria-modal="false", labelled "Kaava tour, 2 of 5". Focus goes to it when it
//   opens and back to the terminal when it closes. Enter or → next, ← back, Esc closes for good.
// - Placed again only when the window or the target changes size (one observer, of the window and
//   the stop's target, while the tour is open), when the stop changes, or when what it is placed
//   by changes (the projects, the layout, whether a session on screen needs you). A tab shown, a
//   split or a status published reads no layout here (K3).
// - While a session on screen needs you, a callout that would overlap the stage goes elsewhere,
//   or the tour pauses ("Paused while S02 needs you") until it no longer does. It never takes the
//   keyboard from a terminal that needs you.
// - It hides while a popover (the path box Browse… is in, Customize) or the brief is open.
import { useComputed } from '@preact/signals';
import { render, type JSX } from 'preact';
import { useLayoutEffect, useMemo, useRef, useState } from 'preact/hooks';
import { StateBadge } from '../ui/StateBadge';
import type { TourHost } from './gate';
import { STOPS, back, begin, needsYouShown, next, pause, place, position, resume, shown, type Has, type TourState } from './model';
import css from './tour.css?inline';

/** The status pill's three words (StateBadge draws each), and what they mean. */
const BADGES = [
  ['needsYou', ' an agent waits on you'],
  ['done', ' finished since you last looked'],
  ['working', ''],
] as const;

/** How the pointer (a square with its top and left edges drawn) is turned to face each way. */
const TURN = { below: 45, right: -45, above: 225, left: 135 };

/** An element's box, or null when it is not on the page (absent, or laid out to nothing). */
function boxOf(el: Element | null): DOMRect | null {
  const r = el?.getBoundingClientRect();
  return r && r.width > 0 && r.height > 0 ? r : null;
}

/** Opens the tour at its first stop with a target. */
export function runTour(host: TourHost): void {
  const style = document.createElement('style');
  style.textContent = css;
  const root = document.createElement('div');
  document.head.append(style);
  document.body.append(root);
  let gone = false;
  const end = (refocus: boolean): void => {
    if (gone) return;
    gone = true;
    render(null, root);
    root.remove();
    style.remove();
    if (refocus) host.focusTerminal();
    host.onEnd();
  };
  render(<Tour host={host} end={end} />, root);
}

function Tour({ host, end }: { host: TourHost; end: (refocus: boolean) => void }): JSX.Element {
  const { store } = host;
  // What the callout reads, each as the one fact it needs (a computed): it renders again only when
  // one of these changes. A tab shown, a split, a status published (needsYouShown reads the split,
  // the tab shown and the states) change none of them while no session on screen needs you, so a
  // show reads no layout here (K3: each read is a style and layout of the page in the show's task).
  const hasProject = useComputed(() => store.recent.value.length > 0).value;
  const blocked = useComputed(() => needsYouShown(store)).value;
  const covered = useComputed(() => !!(store.overlay.value || store.brief.value)).value;
  const preset = store.layout.value;
  const narrow = store.narrow.value;
  const target = (i: number): Element | null => document.querySelector(shown(STOPS[i], hasProject).target);
  const has: Has = (i) => !!boxOf(target(i));
  const [s, setS] = useState<TourState>(() => begin(has));
  const ref = useRef<HTMLDivElement>(null);
  const waited = useRef(false);
  const opened = useRef(false);
  const view = shown(STOPS[s.at], hasProject);
  if (view.waiting) waited.current = true;

  /** Focus was in the tour, or nowhere: closing gives it back to the terminal. */
  const finish = (): void => {
    const a = document.activeElement;
    end(!a || a === document.body || !!a.closest('.tour, .tour-paused'));
  };
  const go = (n: TourState): void => (n.done ? finish() : setS(n));
  const onNext = (): void => {
    if (!view.waiting) go(next(s, has));
  };
  const onBack = (): void => go(back(s, has));

  /** Places the callout (or pauses the tour) for the stop shown. */
  const layout = (): void => {
    const el = ref.current!;
    const box = boxOf(target(s.at));
    if (!box) {
      // Its target went (a layout switch): on to the next stop that has one (or the end, after
      // this render).
      const n = next(s, has);
      if (n.done) queueMicrotask(finish);
      else setS(n);
      return;
    }
    const p = place(STOPS[s.at], box, { w: el.offsetWidth, h: el.offsetHeight }, boxOf(document.querySelector('.stage')), { w: innerWidth, h: innerHeight }, blocked !== null);
    if (p === 'pause') {
      if (s.paused) return;
      // The keyboard goes back to the terminal that asks for it.
      if (el.contains(document.activeElement)) host.focusTerminal();
      setS(pause(s));
      return;
    }
    if (s.paused) setS(resume(s));
    el.style.left = `${p.x}px`;
    el.style.top = `${p.y}px`;
    el.dataset.side = p.side;
    // The pointer on the edge that faces the target, turned toward it; none for a callout moved
    // past its target (aside, off the stage).
    const along = `${p.arrow! - 6}px`;
    const edge = p.side === 'below' || p.side === 'right' ? '-6px' : 'calc(100% - 5px)';
    const v = p.side === 'below' || p.side === 'above';
    (el.lastChild as HTMLElement).style.cssText =
      p.arrow === null ? 'display:none' : `left:${v ? along : edge};top:${v ? edge : along};transform:rotate(${TURN[p.side]}deg)`;
  };
  const layoutRef = useRef(layout);
  layoutRef.current = layout;
  // Placed when the stop, a pause, the projects, who needs you, the preset or the width change (and
  // by the observer, below). A popover closing shows it again where it was: nothing it is placed
  // by moved while it was aside, or one of these did.
  useLayoutEffect(layout, [s.at, s.paused, hasProject, blocked, preset, narrow]);

  // The observer, of the window (the root element's box follows it) and this stop's target.
  useLayoutEffect(() => {
    const o = new ResizeObserver(() => layoutRef.current());
    o.observe(document.documentElement);
    const t = target(s.at);
    if (t) o.observe(t);
    return () => o.disconnect();
  }, [s.at, hasProject]);

  // Stop 1 waited for a first project: once one opens, the tour goes on by itself.
  useLayoutEffect(() => {
    if (hasProject && waited.current && !s.at) {
      waited.current = false;
      go(next(s, has));
    }
  }, [hasProject]);

  // A new stop (a new callout, keyed by it: its one rise is tour.css's): the keyboard, when the
  // tour opens or when nothing has it, unless a terminal on screen needs you.
  useLayoutEffect(() => {
    const a = document.activeElement;
    if (blocked === null && !s.paused && (!opened.current || !a || a === document.body)) ref.current!.focus();
    opened.current = true;
  }, [s.at]);

  const keys = (e: KeyboardEvent): void => {
    if (e.key === 'Escape') finish();
    else if (e.key === 'ArrowRight' || (e.key === 'Enter' && !(e.target as Element).closest('button'))) onNext();
    else if (e.key === 'ArrowLeft') onBack();
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  // "2 of 5" reads every stop's target box: only when which targets are on the page may change.
  const { n, of } = useMemo(() => position(s, has), [s.at, hasProject, preset, narrow]);
  const skip = (): JSX.Element => (
    <button class="btn btn-ghost" onClick={finish}>
      Skip tour
    </button>
  );
  const who = blocked !== null && store.sessions.value.find((f) => f.id === blocked)?.title.split(' · ')[0];
  return (
    <>
      <div
        key={s.at}
        ref={ref}
        class={`pop tour${s.paused || covered ? ' off' : ''}`}
        role="dialog"
        aria-modal="false"
        aria-label={`Kaava tour, ${n} of ${of}`}
        data-stop={STOPS[s.at].id}
        tabIndex={-1}
        onKeyDown={keys}
      >
        <h3>{view.title}</h3>
        {view.text && <p>{view.text}</p>}
        {STOPS[s.at].id === 'status' && (
          <ul>
            {BADGES.map(([state, words]) => (
              <li key={state}>
                <StateBadge state={state} />
                {words}
              </li>
            ))}
          </ul>
        )}
        <div class="foot">
          <span class="n">{`${n} of ${of}`}</span>
          {skip()}
          {n > 1 && (
            <button class="btn" onClick={onBack}>
              Back
            </button>
          )}
          {!view.waiting && (
            <button class="btn btn-quiet" onClick={onNext}>
              {n === of ? 'Done' : 'Next'}
            </button>
          )}
        </div>
        <i aria-hidden="true" />
      </div>
      {s.paused && blocked !== null && (
        <div class="pop tour-paused" role="status">
          {`Paused while ${who || 'a session'} needs you`}
          {skip()}
        </div>
      )}
    </>
  );
}
