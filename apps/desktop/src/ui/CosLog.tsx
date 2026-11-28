// The project log's panel (docs/plans/2026-11-28-chief-of-staff-teams.md, §2.5), its own lazy chunk
// (`CosLog`), opened from the Build Map's header (**Log**). Read-only: the lead keeps
// `<folder>/log/` (dated claims, superseded never rewritten) and Kaava shows what its mechanical lint
// counts, quietly, never fixing anything. **Ask the lead to lint** fills the composer (R2: the user
// sends it). Watched only while it is open; no timer.
import type { JSX } from 'preact';
import { cosOf, lintWords, say } from '../state/cosView';
import type { ProjectKey } from '../state/projects';
import type { Store } from '../state/store';
import { cosStyles } from './cos-css';
import { fill, leadTab, useCosWatch } from './cosFill';

export interface LogProps {
  store: Store;
  project: ProjectKey;
  folder: string | null;
  integration?: string;
  onClose: () => void;
}

export function CosLog({ store, project, folder, integration, onClose }: LogProps): JSX.Element {
  cosStyles();
  useCosWatch(store, project, folder);
  const raw = store.cos.byProject.value.get(project);
  const cos = cosOf(raw);
  const words = cos ? lintWords(cos.log) : [];
  const where = `${cos?.folder ?? 'docs/cos'}/log/`;
  return (
    <section class="cos-log" aria-label="Project log">
      <h3 class="cos-head">
        Log · {where} · read-only
        <button type="button" class="btn btn-ghost" onClick={onClose}>
          Close
        </button>
      </h3>
      {!raw ? (
        <p class="note">Reading the log…</p>
      ) : !cos ? (
        <p class="note">The log's message can't be read (a newer or damaged message). Nothing is shown rather than a guess.</p>
      ) : cos.log.pages === 0 && !cos.log.index ? (
        <p class="note">No log yet. The lead keeps it in {where}; Kaava only reads it.</p>
      ) : (
        <>
          <p class="bm-sub">
            {cos.log.pages} page{cos.log.pages === 1 ? '' : 's'}
            {cos.log.index ? ' · index.md' : ''}
            {cos.log.retros ? ` · ${cos.log.retros} retro${cos.log.retros === 1 ? '' : 's'}` : ''}
          </p>
          {words.length === 0 ? (
            <p class="bm-sub">Lint: nothing found.</p>
          ) : (
            <>
              <ul class="cos-list" aria-label="Lint">
                {words.map((w) => (
                  <li key={w}>{w}</li>
                ))}
              </ul>
              <p class="cos-head">
                <button type="button" class="btn" onClick={() => fill(store, say.lint(cos.folder, words), leadTab(store, project, integration))}>
                  Ask the lead to lint
                </button>
                <span class="bm-sub">Fills the composer; nothing is sent until you press Enter.</span>
              </p>
            </>
          )}
        </>
      )}
    </section>
  );
}
