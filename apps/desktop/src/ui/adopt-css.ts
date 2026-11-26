// A lazily loaded chunk's styles. The app's build makes Vite's preload helper a plain call
// (vite.config.ts, kaava:no-preload), and that helper is what loads the CSS a dynamic chunk
// imports: a chunk's `import './x.css'` is dropped from the built app (it works only under `vite`
// dev and the tests). So a chunk carries its CSS as text (`import css from './x.css?inline'`) and
// adds it here, once, on first use, as the tour does. styles.lint.test.ts holds the rule.

const adopted = new Set<string>();

/** Adds `css` to the page once for `id` (a second call with the same id does nothing). */
export function adoptCss(id: string, css: string): void {
  if (adopted.has(id) || typeof document === 'undefined') return;
  adopted.add(id);
  const style = document.createElement('style');
  style.dataset.kaava = id;
  style.textContent = css;
  document.head.append(style);
}
