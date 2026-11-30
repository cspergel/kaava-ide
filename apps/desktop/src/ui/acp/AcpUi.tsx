// The ACP tab (docs/plans/2026-11-29-acp-adapter.md, Task X6; the `AcpUi` chunk, loaded by
// ui/acp/lazy.ts): a Kaava-drawn conversation, not a terminal.
// - **Tabs** (in the tab row, after the terminals'), **View** (over the stage), **Rail** (the
//   project's ACP sessions and the ended ones kept), **Count** (the status bar), **Start** (New ACP
//   session…: the agents the supervisor found, and a custom command).
// - The view: the messages as they stream, each tool call a card, the plan, the permission card,
//   Stop, the mode chip (a mode that asks less gets its sheet first), sign-in, the held prompts'
//   receipts, and the composer (only the user's text: Enter sends).
// - **A permission request is answered only by a click on one of its own options** (model.ts
//   `answer`): no button is the default, nothing answers by itself, and one answer per request.
// - Every dialog is in the page. All agent text goes through text.tsx (AA10).
// This chunk imports neither the signals nor protocol.ts (it is handed lazy.ts's link).
import type { ComponentChildren, JSX } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import type { Actions, Rect, Store } from '../../state/store';
import type { SessionState } from '../../state/status';
import { folderKey } from '../../state/projects';
import { adoptCss } from '../adopt-css';
import { Popover, type CloseReason } from '../Popover';
import { Glyph } from '../StateBadge';
import type { AcpLink } from './lazy';
import { Model, canPrompt, ordered, reasonWords, running, saysAsksLess, type Info, type Mode, type Perm, type Tool } from './model';
import { Markdown, Txt, reveal } from './text';
import css from './acp.css?inline';

let link: AcpLink | null = null;
/** The chunk's one model (tests read it). */
export let model: Model | null = null;

/** Called once by lazy.ts when the chunk loads: the model, its CSS, and what came before it. */
export function attach(l: AcpLink): void {
  link = l;
  adoptCss('acp', css);
  const m = new Model(
    (msg) => l.send?.(msg),
    () => {
      if (m.started !== null) {
        const id = m.started;
        m.started = null;
        show(id);
      }
      l.tick.value++;
    },
  );
  model = m;
  for (const msg of l.queue.splice(0)) m.take(msg);
  l.tick.value++;
}

/** At each welcome: the watches are made again (from their sequence numbers) once the list comes. */
export function reset(on: boolean): void {
  model?.reset();
  if (!on && link) link.shown.value = null;
}

export function take(m: Record<string, unknown>): void {
  model?.take(m);
}

/** Shows ACP session `id` over the stage, and watches it. */
export function show(id: number): void {
  if (!link || !model) return;
  link.shown.value = id;
  model.watch(id);
}

const pad = (id: number): string => `S${String(id).padStart(2, '0')}`;
const titleOf = (i: Info): string => `${pad(i.id)} · ${reveal(i.label)}`;

const WORD: Record<string, string> = {
  starting: 'Starting', sign_in: 'Sign in', idle: 'Idle', working: 'Working', needs_you: 'Needs you', done: 'Done', stopped: 'Stopped', failed: 'Failed', ended: 'Ended',
};
const GLYPH: Record<string, SessionState> = {
  starting: 'starting', sign_in: 'needsYou', idle: 'idle', working: 'working', needs_you: 'needsYou', done: 'done', stopped: 'idle', failed: 'failed', ended: 'ended',
};
const KIND: Record<string, string> = { needs_you: 'attention', sign_in: 'attention', failed: 'error', done: 'done', working: 'working' };
const stateOf = (i: Info): string => (i.ended && i.state !== 'failed' ? 'ended' : i.state);
const wordOf = (i: Info): string => WORD[stateOf(i)] ?? 'Unknown';

/** The current project's folders (its primary one and a binder's others), or null (no project: all). */
function folders(store: Store): Set<string> | null {
  const p = store.current.value;
  if (p === null) return null;
  return new Set([store.model.get(p)?.folder, ...(store.binders.value?.others(p) ?? [])].map(folderKey));
}
const inProject = (store: Store, cwd: string): boolean => folders(store)?.has(folderKey(cwd)) ?? true;
/** The current project's ACP tabs, live or ended in this run, not closed. */
const tabsOf = (store: Store): Info[] => (model ? [...model.sessions.values()].filter((i) => !model!.closed.has(i.id) && inProject(store, i.cwd)).sort((a, b) => a.id - b.id) : []);

