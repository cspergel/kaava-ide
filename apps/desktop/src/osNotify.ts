// The Windows notification's words (the review cards plan, Task 9; Part B §B2.3, Minimal): "Kaava"
// and "App · S02 Done" or "App · S03 needs you", the project's name, the tab's chip and its state
// only; never a prompt, a reply, a title, a path or screen text.
//
// The notification itself is the supervisor's since 2026-11-28 ("Decided 2026-11-28": option B,
// crates/kaava-supervisor/src/notify/toast.rs, with notify/words.rs's `minimal`, which reads the
// same fixtures/push_words.json), so it shows while the window is closed. What is left here is
// these words, for the phone (apps/phone/src/shared.ts) and the parity tests: no timer, no call.

type Kind = 'done' | 'needsYou';

/** Minimal content (B2.3): the project, the chip and the state. */
export function minimal(project: string, chip: number, kind: Kind): { title: string; body: string } {
  const tab = `S${String(chip).padStart(2, '0')}`;
  return { title: 'Kaava', body: `${project} · ${tab} ${kind === 'done' ? 'Done' : 'needs you'}` };
}

/** What a Needs you waits for (kaava-ipc's `PushWait`), from Claude's `waitingFor`. */
export type Wait = 'permission' | 'question' | 'dialog';

/** The longest tool name a push may carry (kaava-ipc's `MAX_PUSH_TOOL`). */
export const MAX_TOOL = 24;

const TOOL = /^[A-Za-z0-9_:]{1,24}$/;

/** A tool name the words may name: 1 to 24 ASCII letters, digits, `_` and `:` (kaava-ipc's `push_tool_ok`). */
export function toolOk(name: string): boolean {
  return TOOL.test(name);
}

/** Claude's `waitingFor` as a kind: "permission prompt", "input needed", anything else a dialog. */
export function waitOf(waiting: string | null | undefined): Wait | null {
  if (waiting === null || waiting === undefined) return null;
  const w = waiting.trim();
  return w === 'permission prompt' ? 'permission' : w === 'input needed' ? 'question' : 'dialog';
}

/**
 * A Needs you's words (the ACP plan's §2.7, phone approvals; notify/words.rs's `needs_you`, held to
 * the same fixtures/push_words.json `needs` cases): a permission prompt names the tool ("App · S03
 * needs you · Bash"), a question says so ("App · S04 has a question"), anything else "needs you".
 * A tool name of another shape is left out. Never the command.
 */
export function needsYou(
  project: string,
  chip: number | null,
  waiting: string | null | undefined,
  tool: string | null | undefined,
): { title: string; body: string; kind: Wait | null; tool: string | null } {
  const tab = chip === null ? 'a tab' : `S${String(chip).padStart(2, '0')}`;
  const kind = waitOf(waiting);
  const named = kind === 'permission' && typeof tool === 'string' && toolOk(tool) ? tool : null;
  const state = kind === 'question' ? 'has a question' : named ? `needs you · ${named}` : 'needs you';
  return { title: 'Kaava', body: `${project} · ${tab} ${state}`, kind, tool: named };
}
