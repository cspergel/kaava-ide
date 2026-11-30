// The Chief of Staff's prompts (docs/plans/2026-11-28-chief-of-staff-teams.md, §4.1, §4.2, §2.2,
// §2.9, §2.10, §2.11): pure text, in a chunk shared by the Chief of Staff sheet (ui/CosStart.tsx)
// and Team Builder. **Each one only fills the composer**: the user sees it, can edit it, and only the
// user's Enter sends it (R2). Nothing here types, and no text names `/model` or `/effort`; the
// optional `/goal` start of the build prompt is the user's checkbox, off by default.
//
// The goal's own words go only into the composer (the interview prompt), never into a file Kaava
// writes or a row it keeps (CS12): the agent files name the goal's folder, its slug.
import type { CosRole, Leeway, QuestionsReply, TeamSpec } from '../runs';
import { attachmentsText, copyTo, FEASIBILITY, LOOK_NOWHERE_ATTACHED, MOCKUPS_RULE, mockupsParagraph, withMockups, type Attachment } from './mockupText';

export { LOOK_NOWHERE_ATTACHED, MOCKUPS_RULE, mockupsParagraph, withMockups } from './mockupText';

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

/** A goal as one sentence: its own end mark kept, else a period (E2E run 2: "parallel.."). */
const sentence = (goal: string): string => {
  const g = goal.trim();
  return /[.!?…]$/.test(g) ? g : `${g}.`;
};

/**
 * A new project's brief (docs/plans/2026-11-29-new-project.md): the plans New project copied into
 * `docs/plans/`, and whether it copied mockups into the Chief of Staff's `docs/cos/mockups/` (with
 * their index). Paths relative to the project, `/`-separated.
 */
export interface Brief {
  plans: readonly string[];
  mockups: boolean;
}

/** Where New project copies the mockups (the default Chief of Staff folder's mockups folder). */
export const NEW_PROJECT_MOCKUPS = `${DEFAULT_ROOT}/mockups`;

/** The interview's Brief paragraph: read the plans first; the mockups are already in place. */
export function briefParagraph(brief: Brief, root = DEFAULT_ROOT): string {
  const plans = brief.plans.length ? `The brief: this new project's plans are in ${brief.plans.join(', ')}. Read them first; the interview settles what they leave open.` : '';
  const look = brief.mockups ? `${MOCKUPS_RULE(root)} The mockups are already in ${NEW_PROJECT_MOCKUPS}/, listed in ${NEW_PROJECT_MOCKUPS}/index.md: read them now.` : '';
  return [plans, look].filter(Boolean).join(' ');
}