/** Closes tab `id`: asked first (in its view) while a request is open. */
function closeTab(id: number): void {
  if (!model || !link) return;
  if (model.close(id)) {
    if (link.shown.peek() === id) link.shown.value = null;
  } else show(id);
}

interface Props {
  store: Store;
  actions: Actions;
}

// ---- Tabs, rail, count ----

export function Tabs({ store }: Props): JSX.Element | null {
  const list = tabsOf(store);
  const shown = link?.shown.value ?? null;
  if (!list.length) return null;
  return (
    <>
      {list.map((i) => (
        <button type="button" role="tab" key={i.id} class={`tab acp-tab${shown === i.id ? ' active' : ''}`} aria-selected={shown === i.id} data-acp={i.id} data-state={KIND[stateOf(i)] ?? 'idle'} title={`${reveal(i.label)} (ACP) in ${reveal(i.cwd)}`} onClick={() => show(i.id)}>
          <span class="acp-badge">ACP</span>
          <span class="label">{titleOf(i)}</span>
          <span class="tword">{wordOf(i)}</span>
          <span
            class="close"
            role="button"
            aria-label={`Close ${titleOf(i)}`}
            onClick={(e) => {
              e.stopPropagation();
              closeTab(i.id);
            }}
          >
            ×
          </span>
        </button>
      ))}
    </>
  );
}

