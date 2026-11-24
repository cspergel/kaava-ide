// The theme on <html data-theme>: dark (the default), light, or auto (follows Windows). The
// generated tokens.css holds both palettes; nothing else knows a colour.

export type Theme = 'dark' | 'light' | 'auto';

/** The theme stored under `kaava.theme`, read by `read`; dark when none, another value, or no storage. */
export function storedTheme(read: () => string | null): Theme {
  let v: string | null = null;
  try {
    v = read();
  } catch {
    /* storage unavailable */
  }
  return v === 'light' || v === 'auto' || v === 'dark' ? v : 'dark';
}

/** The theme on screen: auto is what Windows asks for (`prefers-color-scheme`), the others themselves. */
export function shownTheme(theme: Theme, osDark: boolean): 'dark' | 'light' {
  return theme === 'auto' ? (osDark ? 'dark' : 'light') : theme;
}

/** The top bar's theme button: the other of the theme on screen, chosen explicitly (Auto is in Customize). */
export function flippedTheme(theme: Theme, osDark: boolean): 'dark' | 'light' {
  return shownTheme(theme, osDark) === 'dark' ? 'light' : 'dark';
}

/** Ambient light (the sidebar's static warm light), stored under `kaava.ambient`: on unless "off". */
export function storedAmbient(read: () => string | null): boolean {
  try {
    return read() !== 'off';
  } catch {
    return true;
  }
}
