// The Chief of Staff's prompts (docs/plans/2026-11-28-chief-of-staff-teams.md, §4.1, §4.2, §2.2,
// §2.9, §2.10, §2.11): pure text, in a chunk shared by the Chief of Staff sheet (ui/CosStart.tsx)
// and Team Builder. **Each one only fills the composer**: the user sees it, can edit it, and only the
// user's Enter sends it (R2). Nothing here types, and no text names `/model` or `/effort`; the
// optional `/goal` start of the build prompt is the user's checkbox, off by default.
//
// The goal's own words go only into the composer (the interview prompt), never into a file Kaava
// writes or a row it keeps (CS12): the agent files name the goal's folder, its slug.
import type { Leeway, QuestionsReply, TeamSpec } from '../runs';

/** The Chief of Staff's folder when the project has none set (crates/kaava-ipc/src/cos.rs `DEFAULT_FOLDER`). */
export const DEFAULT_ROOT = 'docs/cos';
/** The heartbeat's default (question 7). */
export const HEARTBEAT = 10;
/** The longest slug (agent_files.rs `SLUG_MAX`). */
const SLUG_MAX = 40;

/** A goal's slug, as the supervisor slugs a label: lower-case a-z 0-9, `-` between words, 40 at most. */
export function slugOf(goal: string): string {
  let out = '';
  for (const c of goal.toLowerCase()) {
    if (out.length >= SLUG_MAX) break;
    if (/[a-z0-9]/.test(c)) out += c;
    else if (out && !out.endsWith('-')) out += '-';
  }
  return out.replace(/-+$/, '');
}

/** A folder the user typed, as the setting keeps it: `/`-separated, no leading or trailing `/`. */
export const rootOf = (typed: string): string => typed.trim().replace(/\\/g, '/').replace(/^\/+|\/+$/g, '').replace(/\/{2,}/g, '/');
/** A folder the check takes (format.rs `cos_folder_ok`): parts of A-Z a-z 0-9 . _ -, never `.` or `..`. */
export const folderOk = (f: string): boolean => f.length > 0 && f.length <= 200 && f.split('/').every((p) => /^[A-Za-z0-9._-]+$/.test(p) && p !== '.' && p !== '..');

/** The plan phase a Chief of Staff run builds: the newest with a `spec`, else the newest one (none: no phases). */
export function specPhase(plan: Record<string, unknown> | undefined): string | undefined {
  const phases = Array.isArray(plan?.phases) ? (plan.phases as unknown[]).filter((p): p is Record<string, unknown> => typeof p === 'object' && p !== null && typeof (p as { id?: unknown }).id === 'string') : [];
  return ([...phases].reverse().find((p) => typeof p.spec === 'string') ?? phases[phases.length - 1])?.id as string | undefined;
}

/** The skills Kaava offers to use when a project has them (§2.9), with or without a plugin prefix. */
export const SKILLS = ['grilling', 'to-spec', 'to-tickets', 'implement-spec', 'code-review', 'tdd'] as const;
/** The skill folder names a survey listed that are ones Kaava knows (`plugin:to-tickets` counts). */
export const skillsFound = (names: readonly string[]): string[] => SKILLS.filter((s) => names.some((n) => n === s || n.endsWith(`:${s}`)));

/** The block's shape, as the interview prompt shows it (§3.3). */
export const QUESTIONS_EXAMPLE = '{"round": 1, "questions": [{"n": 1, "q": "…", "recommended": "…", "why": "…"}], "done": false, "summary": null}';

/** The Chief of Staff folder of goal folder `folder` (`<root>/<slug>`, §3.0). */
export function rootOfGoal(folder: string): string {
  const f = folder.replace(/\/+$/, '');
  const i = f.lastIndexOf('/');
  return i > 0 ? f.slice(0, i) : DEFAULT_ROOT;
}

/**
 * The E2E run of 2026-11-28 (the plan's "E2E fixes"): a prompt that only named Kaava's formats sent
 * the lead looking for them in the user's home and in Kaava's own source. Every prompt now says
 * this, and carries the formats it needs inline.
 */
export const LOOK_NOWHERE = "Look nothing up outside this project: everything you need about Kaava's formats is in this message.";