export function Rail({ store }: Props): JSX.Element | null {
  if (!model) return null;
  const list = tabsOf(store);
  const ended = model.ended.filter((e) => inProject(store, e.cwd));
  const refused = model.refused;
  if (!list.length && !ended.length && !refused) return null;
  const shown = link?.shown.value ?? null;
  return (
    <>
      <h3>ACP sessions</h3>
      {refused && !model.starting && (
        <p class="acp-err" role="status">
          {reveal(refused.agent)}: {refusalWords(refused.reason, refused.detail)}
        </p>
      )}
      {list.length > 0 && (
        <ul class="cards acp-cards" aria-label="ACP sessions">
          {list.map((i) => (
            <li key={i.id} class={`card${stateOf(i) === 'needs_you' ? ' needs' : ''}`} aria-current={shown === i.id} data-acp-card={i.id}>
              <button type="button" class="card-open" onClick={() => show(i.id)}>
                <Glyph state={GLYPH[stateOf(i)] ?? 'idle'} /> <span class="name">{titleOf(i)}</span> <span class="word">{wordOf(i)}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
      {ended.length > 0 && (
        <ul class="acp-ended" aria-label="Ended ACP sessions">
          {ended.map((e) => (
            <li key={e.row} data-acp-row={e.row}>
              <Txt s={e.label} /> · ended{e.ended ? ` ${new Date(e.ended).toLocaleString()}` : ''}{' '}
              {e.resume ? (
                <button type="button" class="btn" onClick={() => model!.resume(e.row)}>
                  Resume
                </button>
              ) : (
                <span class="acp-note">can't be resumed</span>
              )}
            </li>
          ))}
        </ul>
      )}
    </>
  );
}

export function Count(): JSX.Element | null {
  if (!model) return null;
  const live = [...model.sessions.values()].filter((i) => !i.ended && !model!.closed.has(i.id));
  const needs = live.filter((i) => i.state === 'needs_you').length;
  if (!live.length) return null;
  return (
    <>
      {` · ${live.length} ACP`}
      {needs > 0 && ` (${needs} needs you)`}
    </>
  );
}

// ---- New ACP session… ----

const REFUSAL: Record<string, string> = {
  unknown_agent: 'Kaava doesn’t know this agent',
  not_installed: 'not installed: Kaava found no program for it',
  version: 'it speaks another ACP version',
  auth_required: 'it asks you to sign in first',
  bad_command: 'Kaava won’t start this command',
  bad_folder: 'the folder isn’t one Kaava can start in',
  not_resumable: 'this conversation can’t be resumed',
  failed: 'it didn’t start',
  stopping: 'the supervisor is stopping',
};
const refusalWords = (reason: string, detail?: string): string => `${REFUSAL[reason] ?? reason.replace(/_/g, ' ')}${detail ? ` (${reveal(detail)})` : ''}`;
const FOUND: Record<string, string> = { path: 'found', npm: 'found (npm)', none: 'not installed' };
const CONTROL = /[\u0000-\u001f\u007f]/;

/**
 * The custom command, by the shell profiles' rules: the program trimmed, one argument a row (each
 * passed as one, no shell), empty rows dropped. The supervisor checks the rest (a batch file,
 * Claude Code or Codex refused).
 */
export function customCommand(exe: string, args: string, name: string): { command: { exe: string; args: string[] }; label: string } | string {
  const program = exe.trim();
  if (!program) return 'Name the program to start.';
  const list = args.split(/\r?\n/).filter((a) => a !== '');
  if (CONTROL.test(program) || list.some((a) => CONTROL.test(a)) || CONTROL.test(name)) return 'A control character isn’t allowed in the program, its arguments or its name.';
  return { command: { exe: program, args: list }, label: name.trim() || program.split(/[\\/]/).pop()! };
}

export function Start({ store, anchor, onClose }: Props & { anchor: Rect | null; onClose: (r: CloseReason) => void }): JSX.Element | null {
  const [custom, setCustom] = useState(false);
  const [exe, setExe] = useState('');
  const [args, setArgs] = useState('');
  const [name, setName] = useState('');
  const [problem, setProblem] = useState<string | null>(null);
  const asked = useRef(false);
  const m = model;
  useEffect(() => {
    if (asked.current && m && !m.starting && !m.refused) onClose('done');
  });
  if (!m || !link) return null;
  const p = store.current.value;
  const cwd = p === null ? undefined : store.model.get(p)?.folder;
  const go = (agent: string, extra?: Parameters<Model['start']>[2]): void => {
    if (!cwd) return;
    asked.current = true;
    m.start(agent, cwd, extra);
  };
  const agents = link.agents.value;
  return (
    <Popover anchor={anchor} align="end" role="menu" label="New ACP session" class="menu acp-start" trigger="new" onClose={onClose}>
      <div class="menu-title">ACP agents{cwd ? '' : ': open a project first'}</div>
      {agents.length === 0 && <p class="acp-note">The supervisor found no ACP agent it knows.</p>}
      {agents.map((a) => (
        <button type="button" role="menuitem" class="menu-row" key={a.id} data-acp-agent={a.id} disabled={!a.installed || !cwd || !!m.starting} onClick={() => go(a.id)}>
          <span class="lbl">{reveal(a.label ?? a.id)}</span>
          <span class="hint">{FOUND[a.found ?? (a.installed ? 'path' : 'none')] ?? a.found}</span>
        </button>
      ))}
      <div class="menu-sep" />
      {!custom ? (
        <button type="button" role="menuitem" class="menu-row" disabled={!cwd} onClick={() => setCustom(true)}>
          <span class="lbl">Custom ACP command…</span>
          <span class="hint">a program and its arguments</span>
        </button>
      ) : (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            const c = customCommand(exe, args, name);
            if (typeof c === 'string') setProblem(c);
            else {
              setProblem(null);
              go('acp:custom', c);
            }
          }}
        >
          <label>
            Program <input value={exe} placeholder="C:\…\my-agent.exe" aria-label="Program" data-autofocus onInput={(e) => setExe(e.currentTarget.value)} />
          </label>
          <label>
            Arguments, one a row (no shell)
            <textarea rows={3} value={args} aria-label="Arguments" onInput={(e) => setArgs(e.currentTarget.value)} />
          </label>
          <label>
            Name <input value={name} aria-label="Name" onInput={(e) => setName(e.currentTarget.value)} />
          </label>
          <span class="row">
            <button type="submit" class="btn btn-quiet" disabled={!!m.starting}>
              Start
            </button>
          </span>
        </form>
      )}
      {m.starting && <p class="acp-note">Starting…</p>}
      {problem && <p class="acp-err">{problem}</p>}
      {m.refused && !m.starting && (
        <p class="acp-err" role="status">
          {reveal(m.refused.agent)}: {refusalWords(m.refused.reason, m.refused.detail)}
        </p>
      )}
    </Popover>
  );
}

// ---- The view ----

export function View({ store, actions }: Props): JSX.Element | null {
  const id = link?.shown.value ?? null;
  const info = id === null ? undefined : model?.sessions.get(id);
  if (!model || !info || model.closed.has(info.id) || !inProject(store, info.cwd)) return null;
  return <Conversation key={info.id} info={info} actions={actions} />;
}

const KIND_WORD: Record<string, string> = {
  read: 'Read', edit: 'Edit', delete: 'Delete', move: 'Move', search: 'Search', execute: 'Command', think: 'Think', fetch: 'Fetch', switch_mode: 'Mode', other: 'Tool',
};
const VERB: Record<string, string> = {
  read: 'read files', edit: 'edit files', delete: 'delete files', move: 'move files', search: 'search', execute: 'run a command', think: 'think', fetch: 'fetch from the web', switch_mode: 'switch its mode',
};
const STATUS_WORD: Record<string, string> = { pending: 'Pending', in_progress: 'Running', completed: 'Done', failed: 'Failed' };
const OUTCOME: Record<string, string> = { selected: 'your click', cancelled: 'cancelled (Stop, or the tab closed)', withdrawn: 'withdrawn by the agent' };

function Paths({ tool }: { tool: Tool }): JSX.Element | null {
  if (!tool.paths?.length && !tool.outside) return null;
  return (
    <>
      {!!tool.paths?.length && (
        <ul class="acp-paths">
          {tool.paths.map((p, i) => (
            <li key={i}>
              <Txt s={p} />
            </li>
          ))}
        </ul>
      )}
      {tool.outside && <span class="acp-outside">outside this project</span>}
    </>
  );
}

function Details({ tool }: { tool: Tool }): JSX.Element {
  return (
    <>
      {tool.command !== undefined ? (
        <pre class="acp-cmd" aria-label="The command, in full">
          <Txt s={tool.command} />
        </pre>
      ) : (
        tool.raw_input !== undefined && (
          <pre class="acp-cmd" aria-label="Its input">
            <Txt s={tool.raw_input} />
          </pre>
        )
      )}
      <Paths tool={tool} />
      {tool.diffs?.map((d, i) => (
        <pre class="acp-diff" key={i}>
          <Txt s={d.path} />
          {'\n'}
          {(d.old_text ?? '').split('\n').filter((l, j, all) => l !== '' || j < all.length - 1).map((l, j) => (
            <span class="del" key={`d${j}`}>
              {'- '}
              <Txt s={l} />
              {'\n'}
            </span>
          ))}
          {d.new_text.split('\n').map((l, j) => (
            <span class="add" key={`a${j}`}>
              {'+ '}
              <Txt s={l} />
              {'\n'}
            </span>
          ))}
        </pre>
      ))}
    </>
  );
}

function ToolCard({ tool }: { tool: Tool }): JSX.Element {
  return (
    <div class="acp-tool" data-tool={tool.tool_call_id} data-status={tool.status}>
      <div class="acp-tool-head">
        <span class="acp-kind">{KIND_WORD[tool.kind ?? ''] ?? 'Tool'}</span>
        {tool.title !== undefined && (
          <span class="acp-words">
            <Txt s={tool.title} />
          </span>
        )}
        {tool.status && <span class="acp-status">{STATUS_WORD[tool.status] ?? tool.status}</span>}
      </div>
      <Details tool={tool} />
      {tool.output !== undefined && (
        <details>
          <summary>Output</summary>
          <pre class="acp-code">
            <Txt s={tool.output} />
          </pre>
        </details>
      )}
    </div>
  );
}

/**
 * A permission request: what it is about in full, and its own options as buttons, ordered by kind,
 * labelled with their names. None is the default (the card itself takes focus, never a button);
 * only a click answers, once.
 */
function PermissionCard({ id, label, p }: { id: number; label: string; p: Perm }): JSX.Element {
  const ref = useRef<HTMLElement>(null);
  useEffect(() => {
    const a = document.activeElement;
    if (!(a instanceof HTMLTextAreaElement || a instanceof HTMLInputElement)) ref.current?.focus();
  }, []);
  const busy = p.answering !== undefined || p.answered === true;
  return (
    <section class="acp-perm" role="group" aria-label="Permission request" tabIndex={-1} ref={ref} data-request={p.request_id}>
      <h3>
        {reveal(label)} wants to {VERB[p.tool.kind ?? ''] ?? 'use a tool'}
      </h3>
      <Details tool={p.tool} />
      {p.tool.title !== undefined && (
        <p class="acp-words">
          <Txt s={p.tool.title} />
        </p>
      )}
      {p.refused ? (
        <p class="acp-err">{p.refused === 'stale' ? 'This request is no longer open.' : `Your answer wasn’t sent: ${p.refused.replace(/_/g, ' ')}.`}</p>
      ) : (
        <div class="acp-opts">
          {ordered(p.options).map((o) => (
            <button type="button" class={o.kind.startsWith('allow') ? 'btn btn-quiet' : 'btn'} key={o.option_id} data-option={o.option_id} data-kind={o.kind} disabled={busy} aria-pressed={p.answering === o.option_id} onClick={() => model?.answer(id, p.request_id, o.option_id)}>
              {reveal(o.name)}
            </button>
          ))}
        </div>
      )}
      {busy && <p class="acp-note">Your answer is on its way.</p>}
    </section>
  );
}

function ModeChip({ info }: { info: Info }): JSX.Element | null {
  const [menu, setMenu] = useState(false);
  const modes = info.modes ?? [];
  if (!modes.length) return null;
  const now = modes.find((m) => m.id === info.current_mode);
  return (
    <span class="acp-modechip">
      <button type="button" class="btn" aria-haspopup="menu" aria-expanded={menu} data-acp-mode onClick={() => setMenu(!menu)}>
        Mode: {now ? reveal(now.name) : 'agent’s default'} ▾
      </button>
      {menu && (
        <div class="acp-menu" role="menu" aria-label="Modes">
          {modes.map((m) => (
            <button
              type="button"
              role="menuitemradio"
              class="menu-row"
              key={m.id}
              aria-checked={m.id === info.current_mode}
              data-mode={m.id}
              onClick={() => {
                setMenu(false);
                model?.pickMode(info.id, m);
              }}
            >
              <span class="lbl">{reveal(m.name)}</span>
              {m.asks_less && <span class="hint">asks first</span>}
            </button>
          ))}
        </div>
      )}
    </span>
  );
}

/** An in-page dialog over the conversation (never a window's): it takes focus, no button is the default. */
function Sheet({ label, children, onEscape }: { label: string; children: ComponentChildren; onEscape: () => void }): JSX.Element {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => ref.current?.focus(), []);
  return (
    <div class="acp-sheet-back">
      <div
        class="acp-sheet"
        role="dialog"
        aria-modal="true"
        aria-label={label}
        tabIndex={-1}
        ref={ref}
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.stopPropagation();
            onEscape();
          }
        }}
      >
        {children}
      </div>
    </div>
  );
}

