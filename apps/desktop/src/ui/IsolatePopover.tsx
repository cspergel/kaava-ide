// "Isolate this session" (the radar plan, Task 7; §2.4), in the lazy chunk `collision`: a popover,
// not a modal. It asks the supervisor for a plan (`isolate_check`), shows it (the rung, the worktree
// and its branch, the uncommitted files, the exact prompt, editable), and only on the user's click
// sends `isolate` with the prompt as the user left it. Kaava changes no file and runs no mutating
// git: the new session carries the edits itself, through that prompt. The move is confirmed by
// evidence (`isolated`: the new tab's link is in its worktree), never by the click.
import { signal } from '@preact/signals';
import { render, type JSX } from 'preact';
import { useRef } from 'preact/hooks';
import type { IsolateFile, IsolatePlanMsg, IsolateServerMsg, IsolateRefusal, IsolatePending } from '../state/radarActions';
import { isolateMsg } from '../state/radarActions';
import type { Rect } from '../state/store';
import type { SessionId } from '../state/status';
import { Popover } from './Popover';

/** What the popover needs of the app. */
export interface IsolateEnv {
  send(m: ReturnType<typeof isolateMsg.check> | ReturnType<typeof isolateMsg.isolate>): void;
  /** A session's name in words ("S03 · Claude"). */
  name(id: SessionId): string;
  /** The old session's own actions after the move (each a click): Interrupt it, close its tab. */
  interrupt?(id: SessionId): void;
  closeTab?(id: SessionId): void;
}

type Phase =
  | { at: 'checking' }
  | { at: 'plan'; plan: IsolatePlanMsg }
  | { at: 'refused'; reason: IsolateRefusal; detail?: string }
  | { at: 'starting'; plan: IsolatePlanMsg; started?: SessionId; receipt?: string; pending?: IsolatePending }
  | { at: 'isolated'; plan: IsolatePlanMsg; started: SessionId; branch: string };

interface Open {
  session: SessionId;
  anchor: Rect | null;
  env: IsolateEnv;
  phase: Phase;
}

/** The one open Isolate popover (tests read it). */
export const isolating = signal<Open | null>(null);

/** A refusal in words: what was checked, and that nothing was started. */
export const REFUSED: Record<IsolateRefusal, string> = {
  no_session: 'That session is gone.',
  not_claude: 'Only a Claude tab can be isolated.',
  ended: 'It has ended: Resume it first.',
  not_linked: "It isn't linked to a conversation, so there's no brief to hand over.",
  isolated: 'It already works in its own copy.',
  not_a_repo: "Its folder is in no git repository, so there's no worktree to make.",
  network: 'The repository is in a network folder, where worktrees break.',
  synced: 'The repository is in a folder OneDrive or Dropbox syncs, which breaks worktrees.',
  too_long: "Its worktree's folder would be too long for the repository's own paths.",
  no_name: 'Every worktree name for it is taken.',
  stale: 'Something changed since the plan was made: check again.',
  no_rung: "There's no way to isolate it now.",
};

/** Why the move isn't confirmed yet, in words. */
export const PENDING: Record<IsolatePending, string> = {
  starting: 'The new session is starting; Kaava confirms the move once its folder is seen in the worktree.',
  not_linked: "The new session never linked to a conversation, so Kaava can't confirm the move.",
  elsewhere: "The new session is working outside its worktree, so it isn't isolated. Look at its tab.",
  ended: 'The new session ended before it was seen in its worktree.',
};

/** Opens the popover for `session` and asks for its plan. */
export function openIsolate(session: SessionId, anchor: Rect | null, env: IsolateEnv): void {
  isolating.value = { session, anchor, env, phase: { at: 'checking' } };
  env.send(isolateMsg.check(session));
  draw();
}

/** A message for the popover (main.ts hands every `isolate_*` and `isolated` here, and receipts of its prompt). */
export function isolateTake(m: IsolateServerMsg | { type: 'receipt'; id: string; session_id: SessionId; state: string }): void {
  const o = isolating.peek();
  if (!o) return;
  const p = o.phase;
  let next: Phase | null = null;
  switch (m.type) {
    case 'isolate_plan':
      if (m.session_id === o.session && p.at === 'checking') next = { at: 'plan', plan: m };
      break;
    case 'isolate_refused':
      if (m.session_id === o.session && (p.at === 'checking' || p.at === 'starting')) next = { at: 'refused', reason: m.reason, ...(m.detail ? { detail: m.detail } : {}) };
      break;
    case 'isolate_pending':
      if (m.session_id === o.session && p.at === 'starting') next = { ...p, pending: m.reason, ...(m.new_session_id !== undefined ? { started: m.new_session_id } : {}) };
      break;
    case 'isolated':
      if (m.session_id === o.session && p.at === 'starting') next = { at: 'isolated', plan: p.plan, started: m.new_session_id, branch: m.branch };
      break;
    case 'receipt':
      if (p.at === 'starting' && m.id === promptId(p.plan)) next = { ...p, started: m.session_id, receipt: m.state };
      break;
  }
  if (next) {
    isolating.value = { ...o, phase: next };
    draw();
  }
}

/** The composer id the supervisor gives the prompt's receipts. */
export const promptId = (plan: IsolatePlanMsg): string => `isolate-${plan.plan_id}`;

