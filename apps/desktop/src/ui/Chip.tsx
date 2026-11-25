// A terminal's chip (state/chips.ts): its number in its project, in that number's colour (tokens
// `chip.1` to `chip.6`). The same mark as main.ts puts on each tab button.
import type { JSX } from 'preact';
import { chipColour } from '../state/chips';

export function Chip({ n }: { n: number }): JSX.Element {
  return (
    <span class={`chip c${chipColour(n)}`} aria-hidden="true">
      {n}
    </span>
  );
}
