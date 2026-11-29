// The push words' one golden (PA1; the ACP plan's §2.7): fixtures/push_words.json's cases, which
// notify/words.rs's tests read too, so the PC's push and these words can't drift apart.
import { describe, expect, it } from 'vitest';
import words from '../../../crates/kaava-ipc/fixtures/push_words.json';
import { minimal, needsYou, toolOk, waitOf } from './osNotify';

describe('the push words', () => {
  it('a Done or a Needs you says the project, the chip and the state', () => {
    for (const c of words.words.filter((w) => w.desktop)) expect(minimal(c.project, c.chip!, c.kind as 'done' | 'needsYou').body).toBe(c.body);
  });

  it('a Needs you names the tool for a permission, says a question, and leaves out a tool name of another shape', () => {
    expect(words.needs.length).toBeGreaterThanOrEqual(8);
    for (const c of words.needs) {
      const got = needsYou(c.project, c.chip, c.waiting, c.tool);
      expect([c.about, got.body, got.kind, got.tool]).toEqual([c.about, c.body, c.kind, c.sent_tool]);
    }
  });

  it('the tool rule and the kinds at their edges', () => {
    expect(toolOk('a'.repeat(24))).toBe(true);
    expect(toolOk('a'.repeat(25))).toBe(false);
    for (const bad of ['', 'Bash x', 'Ba​sh', 'Ba‮sh', 'Wéb', 'a/b', 'a.b']) expect(toolOk(bad)).toBe(false);
    expect([waitOf('permission prompt'), waitOf('input needed'), waitOf('plan approval'), waitOf(null)]).toEqual(['permission', 'question', 'dialog', null]);
  });
});
