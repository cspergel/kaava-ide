// Team Builder's Smart mode row for one Chief of Staff team lead (docs/plans/2026-11-28-chief-of-
// staff-teams.md, Part S, §S.1, §S.3; decided 2026-11-28), its own lazy chunk (`SmartLead`, Team
// Builder's at its cap): the **Models: Fixed · Smart** chip, the lead's **token budget** and its
// **model allowlist**.
//
// - **Opt-in per lead; Fixed is the default.** Smart writes the routing brief into the lead's agent
//   file, its implementers' files at `model: inherit` with no effort, and its tier agents (a model
//   and an effort each in its file). All of it reaches the files only through Per-agent models →
//   Preview files → one Approve, with Undo: this row only edits the tree.
// - **Only a team lead without a tab of its own, with per-agent models on**: a Smart brief lives in
//   its agent file, and with agent files no tab gets `CLAUDE_CODE_EFFORT_LEVEL` (SM4).
// - **The allowlist lives in the brief** (no settings key); none ticked is the default (haiku,
//   sonnet, opus). **The budget** is shown against the lead's spend on the Build Map, amber at
//   80 % and red at 100 % (est.); Kaava never intervenes by typing.
//
// Types only from the main bundle; no signal, no protocol, no timer.
import type { JSX } from 'preact';
// A hook, as every chunk with JSX has one: Rolldown then keeps preact/hooks in Preact's own chunk
// (K7's first load is the main bundle and jsxRuntime only).
import { useMemo } from 'preact/hooks';
import type { TeamNode } from '../runs';
import { MAX_BUDGET, SMART_DEFAULT, SMART_MODELS } from '../state/spend';

export interface Props {
  node: TeamNode;
  /** The team uses per-agent models (agent files). */
  files: boolean;
  set: (patch: Partial<TeamNode>) => void;
  /** The Chief of Staff's own lead (E2E run 3): a flat tree's lead routes its implementers itself. */
  main?: boolean;
}

/** The allowlist with `m` ticked or not (cheapest first; none: the field left out). */
export function toggle(allowed: readonly string[] | undefined, m: string, on: boolean): string[] | undefined {
  const next = SMART_MODELS.filter((x) => (x === m ? on : (allowed ?? []).includes(x)));
  return next.length ? [...next] : undefined;
}

/** A budget field's text as tokens (empty or not a whole number above 0: none). */
export function budgetOf(text: string): number | undefined {
  const v = Number(text.replace(/[\s_,]/g, ''));
  return Number.isSafeInteger(v) && v > 0 ? Math.min(v, MAX_BUDGET) : undefined;
}

export function SmartLead({ node, files, set, main }: Props): JSX.Element {
  const who = node.label || (main ? 'The lead' : 'Team lead');
  // The lead itself has no agent file: its routing brief goes in the build prompt you send.
  const can = files && (main || !node.tab);
  const smart = node.models === 'smart';
  const allowed: readonly string[] = useMemo(() => (node.allowed?.length ? node.allowed : SMART_DEFAULT), [node.allowed]);
  const why = main && files ? "The lead picks each implementer's model and effort by a routing brief in its build prompt; its implementers and tier agents are written on Approve" : !main && node.tab ? 'Smart is for a team lead without a tab of its own: its agent file carries the routing brief' : files ? 'The lead picks each agent\'s model and effort by its routing brief, written into its file on Approve' : 'Smart needs Per-agent models: turn them on first';
  return (
    <div class="st-row" aria-label={`${who}: Smart mode`}>
      <select aria-label={`${who}: models`} title={why} value={smart ? 'smart' : 'fixed'} disabled={!can && !smart} onChange={(e) => set({ models: e.currentTarget.value === 'smart' ? 'smart' : undefined })}>
        <option value="fixed">Models: Fixed</option>
        <option value="smart">Models: Smart</option>
      </select>
      {smart && (
        <>
          <span class="st-note">Allowed:</span>
          {SMART_MODELS.map((m) => (
            <label key={m}>
              <input type="checkbox" aria-label={`${who}: allow ${m}`} checked={allowed.includes(m)} onChange={(e) => set({ allowed: toggle(allowed, m, e.currentTarget.checked) })} /> {m}
            </label>
          ))}
          <label title="Shown against its spend (est.): amber at 80 %, red at 100 %. Empty: none">
            {'Budget '}
            <input type="text" inputMode="numeric" aria-label={`${who}: token budget`} placeholder="none" size={9} value={node.budget ?? ''} onInput={(e) => set({ budget: budgetOf(e.currentTarget.value) })} />
            {' tokens'}
          </label>
        </>
      )}
      {smart && !can && <span class="st-warn">{why}.</span>}
      {smart && can && <span class="st-note">Preview files, then Approve: agents started after Claude reloads its agents use it.</span>}
    </div>
  );
}
