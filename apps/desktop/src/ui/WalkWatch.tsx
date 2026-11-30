// Run plan…'s Watch view (the walkthrough's end; ui/Walkthrough.tsx), the `WalkWatch` chunk: the
// project's agents (a click opens the tab), the live previews (the Peek grid, on once per run), the
// lead's line (what it waits for and what to do), the Build Map line, the Chief of Staff panel
// (lane b's `walkLink.cosPanel`, else Open Chief of Staff), and the phone line.
import type { JSX } from 'preact';
import { useEffect } from 'preact/hooks';
import { runsLink } from '../runs';
import { folderKey } from '../state/projects';
import type { Actions, SessionFacts, Store } from '../state/store';
import { walkLink } from '../walkthrough';
import { rectOf } from './Popover';
import { Screen, type Run } from './Walkthrough';

interface Props {
  store: Store;
  actions: Actions;
}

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
  const asked = t && q?.session_id === t.id && q.block && !q.block.done ? q.block.questions.length : 0;
  const answer = (): void => void (runsLink.cos.value = { project, folder: r.c.folder });
  const receipt = store.composer.sent.value?.id === r.id ? store.composer.sent.value?.receipts.get(t?.id ?? -1) : undefined;
  const btn = (label: string, on: () => void): JSX.Element => (
    <button type="button" class="btn btn-quiet" onClick={on}>
      {label}
    </button>
  );
  const line: [string, JSX.Element | false] = !t?.alive
    ? [`The lead ended${t?.exitCode != null ? ` (exit ${t.exitCode})` : ''}. Resume its conversation to go on.`, !!t && btn('Resume the lead', () => actions.resume(t.id, false))]
    : asked
      ? [`The lead asked ${asked} question${asked > 1 ? 's' : ''}: they need you.`, btn('Answer', answer)]
      : receipt?.state === 'held'
        ? [`Your brief is waiting to be typed (${receipt.reason ?? 'the tab is busy'}): it goes by itself.`, false]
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
      <div data-hook="cos-panel">{Panel ? <Panel store={store} actions={actions} project={project} folder={r.c.folder} /> : r.c.team !== 'solo' && <p class="st-row">{btn('Open Chief of Staff', answer)}</p>}</div>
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
