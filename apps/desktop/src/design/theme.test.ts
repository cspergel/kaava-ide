import { describe, expect, it } from 'vitest';
import { storedTheme } from './theme';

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
