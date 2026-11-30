// A read-only Peek frame (its own chunk): the desktop's own renderer (ui/PeekScreen.ts `drawScreen`,
// a canvas, checked by peek.ts `isScreen`), so the phone draws a frame exactly as the PC's Peek does.
// The screen is a dark island (DESIGN: Peek screens stay dark), in the terminal's dark palette; its
// text, for a screen reader, is the figure's caption.
import { useLayoutEffect, useRef } from 'preact/hooks';
import { isScreen } from '../../../desktop/src/peek';
import { drawScreen, fitScale, paletteOf, SCREEN_PX, screenRows } from '../../../desktop/src/ui/PeekScreen';
import { TERMINAL_THEME } from '../../../desktop/src/design/tokens';

const PALETTE = paletteOf(TERMINAL_THEME);

export function PeekPanel({ screen, name }: { screen: unknown; name: string }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const box = useRef<HTMLDivElement>(null);
  // The box's width, read once (the panel is the phone's width): no layout read on a frame.
  const width = useRef(0);
  const ok = isScreen(screen);
  useLayoutEffect(() => {
    if (!ok || !canvas.current || !box.current) return;
    width.current ||= box.current.clientWidth || 320;
    const w = width.current;
    const scale = fitScale(screen.cols, screen.rows, { width: w, height: w * 0.75 }, SCREEN_PX, 0.3);
    const height = Math.ceil(screen.rows * SCREEN_PX * 1.2 * scale);
    if (box.current.style.height !== `${height}px`) box.current.style.height = `${height}px`;
    drawScreen(canvas.current, screen, PALETTE, { width: w, height, scale });
  });
  if (!ok) return <p class="note">This screen could not be read.</p>;
  return (
    <figure class="pk k-dark">
      <div class="pk-box" ref={box} role="img" aria-label={`${name}'s screen, read-only`}>
        <canvas ref={canvas} class="pk-screen" aria-hidden="true" />
      </div>
      <figcaption class="sr-only">
        <pre>{screenRows(screen).map((r) => r.trimEnd()).join('\n')}</pre>
      </figcaption>
    </figure>
  );
}
