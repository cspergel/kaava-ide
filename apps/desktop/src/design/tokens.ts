// Kaava design tokens for code. GENERATED from docs/design/tokens.json by docs/design/tools/build_tokens.py;
// do not edit by hand.
import type { ITheme } from '@xterm/xterm';

/** themes.dark.terminal: the dark palette (Terminal colours: Always dark, and Match theme in the
    dark theme). xterm.js's canvas and WebGL renderers cannot read CSS variables. */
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

/** themes.light.terminal: the light palette (Terminal colours: Match theme in the light theme). */
export const TERMINAL_THEME_LIGHT: ITheme = {
  background: '#fcfaf5',
  foreground: '#15213b',
  cursor: '#8d6418',
  cursorAccent: '#fcfaf5',
  selectionBackground: 'rgba(184, 137, 46, 0.28)',
  black: '#e7e1d3',
  red: '#ad2530',
  green: '#19683a',
  yellow: '#735300',
  blue: '#1b5aa0',
  magenta: '#763da0',
  cyan: '#0b636b',
  white: '#4a5468',
  brightBlack: '#535c74',
  brightRed: '#a8351c',
  brightGreen: '#2a6912',
  brightYellow: '#7c5200',
  brightBlue: '#2f53c2',
  brightMagenta: '#952d8a',
  brightCyan: '#0d6470',
  brightWhite: '#1b2438',
};

/** motion.duration.pulse (700ms). */
export const DUR_PULSE = 700;
/** motion.duration.highlight (900ms). */
export const DUR_HIGHLIGHT = 900;
/** motion.delay.toastCollapse (8000ms). */
export const DELAY_TOAST_COLLAPSE = 8000;
/** motion.delay.peek (400ms). */
export const DELAY_PEEK = 400;
/** motion.delay.arrivalGap (3000ms). */
export const DELAY_ARRIVAL_GAP = 3000;
