// The status bar (DESIGN §3, §4): the session counts, and at the right the layout switcher, the
// only always-visible preset control: Focus · Agents, 24 px buttons, pressed = gold text and
// outline. Switching is instant (no transition) and refits the shown terminal once (main.ts).
import type { JSX } from 'preact';
import type { RepoCheck, RepoState } from '../repo';
import type { Actions, Layout, Store } from '../state/store';
import { Icon } from './icons';
import { clockTime } from './names';
import { rectOf } from './Popover';
import { AcpPart } from './acp/lazy';

interface Props {
  store: Store;
  actions: Actions;
}

const PRESETS: Array<{ layout: Layout; label: string; icon: 'layoutFocus' | 'layoutAgents' }> = [
  { layout: 'focus', label: 'Focus', icon: 'layoutFocus' },
  { layout: 'agents', label: 'Agents', icon: 'layoutAgents' },
];

export function LayoutSwitcher({ store, actions }: Props): JSX.Element {
  const layout = store.layout.value;
  return (
    <span class="sb-layout" role="group" aria-label="Layout">
      <span class="lbl" aria-hidden="true">
        Layout
      </span>
      <span class="sb-seg">
        {PRESETS.map((p) => (
          <button type="button" key={p.layout} data-layout-option={p.layout} aria-pressed={layout === p.layout} onClick={() => actions.setLayout(p.layout)}>
            <Icon name={p.icon} />
            {p.label}
          </button>
        ))}
      </span>
    </span>
  );
}

/** The connection in a word, for the status bar's dot: the supervisor's full words are its title. */
export function connectionWord(text: string): { kind: 'ok' | 'busy' | 'down'; word: string } {
  if (/^(Re)?connected\b/i.test(text)) return { kind: 'ok', word: 'Connected' };
  if (/^Starting|connecting…|reconnecting…/i.test(text)) return { kind: 'busy', word: /reconnecting/i.test(text) ? 'Reconnecting…' : 'Connecting…' };
  return { kind: 'down', word: /^Error/.test(text) ? 'Error' : 'Disconnected' };
}

/** A dot and a word ("Connected"); the full words (main.ts's #status, read by screen readers) on hover. */
export function ConnectionStatus({ store }: Props): JSX.Element {
  const text = store.connection.value;
  const c = connectionWord(text);
  return (
    <span class={`sb conn conn-${c.kind}`} title={text} aria-hidden="true">
      <span class="dot" />
      {c.word}
    </span>
  );
}

/** One fact of the shown tab's repository, in words (the status bar's, and RepoDetail's). */
export interface RepoFact {
  key: 'branch' | 'sync' | 'changes' | 'op' | 'build' | 'tests';
  text: string;
  /** The status vocabulary's glyph class (StateBadge.tsx `GLYPH_CLASS`), when it has one. */
  glyph?: 'st-done' | 'st-error' | 'st-working' | 'st-idle' | 'st-attention';
  /** Shown in the attention colour (a conflict, an operation under way). */
  attention?: boolean;
  /** A run from before the worktree's latest changes: dimmed. */
  stale?: boolean;
}

const OP_WORD = { merge: 'Merging', rebase: 'Rebasing', cherry_pick: 'Cherry-picking', revert: 'Reverting', am: 'Applying patches' } as const;
const CHECK_GLYPH = { passed: 'st-done', failed: 'st-error', running: 'st-working', finished: 'st-idle' } as const;

/** "Tests 877 passed", "Tests 2 failed", "Build passed", "Tests running": counts only where the runner printed them. */
export function checkWords(what: 'Build' | 'Tests', c: RepoCheck): string {
  if (c.state === 'passed' && c.passed !== undefined) return `${what} ${c.passed} passed`;
  if (c.state === 'failed' && c.failed !== undefined) return `${what} ${c.failed} failed`;
  return `${what} ${c.state}`;
}

/** "↑2 ↓1", "✓ in sync", "no upstream": against the upstream, as of the last fetch. */
export function syncWords(r: RepoState): string {
  if (r.upstream === undefined) return 'no upstream';
  if (r.ahead === undefined || r.behind === undefined) return 'upstream gone';
  if (r.ahead === 0 && r.behind === 0) return '✓ in sync';
  return [r.ahead > 0 ? `↑${r.ahead}` : '', r.behind > 0 ? `↓${r.behind}` : ''].filter(Boolean).join(' ');
}

/** The facts the status bar shows, in order: branch, sync, changes, a conflict or operation, build, tests. */
export function repoFacts(r: RepoState): RepoFact[] {
  const out: RepoFact[] = [{ key: 'branch', text: r.branch ?? (r.head ? `detached at ${r.head}` : 'no commit yet') }];
  out.push({ key: 'sync', text: syncWords(r) });
  if (r.dirty.changed > 0) out.push({ key: 'changes', text: `${r.dirty.changed} changed` });
  if (r.dirty.conflicted > 0) out.push({ key: 'op', text: 'Conflict', glyph: 'st-attention', attention: true });
  else if (r.op) out.push({ key: 'op', text: OP_WORD[r.op], glyph: 'st-attention', attention: true });
  for (const [key, what] of [['build', 'Build'], ['tests', 'Tests']] as const) {
    const c = r.checks?.[key];
    if (c) out.push({ key, text: checkWords(what, c), glyph: CHECK_GLYPH[c.state], stale: c.stale });
  }
  return out;
}

