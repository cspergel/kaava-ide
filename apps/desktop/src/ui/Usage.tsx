// The quota forecaster's lazy chunk `usage`: the popover (UsageDetail) and Customize → Usage
// (StatuslineSheet), with their CSS, loaded the first time either opens (then kept).
import { adoptCss } from './adopt-css';
import css from './usage.css?inline';

// A lazy chunk: its CSS as text, added once (./adopt-css.ts; a plain CSS import is dropped from the build).
adoptCss('usage', css);

export { UsageDetail } from './UsageDetail';
export { StatuslineSheet } from './StatuslineSheet';
export { take, takeSnippet } from '../state/usage';
export { UsageToast } from './UsageToast';
