// Run plan…'s Watch view (the walkthrough's end; ui/Walkthrough.tsx), the `WalkWatch` chunk: the
// project's agents (a click opens the tab), the live previews (the Peek grid, on once per run), the
// lead's line (what it waits for and what to do), the Build Map line, the Chief of Staff panel
// (the dock's, ui/CosDock.tsx, wired into `walkLink.cosPanel` as this chunk loads, before the view
// first draws: no redraw race, `ready`), and the phone line. The lead's questions are answered in one click here
// (Answer: the recommended answers, ui/cosAnswer.ts `answerLead`, the user's decision 2026-11-30),
// or one by one in the panel, under one key: a round goes once.
import type { ComponentType, JSX } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { runsLink } from '../runs';
import { answerText } from '../state/cosPrompts';
import { folderKey } from '../state/projects';
import type { Actions, SessionFacts, Store } from '../state/store';
import { walkLink, type CosPanelProps } from '../walkthrough';
import { answerLead, answerOf, answerView, leadRun, roundKey } from './cosAnswer';
import type { DockProps } from './CosDock';
import { rectOf } from './Popover';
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
 * The dock's chunk loaded and the panel wired: the walkthrough shows this view only after it (its
 * own chunk, the dock's, shared with the workspace's dock; a static import split Preact's hooks out
 * of the main bundle, K7).
 */
export const ready: Promise<void> = import('./CosDock').then((m) => {
  Dock = m.CosDock;
  walkLink.cosPanel ??= CosPanel;
});

export function Running({ store, actions, run: r, lead: t, away }: Props & { run: Run; lead?: SessionFacts; away: JSX.Element | false }): JSX.Element {
  const ui = actions.peek;
  const tabs = store.sessions.value.filter((f) => f.alive && (f.project === t?.project || folderKey(f.folder) === r.key));
  const project = t?.project ?? tabs[0]?.project ?? '';
  // The live previews (the Peek grid), on once for this run.
  useEffect(() => {
    if (ui && project && !r.grid && !ui.gridOn(project)) ui.toggleGrid(project);
    r.grid = true;
  }, [project]);
  const views = store.status.value.sessions;
  const state = t ? views.get(t.id)?.state : undefined;
  const q = runsLink.questions.value;
  const block = t && q?.session_id === t.id && q.block && !q.block.done ? q.block : undefined;
  const asked = block ? block.questions.length : 0;
  // Answer: the round's recommended answers, sent to the lead on this click (held while it works),
  // under the sheet's and the panel's key: once, wherever it is answered.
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
  const line: [string, JSX.Element | false] = !t?.alive
    ? [`The lead ended${t?.exitCode != null ? ` (exit ${t.exitCode})` : ''}. Resume its conversation to go on.`, !!t && btn('Resume the lead', () => actions.resume(t.id, false))]
    : asked && !(out && out.at !== 'failed')
      ? [`The lead asked ${asked} question${asked > 1 ? 's' : ''}: they need you. Answer sends the recommended answers; or change them in the panel below.${refused ? ` (${refused})` : out ? ` (${out.words})` : ''}`, btn('Answer', answer)]
      : asked
        ? [`Your answers: ${out!.words}.`, false]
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
    <Screen actions={actions} title={`Watching ${r.c.name}`} help="Your plan is running. Click an agent to open its tab.">
      {away}
      <p class="st-row" role="status" aria-label="The lead">
        <span>{line[0]}</span>
        {line[1]}
      </p>
      <ul class="wk-tiles" aria-label="Agents">
        {tabs.map((f) => (
          <li key={f.id}>
            <button type="button" class="btn" aria-label={`Open ${f.title}`} onClick={() => actions.activate(f.id)}>
              <b>{f.title}</b>
              <span class="st-note">{`${f.id === t?.id ? 'Lead · ' : ''}${views.get(f.id)?.word ?? ''}`}</span>
            </button>
          </li>
        ))}
      </ul>
      {ui && project && (
        <p class="st-row">
          <button type="button" class="btn" aria-pressed={ui.gridOn(project)} onClick={() => ui.toggleGrid(project)}>
            Live previews
          </button>
          <span class="st-note">under the terminal: each agent's screen, live</span>
        </p>
      )}
      <p class="st-row" aria-label="Build Map">
        <span>{tasks.length ? `Build Map: ${tasks.filter((x) => x.state === 'done').length} of ${tasks.length} tasks done${Array.isArray(plan?.phases) ? ` · ${plan.phases.length} phases` : ''}` : 'The Build Map fills in once the lead writes the tickets.'}</span>
        {project && store.plans.on.value && btn('Open Build Map', () => store.plans.openMap(project))}
      </p>
      <div data-hook="cos-panel">{r.c.team !== 'solo' && (Panel && project ? <Panel store={store} actions={actions} project={project} folder={r.c.folder} /> : <p class="st-row">{btn('Open Chief of Staff', sheet)}</p>)}</div>
      <p class="st-row">
        <span class="st-note">Your phone shows this too. Pair it in Phone if you haven't.</span>
        <button type="button" class="btn" onClick={(e) => (store.overlay.value = { kind: 'phone', anchor: rectOf(e.currentTarget) })}>
          Phone…
        </button>
      </p>
      <button type="button" class="btn btn-ghost" onClick={() => (walkLink.open.value = { folder: r.c.folder, step: 0 })}>
        Run another plan…
      </button>
    </Screen>
  );
}
