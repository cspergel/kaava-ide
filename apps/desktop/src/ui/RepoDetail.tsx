// The status bar's repository in detail (plan Task 12), a popover over the status bar, loaded on
// first use (its own chunk, with repo-detail.css): the folder, branch, upstream and last fetch, the
// changes by kind, the operation under way, and each build and test run seen, with its command, its
// tab, its time and its counts, and Show tab. Read-only: nothing here runs git or changes a repository
// (no branch switcher: a checkout writes the worktree).
import type { JSX } from 'preact';
import type { RepoCheck, RepoState } from '../repo';
import type { Actions, Rect, Store } from '../state/store';
import { clockTime, sessionName } from './names';
import { Popover, type CloseReason } from './Popover';
import { checkWords, fetchWords, syncWords } from './StatusBar';
import { adoptCss } from './adopt-css';
import css from './repo-detail.css?inline';

// A lazy chunk: its CSS as text, added once (./adopt-css.ts; a plain CSS import is dropped from the build).
adoptCss('repo-detail', css);

const OP_LONG = { merge: 'A merge', rebase: 'A rebase', cherry_pick: 'A cherry-pick', revert: 'A revert', am: 'Applying patches (git am)' } as const;

interface Props {
  store: Store;
  actions: Actions;
  anchor: Rect;
  onClose: (reason: CloseReason) => void;
}

function Check({ what, c, store, actions, onClose }: { what: 'Build' | 'Tests'; c: RepoCheck; store: Store; actions: Actions; onClose: Props['onClose'] }): JSX.Element {
  const counts = [c.passed !== undefined ? `${c.passed} passed` : '', c.failed !== undefined ? `${c.failed} failed` : '', c.total !== undefined ? `${c.total} in all` : ''].filter(Boolean);
  return (
    <div class={`rd-check${c.stale ? ' stale' : ''}`}>
      <div class="rd-k">{checkWords(what, c)}</div>
      <div class="rd-v">
        <code>{c.command}</code>
        <span>
          {sessionName(store, c.session_id)} · {clockTime(c.at)}
          {counts.length > 0 && ` · ${counts.join(', ')}`}
          {c.stale && ' · before the latest changes'}
        </span>
        <button
          type="button"
          class="btn btn-quiet"
          onClick={() => {
            onClose('done');
            actions.activate(c.session_id);
          }}
        >
          Show tab
        </button>
      </div>
    </div>
  );
}

export function RepoDetail({ store, actions, anchor, onClose }: Props): JSX.Element | null {
  const r: RepoState | null | undefined = store.repoOf(store.repoFolder.value);
  if (!r) return null;
  const d = r.dirty;
  const row = (k: string, v: JSX.Element | string): JSX.Element => (
    <>
      <dt>{k}</dt>
      <dd>{v}</dd>
    </>
  );
  return (
    <Popover anchor={anchor} up role="dialog" label="Repository" class="repo-pop" trigger="repo" onClose={onClose}>
      <dl class="rd">
        {row('Folder', <code>{r.root}</code>)}
        {row('Branch', r.branch ? `${r.branch}${r.head ? ` at ${r.head}` : ''}` : r.head ? `detached at ${r.head}` : 'no commit yet')}
        {row('Upstream', r.upstream ? `${r.upstream}: ${syncWords(r)}. ${fetchWords(r)}` : 'none: nothing to compare with')}
        {row('Changes', d.changed === 0 ? 'none' : `${d.changed} changed: ${d.staged} staged, ${d.modified} modified, ${d.untracked} untracked, ${d.conflicted} conflicted`)}
        {r.op && row('Under way', `${OP_LONG[r.op]}${d.conflicted > 0 ? `, ${d.conflicted} conflicted` : ''}`)}
        {row('Read', clockTime(r.checked_at))}
      </dl>
      {r.checks?.build && <Check what="Build" c={r.checks.build} store={store} actions={actions} onClose={onClose} />}
      {r.checks?.tests && <Check what="Tests" c={r.checks.tests} store={store} actions={actions} onClose={onClose} />}
      {!r.checks?.build && !r.checks?.tests && <p class="rd-none">No build or test run seen in this folder. Kaava never runs one itself.</p>}
    </Popover>
  );
}
