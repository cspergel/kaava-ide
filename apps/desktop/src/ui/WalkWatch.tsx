// The Watch view (after Go; ui/Walkthrough.tsx), the `WalkWatch` chunk, one view:
//
// - **On the side, the agents' tiles:** the lead first, then its subagents and teammates as they
//   appear (the Spy's, `store.children`), then the project's other tabs; each with its Spy row (its
//   tool call now, or its state). A click opens the tab (a subagent: its lead's tab).
// - **The lead's line:** what it waits for and what to do. A blocker question is answered in one
//   click (Answer: the recommended answer, ui/cosAnswer.ts `answerLead`, the user's decision
//   2026-11-30), or in the panel, under one key: a question goes once. Its answer's state is the
//   truth (ui/AnswerState.tsx: sending, waiting and why, sent, failed and why), with Retry.
// - **The Chief of Staff panel** (the dock's, ui/CosDock.tsx: progress, Needs you, Leads, Next, and
//   Change how it runs…), wired into `walkLink.cosPanel` as this chunk loads, before the view first
//   draws (no redraw race, `ready`), and **the Build Map strip**.
import type { ComponentType, JSX } from 'preact';
import { useState } from 'preact/hooks';
import { runsLink } from '../runs';
import { CHILD_WORD, leadLine } from '../spy';
import { answerText } from '../state/cosPrompts';
import { folderKey } from '../state/projects';
import type { Actions, SessionFacts, Store } from '../state/store';
import { walkLink, type CosPanelProps } from '../walkthrough';
import { AnswerState } from './AnswerState';
import { answerLead, answerOf, answerView, leadRun, retryAnswer, roundKey } from './cosAnswer';
import type { DockProps } from './CosDock';
import { Screen, type Run } from './Walkthrough';

interface Props {
  store: Store;
  actions: Actions;
}

/** The dock's component, once its chunk is here (`ready`). */
let Dock: ComponentType<DockProps> | null = null;
/** The Chief of Staff's panel in the Watch view: the dock's, on the run's project. */
export const CosPanel = ({ store, actions, project }: CosPanelProps): JSX.Element | null => (Dock ? <Dock store={store} actions={actions} project={project} runs={runsLink} /> : null);
/**
 * The dock's chunk loaded and the panel wired: the sheet shows this view only after it (its own
 * chunk, the dock's, shared with the workspace's dock; a static import split Preact's hooks out of
 * the main bundle, K7).
 */
export const ready: Promise<void> = import('./CosDock').then((m) => {
  Dock = m.CosDock;
  walkLink.cosPanel ??= CosPanel;
});

/** One agent's tile: who, what kind, and its Spy row. */
interface Tile {
  id: string;
  name: string;
  kind: string;
  row: string;
  open: number;
  depth: number;
}

/** The tiles: the lead, its subagents and teammates, then the project's other tabs and theirs. */
export function tilesOf(store: Store, lead: SessionFacts | undefined, tabs: readonly SessionFacts[]): Tile[] {
  const views = store.status.value.sessions;
  const order = lead ? [lead, ...tabs.filter((f) => f.id !== lead.id)] : [...tabs];
  return order.flatMap((f) => {
    const v = views.get(f.id);
    const own = leadLine(store.spy.value.get(f.id), v?.state === 'needsYou') ?? v?.word ?? '';
    const kids = (store.children.value.get(f.id) ?? []).map((k) => ({
      id: `${f.id}:${k.id}`,
      name: k.name,
      kind: k.role === 'teammate' ? 'Teammate' : 'Subagent',
      row: [k.state ? CHILD_WORD[k.state] : k.word, k.detail].filter(Boolean).join(' · '),
      open: f.id,
      depth: k.depth ?? 1,
    }));
    return [{ id: String(f.id), name: f.title, kind: f.id === lead?.id ? 'Lead' : 'Tab', row: own, open: f.id, depth: 0 }, ...kids];
  });
}