/** §4.1: the lead's interview prompt. `skills`: the ones found and chosen (Use them); `root`: the Chief of Staff folder. */
export function interviewPrompt(goal: string, skills: readonly string[] = [], root = DEFAULT_ROOT): string {
  const use = skills.includes('grilling') ? ' Use your grilling skill for the rounds, in the format below.' : '';
  return [
    `You are the Chief of Staff for this goal: ${goal.trim()}. You coordinate; you delegate work to fresh-context subagents by pointer (files, commits, sections), never by pasting.`,
    `First, interview me in rounds to settle the design.${use} Keep a design tree; each round ask only the questions whose prerequisites are settled, numbered, each with your recommended answer worded so that "yes" accepts it. Look facts up in this project yourself (start a read-only subagent if needed); ask me only for decisions.`,
    `End each round with one \`\`\`kaava-questions block in this shape: ${QUESTIONS_EXAMPLE}. When nothing is left to decide, send the block with "done": true and a short summary, and wait for my confirmation. Change no file until I confirm: my confirmation brings the file formats.`,
    `${LOOK_NOWHERE} Read ${root}/log/index.md first if it exists.`,
  ].join('\n\n');
}

/** The ticket file's template (§3.2), as the Confirm shows it. */
export const TICKET_TEMPLATE = '---\nid: T01\ntitle: …\narea: …\nsize: S\nafter: []\ncontext: [interfaces#…]\n---\n## Goal\n## Acceptance\n## Out of scope\n## Report';

/** A compact `kaava.build-plan/2` skeleton (§3.1) for goal folder `folder`: one phase with its spec, one task. */
export function planSkeleton(folder: string): string {
  return JSON.stringify({
    schema: 'kaava.build-plan/2',
    title: '…',
    cos: { folder, integration: '<your branch>' },
    phases: [{ id: 'S1', name: '… (spec)', spec: `${folder}/spec.md` }],
    tasks: [{ id: 'T01', phase: 'S1', name: '…', does: '…', state: 'not_started', after: [], area: '…', size: 'S', ticket: `${folder}/tickets/01-….md`, context: ['interfaces#…'] }],
    revisions: [{ at: '<ISO time>', by: LEAD_NAME, summary: 'tickets written' }],
  });
}

/** When the Confirm says to stop (§2.10): at Ask and at Plan, then go, once for the spec and the tickets; at Goal-level, not. */
const STOP: Record<Leeway, string> = {
  ask: 'Then stop for my review of the spec and the tickets.',
  plan: 'Then stop once for my review of the spec and the tickets; after my OK you go on within your leeway.',
  goal: "Don't stop for a review: when they are written, say so, and wait for the build prompt (I approve the team in Kaava first).",
};

/** The panel's Confirm (§2.2 step 5), and with the skills chosen (§2.9): the formats inline, the stop by leeway. */
export function confirmText(folder: string, skills: readonly string[] = [], leeway: Leeway = 'ask'): string {
  const use = skills.filter((s) => s === 'to-spec' || s === 'to-tickets');
  const how = use.length > 0 ? ` Use your ${use.join(' and ')} skill${use.length > 1 ? 's' : ''} for them, in the formats below.` : '';
  const root = rootOfGoal(folder);
  return [
    `Confirmed. Write the spec and the tickets as agreed.${how} ${LOOK_NOWHERE}`,
    `The files: ${folder}/spec.md (Problem, Solution, User stories, Implementation decisions, Testing decisions, Out of scope, Notes); ${folder}/contracts.md (dated decisions); ${folder}/tickets/NN-slug.md, one tracer-bullet ticket each; later ${folder}/reports/ (with a .gitignore of *) and ${folder}/reviews/. Beside them: ${root}/log/ (index.md and dated pages) and ${root}/context/ (the scouts' pack: modules, interfaces, conventions, rules, commands, pitfalls .md).`,
    `A ticket file:\n${TICKET_TEMPLATE}`,
    `The task graph: the first \`\`\`json block of docs/BUILD-PLAN.md (start the file if there is none; else keep what is there, add the phase and its tasks, and set "schema" to kaava.build-plan/2), in this shape: ${planSkeleton(folder)}. A task per ticket; after lists the ids it waits on; state is not_started, working, needs_you, in_review, done (merged) or failed; size S (under an hour), M (one context window) or L (split it).`,
    STOP[leeway],
  ].join('\n\n');
}

/** One answer in the panel: Yes (the recommendation) on, or the user's own words. */
export interface Answer {
  yes: boolean;
  text: string;
}

