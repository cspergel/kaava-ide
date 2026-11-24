// Renders the chrome's components into jsdom for tests, synchronously: a state change is on the
// page as soon as it is made (Preact's `debounceRendering` runs the render at once, and a signal
// bound to a text node is written at once). No testing
// library: tests query the DOM by role, name, words and meaningful classes.
import { options, render, type ComponentChild } from 'preact';

options.debounceRendering = (cb) => cb();
// A signal bound to a text node (the strip's title) is written by @preact/signals after two
// microtasks, or through this hook when set: at once in tests, as the renders above.
(options as { requestAnimationFrame?: (cb: () => void) => void }).requestAnimationFrame = (cb) => cb();

/** Renders `node` into a fresh container in the document; `unmount` removes both. */
export function mount(node: ComponentChild): { root: HTMLElement; unmount: () => void } {
  const root = document.createElement('div');
  document.body.appendChild(root);
  render(node, root);
  return {
    root,
    unmount: () => {
      render(null, root);
      root.remove();
    },
  };
}

/** Elements under `root` with `role` (explicit, or the implicit one of a button), by accessible name. */
export function byRole(root: ParentNode, role: string, name?: string | RegExp): HTMLElement[] {
  const implicit: Record<string, string> = { button: 'button', dialog: 'dialog', li: 'listitem' };
  const all = [...root.querySelectorAll<HTMLElement>('*')].filter((el) => (el.getAttribute('role') ?? implicit[el.tagName.toLowerCase()]) === role);
  if (name === undefined) return all;
  return all.filter((el) => {
    const n = accessibleName(el);
    return typeof name === 'string' ? n === name : name.test(n);
  });
}

/** The accessible name, as far as the chrome uses it: aria-label, else the text. */
export function accessibleName(el: HTMLElement): string {
  return (el.getAttribute('aria-label') ?? el.textContent ?? '').replace(/\s+/g, ' ').trim();
}
