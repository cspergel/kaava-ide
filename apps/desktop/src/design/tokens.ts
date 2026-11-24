// Kaava design tokens for code. GENERATED from docs/design/tokens.json by docs/design/tools/build_tokens.py;
// do not edit by hand.
import type { ITheme } from '@xterm/xterm';

/** themes.dark.terminal: the terminal is a dark island in both themes (DESIGN 12), and xterm.js's
    canvas and WebGL renderers cannot read CSS variables. */
export const TERMINAL_THEME: ITheme = {
  background: '#071227',
  foreground: '#e6dfcf',
  cursor: '#d6b25e',
  cursorAccent: '#071227',
  selectionBackground: 'rgba(214, 178, 94, 0.28)',
  black: '#1b2438',
  red: '#ff6b6b',
  green: '#34e39c',
  yellow: '#e8c25e',
  blue: '#5aaef5',
  magenta: '#b48cf2',
  cyan: '#5ee0e6',
  white: '#d7d2c4',
  brightBlack: '#8590a6',
  brightRed: '#ff9090',
  brightGreen: '#b0ec7c',
  brightYellow: '#f6dc8a',
  brightBlue: '#8cc8ff',
  brightMagenta: '#e7a6f2',
  brightCyan: '#92f0f2',
  brightWhite: '#ffffff',
};

/** motion.duration.pulse (700ms). */
export const DUR_PULSE = 700;
/** motion.duration.highlight (900ms). */
export const DUR_HIGHLIGHT = 900;
/** motion.delay.toastCollapse (8000ms). */
export const DELAY_TOAST_COLLAPSE = 8000;
/** motion.delay.peek (400ms). */
export const DELAY_PEEK = 400;