/** The panel's Answer: "1. yes" or "2. no: <the user's words>", one a line, in the block's order. */
export function answerText(block: NonNullable<QuestionsReply['block']>, answers: readonly Answer[]): string {
  return block.questions
    .map((q, i) => {
      const a = answers[i] ?? { yes: true, text: '' };
      const words = a.text.trim().replace(/\s*\n\s*/g, ' ');
      return a.yes && !words ? `${q.n}. yes` : a.yes ? `${q.n}. yes: ${words}` : `${q.n}. no${words ? `: ${words}` : ''}`;
    })
    .join('\n');
}

/** §2.10: each level's words, what the leads may do alone, and the report kinds that wait (cos.rs `Leeway::waiting`). */
export const LEEWAY: Record<Leeway, { words: string; may: string; waits: readonly string[] }> = {
  ask: { words: 'Ask', may: 'do nothing beyond your tickets', waits: ['replan', 'scope', 'reroute', 'budget', 'outside', 'phase'] },
  plan: { words: 'Plan, then go', may: "you may re-split a ticket, add follow-up tickets inside the spec's scope, re-route models within the allowlist and reorder the frontier, within the caps and budget", waits: ['scope', 'budget', 'outside'] },
  goal: { words: 'Goal-level', may: "you may write and revise the spec and tickets and reshape the team's slots within the caps", waits: ['budget', 'outside'] },
};

/** The lead's own report file's name (its `reports/<name>.jsonl`). */
export const LEAD_NAME = 'kaava-lead';

/** A report line's shape, as the build prompt shows it (§3.4). */
export const REPORT_EXAMPLE = '{"v": 1, "at": "2026-01-01T00:00:00Z", "lead": "…", "kind": "done", "ticket": "T02", "outcome": "…", "decisions": [], "running": 2, "out": 5}';

/** The optional `/goal` start (§2.11): the user's checkbox, off by default; at leeway Plan or Goal only. */
export interface GoalLoop {
  turns: number;
}

/** §4.2: the lead's build prompt for team `spec` (a Chief of Staff team: `spec.cos`), plan phase `phase`. */
export function buildPrompt(spec: TeamSpec, phase: string, loop?: GoalLoop, skills: readonly string[] = []): string {
  const folder = spec.cos?.folder ?? DEFAULT_ROOT;
  const root = spec.cos ? rootOfGoal(folder) : DEFAULT_ROOT;
  const integration = spec.cos?.integration ?? "this worktree's branch";
  const level = spec.leeway ?? 'ask';
  const l = LEEWAY[level];
  const n = spec.cos?.heartbeat_min ?? HEARTBEAT;
  const { total, parallel } = spec.limits;
  const tdd = skills.includes('implement-spec') ? ' (as your implement-spec skill does)' : '';
  const goal = loop && level !== 'ask' ? `/goal every ticket of phase ${phase} in docs/BUILD-PLAN.md is done and the project's tests pass, or stop after ${loop.turns} turns\n\n` : '';
  return `${goal}${[
    `Build the spec in ${folder} through its tickets in docs/BUILD-PLAN.md (phase ${phase}). Work on ${integration}: it is the integration branch. ${LOOK_NOWHERE}`,
    `First, before any implementer: start the scouts (kaava-scout) to write or refresh ${root}/context/, one file per section the tickets name (each starting <!-- kaava-pack rev=<commit> at=<date> -->), and wait for them. Start no implementer while a section its ticket names is missing; Kaava's Build Map shows it.`,
    `Then loop${tdd}: compute the ready frontier (not_started tickets whose after are all done); start one implementer per ready ticket by its agent name, within ${total} agents out and ${parallel} at once; each works in its own worktree. When one reports done, have kaava-merger merge its branch into the integration branch, one merge at a time; set the ticket's state, merged and tries in the plan; recompute the frontier. Use kaava-architect only for cross-cutting design, ambiguity or a high blast radius.`,
    `Leeway is ${l.words}: ${l.may}. For ${l.waits.join(', ')}, write the report line with "ack": true and an "id", and stop that branch of work until I send "ack <id>" or "no <id>: …".`,
    `Report: append a line to ${folder}/reports/${LEAD_NAME}.jsonl at each started, done, failed, blocked or retry, and a heartbeat at most every ${n} minutes while work runs (shape: ${REPORT_EXAMPLE}); your team leads do the same in their own files.`,
    `Keep ${root}/log/ (dated claims; superseded, never rewritten; query it before briefing). Run a short retro after about 1 in 5 subagent sessions, failures first, into ${root}/log/retros/.`,
    'Never merge into main, never push, and ask me before anything outside the spec.',
  ].join('\n\n')}`;
}
