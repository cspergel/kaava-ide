// The recovery brief (Phase 1 plan, Task 12): what an ended Claude tab's conversation was doing,
// from its transcript (capped, kept sealed), and what git says changed since the tab started. Each
// section is shown only when there is something in it: nothing is guessed. The last screen is the
// tab's own, behind the panel. In a chunk of its own (ui/mount.tsx `LazyBrief`), loaded when the
// first brief comes.
import type { ComponentChildren, JSX } from 'preact';
import type { BriefInfo } from '../protocol';
import { useLayoutEffect, useRef } from 'preact/hooks';
import type { Actions, Store } from '../state/store';

function Section({ title, children }: { title: string; children: ComponentChildren }): JSX.Element {
  return (
    <section>
      <h3>{title}</h3>
      {children}
    </section>
  );
}

const lines = (l: readonly string[]): JSX.Element => (
  <ul>
    {l.map((x, i) => (
      <li key={i}>{x}</li>
    ))}
  </ul>
);

export function BriefBody({ brief, screen }: { brief: BriefInfo; screen?: readonly string[] }): JSX.Element {
  const g = brief.git;
  return (
    <>
      {!brief.saved && <p class="note">No conversation was saved for this tab: only git and its last screen tell what happened.</p>}
      {brief.last_prompt && <Section title="Last prompt">{brief.last_prompt}</Section>}
      {brief.last_reply && <Section title="Last reply">{brief.last_reply}</Section>}
      {brief.in_flight && <Section title="In flight">{brief.in_flight}</Section>}
      {brief.files && brief.files.length > 0 && <Section title={brief.files_since ? `Files touched since ${brief.files_since}` : 'Files touched'}>{lines(brief.files)}</Section>}
      {brief.lost && brief.lost.length > 0 && <Section title="Background work lost">{lines(brief.lost)}</Section>}
      {brief.compacted && <Section title="Compaction">{brief.compacted}</Section>}
      {g && (
        <Section title="Git">
          <p>{g.branch_then && g.branch_then !== g.branch_now ? `Branch ${g.branch_then} at the start, ${g.branch_now ?? 'none'} now` : `Branch ${g.branch_now ?? 'none'}`}</p>
          {g.log && g.log.length > 0 ? lines(g.log) : <p class="note">No commit since the tab started.</p>}
          {g.diff_stat && g.diff_stat.length > 0 && lines(g.diff_stat)}
          {g.status && g.status.length > 0 && lines(g.status.filter((l) => !l.startsWith('#')))}
        </Section>
      )}
      {(brief.unreadable ?? 0) > 0 && <p class="note">{brief.unreadable} lines of the transcript could not be read.</p>}
      {screen ? (
        <Section title="Last screen">
          <pre class="brief-screen">{screen.join('\n')}</pre>
        </Section>
      ) : (
        <p class="note">The tab's last screen is behind this panel.</p>
      )}
    </>
  );
}

/**
 * The panel, while a brief is open. A dialog (DESIGN §8): it takes the keyboard when a brief opens
 * in it, and Esc (or Close) closes it and gives the keyboard back to the terminal.
 */
export function BriefPanel({ store, actions }: { store: Store; actions: Pick<Actions, 'focusTerminal'> }): JSX.Element | null {
  const open = store.brief.value;
  const close = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => close.current?.focus(), [open]);
  if (!open) return null;
  const done = (): void => {
    store.brief.value = null;
    actions.focusTerminal();
  };
  return (
    <div class="brief" role="dialog" aria-label="Brief" onKeyDown={(e) => e.key === 'Escape' && (e.preventDefault(), done())}>
      <header>
        <h2>{open.before ? 'Before this Resume' : 'Brief'}</h2>
        <button type="button" class="btn btn-ghost" ref={close} onClick={done}>
          Close
        </button>
      </header>
      <BriefBody brief={open.brief} screen={open.screen} />
    </div>
  );
}