function ModeSheet({ info, mode }: { info: Info; mode: Mode }): JSX.Element {
  const label = reveal(info.label);
  return (
    <Sheet label="A mode that asks less" onEscape={() => model?.cancelMode(info.id)}>
      <h3>
        {label}’s “{reveal(mode.name)}” mode
      </h3>
      <p>{saysAsksLess(mode) ? `${label} will run tools without asking you. Kaava won’t ask either.` : `You haven’t picked this mode in this session before. ${label} may ask you less in it.`}</p>
      {mode.description && (
        <p class="acp-words">
          <Txt s={mode.description} />
        </p>
      )}
      <span class="row">
        <button type="button" class="btn" data-confirm-mode onClick={() => model?.confirmMode(info.id)}>
          Use “{reveal(mode.name)}”
        </button>
        <button type="button" class="btn" onClick={() => model?.cancelMode(info.id)}>
          Cancel
        </button>
      </span>
    </Sheet>
  );
}

function CloseSheet({ info }: { info: Info }): JSX.Element {
  return (
    <Sheet label="Close this tab?" onEscape={() => model?.keepOpen(info.id)}>
      <h3>{reveal(info.label)} is asking for permission</h3>
      <p>Closing cancels it: {reveal(info.label)} is told the request was cancelled, and stops.</p>
      <span class="row">
        <button type="button" class="btn" data-close-anyway onClick={() => model?.close(info.id, true) && link && (link.shown.value = null)}>
          Close tab
        </button>
        <button type="button" class="btn" onClick={() => model?.keepOpen(info.id)}>
          Keep it open
        </button>
      </span>
    </Sheet>
  );
}