export function Running({ store, actions, run: r, lead: t, away }: Props & { run: Run; lead?: SessionFacts; away: JSX.Element | false }): JSX.Element {
  const tabs = store.sessions.value.filter((f) => f.alive && (f.project === t?.project || folderKey(f.folder) === r.key));
  const project = t?.project ?? tabs[0]?.project ?? '';
  const state = t ? store.status.value.sessions.get(t.id)?.state : undefined;
  const q = runsLink.questions.value;
  const block = t && q?.session_id === t.id && q.block && !q.block.done ? q.block : undefined;
  const asked = block ? block.questions.length : 0;
  // Answer: the recommended answer, sent to the lead on this click (held while it works), under the
  // panel's key: once, wherever it is answered.
  const key = block && t ? roundKey(t.id, leadRun(store, project, t.id), block.round, false) : '';
  const out = key ? answerOf(store, key) : null;
  const [refused, setRefused] = useState<string | null>(null);
  const answer = (): void => void (block && t && setRefused(answerLead(store, { key, text: answerText(block, []), lead: t.id })));
  const sheet = (): void => void (runsLink.cos.value = { project, folder: r.c.folder });
  // The brief's own delivery (the run's key), whatever else the composer sent since.
  const brief = r.id ? answerView(store.composer.delivered.value.get(r.id)) : null;
  const btn = (label: string, on: () => void): JSX.Element => (
    <button type="button" class="btn btn-quiet" onClick={on}>
      {label}
    </button>
  );
  const ask = block?.questions[0];
  const line: [string, JSX.Element | false] = !t?.alive
    ? [`The lead ended${t?.exitCode != null ? ` (exit ${t.exitCode})` : ''}. Resume its conversation to go on.`, !!t && btn('Resume the lead', () => actions.resume(t.id, false))]
    : asked && !out
      ? [`${ask!.q}${ask!.recommended ? ` (recommended: ${ask!.recommended})` : ''}${asked > 1 ? ` · and ${asked - 1} more in the panel` : ''}${refused ? ` (${refused})` : ''}`, btn('Answer', answer)]
      : asked
        ? // Its answer, truthfully (sending, waiting and why, sent, or failed and why), with Retry where it failed or waits on this window.
          [`${refused ? `${refused} · ` : ''}Your answer: `, <AnswerState key="a" a={out} retry={() => void setRefused(retryAnswer(store, key, t!.id))} />]
        : brief?.at === 'waiting'
          ? [`Your brief is ${brief.words}: nothing to do.`, false]
          : brief?.at === 'failed'
            ? [`Your brief was not sent (${brief.words}).`, btn('Send it again', () => t && r.id && store.composer.deliver(r.id, t.id, brief.text))]
            : state === 'needsYou'
              ? ['The lead needs you in its tab: a permission or a question.', btn('Show that tab', () => actions.activate(t.id))]
              : state === 'working'
                ? ['The lead is working. Nothing needs you.', false]
                : ['The lead is at its prompt: read its last message.', btn('Show that tab', () => actions.activate(t.id))];
  const plan = store.plans.byProject.value.get(project)?.plan as { tasks?: Array<{ state?: string }>; phases?: unknown[] } | undefined;
  const tasks = Array.isArray(plan?.tasks) ? plan.tasks : [];
  const Panel = walkLink.cosPanel;
  return (
    <Screen actions={actions} title={`Watching ${r.c.name}`} help="Your build is running. Click an agent to open its tab.">
      {away}
      <div class="wk-watch">
        <ul class="wk-tiles" aria-label="Agents">
          {tilesOf(store, t, tabs).map((x) => (
            <li key={x.id} data-kind={x.kind} data-depth={x.depth}>
              <button type="button" class="btn" aria-label={`Open ${x.name}`} onClick={() => actions.activate(x.open)}>
                <b>{x.name}</b>
                <span class="st-note" data-spy="">{`${x.kind}${x.row ? ` · ${x.row}` : ''}`}</span>
              </button>
            </li>
          ))}
        </ul>
        <div class="wk-main">
          <p class="st-row" role="status" aria-label="The lead">
            <span>{line[0]}</span>
            {line[1]}
          </p>
          <p class="st-row" aria-label="Build Map">
            <span>{tasks.length ? `Build Map: ${tasks.filter((x) => x.state === 'done').length} of ${tasks.length} tasks done${Array.isArray(plan?.phases) ? ` · ${plan.phases.length} phases` : ''}` : 'The Build Map fills in once the lead writes the plan.'}</span>
            {project && store.plans.on.value && btn('Open Build Map', () => store.plans.openMap(project))}
          </p>
          <div data-hook="cos-panel">{r.c.team !== 'solo' && (Panel && project ? <Panel store={store} actions={actions} project={project} folder={r.c.folder} /> : <p class="st-row">{btn('Open Chief of Staff', sheet)}</p>)}</div>
        </div>
      </div>
    </Screen>
  );
}