let host: HTMLElement | null = null;
function draw(): void {
  if (!host || !host.isConnected) {
    host = document.createElement('div');
    host.className = 'coll-isolate';
    (document.getElementById('overlays') ?? document.body).append(host);
  }
  render(isolating.peek() ? <IsolatePopover /> : null, host);
}
function close(): void {
  isolating.value = null;
  draw();
}

/** The uncommitted files, "only this session" then "also another's". */
function Files({ files, name }: { files: IsolateFile[]; name: (id: SessionId) => string }): JSX.Element {
  if (files.length === 0) return <div class="menu-note">No uncommitted edits of its were seen.</div>;
  const shared = files.filter((f) => (f.also_by ?? []).length > 0);
  const own = files.filter((f) => (f.also_by ?? []).length === 0);
  return (
    <ul class="iso-files">
      {own.map((f) => <li key={f.path}>{f.path} <span class="hint">(only this session)</span></li>)}
      {shared.map((f) => (
        <li key={f.path}>
          {f.path} <span class="hint">{`(also edited by ${(f.also_by ?? []).map(name).join(', ')}: it stays in the shared copy too)`}</span>
        </li>
      ))}
    </ul>
  );
}

export function IsolatePopover(): JSX.Element | null {
  const o = isolating.value;
  const text = useRef<HTMLTextAreaElement>(null);
  if (!o) return null;
  const who = o.env.name(o.session);
  const p = o.phase;
  const body = ((): JSX.Element => {
    switch (p.at) {
      case 'checking':
        return <div class="menu-note">Checking whether it can be isolated…</div>;
      case 'refused':
        return (
          <>
            <div class="menu-note">{`Not isolated: ${REFUSED[p.reason]}`}</div>
            {p.detail && <div class="menu-foot">{p.detail}</div>}
            <div class="coll-ask-acts">
              <button type="button" class="btn btn-ghost" data-autofocus onClick={close}>
                OK
              </button>
            </div>
          </>
        );
      case 'plan': {
        const plan = p.plan;
        return (
          <>
            <div class="menu-note">{`It moves into its own copy: ${plan.folder}, on branch ${plan.branch}${plan.base ? `, from ${plan.base.slice(0, 7)}` : ''}.`}</div>
            <div class="menu-note">{`How: a new session starts there and is handed ${who}'s brief. ${who} keeps running as it is; you can interrupt it or close it after.`}</div>
            <div class="menu-note">Its uncommitted edits in the shared copy:</div>
            <Files files={plan.files} name={o.env.name} />
            <div class="menu-note">The new session will be asked to bring them over. Kaava changes no files itself. The prompt it will get (you can edit it):</div>
            <textarea ref={text} class="iso-prompt" rows={8} aria-label="The prompt the new session will get" defaultValue={plan.prompt} />
            <div class="coll-ask-acts">
              <button type="button" class="btn btn-ghost" onClick={close}>
                Cancel
              </button>
              <button
                type="button"
                class="btn"
                data-autofocus
                onClick={() => {
                  const prompt = text.current?.value ?? plan.prompt;
                  if (!prompt.trim()) return;
                  o.env.send(isolateMsg.isolate(o.session, plan.plan_id, prompt));
                  isolating.value = { ...o, phase: { at: 'starting', plan } };
                  draw();
                }}
              >
                {`Isolate ${who}`}
              </button>
            </div>
          </>
        );
      }
      case 'starting':
        return (
          <>
            <div class="menu-note">{p.started === undefined ? 'Starting the new session…' : `${o.env.name(p.started)} started in ${p.plan.folder}.`}</div>
            <div class="menu-note">{p.receipt === 'sent' ? 'Its prompt was sent.' : 'Its prompt waits until it is ready at its prompt.'}</div>
            <div class="menu-note">{p.pending ? PENDING[p.pending] : `${who} hasn't moved yet: the new session may still be starting.`}</div>
            <div class="coll-ask-acts">
              <button type="button" class="btn btn-ghost" onClick={close}>
                Close
              </button>
            </div>
          </>
        );
      case 'isolated':
        return (
          <>
            <div class="menu-note">{`${who}'s work goes on in ${o.env.name(p.started)}, in its own copy on ${p.branch}.`}</div>
            <div class="menu-note">{`${who} itself is still running in the shared copy. Interrupt it, or close its tab, when you're ready.`}</div>
            <div class="coll-ask-acts">
              {o.env.interrupt && (
                <button type="button" class="btn btn-quiet" onClick={() => o.env.interrupt!(o.session)}>
                  {`Interrupt ${who}`}
                </button>
              )}
              {o.env.closeTab && (
                <button type="button" class="btn btn-quiet" onClick={() => (close(), o.env.closeTab!(o.session))}>
                  {`Close ${who}`}
                </button>
              )}
              <button type="button" class="btn btn-ghost" data-autofocus onClick={close}>
                Done
              </button>
            </div>
          </>
        );
    }
  })();
  return (
    <Popover anchor={o.anchor} role="dialog" label={`Isolate ${who}?`} class="menu coll-ask iso-pop" trigger="isolate" onClose={close}>
      <div class="menu-title">{`Isolate ${who}?`}</div>
      {body}
    </Popover>
  );
}