function ConversationsSheet({ info }: { info: Info }): JSX.Element | null {
  const c = model?.convs.get(info.id)?.conversations;
  if (!c || !model) return null;
  return (
    <Sheet label="Choose conversation" onEscape={() => model?.closeConversations(info.id)}>
      <h3>{reveal(info.label)}’s conversations in this folder</h3>
      {c === 'asking' ? (
        <p class="acp-note">Asking {reveal(info.label)}…</p>
      ) : c.refused ? (
        <p class="acp-err">{reveal(info.label)} doesn’t list its conversations here.</p>
      ) : c.list.length === 0 ? (
        <p class="acp-note">None.</p>
      ) : (
        <ul>
          {c.list.map((x) => {
            const row = model!.rowOf(info.agent, x.conv_id);
            return (
              <li key={x.conv_id} data-conv={x.conv_id}>
                <Txt s={x.title ?? x.conv_id} />
                {x.updated && <span class="acp-note"> · {reveal(x.updated)}</span>}{' '}
                {row !== undefined ? (
                  <button type="button" class="btn" onClick={() => (model!.closeConversations(info.id), model!.resume(row))}>
                    Resume
                  </button>
                ) : (
                  <span class="acp-note">not one Kaava kept: open it in {reveal(info.label)} itself</span>
                )}
              </li>
            );
          })}
        </ul>
      )}
      <span class="row">
        <button type="button" class="btn" onClick={() => model?.closeConversations(info.id)}>
          Close
        </button>
      </span>
    </Sheet>
  );
}

