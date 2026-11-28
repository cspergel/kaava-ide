// The Chief of Staff's views' styles (ui/cosgraph.css), once, through adopt-css: one module the
// Graph view, the Log and the offers share, so the text is in the build once (a lazy chunk's CSS
// comes as text: lazy-css.lint.test.ts).
import { adoptCss } from './adopt-css';
import css from './cosgraph.css?inline';

export const cosStyles = (): void => adoptCss('cos', css);