/** "As of the last fetch, 14:02. Kaava never fetches." */
export function fetchWords(r: RepoState): string {
  return `${r.fetched_at !== undefined ? `As of the last fetch, ${clockTime(r.fetched_at)}` : 'No fetch recorded'}. Kaava never fetches.`;
}

/**
 * The shown tab's repository (plan Task 12; D7: its folder, not the project's): branch, sync,
 * changes, a conflict or an operation, build and tests, one button that opens RepoDetail. Nothing
 * outside a repository or while unknown. Fixed height, no motion: a running check's glyph is the
 * static half circle, and no time ticks.
 */
export function RepoFacts({ store }: Props): JSX.Element | null {
  const r = store.repoOf(store.repoFolder.value);
  if (!r) return null;
  const facts = repoFacts(r);
  const open = store.overlay.value?.kind === 'repo';
  const title = (f: RepoFact): string | undefined => {
    if (f.key === 'branch') return r.branch ? `${r.branch}${r.head ? ` at ${r.head}` : ''}` : f.text;
    if (f.key === 'sync') return r.upstream ? `Against ${r.upstream}. ${fetchWords(r)}` : 'This branch has no upstream to compare with.';
    if (f.key === 'changes') return `${r.dirty.staged} staged · ${r.dirty.modified} modified · ${r.dirty.untracked} untracked`;
    if (f.key === 'build' || f.key === 'tests') {
      const c = r.checks![f.key]!;
      return `${c.command} · ${clockTime(c.at)}${c.stale ? ' · before the latest changes' : ''}`;
    }
    return undefined;
  };
  return (
    <button
      type="button"
      class="sb repo"
      data-opens="repo"
      aria-haspopup="dialog"
      aria-expanded={open}
      aria-label={`Repository: ${facts.map((f) => f.text + (f.stale ? ' (stale)' : '')).join(', ')}`}
      onClick={(e) => (store.overlay.value = open ? null : { kind: 'repo', anchor: rectOf(e.currentTarget) })}
    >
      {facts.map((f) => (
        <span key={f.key} class={`rf rf-${f.key}${f.attention ? ' attention' : ''}${f.stale ? ' stale' : ''}`} title={title(f)}>
          {f.key === 'branch' && <Icon name="branch" />}
          {f.glyph && <span class={`st ${f.glyph}`} aria-hidden="true" />}
          <span class="t">{f.text}</span>
          {f.stale && <span class="sw">stale</span>}
        </span>
      ))}
    </button>
  );
}

/**
 * The usage segment (the quota forecaster's §2.2; its words are the `usage` chunk's, state/usage.ts): "5h 62% · resets 16:40" (Claude Code's own) or
 * "5h ≈ $18.40 est. · 22 k tok/min" (Kaava's), "hit ~15:20 est." when a hit is projected before the
 * reset. Fixed width, truncating, the bar's own height; the attention colour at soon, imminent and
 * a hit, with no motion. Opening it asks for the usage as of now (`watch_usage` again): nothing
 * here keeps time.
 */
export function UsageSegment({ store, actions }: Props): JSX.Element | null {
  const v = store.usage.view.value;
  if (!store.usage.on.value || !v) return null;
  const s = v.segment;
  const open = store.overlay.value?.kind === 'usage';
  return (
    <button
      type="button"
      class={`sb usage${s.attention ? ' attention' : ''}`}
      data-opens="usage"
      data-source={s.source}
      aria-haspopup="dialog"
      aria-expanded={open}
      aria-label={`Usage: ${s.label}`}
      title={s.label}
      onClick={(e) => {
        if (open) {
          store.overlay.value = null;
          return;
        }
        store.overlay.value = { kind: 'usage', anchor: rectOf(e.currentTarget) };
        actions.usageSend?.({ type: 'watch_usage' });
      }}
    >
      <span class="t">{s.text}</span>
    </button>
  );
}

/**
 * "3 sessions · 1 ended · 2 working": every tab open (E2E run 2: "2 sessions" with 3 tabs open, one
 * of them ended), the ended ones named, and how many are at work.
 */
export function StatusBar(props: Props): JSX.Element {
  const all = props.store.sessions.value;
  const ended = all.filter((s) => !s.alive).length;
  const working = props.store.status.value.queue.working.length;
  return (
    <>
      <ConnectionStatus {...props} />
      <span class="sb counts">
        {all.length === 1 ? '1 session' : `${all.length} sessions`}
        {ended > 0 && ` · ${ended} ended`}
        {working > 0 && ` · ${working} working`}
        <AcpPart n="Count" />
      </span>
      <RepoFacts {...props} />
      <span class="sb-right">
        <UsageSegment {...props} />
        <LayoutSwitcher {...props} />
      </span>
    </>
  );
}
