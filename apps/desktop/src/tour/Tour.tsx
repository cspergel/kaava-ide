// The first-run tour's callout (plan Task O2), in the tour's own chunk: main.ts imports this module
// only when the tour shows (tour/gate.ts), and nothing of it stays once it ends: its element, its
// style and its one ResizeObserver go with it.
//
// - One small callout beside its stop's target, with a pointer toward it. No scrim, ever.
// - role="dialog" with aria-modal="false", labelled "Kaava tour, 2 of 5". Focus goes to it when it
//   opens and back to the terminal when it closes. Enter or → next, ← back, Esc closes for good.
// - Placed again only when the window or the target changes size (the observer), when the stop
//   changes, or when what it reads changes (the projects, the layout, a popover, the states).
// - While a session on screen needs you, a callout that would overlap the stage goes elsewhere,
//   or the tour pauses ("Paused while S02 needs you") until it no longer does. It never takes the
//   keyboard from a terminal that needs you.
// - It hides while a popover is open (the path box Browse… is in, Customize), and comes back.
import { render, type JSX } from 'preact';
import { useLayoutEffect, useRef, useState } from 'preact/hooks';
import { StateBadge } from '../ui/StateBadge';
import { needsYouShown, type TourHost } from './gate';
import { STOPS, back, begin, next, pause, place, position, resume, shown, type Has, type TourState } from './model';
import css from './tour.css?inline';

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
  // What the callout reads (each a signal: a change renders and places it again).
  const hasProject = store.recent.value.length > 0;
  const blocked = needsYouShown(store);
  const covered = store.overlay.value !== null || store.brief.value !== null;
  void store.layout.value;
  void store.narrow.value;
  const target = (i: number): Element | null => document.querySelector(shown(STOPS[i], hasProject).target);
  const has: Has = (i) => boxOf(target(i)) !== null;
  const [s, setS] = useState<TourState>(() => begin(has));
  const ref = useRef<HTMLDivElement>(null);
  const waited = useRef(false);
  const observer = useRef<ResizeObserver | null>(null);
  const observed = useRef<Element | null>(null);
  const opened = useRef(false);
  const view = shown(STOPS[s.at], hasProject);
  if (view.waiting) waited.current = true;

  /** Focus was in the tour, or nowhere: closing gives it back to the terminal. */
  const ours = (): boolean => {
    const a = document.activeElement;
    return !a || a === document.body || !!a.closest('.tour, .tour-paused');
  };
  const finish = (): void => end(ours());
  const go = (n: TourState): void => (n.done ? finish() : setS(n));
  const onNext = (): void => {
    if (!view.waiting) go(next(s, has));
  };
  const onBack = (): void => go(back(s, has));

  /** Places the callout (or pauses the tour) for the stop shown. */
  const layout = (): void => {
    const el = ref.current;
    if (!el || s.done) return;
    const t = target(s.at);
    const box = boxOf(t);
    if (!box) {
      // Its target went (a layout switch): on to the next stop that has one (or the end, after
      // this render).
      const n = next(s, has);
      if (n.done) queueMicrotask(finish);
      else setS(n);
      return;
    }
    if (t !== observed.current) {
      if (observed.current) observer.current?.unobserve(observed.current);
      if (t) observer.current?.observe(t);
      observed.current = t;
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
    el.style.setProperty('--arrow', `${p.arrow ?? 0}px`);
    // No pointer for a callout moved past its target (aside, off the stage).
    if (p.arrow === null) delete el.dataset.side;
    else el.dataset.side = p.side;
  };
  const layoutRef = useRef(layout);
  layoutRef.current = layout;

  // The one observer: the window (the root element's box follows it) and the stop's target.
  useLayoutEffect(() => {
    const o = new ResizeObserver(() => layoutRef.current());
    observer.current = o;
    o.observe(document.documentElement);
    return () => o.disconnect();
  }, []);

  useLayoutEffect(layout);

  // Stop 1 waited for a first project: once one opens, the tour goes on by itself.
  useLayoutEffect(() => {
    if (hasProject && waited.current && s.at === 0) {
      waited.current = false;
      go(next(s, has));
    }
  }, [hasProject]);

  // A new stop: one 180 ms rise (none under reduced motion: the token is 0 then), and the keyboard,
  // when it opens or when nothing has it, unless a terminal on screen needs you.
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const cs = getComputedStyle(el);
    const ms = parseFloat(cs.getPropertyValue('--k-dur-base'));
    if (ms > 0) el.animate?.([{ opacity: 0, transform: 'translateY(4px)' }, { opacity: 1, transform: 'none' }], { duration: ms, easing: cs.getPropertyValue('--k-ease-out').trim() || 'ease-out' });
    const a = document.activeElement;
    if (blocked === null && !s.paused && (!opened.current || !a || a === document.body)) el.focus();
    opened.current = true;
  }, [s.at]);

  const keys = (e: KeyboardEvent): void => {
    const onButton = (e.target as Element | null)?.closest?.('button');
    if (e.key === 'Escape') finish();
    else if (e.key === 'ArrowRight' || (e.key === 'Enter' && !onButton)) onNext();
    else if (e.key === 'ArrowLeft') onBack();
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  const { n, of } = position(s, has);
  const who = blocked === null ? null : (store.sessions.value.find((f) => f.id === blocked)?.title.split(' · ')[0] ?? 'a session');
  return (
    <>
      <div
        ref={ref}
        class={`tour${s.paused || covered ? ' off' : ''}`}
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
            <li>
              <StateBadge state="needsYou" /> an agent waits on you
            </li>
            <li>
              <StateBadge state="done" /> finished since you last looked
            </li>
            <li>
              <StateBadge state="working" />
            </li>
          </ul>
        )}
        {view.waiting && <p class="wait">Waiting for your first project.</p>}
        <div class="foot">
          <span class="n">
            {n} of {of}
          </span>
          <button type="button" class="btn btn-ghost" onClick={finish}>
            Skip tour
          </button>
          {n > 1 && (
            <button type="button" class="btn" onClick={onBack}>
              Back
            </button>
          )}
          {!view.waiting && (
            <button type="button" class="btn btn-quiet" onClick={onNext}>
              {n === of ? 'Done' : 'Next'}
            </button>
          )}
        </div>
      </div>
      {s.paused && who && (
        <div class="tour-paused" role="status">
          {`Paused while ${who} needs you`}
          <button type="button" class="btn btn-ghost" onClick={finish}>
            Skip tour
          </button>
        </div>
      )}
    </>
  );
}
