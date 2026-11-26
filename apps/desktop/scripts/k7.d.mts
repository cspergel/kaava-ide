// Types for k7.mjs (imported by src/k7.test.ts).
export interface Size {
  raw: number;
  gzip: number;
}
export interface Measure {
  /** `index-*.js`, gzip level 9, bytes. */
  mainJs: number;
  mainJsRaw: number;
  /** The main bundle and its static imports (Preact's shared chunk), gzip level 9. */
  firstLoad: number;
  /** `index-*.css`, bytes as built. */
  mainCss: number;
  /** `index-*.css` itself. */
  mainCssText: string;
  /** Each lazy chunk by name. */
  chunks: Record<string, Size>;
  sizes: Record<string, Size>;
  /** Each chunk's modules, repo-relative (`src/ui/Rail.tsx`). */
  modules: Record<string, string[]>;
  /** Each chunk's static imports, by chunk name. */
  statics: Record<string, string[]>;
}
export const BUDGETS: { mainJs: number; mainCss: number; chunks: Record<string, number>; chunk: number };
export function measure(): Promise<Measure>;
export function overBudget(m: Measure): string[];
export function kb(n: number): string;
