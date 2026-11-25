// Customize → Terminal colours, pure: the palette each choice gives in each theme and in Auto,
// Windows Terminal's scheme as xterm.js takes it, and the words Customize says.
import { describe, expect, it } from 'vitest';
import { TERMINAL_THEME, TERMINAL_THEME_LIGHT } from './design/tokens';
import { resolveColors, schemesOf, storedTerminalColors, type WtScheme, type WtSchemes } from './terminalColors';

const KEYS = ['foreground', 'background', 'cursor', 'selectionBackground', 'black', 'red', 'green', 'yellow', 'blue', 'magenta', 'cyan', 'white', 'brightBlack', 'brightRed', 'brightGreen', 'brightYellow', 'brightBlue', 'brightMagenta', 'brightCyan', 'brightWhite'];
/** A scheme as wt_scheme.rs replies it: xterm.js's theme, and whether it is light. */
const scheme = (name: string, background: string, over: Record<string, string> = {}, light = background > '#8'): WtScheme => ({
  name,
  missing: null,
  light,
  label: `${name} · from Windows Terminal (PowerShell)`,
  theme: { ...Object.fromEntries(KEYS.map((k, i) => [k, `#${(i + 16).toString(16).padStart(2, '0')}2030`])), cursorAccent: background, background, ...over },
});
const WT: WtSchemes = { profile: 'PowerShell', dark: scheme('One Half Dark', '#282c34'), light: scheme('One Half Light', '#fafafa') };

describe('the palette for each choice', () => {
  it('Match theme: light in the light theme, dark in the dark theme; Auto follows Windows', () => {
    expect(resolveColors('match', 'light', true, null)).toMatchObject({ theme: TERMINAL_THEME_LIGHT, light: true });
    expect(resolveColors('match', 'dark', false, null)).toMatchObject({ theme: TERMINAL_THEME, light: false });
    expect(resolveColors('match', 'auto', false, null).theme, 'Windows light').toBe(TERMINAL_THEME_LIGHT);
    expect(resolveColors('match', 'auto', true, null).theme, 'Windows dark').toBe(TERMINAL_THEME);
  });

  it('Always dark: the dark palette in every theme and in Auto', () => {
    for (const [theme, osDark] of [['dark', true], ['light', true], ['light', false], ['auto', false], ['auto', true]] as const) {
      expect([theme, osDark, resolveColors('dark', theme, osDark, WT).theme]).toEqual([theme, osDark, TERMINAL_THEME]);
    }
  });

  it("Windows Terminal's scheme: the scheme of the theme shown; its tone from its background; the dark palette until it is read", () => {
    const light = resolveColors('wt', 'light', true, WT);
    expect([light.theme, light.light]).toEqual([WT.light.theme, true]);
    expect(resolveColors('wt', 'light', true, { ...WT, light: { ...WT.light, light: false } }).light, "the tone is the reply's").toBe(false);
    const dark = resolveColors('wt', 'dark', false, WT);
    expect([dark.theme.background, dark.light]).toEqual(['#282c34', false]);
    expect(resolveColors('wt', 'auto', false, WT).theme.background, 'Auto, Windows light').toBe('#fafafa');
    expect(resolveColors('wt', 'light', false, null).theme, 'not read yet').toBe(TERMINAL_THEME);
  });

  it('the same choice in the same theme gives the same key; any change gives another', () => {
    const keys = [resolveColors('match', 'dark', true, WT).key, resolveColors('match', 'light', true, WT).key, resolveColors('wt', 'dark', true, WT).key, resolveColors('wt', 'light', true, WT).key];
    expect(new Set(keys).size).toBe(4);
    expect(resolveColors('match', 'dark', true, null).key).toBe(resolveColors('dark', 'light', true, null).key);
    expect(resolveColors('wt', 'dark', true, WT).key).toBe(resolveColors('wt', 'dark', true, { ...WT, profile: 'defaults' }).key);
    const changed = { ...WT, dark: scheme('One Half Dark', '#282c34', { red: '#ff0000' }) };
    expect(resolveColors('wt', 'dark', true, changed).key).not.toBe(resolveColors('wt', 'dark', true, WT).key);
  });
});

describe("Windows Terminal's scheme from the reply", () => {
  it('a reply without a scheme for each theme is none', () => {
    expect(schemesOf({ face: 'x', scheme: WT })).toEqual(WT);
    expect(schemesOf({ face: 'x' })).toBeNull();
    expect(schemesOf(null)).toBeNull();
    expect(schemesOf({ scheme: { profile: null, dark: WT.dark } }), 'one theme missing').toBeNull();
    expect(schemesOf({ scheme: { ...WT, light: { ...WT.light, theme: undefined } } }), 'no theme').toBeNull();
    expect(schemesOf({ scheme: null })).toBeNull();
  });
});

describe('the choice stored, and the words', () => {
  it('Match theme unless kaava.terminalColors says another, or storage throws', () => {
    expect([storedTerminalColors(() => null), storedTerminalColors(() => 'dark'), storedTerminalColors(() => 'wt'), storedTerminalColors(() => 'match'), storedTerminalColors(() => 'light')]).toEqual(['match', 'dark', 'wt', 'match', 'match']);
    expect(
      storedTerminalColors(() => {
        throw new Error('no storage');
      }),
    ).toBe('match');
  });

});
