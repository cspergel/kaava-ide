// Kaava's own conversation picker (the resume-ux lane): a project folder's Claude conversations,
// read-only from Claude Code's transcripts (the supervisor's `conversations`), newest first, with a
// search box and the arrow keys. Picking one resumes exactly `claude --resume <id>` through Phase
// 1's Resume and its checks, on the click (or Enter) only: the ended tab's own Resume (`from`),
// reusing that tab, or a new tab in a project with none. In its own chunk, loaded the first time
// it opens (K7). The prompts are shown here only: nothing here keeps, seals or logs them.
import type { JSX } from 'preact';
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import type { Conversation, SessionId } from '../protocol';
import type { Actions, Rect, Store } from '../state/store';
import { Popover, type CloseReason } from './Popover';
import { adoptCss } from './adopt-css';
import css from './conversations.css?inline';

interface Props {
  store: Store;
  actions: Actions;
  anchor: Rect | null;
  folder: string;
  from?: SessionId;
  onClose: (reason: CloseReason) => void;
}

/** "just now", "5 min ago", "3 h ago", "yesterday", else the user's own short date. */
export function ago(at: number, now = Date.now()): string {
  const min = Math.floor((now - at) / 60_000);
  if (min < 1) return 'just now';
  if (min < 60) return `${min} min ago`;
  if (min < 24 * 60) return `${Math.floor(min / 60)} h ago`;
  if (min < 48 * 60) return 'yesterday';
  return new Date(at).toLocaleDateString(undefined, { month: 'short', day: 'numeric', ...(new Date(at).getFullYear() === new Date(now).getFullYear() ? {} : { year: 'numeric' }) });
}

/** A transcript's size: "820 B", "14 KB", "2.3 MB". */
export function size(bytes: number): string {
  if (bytes < 1000) return `${bytes} B`;
  if (bytes < 1_000_000) return `${Math.round(bytes / 1000)} KB`;
  return `${(bytes / 1_000_000).toFixed(1)} MB`;
}

/** The conversations whose prompt, branch or id has every word of `q` (case aside). */
export function search(list: readonly Conversation[], q: string): Conversation[] {
  const words = q.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [...list];
  return list.filter((c) => {
    const hay = `${c.prompt} ${c.branch ?? ''} ${c.id}`.toLowerCase();
    return words.every((w) => hay.includes(w));
  });
}

export function Conversations({ store, actions, anchor, folder, from, onClose }: Props): JSX.Element {
  adoptCss('conversations', css);
  const [q, setQ] = useState('');
  const [at, setAt] = useState(0);
  const listRef = useRef<HTMLUListElement>(null);
  // Fresh each time it opens: the list as the folder has it now.
  useEffect(() => actions.listConversations(folder), [folder]);
  const reply = store.conversations.value;
  const all = reply?.cwd === folder ? reply.list : null;
  const shown = useMemo(() => (all ? search(all, q) : []), [all, q]);
  const sel = Math.min(at, Math.max(0, shown.length - 1));
  useEffect(() => {
    listRef.current?.querySelector('[aria-selected="true"]')?.scrollIntoView?.({ block: 'nearest' });
  }, [sel]);
  const pick = (c: Conversation): void => {
    onClose('done');
    actions.resumeConversation(folder, c.id, from);
  };
  const keys = (e: KeyboardEvent): void => {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      if (shown.length > 0) setAt((sel + (e.key === 'ArrowDown' ? 1 : shown.length - 1)) % shown.length);
    } else if (e.key === 'Enter' && !e.isComposing) {
      e.preventDefault();
      if (shown[sel]) pick(shown[sel]);
    }
  };
  return (
    <Popover anchor={anchor} role="dialog" label="Resume a conversation" class="convs" trigger="conversations" onClose={onClose}>
      <input
        type="search"
        data-autofocus
        aria-label="Search conversations"
        aria-controls="conv-list"
        aria-activedescendant={shown[sel] ? `conv-${shown[sel].id}` : undefined}
        placeholder="Search conversations"
        value={q}
        onInput={(e) => {
          setQ((e.currentTarget as HTMLInputElement).value);
          setAt(0);
        }}
        onKeyDown={keys}
      />
      {all === null ? (
        <p class="menu-note">Reading this folder’s conversations…</p>
      ) : shown.length === 0 ? (
        <p class="menu-note">{all.length === 0 ? 'No conversation in this folder yet.' : 'No conversation matches.'}</p>
      ) : (
        <ul id="conv-list" role="listbox" aria-label="Conversations, newest first" ref={listRef}>
          {shown.map((c, i) => (
            <li
              key={c.id}
              id={`conv-${c.id}`}
              role="option"
              aria-selected={i === sel}
              title={c.prompt}
              onClick={() => pick(c)}
              onMouseMove={() => i !== sel && setAt(i)}
            >
              <span class="cv-prompt">{c.prompt}</span>
              <span class="cv-meta">
                {ago(c.last_at)}
                {c.branch && ` · ${c.branch}`} · {size(c.bytes)}
              </span>
            </li>
          ))}
        </ul>
      )}
      <p class="menu-foot">Picking one runs claude --resume with its id here, after the usual checks. Nothing starts until you pick.</p>
    </Popover>
  );
}
