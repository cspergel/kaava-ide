// Start from phone's confirm sheet (its own chunk; the phone companion plan, "Decided 2026-11-27:
// start from phone"). It says exactly what will run and where, before the second tap: `claude` (or
// `claude --worktree kaava-s<NN>`, the name Kaava's own) in the project's folder, or
// `claude --resume <conversation>` in the folder the PC's checks chose. A profile changes the
// environment only, never the command. Then the PC's answer, or that none came: never retried.
import type { Phone, StartSheet as Sheet } from '../phone';
import type { WorkspaceView } from '../model';
import { command, YOUR_ENVIRONMENT } from '../starts';

/** The profile choice's words: absent is the project's default, as a desktop "New Claude tab". */
const profileName = (v: WorkspaceView, id: string | null): string =>
  id === null ? 'The project’s default' : id === YOUR_ENVIRONMENT ? 'Your environment' : v.starts?.profiles.find((p) => p.id === id)?.name ?? id;

export function StartSheet({ phone, sheet, v }: { phone: Phone; sheet: Sheet; v: WorkspaceView }) {
  const live = v.link.kind === 'live';
  const confirming = sheet.at.step === 'confirm';
  const title = sheet.kind === 'start' ? `New session in ${sheet.binder.name}` : `Resume ${sheet.tab}`;
  const run = sheet.kind === 'start' ? command('start', { isolated: sheet.isolated }) : command('resume', { conversation: sheet.conversation });
  const folder = sheet.kind === 'start' ? sheet.binder.folder : sheet.folder;
  return (
    <div class="sheet" role="dialog" aria-modal="true" aria-labelledby="sheet-title">
      <h2 id="sheet-title">{title}</h2>
      <p class="sheet-what">On the PC, Kaava will run exactly:</p>
      <pre class="sheet-cmd" data-run>
        {run}
      </pre>
      <p class="note">
        in <span class="sheet-folder">{folder}</span>
      </p>
      {sheet.kind === 'start' && sheet.isolated ? <p class="note">Its own worktree; NN is the new tab's number.</p> : null}
      {sheet.kind === 'start' && confirming ? (
        <>
          {sheet.binder.isolate ? (
            <label class="sheet-row">
              <input type="checkbox" checked={sheet.isolated} onChange={(e) => phone.choose({ isolated: e.currentTarget.checked })} /> Isolated (its own worktree)
            </label>
          ) : null}
          <label class="sheet-row">
            Launch profile{' '}
            <select value={sheet.profile ?? ''} onChange={(e) => phone.choose({ profile: e.currentTarget.value === '' ? null : e.currentTarget.value })}>
              <option value="">{profileName(v, null)}</option>
              <option value={YOUR_ENVIRONMENT}>{profileName(v, YOUR_ENVIRONMENT)}</option>
              {(v.starts?.profiles ?? []).map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </label>
          <p class="note">A profile sets environment variables only, never the command.</p>
        </>
      ) : null}
      {sheet.kind === 'start' && !confirming ? <p class="note">Launch profile: {profileName(v, sheet.profile)}</p> : null}
      <p class="sheet-state" role="status" aria-live="polite">
        {sheet.at.step === 'sending' ? 'Sent to the PC…' : sheet.at.step === 'done' || sheet.at.step === 'refused' ? sheet.at.words : ''}
      </p>
      <div class="sheet-buttons">
        {confirming ? (
          <button type="button" class="act go" disabled={!live} onClick={() => phone.confirm()}>
            {sheet.kind === 'start' ? 'Start on the PC' : 'Resume on the PC'}
          </button>
        ) : null}
        <button type="button" class="act" onClick={() => phone.closeSheet()}>
          {confirming ? 'Cancel' : 'Close'}
        </button>
      </div>
    </div>
  );
}