/** §4.1: the lead's interview prompt. `skills`: the ones found and chosen (Use them); `root`: the Chief of Staff folder; `brief`: a new project's plans and mockups. */
export function interviewPrompt(goal: string, skills: readonly string[] = [], root = DEFAULT_ROOT, mockups: readonly Attachment[] = [], brief?: Brief): string {
  const use = skills.includes('grilling') ? ' Use your grilling skill for the rounds, in the format below.' : '';
  const att = mockups.length > 0;
  const told = brief ? briefParagraph(brief, root) : '';
  return [
    `You are the Chief of Staff for this goal: ${sentence(goal)} You coordinate; you delegate work to fresh-context subagents by pointer (files, commits, sections), never by pasting.`,
    `First, interview me in rounds to settle the design.${use} Keep a design tree; each round ask only the questions whose prerequisites are settled, numbered, each with your recommended answer worded so that "yes" accepts it. Look facts up in this project yourself (start a read-only subagent if needed); ask me only for decisions.`,
    `End each round with one \`\`\`kaava-questions block in this shape: ${QUESTIONS_EXAMPLE}. When nothing is left to decide, send the block with "done": true and a short summary, and wait for my confirmation. Change no file until I confirm: my confirmation brings the file formats.`,
    `${att ? LOOK_NOWHERE_ATTACHED : LOOK_NOWHERE} Read ${root}/log/index.md first if it exists.`,
    ...(told ? [told] : []),
    ...(att ? [mockupsParagraph(mockups, root)] : []),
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
export function confirmText(folder: string, skills: readonly string[] = [], leeway: Leeway = 'ask', scouts = true, mockups: readonly Attachment[] = []): string {
  const use = skills.filter((s) => s === 'to-spec' || s === 'to-tickets');
  const how = use.length > 0 ? ` Use your ${use.join(' and ')} skill${use.length > 1 ? 's' : ''} for them, in the formats below.` : '';
  return [`Confirmed. Write the spec and the tickets as agreed.${how} ${LOOK_NOWHERE}`, ...planFormats(folder, scouts, mockups), STOP[leeway]].join('\n\n');
}

/** The plan's files and formats (the Confirm's, and a run's brief's): the spec, the tickets, the task graph in docs/BUILD-PLAN.md. */
export function planFormats(folder: string, scouts = true, mockups: readonly Attachment[] = []): string[] {
  const root = rootOfGoal(folder);
  return [
    `The files: ${folder}/spec.md (Problem, Solution, User stories, Implementation decisions, Testing decisions, Out of scope, Notes); ${folder}/contracts.md (dated decisions); ${folder}/tickets/NN-slug.md, one tracer-bullet ticket each; later ${folder}/reports/ (with a .gitignore of *) and ${folder}/reviews/. Beside them: ${root}/log/ (index.md and dated pages) and ${root}/context/ (the context pack: modules, interfaces, conventions, rules, commands, pitfalls .md)${scouts ? ": leave it to the scouts, whom the build prompt starts; don't write it yourself" : ''}.`,
    `A ticket file:\n${TICKET_TEMPLATE}`,
    ...(mockups.length > 0 ? [`The mockups (${attachmentsText(mockups)}): ${copyTo(root)}. The spec gets a ## Mockups section from index.md, and each ticket that touches a screen its \`mockups\` (screen names) in its front matter and in the plan. ${FEASIBILITY}`] : []),
    `The task graph: the first \`\`\`json block of docs/BUILD-PLAN.md (start the file if there is none; else keep what is there, add the phase and its tasks, and set "schema" to kaava.build-plan/2), in this shape: ${planSkeleton(folder)}. A task per ticket; after lists the ids it waits on; state is not_started, working, needs_you, in_review, done (merged) or failed; size S (under an hour), M (one context window) or L (split it).`,
  ];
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

/** A reviewer's block, as the build prompt shows it (crates/kaava-supervisor/src/cos/blocks.rs `review`: `axis`, `summary`, `findings` of `severity`, `file`, `line`, `text`; the reader has no verdict field, so the verdict leads the summary it shows). */
export const REVIEW_EXAMPLE = '{"axis": "standards", "summary": "<verdict first: pass, or changes needed>; then why", "findings": [{"severity": "high", "file": "src/a.ts", "line": 12, "text": "…"}]}';

/** One agent file the team's Approve writes (`agent_files.rs` `render`): its name and role. */
export interface AgentName {
  name: string;
  role?: CosRole;
  /** The team lead that starts it (absent: the lead). */
  under?: string;
  /** A Smart lead's tier agent (its model, effort): started by name to set both (Part S). */
  tier?: string;
}

/** crates/kaava-ipc/src/cos.rs `SMART_TIERS`: a Smart lead's tier agents, cheapest first. */
const TIERS: ReadonlyArray<readonly [string, string]> = [['haiku', 'low'], ['sonnet', 'medium'], ['opus', 'medium'], ['opus', 'high'], ['fable', 'high']];

/** Whether node `t` of `spec` is Smart as `agent_files.rs` renders it: a tab-less team lead, or a Chief of Staff team's lead (E2E run 3). */
const smartAt = (spec: TeamSpec, node: TeamSpec['lead'], t: number): boolean => node.models === 'smart' && (t > 0 ? !node.tab : !!spec.cos);

/** A Smart node's allowlist (crates/…/agent_files.rs `allowlist`): its own aliases, cheapest first, else haiku, sonnet, opus. */
const allowOf = (n: TeamSpec['lead']): string[] => {
  const mine = ['haiku', 'sonnet', 'opus', 'fable'].filter((m) => n.allowed?.some((a) => a.trim().toLowerCase() === m));
  return mine.length ? mine : ['haiku', 'sonnet', 'opus'];
};

/**
 * The agent files' names, exactly as `agent_files.rs` `render` names them (E2E run 2: the prompt
 * said `kaava-scout`, the file was `kaava-scout-1`; it named `kaava-architect` after the architect
 * was removed): `kaava-<slug of its label>` (`kaava-agent` for none), then `-2`, `-3`… for a name
 * taken, in the tree's order (a team lead without a tab of its own before its subagents).
 */
export function agentNames(spec: TeamSpec): AgentName[] {
  const taken = new Set<string>();
  const nameFor = (label: string): string => {
    const s = slugOf(label);
    const base = s ? `kaava-${s}` : 'kaava-agent';
    let name = base;
    for (let k = 2; taken.has(name); k++) name = `${base}-${k}`;
    taken.add(name);
    return name;
  };
  const out: AgentName[] = [];
  [spec.lead, ...spec.teams].forEach((node, t) => {
    const own = t > 0 && !node.tab ? nameFor(node.label) : undefined;
    const kids = node.subagents.map(nameFor);
    // A Smart node's tier agents are named after its subagents (`render`'s order).
    const tiers = smartAt(spec, node, t) ? TIERS.filter(([m]) => allowOf(node).includes(m)).map(([m, e]) => ({ name: nameFor(`${node.label} ${m} ${e}`), tier: `${m}, ${e}` })) : [];
    if (own) out.push({ name: own, role: node.role ?? 'team_lead' });
    kids.forEach((name, i) => {
      const role = node.picks?.[i]?.role;
      out.push({ name, ...(role ? { role } : {}), ...(t > 0 ? { under: own ?? node.label } : {}) });
    });
    for (const x of tiers) out.push({ ...x, role: 'implementer', ...(t > 0 ? { under: own ?? node.label } : {}) });
  });
  return out;
}

/**
 * The lead's routing brief when it is Smart (E2E run 3: a flat tree has no team lead, so Smart is
 * the lead's own; it has no agent file, so its brief is the build prompt's): the fixture's
 * `models: smart`, short. Opt-in, its allowlist only, cheap first, never an effort variable.
 */
export function smartBrief(spec: TeamSpec): string | null {
  if (!smartAt(spec, spec.lead, 0)) return null;
  const tiers = agentNames(spec).filter((a) => a.tier && a.under === undefined).map((a) => `${a.name} (${a.tier})`);
  // Only allowed tiers are named (E2E run 4: the brief named opus when opus wasn't allowed): each
  // kind of ticket on its tier, else the next allowed one up, else the highest allowed.
  const ok = allowOf(spec.lead);
  const order = ['haiku', 'sonnet', 'opus', 'fable'];
  const at = (m: string): string => ok.find((a) => order.indexOf(a) >= order.indexOf(m)) ?? ok[ok.length - 1]!;
  const uses = `reading and look-ups ${at('haiku')}, low; a well-specified ticket its tests pin ${at('sonnet')}, medium; an ambiguous, cross-module, concurrency, persistence, security or public-interface ticket ${at('opus')}, ${at('opus') === 'opus' || at('opus') === 'fable' ? 'medium to high' : 'high'}`;
  return `Models are Smart: choose each implementer's model and effort per ticket, for the fewest tokens at the accuracy it needs, using only ${and(ok)}: ${uses}. Cheap first: on a failure, run the cheapest check that says why; retry one tier up only if the model was the problem, at most twice; fix a bad brief instead. To set both, start the tier agent by name: ${tiers.join(', ') || 'none'}. Report each spawn's model, effort, outcome, tries and tokens in your line's "spawned".`;
}

const and = (xs: readonly string[]): string => (xs.length <= 1 ? xs.join('') : `${xs.slice(0, -1).join(', ')} and ${xs[xs.length - 1]}`);

/**
 * What "agents out" counts (E2E run 2: a normal 3-ticket run asked for a budget ack): each
 * implementer run, scout, team lead and the architect, and the merger and each reviewer **once**
 * however many merges; a retry counts again. That is the sum `teamShape` makes the total (tickets
 * + scouts + architect + merger + 2 reviewers + team leads), and what the Graph's cap mark compares
 * a report's `out` with; "at once" (the report's `running`) counts the implementers running.
 */
export const OUT_RULE = 'in "out" count each implementer run, scout, team lead and the architect, and the merger and each reviewer once however many merges, a retry again; "running" is the implementers running now';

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
  const names = agentNames(spec);
  const of = (r: CosRole, mine = false): string[] => names.filter((a) => a.role === r && !a.tier && (!mine || a.under === undefined)).map((a) => a.name);
  const smart = smartBrief(spec);
  const scouts = of('scout');
  const impls = of('implementer', true);
  const leads = of('team_lead');
  const merger = of('merger')[0];
  const architect = of('architect')[0];
  const reviewers = [...of('reviewer_standards'), ...of('reviewer_spec')];
  const who = [impls.length > 0 && `your implementers ${and(impls)} (each again for another ticket)`, leads.length > 0 && `the team leads ${and(leads)} for their areas' tickets`].filter(Boolean).join('; ') || 'one implementer per ticket';
  return `${goal}${[
    `Build the spec in ${folder} through its tickets in docs/BUILD-PLAN.md (phase ${phase}). Work on ${integration}: it is the integration branch. ${LOOK_NOWHERE} Start each subagent by its exact name here: these are the team's agent files.`,
    scouts.length > 0
      ? `First, before any implementer: start the scouts (${and(scouts)}) to write or refresh ${root}/context/, one file per section the tickets name (each starting <!-- kaava-pack rev=<commit> at=<date> -->), and wait for them. Start no implementer while a section its ticket names is missing; Kaava's Build Map shows it.`
      : `First, before any implementer: the team has no scouts, so write ${root}/context/ yourself, one file per section the tickets name (each starting <!-- kaava-pack rev=<commit> at=<date> -->).`,
    `Then loop${tdd}: compute the ready frontier (not_started tickets whose after are all done); start one per ready ticket: ${who}; within ${total} agents out and ${parallel} implementers at once (${OUT_RULE}); each works in its own worktree. When one reports done, ${merger ? `have ${merger} merge` : 'merge'} its branch into the integration branch, one merge at a time; set the ticket's state, merged and tries in the plan; recompute the frontier.${architect ? ` Use ${architect} only for cross-cutting design, ambiguity or a high blast radius.` : ''}`,
    `At the end, once every ticket is merged: ${reviewers.length > 0 ? `start ${and(reviewers)}, each on a fresh context, on` : 'review, on the standards and on the spec,'} the integration branch's diff from main. Each review is ${folder}/reviews/standards.md or spec.md, ending with one \`\`\`kaava-review block in this shape (its own "axis", standards or spec; severity high, medium or low): ${REVIEW_EXAMPLE}. Then report outcome first.`,
    ...(smart ? [smart] : []),
    `Leeway is ${l.words}: ${l.may}. For ${l.waits.join(', ')}, and for a tool denied to you or a subagent (a "blocked" line naming the denied action), write the report line with "ack": true and an "id", and stop that branch of work until I send "ack <id>", "<id>: …" or "no <id>: …". The line that answers it repeats the same "id", with no "ack". Never re-run a refused command, or a way round it, without my answer.`,
    `Report: append a line to ${folder}/reports/${LEAD_NAME}.jsonl at each started, done, failed, blocked or retry, and a heartbeat at most every ${n} minutes while work runs (shape: ${REPORT_EXAMPLE}); your team leads do the same in their own files.`,
    ...(withMockups.has(folder) ? [`${MOCKUPS_RULE(root)} The Spec reviewer adds the look list and the look scores to its block; the Standards reviewer the usability scores.`] : []),
    `Keep ${root}/log/ (dated claims; superseded, never rewritten; query it before briefing). Run a short retro after about 1 in 5 subagent sessions, failures first, into ${root}/log/retros/.`,
    'Never merge into main, never push, and ask me before anything outside the spec.',
  ].join('\n\n')}`;
}
