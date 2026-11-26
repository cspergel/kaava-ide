// @vitest-environment jsdom
// The Isolate popover (the radar plan, Task 7; §2.4): it asks for the plan, shows the folder, the
// branch, the files grouped (only this session, also another's) and the prompt, editable; only its
// click sends `isolate`, with the prompt as the user left it; a refusal is named; and "isolated" is
// shown only from the supervisor's evidence, never from the click or a receipt.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/radar_actions_msgs.json';
import type { IsolatePlanMsg, IsolateServerMsg } from '../state/radarActions';
import { byRole } from '../testing/render';
import { PENDING, REFUSED, isolateTake, isolating, openIsolate } from './IsolatePopover';

const server = <T,>(name: string): T => fixtures.server.find((f) => f.name === name)!.json as T;
const name = (id: number): string => `S0${id} · Claude`;

function open() {
  const overlays = document.createElement('div');
  overlays.id = 'overlays';
  document.body.append(overlays);
  const sent: unknown[] = [];
  const env = { send: (m: unknown) => sent.push(m), name, interrupt: vi.fn(), closeTab: vi.fn() };
  openIsolate(3, null, env);
  const pop = (): HTMLElement => overlays.querySelector<HTMLElement>('[role="dialog"]')!;
  return { sent, env, pop };
}

afterEach(() => {
  isolating.value = null;
  document.body.innerHTML = '';
});

describe('the Isolate popover', () => {
  it('asks for the plan only, then shows it whole, the files grouped', () => {
    const { sent, pop } = open();
    expect(sent).toEqual([{ type: 'isolate_check', session_id: 3 }]);
    expect(pop().textContent).toContain('Checking');
    isolateTake(server<IsolatePlanMsg>('isolate_plan'));
    const text = pop().textContent!;
    expect(text).toContain('C:\\Work\\App\\.claude\\worktrees\\kaava-s03, on branch worktree-kaava-s03, from a1b2c3d');
    expect(text).toContain('C:\\Work\\App\\src\\reader\\tests.ts (only this session)');
    expect(text).toContain('C:\\Work\\App\\src\\reader\\progress.ts (also edited by S02 · Claude: it stays in the shared copy too)');
    expect(text).toContain('Kaava changes no files itself.');
    expect(pop().querySelector('textarea')!.value).toBe("You're continuing the work of another Claude Code session (S03).");
    expect(sent.length).toBe(1);
  });

  it('sends `isolate` on its click only, with the prompt as edited; Cancel sends nothing', () => {
    let o = open();
    isolateTake(server<IsolatePlanMsg>('isolate_plan'));
    byRole(o.pop(), 'button', 'Cancel')[0].click();
    expect(o.sent.length).toBe(1);
    document.body.innerHTML = '';
    o = open();
    isolateTake(server<IsolatePlanMsg>('isolate_plan'));
    o.pop().querySelector('textarea')!.value = 'carry src/a.rs over, please';
    byRole(o.pop(), 'button', 'Isolate S03 · Claude')[0].click();
    expect(o.sent.at(-1)).toEqual({ type: 'isolate', session_id: 3, plan_id: '3-0', prompt: 'carry src/a.rs over, please' });
    // An emptied prompt sends nothing (the boundary).
    document.body.innerHTML = '';
    o = open();
    isolateTake(server<IsolatePlanMsg>('isolate_plan'));
    o.pop().querySelector('textarea')!.value = '   ';
    byRole(o.pop(), 'button', 'Isolate S03 · Claude')[0].click();
    expect(o.sent.length).toBe(1);
  });

  it('names a refusal, and never says isolated before the evidence', () => {
    const r = open();
    isolateTake(server<IsolateServerMsg>('isolate_refused'));
    expect(r.pop().textContent).toContain(`Not isolated: ${REFUSED.synced}`);
    document.body.innerHTML = '';
    const o = open();
    isolateTake(server<IsolatePlanMsg>('isolate_plan'));
    byRole(o.pop(), 'button', 'Isolate S03 · Claude')[0].click();
    // A receipt `sent` is no evidence; nor is pending.
    isolateTake({ type: 'receipt', id: 'isolate-3-0', session_id: 5, state: 'sent' });
    expect(o.pop().textContent).toContain('Its prompt was sent.');
    expect(o.pop().textContent).toContain("S03 · Claude hasn't moved yet");
    isolateTake(server<IsolateServerMsg>('isolate_pending'));
    expect(o.pop().textContent).toContain(PENDING.elsewhere);
    expect(o.pop().textContent).not.toContain("work goes on in");
    // The evidence: then, and only then, isolated; the old session is offered Interrupt and Close.
    isolateTake(server<IsolateServerMsg>('isolated'));
    expect(o.pop().textContent).toContain("S03 · Claude's work goes on in S05 · Claude, in its own copy on worktree-kaava-s03.");
    expect(o.env.interrupt).not.toHaveBeenCalled();
    expect(o.env.closeTab).not.toHaveBeenCalled();
    byRole(o.pop(), 'button', 'Interrupt S03 · Claude')[0].click();
    expect(o.env.interrupt).toHaveBeenCalledWith(3);
  });

  it("ignores another session's plan and a receipt of another message", () => {
    const o = open();
    isolateTake({ ...server<IsolatePlanMsg>('isolate_plan'), session_id: 4 });
    expect(o.pop().textContent).toContain('Checking');
    isolateTake(server<IsolatePlanMsg>('isolate_plan'));
    byRole(o.pop(), 'button', 'Isolate S03 · Claude')[0].click();
    isolateTake({ type: 'receipt', id: 'm1', session_id: 5, state: 'sent' });
    expect(o.pop().textContent).toContain('Starting the new session');
  });
});
