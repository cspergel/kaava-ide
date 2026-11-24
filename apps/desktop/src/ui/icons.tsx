// The prototype's SVG symbols that the app uses (docs/design/prototype/index.html), inline: no icon
// font, no sprite file. Strokes take `currentColor`, so every colour comes from the tokens. Each
// is made afresh per use (a vnode is never shared between two places in the tree).
import type { JSX } from 'preact';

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
