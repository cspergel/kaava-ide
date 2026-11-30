// The planning presets (the controller plan, "Decided 2026-11-27 (the user): planning presets for
// existing projects"): for a project without a plan, the ways to start one (state/playbooks.ts
// `planPresets`), "Map this project" first for an existing project and "Create a build plan" first
// for a new folder. Shown in the Build Map's empty state, the empty project's screen (its own lazy
// chunk, loaded by ui/mount.tsx) and, as its first preset alone, on Mission Control's rows without
// a plan. A preset fills the composer for the lead (To, Mode, the text) and never sends: the
// user's Enter does. On the empty project's screen there is no tab yet: it also starts a plain
// Claude tab, exactly as Start's "Start a new Claude tab for this" (MC7), the message held for it.
// The survey (`plan_survey`, names and sizes) is asked for when it shows. During a Chief of Staff
// run on the project (ui/cosRun.ts) none is offered: its state is shown instead, so no second
// planning prompt reaches the run's lead (the user's run, 2026-11-30).
import type { JSX } from 'preact';
import { useEffect } from 'preact/hooks';
import { FEATURE_PLAN_SOURCE } from '../plan';
import { MODE_LABEL } from '../state/composeLogic';
import { fill, planPresets, type Playbook } from '../state/playbooks';
import type { ProjectKey } from '../state/projects';
import type { Actions, Store } from '../state/store';
import { openWalk } from '../walkthrough';
import { adoptCss } from './adopt-css';
import { cosRun } from './cosRun';
import css from './presets.css?inline';

interface Props {
  store: Store;
  actions: Actions;
  project: ProjectKey;
  /** Only the first preset (Mission Control's row). */
  first?: boolean;
  /** No Claude tab in the project yet: a plain one is started for the message. */
  spawn?: boolean;
}

export function PlanPresets({ store, actions, project, first, spawn }: Props): JSX.Element {
  adoptCss('presets', css);
  const { plans, composer: c } = store;
  useEffect(() => plans.askSurvey(project), [project]);
  // A Chief of Staff run on the project (ui/cosRun.ts): no prompt competes with its lead's.
  const run = cosRun(store, project);
  if (run) {
    if (first) return <span class="preset-note" data-cos-run>{run.words}</span>;
    const folder = store.model.get(project)?.folder ?? null;
    return (
      <div class="plan-presets" role="group" aria-label="Plan this project" data-cos-run>
        <span class="preset-note">{`${run.words}. The lead writes docs/BUILD-PLAN.md itself; no planning prompt goes to it meanwhile.`}</span>
        {run.walk && folder && (
          <button
            type="button"
            class="btn btn-ghost"
            onClick={() => {
              plans.close();
              openWalk({ folder });
            }}
          >
            Show the run
          </button>
        )}
      </div>
    );
  }
  const survey = plans.surveys.value.get(project);
  const list = planPresets(survey);
  const pick = (p: Playbook): void => {
    plans.close();
    c.summon();
    c.play({ mode: p.mode, ...fill(p) });
    if (spawn) c.newTab(() => actions.spawn('claude'));
  };
  const hint = (p: Playbook): string => `${MODE_LABEL[p.mode]} · suits /effort ${p.effort}`;
  const button = (p: Playbook, i: number): JSX.Element => (
    <button type="button" class={i === 0 ? 'btn' : 'btn btn-ghost'} data-preset={p.id} title={hint(p)} disabled={!c.ready.value} onClick={() => pick(p)}>
      {p.label}
    </button>
  );
  if (first) return button(list[0], 1);
  const kaava = survey?.kaava_plans === true && plans.features.value.includes(FEATURE_PLAN_SOURCE);
  return (
    <div class="plan-presets" role="group" aria-label="Plan this project">
      {list.map((p, i) => (
        <span class="preset" key={p.id}>
          {button(p, i)}
          <span class="hint">{hint(p)}</span>
        </span>
      ))}
      {kaava && (
        <span class="preset">
          <button
            type="button"
            class="btn btn-ghost"
            data-preset="kaava_plans"
            onClick={() => {
              plans.setSource(project, 'kaava_plans');
              plans.openMap(project);
            }}
          >
            Show docs/plans/ as Kaava plans
          </button>
          <span class="hint">read as it is · nothing typed</span>
        </span>
      )}
      <span class="preset-note">{spawn ? 'Starts a Claude tab and fills the composer' : 'Fills the composer'}; nothing is sent until you press Enter.</span>
    </div>
  );
}