function SignIn({ info, actions }: { info: Info; actions: Actions }): JSX.Element {
  const label = reveal(info.label);
  return (
    <div class="acp-panel" data-sign-in>
      <strong>{label} asks you to sign in.</strong>
      <span class="row">
        {(info.auth_methods ?? []).map((a) => (
          <button type="button" class="btn" key={a.id} data-method={a.id} title={a.description ? reveal(a.description) : undefined} onClick={() => model?.authenticate(info.id, a.id)}>
            {reveal(a.name)}
          </button>
        ))}
      </span>
      <span>Or sign in with {label}’s own command in a terminal, then start a new ACP session.</span>
      <span class="row">
        <button type="button" class="btn" onClick={() => actions.spawn('shell', false, info.cwd)}>
          Open a terminal here
        </button>
      </span>
    </div>
  );
}

function Composer({ info }: { info: Info }): JSX.Element {
  const [text, setText] = useState('');
  const ref = useRef<HTMLTextAreaElement>(null);
  useEffect(() => ref.current?.focus(), []);
  const ok = canPrompt(info);
  const send = (): void => {
    if (model?.submit(info.id, text)) setText('');
  };
  return (
    <form
      class="acp-compose"
      onSubmit={(e) => {
        e.preventDefault();
        send();
      }}
    >
      <textarea
        ref={ref}
        value={text}
        aria-label={`Message ${reveal(info.label)}`}
        placeholder={ok ? `Message ${reveal(info.label)} (Enter sends, Shift+Enter a new line)` : `${reveal(info.label)} isn’t ready`}
        disabled={!ok}
        onInput={(e) => setText(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
            e.preventDefault();
            send();
          }
        }}
      />
      <button type="submit" class="btn btn-quiet" disabled={!ok || !text.trim()}>
        Send
      </button>
    </form>
  );
}

const k = (n: number): string => (n >= 1000 ? `${Math.round(n / 1000)}k` : String(n));

