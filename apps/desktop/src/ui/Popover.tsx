// A popover (menu or dialog), DESIGN §8: position: fixed under its trigger, rendered in #overlays
// so no contained chrome region clips it. It stays inside the window at any size (`place`): above
// its trigger when it does not fit below and there is more room above, moved sideways off the
// window's edges, and no taller than its room, scrolling inside. Opening it moves focus into it;
// Esc closes it and gives the keyboard back to the terminal (the input owner). A click outside
// closes it and leaves focus where the click put it. Menus move with the arrow keys, the focused
// row scrolled into view.
import { useLayoutEffect, useRef } from 'preact/hooks';
import type { ComponentChildren, JSX } from 'preact';
import type { Rect } from '../state/store';

export type CloseReason = 'escape' | 'outside' | 'done';

export interface PopoverProps {
  /** The trigger's box; null: the bottom-right corner, above the status bar (where the toast is). */
  anchor: Rect | null;
  /** Which edge of the trigger it lines up with. */
  align?: 'start' | 'end';
  role: 'dialog' | 'menu';
  label: string;
  class?: string;
  /** The `data-opens` value of its triggers: a click on one toggles, it is not "outside". */
  trigger: string;
  onClose: (reason: CloseReason) => void;
  children: ComponentChildren;
}

const FOCUSABLE = '[data-autofocus], [role^="menuitem"], button:not([disabled]), input, [tabindex]:not([tabindex="-1"])';

/** The gap to the trigger, and the least room kept to the window's edges. */
const GAP = 6;
const EDGE = 8;

/**
 * Where a popover goes, as CSS properties: `w` × `h` its own size (its whole content's height),
 * `vw` × `vh` the window's. Under the trigger, or above it when it does not fit below and there is
 * more room above; its edge lined up with the trigger's (`align`), moved sideways to keep `EDGE`
 * from the window's edges; `--pop-max` its room (shell.css caps its height to it, and it scrolls).
 * Below, the room follows the window's height (`100vh`) if the window is resized while it is open.
 * No anchor: the bottom-right corner, above the status bar (where the toast is).
 */
export function place(anchor: Rect | null, align: 'start' | 'end', w: number, h: number, vw: number, vh: number): Record<string, string> {
  if (!anchor) return { right: '17px', bottom: 'calc(var(--k-size-statusbar) + 17px)' };
  const below = vh - anchor.bottom - GAP - EDGE;
  const above = anchor.top - GAP - EDGE;
  const left = `${Math.max(EDGE, Math.min(align === 'end' ? anchor.right - w : anchor.left, vw - EDGE - w))}px`;
  return h > below && above > below
    ? { left, bottom: `calc(100vh - ${anchor.top - GAP}px)`, '--pop-max': `${above}px` }
    : { left, top: `${anchor.bottom + GAP}px`, '--pop-max': `calc(100vh - ${anchor.bottom + GAP + EDGE}px)` };
}

export function Popover({ anchor, align = 'start', role, label, class: cls, trigger, onClose, children }: PopoverProps): JSX.Element {
  const ref = useRef<HTMLDivElement>(null);
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  // Placed once its size is known, before it is painted and before focus scrolls it (and again for
  // a new anchor: the session menu of another tab reuses it). Written to the element, never
  // rendered, so a re-render keeps it.
  useLayoutEffect(() => {
    const el = ref.current!;
    el.style.cssText = '';
    const at = place(anchor, align, el.offsetWidth, el.scrollHeight + el.offsetHeight - el.clientHeight, innerWidth, innerHeight);
    for (const k in at) el.style.setProperty(k, at[k]);
  }, [anchor]);
  useLayoutEffect(() => {
    const el = ref.current!;
    const first = el.querySelector<HTMLElement>('[data-autofocus]') ?? el.querySelector<HTMLElement>(FOCUSABLE);
    (first ?? el).focus();
    const down = (e: PointerEvent): void => {
      const target = e.target as Element | null;
      if (!target || el.contains(target) || target.closest?.(`[data-opens="${trigger}"]`)) return;
      closeRef.current('outside');
    };
    document.addEventListener('pointerdown', down, true);
    return () => document.removeEventListener('pointerdown', down, true);
  }, []);
  const keys = (e: KeyboardEvent): void => {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      onClose('escape');
      return;
    }
    if (role !== 'menu' || (e.key !== 'ArrowDown' && e.key !== 'ArrowUp' && e.key !== 'Home' && e.key !== 'End')) return;
    const items = [...ref.current!.querySelectorAll<HTMLElement>('[role^="menuitem"]')];
    if (items.length === 0) return;
    e.preventDefault();
    const i = items.indexOf(document.activeElement as HTMLElement);
    const next = e.key === 'Home' ? 0 : e.key === 'End' ? items.length - 1 : (i + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length;
    items[next].focus({ preventScroll: true });
    // In a menu that scrolls (a small window): the row into view, and at the first row the top
    // with its title.
    if (next === 0) ref.current!.scrollTop = 0;
    else items[next].scrollIntoView?.({ block: 'nearest' });
  };
  return (
    <div ref={ref} class={`pop${cls ? ` ${cls}` : ''}`} role={role} aria-label={label} tabIndex={-1} onKeyDown={keys}>
      {children}
    </div>
  );
}

/** A trigger's box, for `anchor`. */
export function rectOf(el: Element): Rect {
  const r = el.getBoundingClientRect();
  return { top: r.top, bottom: r.bottom, left: r.left, right: r.right };
}
