// Team Builder's per-agent models, a short guided flow in a lazy chunk of its own ("Decided
// 2026-11-28 (the user): per-individual-subagent models and effort"; crates/kaava-ipc/src/agent_files.rs).
// Optional: a team that doesn't opt in keeps today's environment-only behaviour.
//
// 1. **What this does** and which files, before anything: one Claude Code subagent file per subagent
//    in the project's `.claude/agents/kaava/` (kept out of git), the lead's effort as the project's
//    `effortLevel`, `claude` started exactly as typed. "Use per-agent models" turns the per-subagent
//    pickers on in the tree; nothing is sent.
// 2. **Preview** asks the supervisor for the exact change (`agent_files_preview`): every file, its
//    full text line by line, and the settings change. Nothing is written.
// 3. **Approve**, one button, sends back the token and exactly the texts shown (`agent_files_write`);
//    the supervisor writes only if they are the preview's and every file is still as it was read.
// 4. **Undo** is a preview of the project's last write undone, then Approve: the files and the lead's
//    effortLevel that same Approve wrote, both back in one preview, all or nothing.
// 5. **Stop using them** keeps the files; while the effortLevel still holds the lead's effort
//    (`effort_back`), it offers a preview of only that put back.
// 6. **A Chief of Staff lead in its own worktree** (`lead`; the plan's E2E fixes, B3): the same files
//    for that worktree's `.claude/agents/kaava/` too, in the same preview (`mirror`), on the same
//    Approve and Undo: a session there sees new agent files only in its own folder.
//
// Its link and its words come in as props (types only from runs.ts): a lazy chunk never imports
// `@preact/signals`, the protocol, or the module that loads it. No timer.
import type { JSX } from 'preact';
import { useEffect } from 'preact/hooks';
import type { RunsLink, TeamSpec } from '../runs';
import { adoptCss } from './adopt-css';
import css from './agentFiles.css?inline';

interface Line {
  op: string;
  text: string;
}
interface FileChange {
  file: string;
  action: string;
  text: string;
  diff: Line[];
}
interface Preview {
  token: string;
  project: string;
  folder: string;
  files: FileChange[];
  unchanged?: string[];
  setting?: { file: string; diff: Line[] };
  setting_note?: string;
  undo?: number;
  git: string;
  mirror?: { folder: string; files: FileChange[]; unchanged?: string[] };
}
interface Write {
  id: number;
  files: string[];
  undoable?: boolean;
}

export interface Props {
  link: RunsLink;
  folder: string;
  spec: TeamSpec;
  /** The protection check found a shared working tree: each definition runs in a worktree of its own. */
  isolate: boolean;
  /** A Chief of Staff team's lead tab: its own worktree gets the same files. */
  lead?: number;
  onSpec: (s: TeamSpec) => void;
  onClose: () => void;
}

const ACTION: Record<string, string> = { create: 'new', replace: 'replaced', remove: 'removed' };
const isArr = Array.isArray;

function diffOf(lines: Line[], label: string): JSX.Element {
  return (
    <pre aria-label={label} data-diff>
      {lines.map((l, i) => (
        <span key={i} class={l.op === '+' ? 'add' : l.op === '-' ? 'del' : undefined}>
          {`${l.op}${l.text}\n`}
        </span>
      ))}
    </pre>
  );
}

