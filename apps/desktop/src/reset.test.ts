// @vitest-environment jsdom
import { afterEach, expect, it } from 'vitest';
import { FULL_RESET } from './session';
import { openTerminal, parsed, type DomTerminal } from './testing/dom-terminal';

let open: DomTerminal | null = null;
afterEach(() => open?.dispose());

it("FULL_RESET shows the cursor again (xterm.js's RIS alone leaves it hidden)", async () => {
  open = openTerminal();
  const { term } = open;
  const replies: string[] = [];
  term.onData((d) => replies.push(d));
  term.write(`\x1b[?25l${FULL_RESET}\x1b[?25$p`); // hide it, reset, then ask (DECRQM 25)
  await parsed(term);
  expect(replies).toEqual(['\x1b[?25;1$y']); // 1: set, the cursor is visible
});
