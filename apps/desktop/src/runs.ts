// Playbooks and their runs' link to the supervisor (FEATURE_PLAYBOOKS; crates/kaava-ipc/src/playbooks.rs,
// the controller plan's M2.4 and M2.5): all the main bundle keeps of them. The messages are read,
// checked and acted on by the `runs` chunk (state/runs.ts), loaded at a welcome that lists the
// feature; the run strip (ui/RunStrip.tsx) and Strategy Studio (ui/Studio.tsx) are chunks of their
// own. The signals live here because a lazy chunk never imports `@preact/signals` (K7: it would
// split Preact's hooks out of the main bundle); the chunk writes them, and keeps the object of a
// run that did not change, so a strip that shows it is not drawn again.
//
// **Nothing here types.** A step's Send fills the composer (its To, Mode and text) and the user's
// Enter sends it, with the step's `compose_id`, under the composer's rules (MC2, MC3, MC11).
import { signal } from '@preact/signals';
import type { ProjectKey } from './state/projects';

/** In `welcome.features` (with `persist`): the supervisor keeps playbooks and runs them. */
export const FEATURE_PLAYBOOKS = 'playbooks';
/** In `welcome.features`: a team's subagent files, written only as the user approved them (crates/kaava-ipc/src/agent_files.rs). */
export const FEATURE_AGENT_FILES = 'agent_files';
/** Smart mode (the Chief of Staff plan, Part S): Smart team leads, `spend`, the ledger's offers, `spawn_facts`. */
export const FEATURE_SMART = 'smart';

export type StepMode = 'ask' | 'plan' | 'delegate' | 'review';
export type Effort = 'low' | 'medium' | 'high' | 'xhigh' | 'max' | 'unknown';
export type StepStateKind = 'waiting' | 'ready' | 'sent' | 'finished' | 'approved' | 'skipped' | 'held' | 'refused' | 'unknown';

/** A step as saved (`kaava.playbook/1`). */
export interface PlaybookStep {
  id: string;
  to: string;
  mode: StepMode;
  effort: Effort;
  when: string;
  text: string;
  count?: number;
  root?: string;
  profile?: string;
  /** The model it suits: a new tab's `ANTHROPIC_MODEL`; a hint to a running tab. */
  model?: string;
  /** Its new tabs' subagents' (`CLAUDE_CODE_SUBAGENT_MODEL`, `CLAUDE_CODE_SUBAGENT_EFFORT`). */
  subagent_model?: string;
  subagent_effort?: Effort;
  /** Its new tabs' team uses the approved subagent files: no `CLAUDE_CODE_EFFORT_LEVEL`. */
  agent_files?: boolean;
}

/** One subagent's own model and effort (by index; through the team's approved subagent files). */
export interface SubagentPick {
  model?: string;
  effort?: Effort;
  /** The Chief of Staff's role (crates/kaava-ipc/src/cos.rs `CosRole`): its agent file's body. */
  role?: CosRole;
  /** Accepted brief tweaks: its role body's addendum. */
  notes?: string;
}

/** The Chief of Staff's roles and leeway levels (strict on the wire: each decides a brief). */
export type CosRole = 'architect' | 'scout' | 'team_lead' | 'implementer' | 'merger' | 'reviewer_standards' | 'reviewer_spec';
export type Leeway = 'ask' | 'plan' | 'goal';
/** The architect's model: Opus at high (xhigh, max), or Fable; never lower. */
export interface ArchitectPick {
  model: 'opus' | 'fable';
  effort?: Effort;
}
/** The goal a Chief of Staff team builds: the role bodies' placeholders (no goal text). */
export interface CosTeam {
  folder: string;
  integration?: string;
  heartbeat_min?: number;
  fixed?: string;
}

/** Team Builder's tree (crates/kaava-ipc/src/playbooks.rs `TeamSpec`): the lead, its team leads, their subagents. */
export interface TeamNode {
  label: string;
  model?: string;
  effort?: Effort;
  subagent_model?: string;
  subagent_effort?: Effort;
  subagents: string[];
  /** Subagent `i`'s own model and effort at `i` (shorter: the node's subagent defaults). */
  picks?: SubagentPick[];
  /** A team lead in a Claude tab of its own (the lead always is one). */
  tab?: boolean;
  /** That tab in a worktree of its own (`claude --worktree`). */
  worktree?: boolean;
  /** A team lead node's Chief of Staff role (`team_lead`). */
  role?: CosRole;
  notes?: string;
  /** Smart mode (Part S): Fixed (absent) or Smart; a token budget; the model allowlist (in the brief only). */
  models?: 'fixed' | 'smart';
  budget?: number;
  allowed?: string[];
}

