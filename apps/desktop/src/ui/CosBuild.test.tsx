// @vitest-environment jsdom
// The Chief of Staff's build step (ui/CosBuild.tsx; the plan's "E2E run 2 fixes"): Claude loads
// agent files only at a session's start, so after an Approve while the lead runs, the build prompt
// waits for **Load the team**: an in-page question, the lead's tab ended on the user's click, its
// conversation resumed (Kaava's Resume, `resume_agent`), and only then the build prompt's fill.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { connectRuns, runsLink } from '../runs';
import { byRole, mount } from '../testing/render';
import { world } from '../testing/status-world';
import { CosBuild, stepOf } from './CosBuild';

let unmount: (() => void) | null = null;
afterEach(() => {
  unmount?.();
  unmount = null;
  runsLink.files.value = null;
  connectRuns(null, []);
});

describe('stepOf', () => {
  it('fills at once with no Approve, and after one only for a lead resumed since', () => {
    expect(stepOf(undefined, { alive: true, state: 'idle' }, undefined)).toBe('fill');
    expect(stepOf(100, undefined, undefined)).toBe('fill');
    expect(stepOf(100, { alive: true, state: 'working' }, undefined)).toBe('reload');
    expect(stepOf(100, { alive: true, state: 'idle' }, 50)).toBe('reload'); // resumed before the Approve: no files then
    expect(stepOf(100, { alive: false }, undefined)).toBe('resume');
    expect(stepOf(100, { alive: true, state: 'starting' }, 150)).toBe('starting');
    expect(stepOf(100, { alive: true, state: 'idle' }, 150)).toBe('fill');
  });

  // E2E run 3: a new goal's lead saw Load the team before its own Approve (the project's previous
  // goal's Approve counted). Only an Approve since the lead was picked for this goal does.
  it("counts only this goal's Approve: one before the lead was picked is another goal's", () => {
    expect(stepOf(100, { alive: true, state: 'idle' }, undefined, 200)).toBe('fill');
    expect(stepOf(200, { alive: true, state: 'idle' }, undefined, 200)).toBe('reload');
    expect(stepOf(250, { alive: false }, undefined, 200)).toBe('resume');
  });

  it("shows no Load the team for a new goal's lead before its own Approve", () => {
    const w = world({ App: [2] });
    connectRuns(() => undefined, ['playbooks']);
    const project = w.key('App');
    runsLink.files.value = { type: 'agent_files', project: 'C:\\Work\\App', writes: [{ at: Date.now() - 60_000 }] } as never;
    w.store.cos.setLeads(project, [{ lead: 'kaava-lead', session_id: 2, picked: Date.now() - 1000 }]);
    const m = mount(<CosBuild store={w.store} actions={w.actions} project={project} folder="C:\Work\App" lead={2} disabled={false} fill={vi.fn()} />);
    unmount = m.unmount;
    expect(m.root.textContent).not.toContain('Load the team');
    expect(byRole(m.root, 'button', 'Fill the build prompt')).toHaveLength(1);
  });
});

describe('Load the team', () => {
  it('asks in the page, ends the lead on the click, resumes its conversation, then fills the build prompt for the resumed tab', () => {
    const w = world({ App: [2] });
    const sent: Array<Record<string, unknown>> = [];
    connectRuns((m) => sent.push(m as never), ['playbooks']);
    const project = w.key('App');
    w.store.cos.setLeads(project, [{ lead: 'kaava-lead', session_id: 2, key: 'k-old' }]);
    runsLink.files.value = { type: 'agent_files', project: 'C:\\Work\\App', writes: [{ at: Date.now() - 1000 }] } as never;
    const fill = vi.fn();
    const m = mount(<CosBuild store={w.store} actions={w.actions} project={project} folder="C:\Work\App" lead={2} disabled={false} fill={fill} />);
    unmount = m.unmount;
    expect(byRole(m.root, 'button', 'Fill the build prompt')).toEqual([]);
    expect(m.root.textContent).toContain('Claude loads agent files only when a session starts');
    byRole(m.root, 'button', "Load the team: restart the lead's conversation")[0].click();
    // The in-page question: nothing ended or sent yet.
    expect(m.root.querySelector('[role="alertdialog"]')?.textContent).toContain('Its current turn will end');
    expect(w.actions.kill).not.toHaveBeenCalled();
    byRole(m.root, 'button', 'Restart')[0].click();
    expect(w.actions.kill).toHaveBeenCalledWith(2);
    expect(sent).toEqual([]);
    // The tab ended: its conversation is resumed, once.
    w.store.sessions.value = w.store.sessions.peek().map((s) => ({ ...s, alive: false }));
    expect(sent).toEqual([{ type: 'resume_agent', session_id: 2, mode: 'resume' }]);
    expect(m.root.textContent).toContain('starting again');
    // The Resume came (main.ts tells the link): the new tab, then its first signals.
    w.store.cos.resumed(2, 5, 'k-new');
    w.store.sessions.value = [{ ...w.store.sessions.peek()[0], id: 5, key: 'k-new', alive: true }];
    expect(byRole(m.root, 'button', 'Fill the build prompt')).toEqual([]);
    w.feed({ type: 'spawned', session: 5, project, program: 'claude' }, { type: 'signals', session: 5, signals: { title: '✳ Claude Code', cursorHidden: false } });
    byRole(m.root, 'button', 'Fill the build prompt')[0].click();
    expect(fill).toHaveBeenCalledWith(5);
    expect(sent).toHaveLength(1);
  });

  it('resumes an ended lead without ending anything, after its question', () => {
    const w = world({ App: [2] });
    const sent: Array<Record<string, unknown>> = [];
    connectRuns((m) => sent.push(m as never), ['playbooks']);
    w.store.sessions.value = w.store.sessions.peek().map((s) => ({ ...s, alive: false }));
    runsLink.files.value = { type: 'agent_files', project: 'C:\\Work\\App', writes: [{ at: 1 }] } as never;
    const m = mount(<CosBuild store={w.store} actions={w.actions} project={w.key('App')} folder="C:\Work\App" lead={2} disabled={false} fill={vi.fn()} />);
    unmount = m.unmount;
    byRole(m.root, 'button', "Load the team: restart the lead's conversation")[0].click();
    byRole(m.root, 'button', 'Resume')[0].click();
    expect(w.actions.kill).not.toHaveBeenCalled();
    expect(sent).toEqual([{ type: 'resume_agent', session_id: 2, mode: 'resume' }]);
  });
});
