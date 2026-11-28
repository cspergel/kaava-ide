// The in-page question (ui/Ask.tsx, its own chunk) for the tests: waits for it, reads it, answers it.
import { vi } from 'vitest';

/** The question on screen, if one is. */
export const shownAsk = (): HTMLElement | null => document.querySelector<HTMLElement>('#overlays .pop.ask');

/** Waits for a question (its chunk loads first) and gives its words, paragraphs joined by a blank line. */
export async function asked(): Promise<string> {
  const el = await vi.waitFor(() => shownAsk() ?? Promise.reject(new Error('no question shown')), { timeout: 3000, interval: 5 });
  return [...el.querySelectorAll('.ask-text p')].map((p) => p.textContent).join('\n\n');
}

/** Waits for a question and clicks OK or Cancel; `value` typed into its field first. Gives its words. */
export async function answer(choice: 'ok' | 'cancel', value?: string): Promise<string> {
  const words = await asked();
  const el = shownAsk()!;
  if (value !== undefined) {
    const field = el.querySelector<HTMLInputElement>('.ask-field')!;
    field.value = value;
  }
  el.querySelector<HTMLButtonElement>(`[data-ask="${choice}"]`)!.click();
  // Its re-render: this one gone (or the next one shown) before the test reads on.
  await new Promise((r) => setTimeout(r, 0));
  return words;
}
