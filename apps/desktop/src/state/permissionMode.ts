// Claude's permission mode as Kaava shows it (the controller plan, M2.9; MC20): read from the
// tab's transcript by the supervisor (the Spy's lead), shown on the composer's To chips and the
// Build Map's owners, and never switched: the user changes it with Shift+Tab in the tab itself.
// Imported only by lazy chunks (the composer, the Build Map).

const WORD: Record<string, string> = { plan: 'plan mode', auto: 'auto mode', acceptEdits: 'accept edits', bypassPermissions: 'bypass permissions', dontAsk: "don't ask" };

/** The mode's words; none for Claude's default (its footer says nothing then) or none known yet. */
export function modeWord(mode: string | undefined): string | null {
  if (mode === undefined || mode === 'default') return null;
  return WORD[mode] ?? 'another mode';
}

/** Modes in which Claude may act without asking first: a "Plan first" message to one says so. */
export const actsAlone = (mode: string | undefined): boolean => mode === 'auto' || mode === 'acceptEdits' || mode === 'bypassPermissions' || mode === 'dontAsk';

/** The title that says how the mode is changed (never by Kaava). */
export const MODE_TITLE = "Claude's permission mode, from its transcript. Shift+Tab in its tab changes it; Kaava never does.";
