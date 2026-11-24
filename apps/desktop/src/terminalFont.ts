// The terminal's font, from the user's Windows Terminal profile (lib.rs `terminal_font`, which
// reads WT's settings read-only: wt_font.rs). Pure: what a reply means, the CSS family it becomes,
// and the words Customize shows. main.ts applies it to every terminal.

/** What `terminal_font` replies (wt_font.rs `TerminalFont`). */
export interface TerminalFont {
  face: string;
  sizePt: number;
  sizePx: number;
  weight: number;
  lineHeight: number;
  /** The WT profile it came from, or null: WT's own default (Cascadia Mono 12pt). */
  profile: string | null;
}

/** Windows Terminal's default, which Kaava uses until (and unless) WT's settings say otherwise. */
export const FALLBACK_FONT: TerminalFont = { face: 'Cascadia Mono', sizePt: 12, sizePx: 16, weight: 400, lineHeight: 1, profile: null };

const num = (v: unknown, min: number, max: number): v is number => typeof v === 'number' && Number.isFinite(v) && v >= min && v <= max;

/** Whether a reply is a font (an older or failing build may answer something else, or nothing). */
export function isTerminalFont(v: unknown): v is TerminalFont {
  if (typeof v !== 'object' || v === null) return false;
  const f = v as Record<string, unknown>;
  return (
    typeof f.face === 'string' && f.face.trim() !== '' && num(f.sizePt, 1, 128) && num(f.sizePx, 1, 200) && num(f.weight, 100, 900) && num(f.lineHeight, 0.5, 3) && (f.profile === null || typeof f.profile === 'string')
  );
}

/** The CSS font family for xterm.js: WT's face (or comma-separated faces), each quoted, then Kaava's fallbacks. */
export function cssFamily(face: string): string {
  const faces = face
    .split(',')
    .map((f) => f.trim().replace(/["\\]/g, ''))
    .filter(Boolean);
  const all = [...faces, ...['Cascadia Mono', 'Consolas'].filter((f) => !faces.includes(f))];
  return `${all.map((f) => `"${f}"`).join(', ')}, monospace`;
}

/** xterm.js's options for the font. */
export function fontOptions(f: TerminalFont): { fontFamily: string; fontSize: number; fontWeight: number; lineHeight: number } {
  return { fontFamily: cssFamily(f.face), fontSize: f.sizePx, fontWeight: f.weight, lineHeight: f.lineHeight };
}

/** The same font (nothing to apply again). */
export function sameFont(a: TerminalFont, b: TerminalFont): boolean {
  return a.face === b.face && a.sizePx === b.sizePx && a.weight === b.weight && a.lineHeight === b.lineHeight;
}

/** Customize's line: "Cascadia Code, 11 pt · from your PowerShell profile in Windows Terminal". */
export function fontLabel(f: TerminalFont): string {
  const size = `${Number.isInteger(f.sizePt) ? f.sizePt : f.sizePt.toFixed(1)} pt`;
  return f.profile === null ? `${f.face}, ${size} · Windows Terminal's default` : `${f.face}, ${size} · from Windows Terminal (${f.profile})`;
}
