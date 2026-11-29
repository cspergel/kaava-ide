// Smart mode's Spend view, its model (docs/plans/2026-11-28-chief-of-staff-teams.md, Part S, §S.3,
// §S.4; crates/kaava-ipc/src/cos.rs `LeadSpend`, `SpawnFact`). Pure, imported only by the lazy
// chunks (the Spend view, Team Builder's Smart chip): no signal, no protocol, no timer.
//
// - **Per lead:** "kaava-supervisor-lead: est. 410k tokens · 9 agents: 3 haiku / 4 sonnet / 2 opus ·
//   2 retried", from the lead's own report file (`spend`, the supervisor's sum of `spawned`).
//   Where the reports give no token figure, the lead's own tab's usage estimate (the quota
//   forecaster's 5-hour window) stands in, said so. Every estimate says "est." (SM3).
// - **Budgets** (decided 2026-11-28): the saved team's budget per lead; amber at 80 %, red at
//   100 %, each exactly at its boundary. At 100 % the view offers **Ask the lead to wrap up**, a
//   composer fill: Kaava never intervenes by typing.
// - **The allowlist** (in the brief only): a model the lead's spawns used outside it is flagged.
// - **Drill-down:** a tab's Agent calls (`spawn_facts`, read once on the click) against the
//   reports: a model seen in the transcripts that the reports don't name is said, both ways.

export interface ModelCount {
  model: string;
  n: number;
}
export interface LeadSpend {
  agents: number;
  models: ModelCount[];
  tokens?: number;
  est: boolean;
  passed: number;
  failed: number;
  retried: number;
}
export interface SpawnFact {
  id: string;
  agent_type?: string;
  description?: string;
  model?: string;
  effort?: string;
  resolved?: string;
  tokens?: number;
  status?: string;
  depth: number;
  at?: number;
}
export interface SpawnFacts {
  session_id: number;
  spawns: SpawnFact[];
  more: number;
  found: boolean;
}
/** A saved team's node, as much of it as Spend reads. */
export interface LeadNode {
  label: string;
  role?: string;
  tab?: boolean;
  models?: 'fixed' | 'smart';
  budget?: number;
  allowed?: string[];
}

/** The aliases a lead may name (crates/kaava-ipc/src/cos.rs `SMART_MODELS`), cheapest first. */
export const SMART_MODELS = ['haiku', 'sonnet', 'opus', 'fable'] as const;
export const SMART_DEFAULT = ['haiku', 'sonnet', 'opus'] as const;
export const WARN_PCT = 80;
export const MAX_BUDGET = 1_000_000_000;

type O = Record<string, unknown>;
const isObj = (v: unknown): v is O => typeof v === 'object' && v !== null && !Array.isArray(v);
const n = (v: unknown): v is number => typeof v === 'number' && Number.isSafeInteger(v) && v >= 0;
const optN = (v: unknown): boolean => v === undefined || n(v);
const optS = (v: unknown): boolean => v === undefined || typeof v === 'string';

/** A report's `spend`, checked whole (null: none, or not one). */
export function checkSpend(v: unknown): LeadSpend | null {
  if (!isObj(v) || !n(v.agents) || !n(v.passed) || !n(v.failed) || !n(v.retried) || !optN(v.tokens) || !(v.est === undefined || typeof v.est === 'boolean')) return null;
  const models = v.models ?? [];
  if (!Array.isArray(models) || !models.every((m) => isObj(m) && typeof m.model === 'string' && n(m.n))) return null;
  return { ...(v as unknown as LeadSpend), models: models as ModelCount[], est: v.est === true };
}

/** A `spawn_facts` reply, checked whole (null: not one). */
export function checkFacts(v: unknown): SpawnFacts | null {
  if (!isObj(v) || v.type !== 'spawn_facts' || !n(v.session_id) || !optN(v.more)) return null;
  const spawns = v.spawns ?? [];
  const ok = (f: unknown): boolean => isObj(f) && typeof f.id === 'string' && n(f.depth) && ['agent_type', 'description', 'model', 'effort', 'resolved', 'status'].every((k) => optS(f[k])) && optN(f.tokens) && optN(f.at);
  if (!Array.isArray(spawns) || !spawns.every(ok)) return null;
  return { session_id: v.session_id, spawns: spawns as SpawnFact[], more: (v.more as number | undefined) ?? 0, found: v.found === true };
}

/** A label's agent name, as the supervisor's `agent_files::slug` makes it: `kaava-` + lower-case ASCII letters and digits, `-` between, at most 40. */
export function agentName(label: string): string {
  let s = '';
  for (const c of label) {
    if (s.length >= 40) break;
    if (/^[A-Za-z0-9]$/.test(c)) s += c.toLowerCase();
    else if (s && !s.endsWith('-')) s += '-';
  }
  s = s.replace(/-+$/, '');
  return s ? `kaava-${s}` : 'kaava-agent';
}

/** A model's alias, when it names one (`claude-opus-5-5` → `opus`). */
export const aliasOf = (m: string | undefined): string | undefined => SMART_MODELS.find((a) => m?.toLowerCase().includes(a));

/** A lead's allowlist: its own aliases, cheapest first, else the default. */
export function allowlist(node: LeadNode | undefined): string[] {
  const mine = SMART_MODELS.filter((m) => node?.allowed?.some((a) => a.trim().toLowerCase() === m));
  return mine.length ? [...mine] : [...SMART_DEFAULT];
}

