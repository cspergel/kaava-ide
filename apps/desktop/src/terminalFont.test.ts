import { describe, expect, it } from 'vitest';
import { FALLBACK_FONT, cssFamily, fontLabel, fontOptions, isTerminalFont, sameFont, type TerminalFont } from './terminalFont';

const font = (over: Partial<TerminalFont> = {}): TerminalFont => ({ face: 'Cascadia Code', sizePt: 11, sizePx: 11 * (96 / 72), weight: 400, lineHeight: 1, profile: 'PowerShell', ...over });

describe('the terminal font from Windows Terminal', () => {
  it('a reply is a font only with every field of the right type and range', () => {
    expect(isTerminalFont(font())).toBe(true);
    expect(isTerminalFont(FALLBACK_FONT)).toBe(true);
    expect(isTerminalFont({ port: 1, token: 'tok' }), 'another command’s reply').toBe(false);
    expect(isTerminalFont(null)).toBe(false);
    expect(isTerminalFont(font({ face: ' ' }))).toBe(false);
    expect(isTerminalFont(font({ sizePx: 0 }))).toBe(false);
    expect(isTerminalFont(font({ sizePx: Number.NaN }))).toBe(false);
    expect(isTerminalFont(font({ weight: 1000 }))).toBe(false);
    expect(isTerminalFont(font({ lineHeight: 5 }))).toBe(false);
    expect(isTerminalFont({ ...font(), profile: 3 })).toBe(false);
  });

  it('the CSS family quotes each of WT’s faces and ends with Kaava’s fallbacks, once each', () => {
    expect(cssFamily('JetBrains Mono')).toBe('"JetBrains Mono", "Cascadia Mono", "Consolas", monospace');
    expect(cssFamily('Cascadia Code, Segoe UI Emoji')).toBe('"Cascadia Code", "Segoe UI Emoji", "Cascadia Mono", "Consolas", monospace');
    expect(cssFamily('Cascadia Mono')).toBe('"Cascadia Mono", "Consolas", monospace');
    expect(cssFamily('Bad"Name\\')).toBe('"BadName", "Cascadia Mono", "Consolas", monospace');
  });

  it('xterm.js gets the face, the size in pixels, the weight and the line height', () => {
    expect(fontOptions(font({ sizePx: 18, weight: 600, lineHeight: 1.2 }))).toEqual({ fontFamily: cssFamily('Cascadia Code'), fontSize: 18, fontWeight: 600, lineHeight: 1.2 });
    expect(fontOptions(FALLBACK_FONT)).toEqual({ fontFamily: '"Cascadia Mono", "Consolas", monospace', fontSize: 16, fontWeight: 400, lineHeight: 1 });
  });

  it('the same font is not applied twice; a change of face, size, weight or line height is a change', () => {
    expect(sameFont(font(), font({ profile: 'Other' }))).toBe(true);
    for (const over of [{ face: 'X' }, { sizePx: 20 }, { weight: 700 }, { lineHeight: 1.1 }]) expect(sameFont(font(), font(over))).toBe(false);
  });

  it('Customize says where the font came from', () => {
    expect(fontLabel(font())).toBe('Cascadia Code, 11 pt · from Windows Terminal (PowerShell)');
    expect(fontLabel(font({ sizePt: 10.5 }))).toBe('Cascadia Code, 10.5 pt · from Windows Terminal (PowerShell)');
    expect(fontLabel(FALLBACK_FONT)).toBe("Cascadia Mono, 12 pt · Windows Terminal's default");
  });
});
