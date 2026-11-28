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
