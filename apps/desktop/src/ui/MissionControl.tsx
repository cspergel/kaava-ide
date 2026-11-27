// Mission Control (the controller plan, M1.7; §2.4): one calm page of every shown project with a
// plan, its chip ("Phase 2/4 · 6/10"), its attention counts and its tabs' states, Needs you first;
// a click opens that project's Build Map. Under them, each project read and found without a plan,
// whose click opens its Build Map's empty state (the planning presets), with its first preset
// beside it ("Map this project" for an existing project, else "Create a build plan"). In the Build Map's chunk
// (ui/BuildMap.tsx's `Board` renders it), its styles there too. Static: it renders on its signals
// only, and nothing ticks.
import type { JSX } from 'preact';
import { chipFacts, chipWords } from '../plan';
import type { RowState } from '../state/status';
import { close, Sheet, type Props } from './BuildMap';
import { Chip } from './Chip';
import { Icon } from './icons';
import { PlanPresets } from './PlanPresets';
import { Glyph } from './StateBadge';
import { folderKey, folderName, type ProjectKey } from '../state/projects';

/** How often it rendered (tests' counter). */
export const missionCounters = { mission: 0 };

/** Attention first: Needs you, then Failed, Done, Working, Idle. */
const ORDER: readonly RowState[] = ['needsYou', 'failed', 'done', 'working', 'idle'];

export function MissionControl(props: Props): JSX.Element {
  missionCounters.mission++;
  const { store } = props;
  const plans = store.plans.byProject.value;
  // A project binder's other folders that have a plan (the binders plan, PB13): a sub-line each, under its row.
  const subLines = (key: ProjectKey): JSX.Element[] =>
    (store.binders.value?.others(key) ?? []).flatMap((root) => {
      const facts = chipFacts(plans.get(folderKey(root))?.plan);
      return facts ? [<span class="mc-sub" key={root} title={root}>{`└ ${folderName(root)} · ${chipWords(facts)}`}</span>] : [];
    });
  const rows = new Map(store.status.value.rows.map((r) => [r.project, r]));
  const withPlan = store.projects.value.filter((p) => plans.get(p.key)?.plan);
  // Read and found without a plan: each a way in to its Build Map's empty state (Create a build
  // plan). A project not read yet (no folder, or its `plan` not come) is counted, not offered.
  const noPlan = store.projects.value.filter((p) => plans.has(p.key) && !plans.get(p.key)!.plan);
  const without = store.projects.value.length - withPlan.length;
  // A stable sort: projects of the same attention keep the sidebar's order.
  const sorted = [...withPlan].sort((a, b) => ORDER.indexOf(rows.get(a.key)?.state ?? 'idle') - ORDER.indexOf(rows.get(b.key)?.state ?? 'idle'));
  return (
    <Sheet {...props} label="Mission Control">
      <header class="bm-head">
        <h2>Mission Control</h2>
        <button type="button" class="icon-btn" aria-label="Close Mission Control" onClick={() => close(props)}>
          <Icon name="x" />
        </button>
      </header>
      {sorted.length === 0 ? (
        <p class="note">No project has a build plan yet (docs/BUILD-PLAN.md, kept by its lead agent).</p>
      ) : (
        <ul class="mc-list">
          {sorted.map((p) => {
            const row = rows.get(p.key);
            const facts = chipFacts(plans.get(p.key)!.plan);
            const tabs = store.sessions.value.filter((s) => s.project === p.key && s.alive);
            return (
              <li key={p.key}>
                <button type="button" class="mc-row" data-project={p.key} onClick={() => store.plans.openMap(p.key)}>
                  <Glyph state={row?.state ?? 'idle'} />
                  <span class="mc-name">{p.name}</span>
                  <span class="mc-chip">{facts ? chipWords(facts) : 'No phases'}</span>
                  <span class="mc-counts">{row?.counts ?? 'Idle'}</span>
                  <span class="mc-tabs">
                    {tabs.map((s) => (
                      <span key={s.id} class="mc-tab" title={store.status.value.sessions.get(s.id)?.label}>
                        <Chip n={s.chip} />
                        <Glyph state={store.status.value.sessions.get(s.id)?.state ?? 'idle'} />
                      </span>
                    ))}
                  </span>
                </button>
                {subLines(p.key)}
              </li>
            );
          })}
        </ul>
      )}
      {without > 0 && <p class="note">{`${without} project${without === 1 ? '' : 's'} without a plan`}</p>}
      {noPlan.length > 0 && (
        <ul class="mc-list">
          {noPlan.map((p) => (
            <li key={p.key}>
              <span class="mc-none-row">
                <button type="button" class="mc-none" data-project={p.key} onClick={() => store.plans.openMap(p.key)}>
                  <span class="mc-name">{p.name}</span>
                  <span class="mc-counts">No plan · Create</span>
                </button>
                {/* Its first planning preset ("Map this project" for an existing project), the rest in its empty state. */}
                <PlanPresets {...props} project={p.key} first />
              </span>
              {subLines(p.key)}
            </li>
          ))}
        </ul>
      )}
    </Sheet>
  );
}
