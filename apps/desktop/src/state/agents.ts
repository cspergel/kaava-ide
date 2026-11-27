// Agent adapters: the only place that knows a particular agent CLI. The status model (status.ts)
// is agent-agnostic: it asks the adapter that detects a session what that session's terminal
// signals mean, and a session no adapter detects (a shell, another CLI) gets only the neutral
// states (idle, and Done or Failed from its exit). Kaava supports Claude Code only for now; other
// CLIs (Codex, Gemini) would each be one more adapter here. The chrome's words for an agent
// ("Claude Code", "New Claude session") come from its adapter too, so no surface names one.
import { signal } from '@preact/signals';
import type { SignalsMsg } from '../protocol';

/** What a session's terminal tells (the supervisor's `signals`, plan Task 13): raw facts, unclassified. */
export interface SessionSignals {
  /** The terminal title (OSC 0 / OSC 2). */
  title?: string;
  /** OSC 9;4 progress: state 0 none, 1 normal, 2 error, 3 indeterminate, 4 paused; value 0-100. */
  progress?: { state: number; value: number };
  /** A bell (BEL outside a string) or a notification sequence since the last signals. */
  bell?: boolean;
  /** A screen marker (none is needed for Claude Code: the research of Task 3). */
  marker?: string;
  /** The cursor is hidden (DECTCEM reset), as settled by the supervisor (held 300 ms). */
  cursorHidden?: boolean;
}

/**
 * A `signals` message as the status model takes it: what is known, and a bell only if one rang.
 * main.ts and the phone (apps/phone/src/model.ts) both take it from here, so the status model gets
 * the same facts from the same message on either side (the phone companion plan, PH8).
 */
export function sessionSignals(m: SignalsMsg): SessionSignals {
  const s: SessionSignals = { cursorHidden: m.cursor_hidden ?? false, bell: m.bell ?? false };
  if (m.title !== undefined) s.title = m.title;
  if (m.progress !== undefined) s.progress = m.progress;
  return s;
}

/** What an agent is doing: working, waiting on the user, or idle at its prompt. */
export type Phase = 'working' | 'waiting' | 'idle';

export interface AgentAdapter {
  /** A short stable name ("claude"). */
  readonly id: string;
  /** How the chrome names it ("Claude Code"). */
  readonly label?: string;
  /**
   * What starts it (a supervisor program, or an agent's id for `spawn_agent`), and the new-session
   * menu's words for that.
   */
  readonly launch?: { program: string; label: string };
  /**
   * Whether this adapter knows the session, by its kind (`program`: the supervisor's program, or a
   * non-Claude agent's id from `SessionInfo.agent`), and its title once known.
   */
  detect(session: { program: string; title?: string }): boolean;
  /** What the signals say, or 'unknown': never a guess (a false "needs you" teaches people to ignore alerts). */
  classify(signals: SessionSignals): Phase | 'unknown';
  /** What it can do (the supervisor's `Caps`): surfaces ask these, not the program. */
  readonly caps?: AgentCaps;
}

/** The supervisor's `agents::Caps`, as far as the desktop uses them (the adapters plan, AP4). */
export interface AgentCaps {
  link: boolean;
  transcript: boolean;
  children: boolean;
  composer: boolean;
  isolate: boolean;
}

/** A title that starts with a spinner glyph and a space (`◐ topic`, `◑ topic`), anything but `✳`. */
const SPINNER_TITLE = /^[^\p{L}\p{N}\s✳] /u;

/**
 * Claude Code, by the rule of docs/research/2026-11-24-claude-terminal-signals.md (Claude Code
 * 2.1.330): working while the title starts with a spinner glyph; otherwise waiting on the user
 * while the cursor is hidden (a permission, a question, the folder-trust dialog); otherwise idle.
 * No standard sequence (OSC 9;4, BEL, OSC 9/777/99) carries anything here, so a bell or progress
 * alone says nothing. The 300 ms hold that settles the cursor is the supervisor's (Task 13): the
 * signals it sends are already settled. With neither a title nor the cursor known: unknown.
 */
export const CLAUDE: AgentAdapter = {
  id: 'claude',
  label: 'Claude Code',
  launch: { program: 'claude', label: 'New Claude session' },
  caps: { link: true, transcript: true, children: true, composer: true, isolate: true },
  detect: (session) => session.program === 'claude',
  classify: (s) => {
    if (s.title === undefined && s.cursorHidden === undefined) return 'unknown';
    if (s.title !== undefined && SPINNER_TITLE.test(s.title)) return 'working';
    return s.cursorHidden === true ? 'waiting' : 'idle';
  },
};

/** Codex's title spinner frames (openai/codex 57b493a, `TERMINAL_TITLE_SPINNER_FRAMES`). */
const CODEX_SPINNER = /^(● )?[⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏]( |$)/u;

/**
 * Codex CLI (the adapters plan, Part C), by the rule its public source states (openai/codex 57b493a,
 * `tui/src/chatwidget/status_surfaces.rs`; the supervisor's `agents::codex::adapter::phase`, one
 * shared fixture): working while the title starts with a spinner frame; waiting while it says
 * `[ ! ] Action Required` (or its blink, `[ . ]`); otherwise idle. The cursor says nothing here.
 * To be confirmed by the recording H-P1. Its tabs are `shell` to the supervisor's wire, with
 * `agent: "codex"`; offered in the new-session menu only once the supervisor finds it installed.
 */
export const CODEX: AgentAdapter = {
  id: 'codex',
  label: 'Codex CLI',
  launch: { program: 'codex', label: 'New Codex session' },
  caps: { link: true, transcript: false, children: false, composer: false, isolate: false },
  detect: (session) => session.program === 'codex',
  classify: (s) => {
    if (s.title === undefined) return 'unknown';
    if (s.title.startsWith('[ ! ] Action Required') || s.title.startsWith('[ . ] Action Required')) return 'waiting';
    return CODEX_SPINNER.test(s.title) ? 'working' : 'idle';
  },
};

/** The adapters the app uses, in the order they are asked. */
export const AGENTS: readonly AgentAdapter[] = [CLAUDE, CODEX];

/**
 * The non-Claude agents the supervisor offers now (its `agents` reply: installed ones only), so a
 * user without Codex sees no new launcher (P1).
 */
export const offered = signal<readonly string[]>([]);

/** A session's kind for the adapters: a non-Claude agent's id (`agent`), else its program. */
export const kindOf = (info: { program: string; agent?: string }): string => info.agent ?? info.program;

/** What a session's program is called: its agent's name, or "Shell" for a program no adapter knows. */
export function programLabel(program: string, agents: readonly AgentAdapter[] = AGENTS): string {
  return agents.find((a) => a.detect({ program }))?.label ?? (program === 'shell' ? 'Shell' : program);
}

/** What a session's agent can do: its adapter's caps, none for a program no adapter knows. */
export function capsOf(program: string, agents: readonly AgentAdapter[] = AGENTS): AgentCaps | undefined {
  return agents.find((a) => a.detect({ program }))?.caps;
}

/** The new-session menu: Claude, each other agent the supervisor offers, then a shell. */
export function launchers(agents: readonly AgentAdapter[] = AGENTS, others: readonly string[] = offered.value): Array<{ program: string; label: string }> {
  return [...agents.flatMap((a) => (a.launch && (a.id === 'claude' || others.includes(a.id)) ? [a.launch] : [])), { program: 'shell', label: 'New shell' }];
}