export interface TeamSpec {
  name: string;
  lead: TeamNode;
  teams: TeamNode[];
  limits: { total: number; parallel: number };
  /** Per-agent models through the approved subagent files in `.claude/agents/kaava/` (opted in). */
  agent_files?: boolean;
  architect?: ArchitectPick;
  leeway?: Leeway;
  cos?: CosTeam;
}

/** The supervisor's last word on a project's agent files (`agent_files`, `agent_files_preview`, `agent_files_refused`), as sent. */
export type AgentFilesReply = Record<string, unknown> & { type: 'agent_files' | 'agent_files_preview' | 'agent_files_refused' };

/** Team Builder's sheet, for a project: a saved team (`id`), the Opus preset, or a new one. */
export interface TeamOpen {
  project: ProjectKey;
  folder: string;
  id?: string;
  preset?: 'opus';
  /** A team the Chief of Staff sheet shaped from the plan, and its lead's tab. */
  shaped?: TeamSpec;
  lead?: number;
  /** Told each edit of the tree: the Chief of Staff sheet keeps the shaped team (its E2E fixes, B4). */
  keep?: (spec: TeamSpec) => void;
  /** Every ticket is merged (E2E run 3): the team is shown read-only, nothing pending. */
  done?: boolean;
}

/** The Chief of Staff sheet (ui/CosStart.tsx), open for a project. */
export interface CosOpen {
  project: ProjectKey;
  folder: string;
}

/** `questions_reply`: the newest `kaava-questions` block of a tab, as the supervisor read it. */
export interface QuestionsReply {
  type: 'questions_reply';
  session_id: number;
  text?: string;
  at?: number;
  block?: { round: number; questions: Array<{ n: number; q: string; recommended: string; why?: string }>; done?: boolean; summary?: string };
  line?: number;
  column?: number;
  message?: string;
}

export interface PlaybookInfo {
  id: string;
  name: string;
  steps: PlaybookStep[];
  builtin: boolean;
  updated: number;
  /** The folder a saved one is scoped to (absent: every project offers it). */
  project?: string;
  /** A saved team's tree (Team Builder opens it). */
  team?: TeamSpec;
}

export interface StepRefusal {
  reason: string;
  detail?: string;
}

export interface Recipient {
  session_id?: number;
  new?: { root: string; profile?: string; isolated?: { name: string; branch: string } };
  permission_mode?: string;
}

export interface PlannedStep {
  id: string;
  to: Recipient[];
  mode: StepMode;
  effort: Effort;
  when: string;
  text: string;
  refused?: StepRefusal;
  model?: string;
  subagent_model?: string;
  subagent_effort?: Effort;
  /** A new tab's model and effort variables as it will start (no value: taken out). */
  env?: Array<{ name: string; value?: string }>;
}

/** `run_plan`: the dry run, as `run_start` would start it. */
export interface RunPlan {
  type: 'run_plan';
  plan_id: string;
  project: string;
  name: string;
  goal: string;
  steps: PlannedStep[];
  shared_copy?: Array<{ steps: string[]; worktree: string }>;
  new_tabs: number;
}

export interface StepState {
  id: string;
  state: StepStateKind;
  sessions: number[];
  to: string;
  mode: StepMode;
  effort: Effort;
  when: string;
  text: string;
  compose_id: string;
  new_tabs?: number;
  spawned?: boolean;
  ready_since?: number;
  evidence?: { kind: string; at: number; detail: string };
  refused?: StepRefusal;
  model?: string;
}

/** A run as the strip shows it: the supervisor's, with the last refusal of one of its actions. */
export interface RunView {
  run_id: string;
  project: string;
  name: string;
  goal: string;
  started_at: number;
  steps: StepState[];
  asks?: Array<{ from: number; to: number; steps: string[] }>;
  /** The words of the last `run_refused` for this run (Skip, a new tab that could not start). */
  note?: string;
}

