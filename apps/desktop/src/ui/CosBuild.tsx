// The Chief of Staff's build step in Team Builder (docs/plans/2026-11-28-chief-of-staff-teams.md,
// "E2E run 2 fixes"), its own lazy chunk (`CosBuild`), loaded only for a Chief of Staff team.
//
// **Why:** Claude Code reads agent files only when a session starts. The second E2E run (Claude
// Code 2.1.330, observed 2026-11-28) showed it: the lead, started before the Approve, answered
// "Agent type 'kaava-scout-1' not found" (the files were in the main checkout's and its own
// worktree's `.claude/agents/`), and once its conversation was resumed (a new process) every
// kaava-* role ran on its file's model. No hot reload: not from main's folder, not from its own.
//
// So after an Approve while the lead runs, the step is **Load the team**: one button, then an
// in-page question (its current turn will end), then Kaava's existing Resume of the lead's
// conversation (`claude --resume <id>`, the one allowed exception, never `--continue`): the tab is
// ended (the user's click, confirmed), and its conversation resumed where it was recorded (its own
// worktree, the supervisor's check). **The build prompt is filled only once the resumed lead is
// up.** Nothing is typed into a tab; the composer is filled, and the user's Enter sends it (R2).
// No timer: the tab's end and the Resume's arrival move it on.
import type { JSX } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { runsLink } from '../runs';
import { LEAD_NAME } from '../state/cosPrompts';
import type { ProjectKey } from '../state/projects';
import type { Actions, Store } from '../state/store';

export interface BuildProps {
  store: Store;
  actions: Actions;
  project: ProjectKey;
  /** The project's folder (the agent files' writes name it). */
  folder: string;
  /** The lead's tab as Team Builder knows it (the cos link comes first). */
  lead?: number;
  disabled: boolean;
  /** Fills the build prompt for tab `to` (Team Builder's). */
  fill: (to?: number) => void;
}

/** What the step offers: fill the build prompt, restart a running lead, resume an ended one, or wait for it. */
export type Step = 'fill' | 'reload' | 'resume' | 'starting';

/**
 * The step, pure (see the module notes): `approved`, the agent files' last Approve for the project
 * (not an Undo); `lead`, its tab now; `loaded`, when a Resume of it came up; `picked`, when the
 * sheet picked it for its goal: an Approve before then is another goal's (E2E run 3: Load the team
 * showed for a new goal's lead before its own Approve).
 */
export function stepOf(approved: number | undefined, lead: { alive: boolean; state?: string } | undefined, loaded: number | undefined, picked?: number): Step {
  if (approved === undefined || !lead || (picked !== undefined && approved < picked)) return 'fill';
  if (loaded !== undefined && loaded >= approved) return lead.alive && lead.state !== undefined && lead.state !== 'starting' ? 'fill' : lead.alive ? 'starting' : 'resume';
  return lead.alive ? 'reload' : 'resume';
}

export function CosBuild(p: BuildProps): JSX.Element {
  const { store, actions } = p;
  const [asking, setAsking] = useState(false);
  const [ending, setEnding] = useState<number | null>(null);
  /** The Resume was sent for this tab: waiting for it to come up (a refusal: main.ts says why; Try again). */
  const [sent, setSent] = useState<number | null>(null);
  const link = store.cos.leads(p.project).find((l) => l.lead === LEAD_NAME);
  const id = link?.session_id ?? p.lead;
  const tab = store.sessions.value.find((s) => s.id === id);
  const files = runsLink.files.value as { type?: string; project?: string; writes?: Array<{ at: number; undoes?: number }> } | null;
  const w0 = files?.type === 'agent_files' && files.project === p.folder ? files.writes?.[0] : undefined;
  const approved = w0 && w0.undoes === undefined ? w0.at : undefined;
  const state = id === undefined ? undefined : store.status.value.sessions.get(id)?.state;
  const step = stepOf(approved, tab && { alive: tab.alive, ...(state ? { state } : {}) }, link?.loaded, link?.picked);
  // The lead ended on the user's confirmed click: its conversation is resumed (Kaava's Resume).
  useEffect(() => {
    if (ending === null || tab?.alive !== false || tab.id !== ending) return;
    setEnding(null);
    setSent(ending);
    runsLink.send?.({ type: 'resume_agent', session_id: ending, mode: 'resume' } as never);
  }, [ending, tab?.alive]);
  const restart = (): void => {
    setAsking(false);
    if (id === undefined) return;
    setEnding(id);
    if (tab?.alive) actions.kill(id);
  };
  if (step === 'fill')
    return (
      <button type="button" class="btn btn-quiet" disabled={p.disabled} title="Puts the lead's build prompt in the composer (after you approve the agent files): your Enter sends it" onClick={() => p.fill(id)}>
        Fill the build prompt
      </button>
    );
  if (step === 'starting' || ending !== null || (sent !== null && sent === id))
    return (
      <span class="st-note">
        {"The lead's conversation is starting again; the build prompt comes once it is up."}
        {sent !== null && sent === id && (
          <button type="button" class="btn" onClick={() => (setSent(null), setAsking(true))}>
            Try again
          </button>
        )}
      </span>
    );
  return asking ? (
    <span class="st-row" role="alertdialog" aria-label="Restart the lead's conversation">
      <span class="st-note">{step === 'reload' ? "Its current turn will end, then its conversation goes on in a new process (claude --resume, where it was recorded). Restart it?" : 'Resume its conversation where it was recorded (claude --resume)?'}</span>
      <button type="button" class="btn btn-quiet" onClick={restart}>
        {step === 'reload' ? 'Restart' : 'Resume'}
      </button>
      <button type="button" class="btn" onClick={() => setAsking(false)}>
        Cancel
      </button>
    </span>
  ) : (
    <>
      <span class="st-note">Claude loads agent files only when a session starts: the lead started before the Approve.</span>
      <button type="button" class="btn btn-quiet" onClick={() => setAsking(true)}>
        {"Load the team: restart the lead's conversation"}
      </button>
    </>
  );
}
