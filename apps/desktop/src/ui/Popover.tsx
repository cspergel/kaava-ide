// A popover (menu or dialog), DESIGN §8: position: fixed under its trigger, rendered in #overlays
// so no contained chrome region clips it. Opening it moves focus into it; Esc closes it and gives
// the keyboard back to the terminal (the input owner). A click outside closes it and leaves focus
// where the click put it. Menus move with the arrow keys.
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

export function Popover({ anchor, align = 'start', role, label, class: cls, trigger, onClose, children }: PopoverProps): JSX.Element {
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
  const style: Record<string, string> = anchor
    ? { top: `${anchor.bottom + 6}px`, ...(align === 'end' ? { right: `${Math.max(8, innerWidth - anchor.right)}px` } : { left: `${Math.max(8, anchor.left)}px` }) }
    : { right: '17px', bottom: 'calc(var(--k-size-statusbar) + 17px)' };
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
    items[next].focus();
  };
  return (
    <div ref={ref} class={`pop${cls ? ` ${cls}` : ''}`} role={role} aria-label={label} tabIndex={-1} style={style} onKeyDown={keys}>
      {children}
    </div>
  );
}

/** A trigger's box, for `anchor`. */
export function rectOf(el: Element): Rect {
  const r = el.getBoundingClientRect();
  return { top: r.top, bottom: r.bottom, left: r.left, right: r.right };
}
