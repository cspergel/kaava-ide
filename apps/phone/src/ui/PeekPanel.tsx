// A read-only Peek frame (its own chunk): the desktop's own renderer (ui/PeekScreen.ts `drawScreen`,
// checked by peek.ts `isScreen`), so the phone draws a frame exactly as the PC's Peek does. The
// screen is a dark island (DESIGN: Peek screens stay dark), in the terminal's dark palette.
import { useLayoutEffect, useRef } from 'preact/hooks';
import { isScreen } from '../../../desktop/src/peek';
import { drawScreen, fitScale, paletteOf, screenRows } from '../../../desktop/src/ui/PeekScreen';
import { TERMINAL_THEME } from '../../../desktop/src/design/tokens';

const PALETTE = paletteOf(TERMINAL_THEME);
/** The frame's font, px (ui/peek.css's 11.5 px). */
const FONT_PX = 11.5;

export function PeekPanel({ screen, name }: { screen: unknown; name: string }) {
  const host = useRef<HTMLDivElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const ok = isScreen(screen);
  useLayoutEffect(() => {
    if (!ok || !host.current || !box.current) return;
    drawScreen(host.current, screen, PALETTE);
    const width = box.current.clientWidth || 320;
    const scale = fitScale(screen.cols, screen.rows, { width, height: width * 0.75 }, FONT_PX, 0.3);
    host.current.style.transform = `scale(${scale})`;
    box.current.style.height = `${Math.ceil(screen.rows * FONT_PX * 1.2 * scale)}px`;
  });
  if (!ok) return <p class="note">This screen could not be read.</p>;
  return (
    <figure class="pk k-dark">
      <div class="pk-box" ref={box} role="img" aria-label={`${name}'s screen, read-only`}>
        <div ref={host} aria-hidden="true" />
      </div>
      <figcaption class="sr-only">
        <pre>{screenRows(screen).map((r) => r.trimEnd()).join('\n')}</pre>
      </figcaption>
    </figure>
  );
}