function Conversation({ info, actions }: { info: Info; actions: Actions }): JSX.Element {
  const m = model!;
  const c = m.conv(info.id);
  const stream = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  useEffect(() => {
    const el = stream.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  });
  const openPerms = m.open(info.id);
  const open = (url: string): void => actions.openUrl?.(url);
  const st = stateOf(info);
  return (
    <div
      class="acp"
      role="tabpanel"
      aria-label={`${titleOf(info)} (ACP)`}
      data-acp-view={info.id}
      onKeyDown={(e) => {
        if (e.key === 'Escape' && !c.confirm && !c.closeAsk && !c.conversations && running(info)) {
          e.preventDefault();
          m.stop(info.id);
        }
      }}
    >
      <header class="acp-head">
        <span class="acp-name">{titleOf(info)}</span>
        <span class="acp-tag">ACP</span>
        <span class={`sbadge ${KIND[st] ?? 'idle'}`} data-acp-state={st}>
          <Glyph state={GLYPH[st] ?? 'idle'} />
          {wordOf(info)}
        </span>
        <ModeChip info={info} />
        {c.usage && (
          <span class="acp-usage">
            {k(c.usage.used)} of {k(c.usage.size)} context{c.usage.cost ? ` · ${c.usage.cost.amount} ${reveal(c.usage.cost.currency)}` : ''}, from {reveal(info.label)}
          </span>
        )}
        <span class="grow" />
        {running(info) && (
          <button type="button" class="btn" data-acp-stop onClick={() => m.stop(info.id)}>
            Stop
          </button>
        )}
        {info.list && (
          <button type="button" class="btn" onClick={() => m.listConversations(info.id)}>
            Choose conversation…
          </button>
        )}
        <button type="button" class="btn" data-acp-close onClick={() => closeTab(info.id)}>
          Close
        </button>
      </header>
      <div class="acp-stream" role="log" aria-live="polite" ref={stream} onScroll={(e) => (stick.current = e.currentTarget.scrollTop + e.currentTarget.clientHeight >= e.currentTarget.scrollHeight - 24)}>
        {c.items.map((it, n) => {
          if (it.k === 'msg')
            return (
              <div class="acp-msg" data-role={it.role} key={n}>
                <Markdown s={it.text} open={open} />
              </div>
            );
          if (it.k === 'tool') return <ToolCard tool={it.tool} key={`t${it.tool.tool_call_id}`} />;
          if (it.k === 'note')
            return (
              <div class="acp-note" data-tone={it.tone} key={n}>
                <Txt s={it.text} />
              </div>
            );
          if (!it.closed)
            return (
              <div class="acp-note" key={`p${it.request_id}`}>
                Waiting for your answer, below.
              </div>
            );
          const chosen = it.options.find((o) => o.option_id === it.closed!.option_id);
          return (
            <div class="acp-note" key={`p${it.request_id}`} data-closed={it.request_id}>
              Permission: {chosen ? `“${reveal(chosen.name)}”, ` : ''}
              {OUTCOME[it.closed.outcome] ?? it.closed.outcome}.
            </div>
          );
        })}
        {info.ended && (
          <div class="acp-panel">
            <span>{info.detail ? reveal(info.detail) : `${reveal(info.label)} has ended.`}</span>
            {info.resume && info.row !== undefined && (
              <span class="row">
                <button type="button" class="btn" onClick={() => m.resume(info.row!)}>
                  Resume
                </button>
              </span>
            )}
          </div>
        )}
      </div>
      {!!c.plan?.length && (
        <ol class="acp-plan" aria-label="The agent’s plan">
          {c.plan.map((e, i) => (
            <li key={i} data-status={e.status}>
              <Txt s={e.content} />
              {e.status && e.status !== 'pending' ? ` (${reveal(e.status).replace(/_/g, ' ')})` : ''}
            </li>
          ))}
        </ol>
      )}
      <div class="acp-pinned">
        {info.state === 'sign_in' && !info.ended && <SignIn info={info} actions={actions} />}
        {openPerms.map((p) => (
          <PermissionCard id={info.id} label={info.label} p={p} key={p.request_id} />
        ))}
        {c.refusal && <p class="acp-err">{reveal(c.refusal)}</p>}
      </div>
      {c.pending.length > 0 && (
        <ul class="acp-receipts" aria-label="Your prompts on their way">
          {c.pending.map((p) => (
            <li key={p.prompt_id} data-state={p.state} data-prompt={p.prompt_id}>
              {p.state === 'held' ? 'Held until this turn ends: ' : p.state === 'refused' ? `Not sent (${reasonWords(p.reason)}): ` : 'Sending: '}“{reveal(p.text.length > 80 ? `${p.text.slice(0, 80)}…` : p.text)}”
              {p.state === 'refused' && (
                <button type="button" class="btn" onClick={() => m.dismiss(info.id, p.prompt_id)}>
                  Dismiss
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
      <Composer info={info} />
      {c.confirm && <ModeSheet info={info} mode={c.confirm} />}
      {c.closeAsk && <CloseSheet info={info} />}
      <ConversationsSheet info={info} />
    </div>
  );
}
