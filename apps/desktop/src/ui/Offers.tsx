// The Chief of Staff's cards on the Build Map (docs/plans/2026-11-28-chief-of-staff-teams.md, §2.7,
// §2.10), their own lazy chunk (`Offers`): the leeway chip in the header ("Leeway: Plan, then go"),
// and in the footer, newest first, the **Acknowledge / Decline…** cards (a lead's line that waits:
// `"ack": true`, CS13), the lines that went ahead without one (shown, never hidden), **one offer card
// at a time** (Accept, Not now, Never for this) and the **Effect** line (only from 2 runs per level).
//
// Every button fills the composer (R2, CS1), except two: an offer's dismissal (a row in Kaava's
// `state.db`), and a brief tweak's Accept, which saves the note into the saved team's nodes (its
// `notes`, Team Builder's own save: `playbook_save` of that team) and opens the agent-files preview
// with that role body's addendum (lane CS-B's flow: one Approve, and Undo). Nothing is accepted on
// its own. No timer.
import type { JSX } from 'preact';
import { useState } from 'preact/hooks';
import type { PlaybookInfo, RunsLink, TeamSpec } from '../runs';
import { savePreset } from '../state/runs';
import { acks, cosOf, effectWords, goalOf, isAnswered, LEEWAY_WORD, say, type CosState, type Offer } from '../state/cosView';
import type { ProjectKey } from '../state/projects';
import type { Store } from '../state/store';
import { agentName } from '../state/spend';
import { cosStyles } from './cos-css';
import { fill, leadTab, teamOf, useCosWatch } from './cosFill';
import { clockTime } from './names';

export interface CosProps {
  store: Store;
  project: ProjectKey;
  folder: string | null;
  /** The plan's `cos` (its goal's folder, its integration branch). */
  cosPlan: { folder?: string; integration?: string };
  /** The playbooks' link (Team Builder's saved teams, the agent-files flow). */
  runs?: RunsLink;
}

const useCos = (p: CosProps): CosState | null => {
  useCosWatch(p.store, p.project, p.folder);
  return cosOf(p.store.cos.byProject.value.get(p.project));
};

/**
 * Whether this is the project's first Chief of Staff goal ever (E2E runs 3 and 4: "Ask (first run)"
 * showed for a second goal, whose lead's fresh worktree held only its own folder): from Kaava's own
 * record (`known_goals`, the supervisor's), no goal but this one; no other goal in its folder, no
 * recorded run, and its saved team, if any, is this goal's.
 */
export function firstRun(cos: CosState, p: Pick<CosProps, 'folder' | 'cosPlan' | 'runs'>): boolean {
  const c = teamOf(p.runs, p.folder)?.spec.cos;
  const me = goalOf(cos, p.cosPlan.folder)?.slug;
  return cos.known_goals.every((g) => g === me) && cos.goals.length < 2 && !cos.effect.some((e) => e.runs) && (!c || c.folder === p.cosPlan.folder);
}

/** "Leeway: Plan, then go"; a project's first run is at Ask until the user raises it (question 9). */
export function LeewayChip(p: CosProps): JSX.Element | null {
  cosStyles();
  const cos = useCos(p);
  if (!cos) return null;
  const l = cos.settings.leeway;
  return (
    <span class="cos-chip" data-leeway={l ?? 'ask'} title="How much the architect and the leads may decide alone (written into their briefs)">
      Leeway: {l ? LEEWAY_WORD[l] : firstRun(cos, p) ? 'Ask (first run)' : 'Ask'}
    </span>
  );
}

type Node = TeamSpec['lead'];
const join = (a: string | undefined, b: string): string => (a ? `${a}\n${b}` : b);

/**
 * The team with `text` added to the notes of every node and subagent pick of `role` (null: none has
 * it); with `lead` (a routing ledger's offer, Part S), only that team lead's own notes.
 */
export function withNote(spec: TeamSpec, role: string, text: string, lead?: string): TeamSpec | null {
  let hit = false;
  const add = (n: Node): Node => {
    if (lead) return agentName(n.label) === lead && n.role === role ? ((hit = true), { ...n, notes: join(n.notes, text) }) : n;
    const picks = n.picks?.map((p) => (p.role === role ? ((hit = true), { ...p, notes: join(p.notes, text) }) : p));
    const own = n.role === role;
    hit ||= own;
    return { ...n, ...(own ? { notes: join(n.notes, text) } : {}), ...(picks ? { picks } : {}) };
  };
  const out = { ...spec, agent_files: true, lead: add(spec.lead), teams: spec.teams.map(add) };
  return hit ? out : null;
}

type FilesComponent = typeof import('./AgentFiles').AgentFiles;

