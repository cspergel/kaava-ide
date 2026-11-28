// A popover (menu or dialog), DESIGN §8: position: fixed under its trigger, rendered in #overlays
// so no contained chrome region clips it. It stays inside the window at any size: shell.css caps
// its height to the room under it (and it scrolls inside) and its width to the room beside it, from
// the two numbers `place` gives it. Opening it moves focus into it; Esc closes it and gives the
// keyboard back to the terminal (the input owner). A click outside closes it and leaves focus where
// the click put it. Menus move with the arrow keys, the focused row scrolled into view.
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
  /** Above its trigger instead of under it (the status bar's), no taller than the room above. */
  up?: boolean;
  /** A question's dialog: Tab and Shift+Tab go round its own controls, never out of it. */
  trap?: boolean;
  onClose: (reason: CloseReason) => void;
  children: ComponentChildren;
}

/** The room (px) a popover keeps on the side it asked for before it opens on the roomier side. */
export const MIN_ROOM = 240;

const FOCUSABLE = '[data-autofocus], [role^="menuitem"], button:not([disabled]), input, [tabindex]:not([tabindex="-1"])';

/**
 * Where a popover goes: under its trigger (`--pop-y`, its top), its edge on the trigger's (`align`),
 * at least 8 px from the window's edge (`--pop-x`). shell.css does the rest in CSS, so it follows a
 * resize: no taller than the room down to 8 px above the window's bottom, no wider than the room
 * to 8 px from the window's other edge. No anchor: the bottom-right corner, above the status bar
 * (where the toast is). Either way it takes the side with room: see MIN_ROOM.
 */
export function place(anchor: Rect | null, align: 'start' | 'end', vw: number, up = false, vh = 0): Record<string, string> {
  if (!anchor) return { right: '17px', bottom: 'calc(var(--k-size-statusbar) + 17px)' };
  const x = `${Math.max(8, align === 'end' ? vw - anchor.right : anchor.left)}px`;
  // The side with room: the side asked for while it has MIN_ROOM, else whichever side has more
  // (an upward sheet opened from a trigger near the top, as Customize → Usage…, hangs under it).
  if (vh > 0) {
    const above = anchor.top - 14;
    const below = vh - anchor.bottom - 14;
    if (up ? above < MIN_ROOM && below > above : below < MIN_ROOM && above > below) up = !up;
  }
  // Above: its bottom 6 px over the trigger, no taller than the room up to 8 px under the window's top.
  if (up) return { bottom: `${vh - anchor.top + 6}px`, maxHeight: `${Math.max(0, anchor.top - 14)}px`, '--pop-x': x, [align === 'end' ? 'right' : 'left']: x };
  return { '--pop-y': `${anchor.bottom + 6}px`, '--pop-x': x, [align === 'end' ? 'right' : 'left']: x };
}

export function Popover({ anchor, align = 'start', role, label, class: cls, trigger, up = false, trap = false, onClose, children }: PopoverProps): JSX.Element {
  const ref = useRef<HTMLDivElement>(null);
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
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
    if (trap && e.key === 'Tab') {
      const f = [...ref.current!.querySelectorAll<HTMLElement>('button:not([disabled]), input, select')];
      if (!f.length) return;
      e.preventDefault();
      const i = f.indexOf(document.activeElement as HTMLElement);
      f[e.shiftKey ? (i <= 0 ? f.length - 1 : i - 1) : (i + 1) % f.length].focus();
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
    <div ref={ref} class={`pop${cls ? ` ${cls}` : ''}`} role={role} aria-label={label} tabIndex={-1} style={place(anchor, align, innerWidth, up, innerHeight)} onKeyDown={keys}>
      {children}
    </div>
  );
}

/** A trigger's box, for `anchor`. */
export function rectOf(el: Element): Rect {
  const r = el.getBoundingClientRect();
  return { top: r.top, bottom: r.bottom, left: r.left, right: r.right };
}
