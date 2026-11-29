// The words a staged mockup brings into a prompt (docs/plans/2026-11-29-change-requests-and-mockups.md,
// §4.1, §4.2 and "Decided 2026-11-29"): shared by the Chief of Staff's prompts (state/cosPrompts.ts)
// and the change-request prompt (state/changes.ts), small so neither chunk carries the other. Pure.

/** A staged file as a prompt names it (the inbox's path, its screen, the screen it replaces, its sha256). */
export interface Attachment {
  path: string;
  screen: string;
  sha256: string;
  replaces?: string;
}

/** The folder part of a path (its last `\` or `/` kept). */
const dirOf = (p: string): string => p.slice(0, Math.max(p.lastIndexOf('\\'), p.lastIndexOf('/')) + 1);

/**
 * The staged files, short (the prompt stays under 3 000 characters with 10, §4.2): their folder once
 * (Kaava's inbox), then each file's name, screen, the screen it replaces and its sha256's first 12
 * hex: "in C:\…\inbox\p-3f2a\: 20261129-140200-a1b2c3d4.png (themes, replaces themes, sha256 a1b2c3d4e5f6…)".
 */
export function attachmentsText(a: readonly Attachment[]): string {
  const dir = a.length > 0 && a.every((x) => dirOf(x.path) === dirOf(a[0].path)) ? dirOf(a[0].path) : '';
  const each = a.map((x) => `${x.path.slice(dir.length)} (${x.screen}${x.replaces ? `, replaces ${x.replaces}` : ''}, sha256 ${x.sha256.slice(0, 12)}…)`).join('; ');
  return dir ? `in ${dir}: ${each}` : each;
}

/** A `kaava-mockups` index block's shape (§3.3). */
export const MOCKUPS_EXAMPLE = '{"v": 1, "mockups": [{"screen": "…", "file": "mockups/YYYY-MM-DD-….png", "added": "YYYY-MM-DD", "change": "C1", "source": "chatgpt"}]}';

/** The lead's feasibility line ("Decided 2026-11-29"): before any ticket is built on a new mockup. */
export const FEASIBILITY = 'Before a ticket is built on a new mockup, judge its feasibility here in one `feasibility` line: "id" F<n>, "screen", "mockup", "criteria" (effort, platform, states, assets, design_system: each a "name", a "score" 1-5 and a one-line "reason") and "gaps"; a low score is a `look_question` with the gaps.';

/** LOOK_NOWHERE's variant when the goal has mockups attached (the change-requests plan, §4). */
export const LOOK_NOWHERE_ATTACHED = 'Look nothing up outside this project, except the attached files named below.';

/** The rule the mockups bring (the change-requests plan, §4.1): every brief says the mockup decides the look. */
export const MOCKUPS_RULE = (root: string): string =>
  `Mockups. The mockups are the source of truth for the look: layout, spacing, colour, type, icons and copy as shown. Don't redesign them, don't "improve" them, and don't ask Claude to make new ones. Point the spec's \`## Mockups\` section and each ticket's \`mockups\` at the screens. When an implementer can't match something, have its team lead write a \`look_question\` line and stop that ticket until I answer. Have each implementer of a ticket with mockups save a shot of each screen it touched into ${root}/shots/ as \`<screen>.<ticket>.<YYYYMMDD-HHMM>.png\`, using the project's own tools, and ask me before installing anything for it.`;

/** The goal folders whose goal has mockups (staged at its start, this window): their build prompt carries MOCKUPS_RULE. */
export const withMockups = new Set<string>();

/** Where the lead copies the attached files at Confirm (§2.1 step 4, §3.3). */
export const copyTo = (root: string): string => `copy them into ${root}/mockups/ as \`YYYY-MM-DD-<screen>.<ext>\` and write ${root}/mockups/index.md with a \`\`\`kaava-mockups block: ${MOCKUPS_EXAMPLE}`;

/** §4.1: the interview's Mockups paragraph, for the files staged at the goal's start. */
export function mockupsParagraph(attachments: readonly Attachment[], root = 'docs/cos'): string {
  return `${MOCKUPS_RULE(root)} Attachments: ${attachmentsText(attachments)}. Read them now; at Confirm, ${copyTo(root)}.`;
}