/** 410000 → "410k"; 1250000 → "1.25M". */
export function tokens(t: number): string {
  if (t >= 1_000_000) return `${Number((t / 1_000_000).toFixed(2))}M`;
  if (t >= 1000) return `${Math.round(t / 1000)}k`;
  return String(t);
}

export type BudgetMark = 'ok' | 'warn' | 'over';
/** Amber from exactly 80 % of the budget, red from exactly 100 % (integers only: no rounding at the edge). */
export function budgetMark(used: number, budget: number): BudgetMark {
  if (used >= budget) return 'over';
  return used * 100 >= budget * WARN_PCT ? 'warn' : 'ok';
}

export interface SpendLine {
  lead: string;
  words: string;
  /** "est. 410k of 600k tokens", with its mark; none without a budget or a figure. */
  budget?: { words: string; mark: BudgetMark };
  /** "kaava-desktop-lead used opus; allowed: haiku, sonnet" (a Smart lead's spawns only). */
  outside?: string;
  smart: boolean;
}

/**
 * Each lead's Spend line, from its report (`spend`) and its saved team node (budget, allowlist,
 * mode). `usage(lead)`: the lead tab's own usage estimate, where the client knows its tab.
 */
export function spendLine(lead: string, spend: LeadSpend | null, node: LeadNode | undefined, usage?: number): SpendLine {
  const smart = node?.models === 'smart';
  const figure = spend?.tokens ?? usage;
  const est = spend?.tokens === undefined ? figure !== undefined : spend.est;
  const words = [`${lead}:`];
  words.push(figure === undefined ? 'no token figure yet' : `${est ? 'est. ' : ''}${tokens(figure)} tokens${spend?.tokens === undefined ? " (its tab's usage)" : ''}`);
  if (spend) {
    const by = spend.models.map((m) => `${m.n} ${m.model}`).join(' / ');
    words.push(`· ${spend.agents} agent${spend.agents === 1 ? '' : 's'}${by ? `: ${by}` : ''}`);
    if (spend.retried) words.push(`· ${spend.retried} retried`);
    if (spend.failed) words.push(`· ${spend.failed} failed`);
  }
  const out: SpendLine = { lead, words: words.join(' '), smart };
  if (node?.budget && figure !== undefined) {
    out.budget = { words: `${est ? 'est. ' : ''}${tokens(figure)} of ${tokens(node.budget)} tokens`, mark: budgetMark(figure, node.budget) };
  }
  if (smart && spend) {
    const allowed = allowlist(node);
    const used = spend.models.map((m) => m.model).filter((m) => (SMART_MODELS as readonly string[]).includes(m) && !allowed.includes(m));
    if (used.length) out.outside = `${lead} used ${used.join(', ')}; allowed: ${allowed.join(', ')}`;
  }
  return out;
}

/** The main lead's report name (state/cosPrompts.ts `LEAD_NAME`; the build prompt's). */
const MAIN_LEAD = 'kaava-lead';

/**
 * The lead's node by its agent name: a team lead's, else the team's own lead for its report
 * ("kaava-lead", E2E run 4: a Smart main lead had no budget chip, its node "Chief of Staff").
 */
export function nodeOf(team: { lead: LeadNode; teams: readonly LeadNode[] } | undefined, lead: string): LeadNode | undefined {
  return team?.teams.find((t) => agentName(t.label) === lead) ?? (team && (lead === MAIN_LEAD || agentName(team.lead.label) === lead) ? team.lead : undefined);
}

/**
 * The drill-down's honest comparison: models the transcripts show (the call's own `model`, else its
 * result's) that the lead's reports don't name, and the other way round. Empty: they agree.
 */
export function drift(reported: readonly ModelCount[], facts: readonly SpawnFact[]): string[] {
  const said = new Set(reported.map((m) => m.model));
  const seen = new Set(facts.map((f) => aliasOf(f.model) ?? aliasOf(f.resolved)).filter((m): m is string => m !== undefined));
  const out: string[] = [];
  for (const m of seen) if (!said.has(m)) out.push(`seen ${m} · not reported`);
  for (const m of said) if ((SMART_MODELS as readonly string[]).includes(m) && !seen.has(m) && facts.length) out.push(`reported ${m} · not seen`);
  return out;
}

/** A lead's `spawned` entry, as much of it as the drill-down reads. */
export interface SpawnedLine {
  ticket?: string;
  model?: string;
  outcome?: string;
}

/**
 * One Agent call, as the drill-down lists it. Its outcome (E2E run 4: "async_launched" showed): the
 * lead's own `spawned` for its ticket and model where there is one, else "started (async)" for a
 * background call, else its status.
 */
export function factWords(f: SpawnFact, spawned: readonly SpawnedLine[] = []): string {
  const model = f.model ?? (f.resolved ? aliasOf(f.resolved) ?? f.resolved : undefined);
  const said = spawned.find((s) => s.outcome && s.ticket && f.description?.includes(s.ticket) && (!s.model || s.model === aliasOf(model)))?.outcome;
  const status = said ?? (f.status === 'async_launched' ? 'started (async)' : f.status);
  return [f.agent_type ?? 'agent', f.description, model && `${model}${f.effort ? ` · ${f.effort}` : ''}`, f.tokens !== undefined ? `${tokens(f.tokens)} tokens` : status, f.depth > 1 ? 'a team lead\'s' : undefined].filter(Boolean).join(' · ');
}

/** The composer's text for a lead at its budget (the user sends it). */
export const wrapUp = (lead: string, used: string): string => `Budget: ${lead} is at ${used}, its budget. Wrap up: finish what is running, start nothing new, and write the final report line.▌`;