/** The saved team `info` again with tree `spec` (its steps as saved): Team Builder's save, by its id. */
export function saveTeam(info: PlaybookInfo, spec: TeamSpec): void {
  savePreset(info.id, JSON.stringify({ schema: 'kaava.playbook/1', name: info.name, ...(info.project ? { project: info.project } : {}), team: spec, steps: info.steps }, null, 2));
}

export function CosFoot(p: CosProps): JSX.Element | null {
  cosStyles();
  const { store, project, folder, runs } = p;
  const cos = useCos(p);
  const [gone, setGone] = useState<ReadonlySet<string>>(new Set());
  const [files, setFiles] = useState<{ C: FilesComponent; spec: TeamSpec } | null>(null);
  const [note, setNote] = useState<string | null>(null);
  if (!cos) return null;
  const lead = leadTab(store, project, p.cosPlan.integration);
  const level = cos.settings.leeway ?? 'ask';
  const { cards, mismatches } = acks(goalOf(cos, p.cosPlan.folder), level);
  // The user's answer went out (E2E run 3): the composer's last send answers a card, to its lead.
  const out = store.composer.sent.value;
  const offers = cos.offers.filter((o) => !gone.has(o.id));
  const offer = offers[0];
  const effect = cos.effect.map(effectWords).filter((w): w is string => w !== null);
  const hide = (id: string): void => setGone(new Set(gone).add(id));
  const accept = (o: Offer): void => {
    if (o.kind !== 'brief_tweak') return fill(store, say.offer(o.text), lead);
    const team = teamOf(runs, folder);
    // A ledger's offer (Part S) names its lead and the brief's line; a retro's text is the line.
    const spec = team && o.role ? withNote(team.spec, o.role, o.note ?? o.text, o.lead) : null;
    if (!spec || !runs) {
      setNote(team ? `No agent of the saved team has the ${o.role ?? 'named'} role: add the note in Team Builder.` : 'No saved team for this project: shape one in Team Builder first.');
      return;
    }
    hide(o.id);
    if (team) saveTeam(team.info, spec);
    void import('./AgentFiles').then((m) => setFiles({ C: m.AgentFiles, spec }));
  };
  const Files = files?.C;
  if (cards.length + mismatches.length === 0 && !offer && effect.length === 0 && !Files && !note) return null;
  return (
    <div class="cos-foot" aria-label="Chief of Staff">
      {cards.map((c) =>
        isAnswered(c, out, lead) ? (
          <p class="bm-sub" data-answered key={`${c.lead}#${c.id}`}>{`${c.lead} · ${c.kind} ${c.id}: answered · waiting for the lead`}</p>
        ) : (
          <div class="cos-card" data-ack key={`${c.lead}#${c.id}`}>
            <p>
              <b>{c.lead}</b> waits for you · {c.kind} {c.id}
              {c.at !== undefined ? ` · ${clockTime(c.at)}` : ''}: {c.outcome}
            </p>
            {/* A denied tool (E2E run 3): the lead may run it if you say so; Kaava never changes Claude's permission mode. */}
            <button type="button" class="btn" onClick={() => fill(store, c.kind === 'blocked' ? say.allow(c.id) : say.ack(c.id), lead)}>
              {c.kind === 'blocked' ? 'Let it run…' : 'Acknowledge'}
            </button>
            <button type="button" class="btn btn-ghost" onClick={() => fill(store, say.decline(c.id), lead)}>
              Decline…
            </button>
          </div>
        ),
      )}
      {mismatches.map((c) => (
        <p class="bm-stale" key={`m${c.lead}#${c.id}`}>
          {`${c.kind} ${c.id} went ahead without your Acknowledge at ${LEEWAY_WORD[level]} (${c.lead})`}
        </p>
      ))}
      {offer && (
        <div class="cos-card" data-offer={offer.id}>
          <p>
            {offer.text}
            <span class="bm-sub">{` · ${offer.source === 'retro' ? `from a retro${offer.at ? `, ${offer.at}` : ''}` : offer.source === 'ledger' ? 'from the routing ledger' : 'from the evidence'}${offers.length > 1 ? ` · 1 of ${offers.length}` : ''}`}</span>
          </p>
          <button type="button" class="btn" onClick={() => accept(offer)}>
            Accept
          </button>
          <button type="button" class="btn btn-ghost" onClick={() => (store.cos.dismiss(project, offer.id, false), hide(offer.id))}>
            Not now
          </button>
          <button type="button" class="btn btn-ghost" onClick={() => (store.cos.dismiss(project, offer.id, true), hide(offer.id))}>
            Never for this
          </button>
        </div>
      )}
      {note && <p class="bm-sub">{note}</p>}
      {Files && runs && folder && <Files link={runs} folder={folder} spec={files.spec} isolate={false} onSpec={(spec) => setFiles({ C: Files, spec })} onClose={() => setFiles(null)} />}
      {effect.length > 0 && <p class="bm-sub" data-effect>Effect: {effect.join(' · ')}</p>}
    </div>
  );
}