export function AgentFiles(p: Props): JSX.Element {
  adoptCss('agent-files', css);
  const { link, folder, spec } = p;
  const send = (m: Record<string, unknown> & { type: string }): void => link.send?.(m);
  useEffect(() => send({ type: 'agent_files', project: folder }), [folder]);
  const r = link.files.value;
  const preview = r?.type === 'agent_files_preview' && (r.preview as Preview | undefined)?.project === folder ? (r.preview as Preview) : null;
  const state = r?.type === 'agent_files' && r.project === folder ? r : null;
  const writes = (state && isArr(state.writes) ? state.writes : []) as Write[];
  const mine = (state && isArr(state.files) ? state.files : []) as string[];
  const dismiss = (): void => {
    link.files.value = null;
    send({ type: 'agent_files', project: folder });
  };
  const refusal = r?.type === 'agent_files_refused' && (
    <p class="st-err" role="alert">
      {String(r.message ?? '')}
    </p>
  );
  if (preview) {
    const back = preview.undo !== undefined && preview.files.length === 0;
    return (
      <section class="af" aria-label="Per-agent models">
        <h3>Per-agent models</h3>
        <p class="st-note">
          {preview.undo
            ? `Undo: ${back ? "the project's effortLevel back as it was before Kaava's change; the files stay, in" : `every file back exactly as it was before Kaava's last change${preview.setting ? ", and the lead's effortLevel with them," : ''} in`} ${preview.folder}`
            : `The files, exactly as they would be written, in ${preview.folder}`}
        </p>
        {preview.files.map((f) => (
          <details key={f.file} open={preview.files.length <= 3}>
            <summary>{`${f.file} · ${ACTION[f.action] ?? f.action}`}</summary>
            {diffOf(f.diff, `${f.file}: the change`)}
          </details>
        ))}
        {preview.mirror && (
          <>
            <p class="st-note">{`And the same in the lead's own worktree, ${preview.mirror.folder}: a session there picks up new agent files only from its own folder.`}</p>
            {preview.mirror.files.map((f) => (
              <details key={`w${f.file}`}>
                <summary>{`${f.file} · ${ACTION[f.action] ?? f.action} · the lead's worktree`}</summary>
                {diffOf(f.diff, `${f.file} in the lead's worktree: the change`)}
              </details>
            ))}
          </>
        )}
        {preview.unchanged && preview.unchanged.length > 0 && <p class="st-note">{`Already as shown: ${preview.unchanged.join(', ')}`}</p>}
        {preview.setting && (
          <details open>
            <summary>{`${preview.setting.file} · the lead's effort${preview.undo ? ', back as it was' : ''}`}</summary>
            {diffOf(preview.setting.diff, 'The settings change')}
          </details>
        )}
        {preview.setting_note && <p class="st-note">{preview.setting_note}</p>}
        {preview.git === 'not_ignored' && <p class="st-note">Git doesn't ignore the folder yet: its own .gitignore, shown above, does that.</p>}
        <p class="st-row">
          <button
            type="button"
            class="btn btn-quiet"
            disabled={preview.files.length === 0 && !preview.setting && !preview.mirror?.files.length}
            onClick={() => (preview.undo === undefined && (link.approved.value = { folder, spec, at: Date.now() }), send({ type: 'agent_files_write', token: preview.token, files: preview.files.map((f) => ({ file: f.file, text: f.text })), ...(preview.mirror ? { mirror_files: preview.mirror.files.map((f) => ({ file: f.file, text: f.text })) } : {}) }))}
          >
            Approve
          </button>
          <button type="button" class="btn" onClick={dismiss}>
            Cancel
          </button>
        </p>
      </section>
    );
  }
  if (!spec.agent_files) {
    const back = state && typeof state.effort_back === 'number' ? state.effort_back : null;
    return (
      <section class="af" aria-label="Per-agent models">
        <h3>Per-agent models</h3>
        {refusal}
        {back !== null && (
          <p class="st-row">
            <span class="st-note">The project's effortLevel still holds the lead's effort from the agent files.</span>
            <button type="button" class="btn" onClick={() => send({ type: 'agent_files_preview', project: folder, undo: back, effort_only: true })}>
              Put effortLevel back…
            </button>
          </p>
        )}
        <ol>
          <li>{`Each subagent gets its own model and effort: Kaava writes one Claude Code subagent file for each (and for each team lead without a tab of its own) into ${folder}\\.claude\\agents\\kaava\\, with a .gitignore there so git leaves them out.`}</li>
          <li>Nothing is written until you have seen every file and approved it. A file Kaava didn't write is never changed, and Undo puts back what was there.</li>
          <li>The lead's effort goes into the project's effortLevel instead of CLAUDE_CODE_EFFORT_LEVEL, which would override every subagent's own effort; claude still starts exactly as typed.</li>
        </ol>
        <p class="st-row">
          <button type="button" class="btn btn-quiet" onClick={() => p.onSpec({ ...spec, agent_files: true })}>
            Use per-agent models
          </button>
          <button type="button" class="btn" onClick={p.onClose}>
            Not now
          </button>
        </p>
      </section>
    );
  }
  return (
    <section class="af" aria-label="Per-agent models">
      <h3>Per-agent models</h3>
      <p class="st-note">Pick each subagent's model and effort in the tree, then preview the files. Save keeps the choice with the team.</p>
      {refusal}
      {mine.length > 0 && <p class="st-note">{`Kaava's files here now: ${mine.join(', ')}`}</p>}
      {state && typeof state.setting === 'string' && <p class="st-note">{state.setting}</p>}
      <p class="st-row">
        <button type="button" class="btn btn-quiet" onClick={() => send({ type: 'agent_files_preview', project: folder, team: spec, ...(p.isolate ? { isolate: true } : {}), ...(p.lead ? { lead: p.lead } : {}) })}>
          Preview files
        </button>
        {writes[0]?.undoable && (
          <button type="button" class="btn" title="The files and the lead's effortLevel, as they were before it" onClick={() => send({ type: 'agent_files_preview', project: folder, undo: writes[0].id })}>
            Undo last change…
          </button>
        )}
        <button type="button" class="btn" title="The files stay until you Undo or remove them; Kaava offers to put the effortLevel back" onClick={() => p.onSpec({ ...spec, agent_files: false })}>
          Stop using them
        </button>
      </p>
    </section>
  );
}
