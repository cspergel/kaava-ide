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
