import { describe, expect, it } from 'vitest';
import { pasteText, rightClickAction } from './clipboard';

describe('pasteText: what a paste sends (keyboard, browser or right-click)', () => {
  it('filters as Windows Terminal does: newlines become CR, control characters go', () => {
    expect(pasteText('line 1\r\nline 2\nend\x1b[31m\x07')).toBe('line 1\rline 2\rend[31m');
  });

  it('pastes nothing for an empty or missing clipboard, or one with only control characters', () => {
    expect(pasteText('')).toBeNull();
    expect(pasteText(undefined)).toBeNull();
    expect(pasteText(null)).toBeNull();
    expect(pasteText('\x1b\x07')).toBeNull();
  });
});

describe("rightClickAction: Windows Terminal's default right-click", () => {
  const plain = { shiftKey: false };
  it('copies the selection when there is one', () => {
    expect(rightClickAction(plain, true, false)).toBe('copy');
  });

  it('pastes when nothing is selected', () => {
    expect(rightClickAction(plain, false, false)).toBe('paste');
  });

  it('leaves the click to the app when it has turned on mouse reporting', () => {
    expect(rightClickAction(plain, true, true)).toBe('app');
    expect(rightClickAction(plain, false, true)).toBe('app');
  });

  it('Shift takes the click back from the app, as in Windows Terminal and xterm.js', () => {
    expect(rightClickAction({ shiftKey: true }, false, true)).toBe('paste');
    expect(rightClickAction({ shiftKey: true }, true, true)).toBe('copy');
  });
});
