import { describe, expect, it } from 'vitest';
import { flippedTheme, shownTheme, storedAmbient, storedTheme } from './theme';

describe('storedTheme', () => {
  it('is the stored theme when it is one of dark, light and auto', () => {
    expect(storedTheme(() => 'light')).toBe('light');
    expect(storedTheme(() => 'auto')).toBe('auto');
    expect(storedTheme(() => 'dark')).toBe('dark');
  });
  it('is dark when nothing is stored, when the value is anything else, or when storage throws', () => {
    expect(storedTheme(() => null)).toBe('dark');
    expect(storedTheme(() => 'Light')).toBe('dark');
    expect(storedTheme(() => '')).toBe('dark');
    expect(
      storedTheme(() => {
        throw new Error('storage unavailable');
      }),
    ).toBe('dark');
  });
});

describe('the theme shown, and the theme button (plan Task 10)', () => {
  it('auto is the theme Windows asks for; dark and light are themselves', () => {
    expect(shownTheme('auto', true)).toBe('dark');
    expect(shownTheme('auto', false)).toBe('light');
    expect(shownTheme('dark', false)).toBe('dark');
    expect(shownTheme('light', true)).toBe('light');
  });
  it('the button switches to the other of the theme shown, as an explicit choice', () => {
    expect(flippedTheme('dark', false)).toBe('light');
    expect(flippedTheme('light', true)).toBe('dark');
    expect(flippedTheme('auto', true)).toBe('light');
    expect(flippedTheme('auto', false)).toBe('dark');
  });
  it('ambient light is on unless "off" is stored (or storage throws: on)', () => {
    expect(storedAmbient(() => null)).toBe(true);
    expect(storedAmbient(() => 'on')).toBe(true);
    expect(storedAmbient(() => 'off')).toBe(false);
    expect(storedAmbient(() => 'Off')).toBe(true);
    expect(
      storedAmbient(() => {
        throw new Error('storage unavailable');
      }),
    ).toBe(true);
  });
});
