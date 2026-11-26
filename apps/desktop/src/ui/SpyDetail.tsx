// A child agent's detail (the Spy plan, Task 5), loaded on first use (its own chunk): its last 8
// tool calls, its type, model, branch and times. A small popover over the rail only: it never
// covers the terminal (a terminal that needs you stays in view). Esc closes it and gives the
// keyboard back to the terminal. Read-only: it shows what Claude Code's files said, nothing else.
import type { JSX } from 'preact';
import { CHILD_WORD, spyPlace, toolWords } from '../spy';
import type { Rect, Store } from '../state/store';
import { clockTime } from './names';
import { Popover, type CloseReason } from './Popover';
import { adoptCss } from './adopt-css';
import css from './spy.css?inline';

// A lazy chunk: its CSS as text, added once (./adopt-css.ts; a plain CSS import is dropped from the build).
adoptCss('spy', css);

/** The popover's width and its tallest. */
export const SPY_W = 284;
const SPY_H = 320;

interface Props {
  store: Store;
  anchor: Rect;
  rail: Rect;
  session: number;
  child: string;
  onClose: (reason: CloseReason) => void;
}

export function SpyDetail({ store, anchor, rail, session, child, onClose }: Props): JSX.Element {
  const kid = store.children.value.get(session)?.find((c) => c.id === child);
  const detail = store.spyDetail.value;
  const tools = detail && detail.session === session && detail.child === child ? detail.tools : null;
  const at = spyPlace(anchor, rail, SPY_W, SPY_H);
  const box: Rect = { top: at.top - 6, bottom: at.top - 6, left: at.left, right: at.left + at.width };
  const facts: [string, string][] = [];
  if (kid?.agentType) facts.push(['Type', kid.agentType]);
  if (kid?.model) facts.push(['Model', kid.model]);
  if (kid?.branch) facts.push(['Branch', kid.branch]);
  if (kid?.since) facts.push(['Started', clockTime(kid.since)]);
  if (kid?.finishedAt) facts.push(['Ended', clockTime(kid.finishedAt)]);
  return (
    <Popover anchor={box} role="dialog" label={`${kid?.name ?? 'Subagent'}: detail`} class="spypop" trigger="spy" onClose={onClose}>
      <div class="spy-head">
        <b>{kid?.name ?? 'Subagent'}</b>
        {kid?.state && <span class="word">{CHILD_WORD[kid.state]}</span>}
      </div>
      {facts.length > 0 && (
        <dl class="spy-facts">
          {facts.map(([k, v]) => (
            <div key={k}>
              <dt>{k}</dt>
              <dd>{v}</dd>
            </div>
          ))}
        </dl>
      )}
      <h3>Last tool calls</h3>
      {tools === null ? (
        <p class="note">Reading…</p>
      ) : tools.length === 0 ? (
        <p class="note">None yet.</p>
      ) : (
        <ol class="spy-tools">
          {tools.map((t, i) => (
            <li key={`${i}-${t.since}`}>
              <time>{t.since ? clockTime(t.since) : ''}</time>
              <span class="what">{toolWords(t)}</span>
            </li>
          ))}
        </ol>
      )}
    </Popover>
  );
}
