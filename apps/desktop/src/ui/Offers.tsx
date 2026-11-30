// The Chief of Staff's cards on the Build Map (docs/plans/2026-11-28-chief-of-staff-teams.md, §2.7,
// §2.10), their own lazy chunk (`Offers`): the leeway chip in the header ("Leeway: Plan, then go"),
// and in the footer, newest first, the **Acknowledge / Decline…** cards (a lead's line that waits:
// `"ack": true`, CS13), the lines that went ahead without one (shown, never hidden), **one offer card
// at a time** (Accept, Not now, Never for this) and the **Effect** line (only from 2 runs per level).
//
// Every button fills the composer (R2, CS1), except these: **Acknowledge and an offer's Accept send**
// (the user's decision, 2026-11-30: "Approve/Answer sends"; the click is the user's send, to the
// lead's tab, held while it works, once per card: ui/cosAnswer.ts), and the card then says sending,
// waiting, sent or failed; an offer's dismissal (a row in Kaava's `state.db`); and a brief tweak's
// Accept, which saves the note into the saved team's nodes (its `notes`, Team Builder's own save:
// `playbook_save` of that team) and opens the agent-files preview with that role body's addendum
// (lane CS-B's flow: one Approve, and Undo). Decline… and Let it run… still only fill (they wait
// for the user's words). Nothing is accepted on its own. No timer.
import type { JSX } from 'preact';
import { useState } from 'preact/hooks';
import type { RunsLink, TeamSpec } from '../runs';
import { acks, cosOf, effectWords, goalOf, isAnswered, LEEWAY_WORD, say, type CosState, type Offer, type WaitTask } from '../state/cosView';
import type { ProjectKey } from '../state/projects';
import type { Store } from '../state/store';
import { AnswerState } from './AnswerState';
import { ackKey, ackState, answerOf, offerKey, retryAnswer, sendAck, sendOffer } from './cosAnswer';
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

type FilesComponent = typeof import('./AgentFiles').AgentFiles;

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
  // The plan's tasks: a change_plan that reopens a merged ticket waits at Plan, then go (as the
  // supervisor's `Leeway::waits_line`).
  const tasks = store.plans.byProject.value.get(project)?.plan?.tasks;
  const { cards: all, mismatches } = acks(goalOf(cos, p.cosPlan.folder), level, Array.isArray(tasks) ? (tasks as WaitTask[]) : undefined);
  // A look question's card is the change parts' (ui/CosChanges.tsx: the mockup's thumbnail, Answer…).
  const cards = all.filter((c) => c.kind !== 'look_question');
  // The user's answer went out (E2E run 3): the composer's last send answers a card, to its lead.
  const out = store.composer.sent.value;
  const offers = cos.offers.filter((o) => !gone.has(o.id));
  const offer = offers[0];
  const sentOffer = offer ? answerOf(store, offerKey(offer.id)) : null;
  const effect = cos.effect.map(effectWords).filter((w): w is string => w !== null);
  const hide = (id: string): void => setGone(new Set(gone).add(id));
  const accept = (o: Offer): void => {
    // Sent to the lead on the click (ui/cosAnswer.ts; refused: said why).
    if (o.kind !== 'brief_tweak') return setNote(sendOffer(store, o, cos.offers, lead));
    const team = teamOf(runs, folder);
    // Its note and save (ui/briefTweak.ts) load with the agent files' chunk, on this click.
    void import('./briefTweak').then(({ withNote, saveTeam }) => {
      // A ledger's offer (Part S) names its lead and the brief's line; a retro's text is the line.
      const spec = team && o.role ? withNote(team.spec, o.role, o.note ?? o.text, o.lead) : null;
      if (!spec || !runs) return setNote(team ? `No agent of the saved team has the ${o.role ?? 'named'} role: add the note in Team Builder.` : 'No saved team for this project: shape one in Team Builder first.');
      hide(o.id);
      saveTeam(team!.info, spec);
      void import('./AgentFiles').then((m) => setFiles({ C: m.AgentFiles, spec }));
    });
  };
  const Files = files?.C;
  if (cards.length + mismatches.length === 0 && !offer && effect.length === 0 && !Files && !note) return null;
  return (
    <div class="cos-foot" aria-label="Chief of Staff">
      {cards.map((c) => {
        const done = isAnswered(c, out, lead);
        const { a, line } = ackState(store, c, done);
        return line ? (
          <p class="bm-sub" data-answered key={`${c.lead}#${c.id}`}>
            {line}
            {a?.retry && (
              <button type="button" class="btn btn-ghost" data-retry onClick={() => setNote(retryAnswer(store, ackKey(c), lead))}>
                Retry
              </button>
            )}
          </p>
        ) : (
          <div class="cos-card" data-ack key={`${c.lead}#${c.id}`}>
            <p>
              <b>{c.lead}</b> waits for you · {c.kind} {c.id}
              {c.at !== undefined ? ` · ${clockTime(c.at)}` : ''}: {c.outcome}
            </p>
            {/* A denied tool (E2E run 3): the lead may run it if you say so; Kaava never changes Claude's permission mode. */}
            <button type="button" class="btn" onClick={() => (c.kind === 'blocked' ? fill(store, say.allow(c.id), lead) : setNote(sendAck(store, c, lead, done)))}>
              {c.kind === 'blocked' ? 'Let it run…' : 'Acknowledge'}
            </button>
            <button type="button" class="btn btn-ghost" onClick={() => fill(store, say.decline(c.id), lead)}>
              Decline…
            </button>
            <AnswerState a={a} retry={() => setNote(retryAnswer(store, ackKey(c), lead))} />
          </div>
        );
      })}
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
          <button type="button" class="btn" disabled={sentOffer !== null && sentOffer.at !== 'failed'} onClick={() => accept(offer)}>
            Accept
          </button>
          <button type="button" class="btn btn-ghost" onClick={() => (store.cos.dismiss(project, offer.id, false), hide(offer.id))}>
            Not now
          </button>
          <button type="button" class="btn btn-ghost" onClick={() => (store.cos.dismiss(project, offer.id, true), hide(offer.id))}>
            Never for this
          </button>
          <AnswerState a={sentOffer} retry={() => setNote(retryAnswer(store, offerKey(offer.id), lead))} />
        </div>
      )}
      {note && <p class="bm-sub">{note}</p>}
      {Files && runs && folder && <Files link={runs} folder={folder} spec={files.spec} isolate={false} onSpec={(spec) => setFiles({ C: Files, spec })} onClose={() => setFiles(null)} />}
      {effect.length > 0 && <p class="bm-sub" data-effect>Effect: {effect.join(' · ')}</p>}
    </div>
  );
}
