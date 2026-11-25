// The terminal's colours (Customize → Terminal colours). Pure: the choice stored under
// `kaava.terminalColors`, what a `terminal_font` reply's scheme means (lib.rs, wt_scheme.rs: read
// from Windows Terminal, read-only), and the palette each choice gives in each theme. main.ts applies the palette to every terminal and to the terminal panel.
//
// - Match theme (the default): the checked light palette in the light theme, the checked dark one
//   in dark; Auto follows Windows.
// - Always dark: the dark palette in every theme (Kaava before this choice existed).
// - Windows Terminal's scheme: the scheme of the profile the font comes from (one per theme if WT
//   names one per theme), Campbell when it names none or one that does not exist.
import type { ITheme } from '@xterm/xterm';
import { TERMINAL_THEME, TERMINAL_THEME_LIGHT } from './design/tokens';
import { shownTheme, storedChoice, type Theme } from './design/theme';

export type TerminalColors = 'match' | 'dark' | 'wt';
export const TERMINAL_COLORS_KEY = 'kaava.terminalColors';
/** The one-time hint about Claude Code's own colours: `off` once dismissed (read as `kaava.ambient` is). */
export const CLAUDE_HINT_KEY = 'kaava.claudeHint';

/** The choice stored under `kaava.terminalColors`: Match theme unless it says another (or storage throws). */
export const storedTerminalColors = (read: () => string | null): TerminalColors => storedChoice<TerminalColors>(read, ['dark', 'wt'], 'match');

/** One scheme from Windows Terminal (wt_scheme.rs `Scheme`): xterm.js's theme, ready to set. */
export interface WtScheme {
  name: string;
  /** The name the settings asked for that no scheme has (Campbell is shown instead). */
  missing: string | null;
  /** Its background is light. */
  light: boolean;
  /** Customize's words: "One Half Dark · from Windows Terminal (PowerShell)". */
  label: string;
  theme: ITheme;
}

/** The `scheme` of a `terminal_font` reply (wt_scheme.rs `TerminalSchemes`). */
export interface WtSchemes {
  /** The WT profile its name came from, "defaults", or null: WT's own default (Campbell). */
  profile: string | null;
  dark: WtScheme;
  light: WtScheme;
}

/** The scheme of a `terminal_font` reply, or null when it has none (an older build). */
export function schemesOf(reply: unknown): WtSchemes | null {
  const s = (reply as { scheme?: WtSchemes } | null)?.scheme;
  return s?.dark?.theme && s.light?.theme ? s : null;
}

/** What the terminal is drawn with: its palette (its background the panel's), light or dark (the panel's chrome follows), and a key (the same key: nothing to apply). */
export interface ResolvedColors {
  theme: ITheme;
  light: boolean;
  key: string;
}

/**
 * The palette for `choice` in `theme` (Auto: by `osDark`), with WT's schemes when read (until
 * then, and from a build that sends none, the dark palette stands in for WT's scheme).
 */
export function resolveColors(choice: TerminalColors, theme: Theme, osDark: boolean, wt: WtSchemes | null): ResolvedColors {
  const shown = shownTheme(theme, osDark);
  if (choice === 'wt' && wt) {
    const s = shown === 'light' ? wt.light : wt.dark;
    return { theme: s.theme, light: s.light, key: `wt:${JSON.stringify(s.theme)}` };
  }
  const light = choice === 'match' && shown === 'light';
  const t = light ? TERMINAL_THEME_LIGHT : TERMINAL_THEME;
  return { theme: t, light, key: light ? 'light' : 'dark' };
}