/** What Studio waits for: a dry run's plan, a refusal (with its line), or a save. */
export type RunReply =
  | RunPlan
  | { type: 'playbook_refused'; line?: number; column?: number; message: string }
  | { type: 'run_refused'; reason: string; detail?: string }
  | { type: 'pending'; save?: boolean }
  | PlaybookReply
  | TeamReply
  | { type: 'saved'; at: number };

/** Team Builder's Describe: the `kaava-team` block Claude wrote, and the team the parser took from it. */
export interface TeamReply {
  type: 'team_reply';
  session_id: number;
  text?: string;
  at?: number;
  team?: TeamSpec;
  line?: number;
  column?: number;
  message?: string;
}

/** Describe's answer: the `kaava-playbook` block Claude wrote, and the parser's error if it has one. */
export interface PlaybookReply {
  type: 'playbook_reply';
  session_id: number;
  text?: string;
  at?: number;
  line?: number;
  column?: number;
  message?: string;
}

/** Studio's sheet, for a project: a preset to edit (or none: a new one), or to run (`preview`). */
export interface StudioOpen {
  project: ProjectKey;
  folder: string;
  id?: string;
  preview?: boolean;
}

export type RunMsg = Record<string, unknown> & { type: string };

export const runsLink = {
  /** The supervisor lists FEATURE_PLAYBOOKS and the link is open. */
  on: signal(false),
  /** Each project's active run (one per project, MC19), by its folder's key (state/projects.ts `folderKey`). */
  runs: signal<ReadonlyMap<string, RunView>>(new Map()),
  /** Every playbook: the built-ins, then the saved ones. */
  playbooks: signal<readonly PlaybookInfo[]>([]),
  /** Studio's sheet, open for a project, or not. */
  studio: signal<StudioOpen | null>(null),
  /** Team Builder's sheet (ui/TeamBuilder.tsx), open for a project, or not. */
  team: signal<TeamOpen | null>(null),
  /** Studio's last answer. */
  reply: signal<RunReply | null>(null),
  /** The supervisor lists FEATURE_AGENT_FILES. */
  filesOn: signal(false),
  /** Its last answer about a project's agent files (the guided flow, ui/AgentFiles.tsx, reads it). */
  files: signal<AgentFilesReply | null>(null),
  /** The Chief of Staff sheet, open for a project, or not; and its questions panel's last read. */
  cos: signal<CosOpen | null>(null),
  questions: signal<QuestionsReply | null>(null),
  /** The team whose agent files were last approved, and for which folder (kept with no Save: E2E run 4). */
  approved: signal<{ folder: string; spec: TeamSpec; at: number } | null>(null),
  /** The supervisor lists FEATURE_SMART; and its last `spawn_facts` (the Spend view checks it). */
  smartOn: signal(false),
  spawns: signal<Record<string, unknown> | null>(null),
  send: null as ((m: RunMsg) => void) | null,
  /** The chunk's reader of the messages main's own parse doesn't know (set when it loads). */
  take: null as ((raw: string) => boolean) | null,
  /** The inbox's, an image's and a capture's replies (FEATURE_MOCKUPS), for state/mockups.ts once a view loads it. */
  mockups: null as ((m: Record<string, unknown>) => void) | null,
};

export type RunsLink = typeof runsLink;

let gen = 0;

/** main.ts at each welcome, and with null at each close: a new connection has no run told yet. */
export function connectRuns(send: ((m: RunMsg) => void) | null, features: readonly string[]): void {
  const on = send !== null && features.includes(FEATURE_PLAYBOOKS);
  const l = runsLink;
  l.send = on ? send : null;
  l.runs.value = new Map();
  l.reply.value = l.files.value = l.questions.value = l.spawns.value = null;
  l.filesOn.value = on && features.includes(FEATURE_AGENT_FILES);
  l.smartOn.value = on && features.includes(FEATURE_SMART);
  l.on.value = on;
  if (!on) l.studio.value = l.team.value = l.cos.value = null;
  const g = ++gen;
  if (on) void import('./state/runs').then((m) => g === gen && m.start(runsLink));
}
