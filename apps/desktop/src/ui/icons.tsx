// The prototype's SVG symbols that the app uses (docs/design/prototype/index.html), inline: no icon
// font, no sprite file. Strokes take `currentColor`, so every colour comes from the tokens. Each
// is made afresh per use (a vnode is never shared between two places in the tree).
import type { JSX } from 'preact';

/** A branch, as one path: the main line, a commit off it, and the curve that joins them. */
export const BRANCH = 'M7 3.5v17M17 4.5a2 2 0 1 0 .01 0M17 8.5c0 4.5-10 3.5-10 8';

/** A pane's outline, cut by `d`. */
const box = (d: string) => () => (
  <>
    <rect x="3.5" y="4.5" width="17" height="15" rx="2.5" />
    <path d={d} />
  </>
);

const PATHS = {
  terminal: () => (
    <>
      <rect x="3" y="4" width="18" height="16" rx="2.5" />
      <path d="M7 9l3 3-3 3M12.5 15H17" />
    </>
  ),
  folder: () => <path d="M3.5 7a2 2 0 0 1 2-2h4l2 2.2h7a2 2 0 0 1 2 2v8.3a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z" />,
  bell: () => (
    <>
      <path d="M6 16.5V11a6 6 0 1 1 12 0v5.5l1.5 2h-15z" />
      <path d="M10 20.5a2 2 0 0 0 4 0" />
    </>
  ),
  chevDown: () => <path d="M6.5 9.5 12 15l5.5-5.5" />,
  plus: () => <path d="M12 5v14M5 12h14" />,
  x: () => <path d="M6.5 6.5l11 11M17.5 6.5l-11 11" />,
  check: () => <path d="M5 12.5l4.5 4.5L19 7.5" />,
  more: () => <path d="M5.5 12h.01M12 12h.01M18.5 12h.01" stroke-width="3" />,
  // Peek: an eye.
  eye: () => (
    <>
      <path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z" />
      <circle cx="12" cy="12" r="2.75" />
    </>
  ),
  layoutFocus: () => (
    <>
      <rect x="3.5" y="4.5" width="17" height="15" rx="2.5" />
      <path d="M7.5 9l2.5 2.5L7.5 14" />
    </>
  ),
  layoutAgents: () => (
    <>
      <rect x="3.5" y="4.5" width="17" height="15" rx="2.5" />
      <path d="M15 4.5v15M3.5 14H15" />
      <circle cx="17.8" cy="8.3" r=".9" />
      <circle cx="17.8" cy="12" r=".9" />
    </>
  ),
  brand: () => <path d="M4 18 9.5 8l4 6 2.5-4 4 8" />,
  sun: () => (
    <>
      <circle cx="12" cy="12" r="4" />
      <path d="M12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4" />
    </>
  ),
  moon: () => <path d="M19.5 14.5A7.8 7.8 0 1 1 9.5 4.5a6.3 6.3 0 0 0 10 10z" />,
  /** Claude Code's spark (the prototype's `i-spark`). */
  spark: () => (
    <>
      <path d="M11 3.5l1.9 5.1 5.1 1.9-5.1 1.9L11 17.5l-1.9-5.1L4 10.5l5.1-1.9z" />
      <path d="M18.5 15v5M16 17.5h5" />
    </>
  ),
  /** Auto theme: half light, half dark. */
  auto: () => (
    <>
      <circle cx="12" cy="12" r="8" />
      <path d="M12 4a8 8 0 0 1 0 16z" fill="currentColor" />
    </>
  ),
  /** Ambient light: a soft glow from a corner. */
  ambient: () => (
    <>
      <circle cx="8" cy="8" r="3" />
      <path d="M8 2.5v1.5M2.5 8H4M13 13a8 8 0 0 0-5-5M19 19a14 14 0 0 0-11-11" />
    </>
  ),
  // The split's arrangements: the pane's outline, cut as the arrangement cuts it.
  split: box('M12 4.5v15'),
  stacked: box('M3.5 12h17'),
  main3: box('M12 4.5v15M12 12h8.5'),
  cols3: box('M9.2 4.5v15M14.8 4.5v15'),
  grid: box('M12 4.5v15M3.5 12h17'),
  kbd: () => (
    <>
      <rect x="2.5" y="6" width="19" height="12" rx="2.5" />
      <path d="M6 10h.01M9.3 10h.01M12.6 10h.01M15.9 10h.01M18 10h.01M7.5 14h9" stroke-width="2" />
    </>
  ),
  lock: () => (
    <>
      <rect x="5" y="10.5" width="14" height="10" rx="2" />
      <path d="M8 10.5V8a4 4 0 0 1 8 0v2.5" />
    </>
  ),
  unlock: () => (
    <>
      <rect x="5" y="10.5" width="14" height="10" rx="2" />
      <path d="M8 10.5V8a4 4 0 0 1 7.6-1.7" />
    </>
  ),
  /** A branch: an isolated session's own worktree (the tab's marker draws the same, ui/tabState.ts). */
  branch: () => <path d={BRANCH} />,
  sliders: () => (
    <>
      <path d="M4 7h9M17 7h3M4 17h3M11 17h9" />
      <circle cx="15" cy="7" r="2" />
      <circle cx="9" cy="17" r="2" />
    </>
  ),
} satisfies Record<string, () => JSX.Element>;

export type IconName = keyof typeof PATHS;

/** A 24-unit icon, decorative (the control that holds it carries the accessible name). */
export function Icon({ name, class: cls }: { name: IconName; class?: string }): JSX.Element {
  return (
    <svg class={cls ? `i ${cls}` : 'i'} viewBox="0 0 24 24" aria-hidden="true" focusable="false">
      {PATHS[name]()}
    </svg>
  );
}
