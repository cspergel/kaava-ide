import { describe, expect, it } from 'vitest';
import { linkToOpen } from './links';

const ctrl = { ctrlKey: true };
const plain = { ctrlKey: false };

describe('linkToOpen: Ctrl+click opens a link in the default browser, as in Windows Terminal', () => {
  it('opens an http or https link on Ctrl+click', () => {
    expect(linkToOpen(ctrl, 'https://example.com/a?b=c#d')).toBe('https://example.com/a?b=c#d');
    expect(linkToOpen(ctrl, 'http://localhost:3000/')).toBe('http://localhost:3000/');
  });

  it('does nothing on a plain click (that selects text, or goes to the app)', () => {
    expect(linkToOpen(plain, 'https://example.com/')).toBeNull();
  });

  it('never opens anything but http and https, even with Ctrl', () => {
    for (const uri of ['file:///C:/Windows/System32/calc.exe', 'javascript:alert(1)', 'ms-settings:privacy', 'mailto:a@b.c', 'C:\\Windows', 'not a url']) {
      expect(linkToOpen(ctrl, uri), uri).toBeNull();
    }
  });

  it('opens the URL as parsed, so an OSC 8 target cannot smuggle in whitespace or control characters', () => {
    expect(linkToOpen(ctrl, 'https://example.com/a b')).toBe('https://example.com/a%20b');
    expect(linkToOpen(ctrl, ' https://example.com/\n')).toBe('https://example.com/');
  });
});
